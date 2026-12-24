//! Constant-work Argon2 timing & semaphore saturation tests (`BL-15 / V41`, `TC-AUTH-TIMING-01`).
//!
//! Verifies every register and login branch performs exactly 1 Argon2 hash or verify outside any
//! DB transaction (`pg_stat_activity` shows zero `idle in transaction`), identical JSON bodies on
//! enumeration-sensitive responses (`202` register, `401` login), and `503 service_unavailable`
//! with zero DB mutations when all Argon2 semaphore permits are exhausted.

use std::time::Duration;

use event_platform::{
    app::App, errors::AppError, models::users::RegisterParams, services::identity,
};
use loco_rs::{app::AppContext, testing::prelude::*};
use sea_orm::{ConnectionTrait, DbBackend, Statement};
use serde_json::{json, Value};
use serial_test::serial;

use crate::{
    requests::multi_account::{assert_error, audits, enable_multi_account, Browser},
    support::{create_session_for_user, create_user, execute, reload, TEST_PASSWORD},
};

fn register_params(email: &str) -> RegisterParams {
    RegisterParams {
        email: email.to_string(),
        password: TEST_PASSWORD.to_string(),
        name: "Timing Tester".to_string(),
        subscribe_event_announcements: true,
    }
}

async fn count_rows(ctx: &AppContext, table: &str) -> i64 {
    ctx.db
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            format!("SELECT count(*)::bigint AS n FROM {table}"),
        ))
        .await
        .expect("row count query")
        .expect("row count")
        .try_get("", "n")
        .expect("count value")
}

#[tokio::test]
#[serial]
async fn tc_auth_timing_01_all_branches_single_argon2_outside_tx_and_503_saturation() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context;

    // Warm dummy_hash OnceLock before resetting call counters.
    let _ = identity::login(&ctx, "warmup-missing@example.test", TEST_PASSWORD, None).await;

    let existing = create_user(&ctx, "timing-active@example.test", TEST_PASSWORD, true).await;
    let locked = create_user(&ctx, "timing-locked@example.test", TEST_PASSWORD, true).await;
    execute(
        &ctx,
        "UPDATE users SET locked_until = now() + interval '15 minutes' WHERE id = $1",
        vec![locked.id.into()],
    )
    .await;
    let unverified =
        create_user(&ctx, "timing-unverified@example.test", TEST_PASSWORD, false).await;
    let suspended = create_user(&ctx, "timing-suspended@example.test", TEST_PASSWORD, true).await;
    execute(
        &ctx,
        "UPDATE users SET status = 'suspended', status_reason = 'test suspension' WHERE id = $1",
        vec![suspended.id.into()],
    )
    .await;

    // 1. Register new email -> 1 hash, 0 verify.
    identity::reset_argon2_call_counts();
    identity::register(&ctx, &register_params("timing-new@example.test"))
        .await
        .expect("new register");
    assert_eq!(identity::argon2_call_counts(), (1, 0), "register new");

    // 2. Register existing email -> 1 hash, 0 verify.
    identity::reset_argon2_call_counts();
    identity::register(&ctx, &register_params(&existing.email))
        .await
        .expect("existing register");
    assert_eq!(identity::argon2_call_counts(), (1, 0), "register existing");

    // 3. Login missing email -> 0 hash, 1 verify (dummy_verify).
    identity::reset_argon2_call_counts();
    let res = identity::login(&ctx, "missing-user@example.test", TEST_PASSWORD, None).await;
    assert!(matches!(res, Err(AppError::InvalidCredentials)));
    assert_eq!(identity::argon2_call_counts(), (0, 1), "login missing");

    // 4. Login locked user -> 0 hash, 1 verify (dummy_verify).
    identity::reset_argon2_call_counts();
    let res = identity::login(&ctx, &locked.email, TEST_PASSWORD, None).await;
    assert!(matches!(res, Err(AppError::InvalidCredentials)));
    assert_eq!(identity::argon2_call_counts(), (0, 1), "login locked");

    // 5. Login wrong password -> 0 hash, 1 verify.
    identity::reset_argon2_call_counts();
    let res = identity::login(&ctx, &existing.email, "wrong horse battery staple", None).await;
    assert!(matches!(res, Err(AppError::InvalidCredentials)));
    assert_eq!(identity::argon2_call_counts(), (0, 1), "login wrong pass");

    // Reset failed_login_attempts before checking valid/suspended/unverified state cleanly.
    execute(
        &ctx,
        "UPDATE users SET failed_login_attempts = 0 WHERE id = $1",
        vec![existing.id.into()],
    )
    .await;

    // 6. Login unverified right password -> 0 hash, 1 verify.
    identity::reset_argon2_call_counts();
    let res = identity::login(&ctx, &unverified.email, TEST_PASSWORD, None).await;
    assert!(matches!(res, Err(AppError::EmailNotVerified)));
    assert_eq!(identity::argon2_call_counts(), (0, 1), "login unverified");

    // 7. Login suspended right password -> 0 hash, 1 verify.
    identity::reset_argon2_call_counts();
    let res = identity::login(&ctx, &suspended.email, TEST_PASSWORD, None).await;
    assert!(matches!(res, Err(AppError::AccountSuspended)));
    assert_eq!(identity::argon2_call_counts(), (0, 1), "login suspended");

    // 8. Login active verified right password -> 0 hash, 1 verify.
    identity::reset_argon2_call_counts();
    let res = identity::login(&ctx, &existing.email, TEST_PASSWORD, None).await;
    assert!(res.is_ok());
    assert_eq!(identity::argon2_call_counts(), (0, 1), "login valid");

    // 9. Prove Argon2 wait / hashing NEVER holds an open transaction (`idle in transaction` == 0).
    let held = identity::drain_argon2_permits();
    let mut held_slot = Some(held);
    let tx_check_params = register_params("timing-tx-check@example.test");
    let reg_fut = identity::register(&ctx, &tx_check_params);
    let login_fut = identity::login(&ctx, &existing.email, TEST_PASSWORD, None);
    let inspector_fut = async {
        tokio::time::sleep(Duration::from_millis(150)).await;
        let idle_in_tx: i64 = ctx
            .db
            .query_one_raw(Statement::from_string(
                DbBackend::Postgres,
                "SELECT count(*)::bigint AS n FROM pg_stat_activity \
                 WHERE datname = current_database() \
                   AND pid <> pg_backend_pid() \
                   AND state = 'idle in transaction'",
            ))
            .await
            .expect("pg_stat_activity")
            .expect("row")
            .try_get("", "n")
            .expect("count");
        assert_eq!(
            idle_in_tx, 0,
            "register/login must never hold an open DB transaction while waiting for Argon2"
        );
        // Release permits so the pending register/login complete immediately.
        held_slot.take();
    };
    let (r_tx, l_tx, ()) = tokio::join!(reg_fut, login_fut, inspector_fut);
    r_tx.expect("register completes after permit release");
    l_tx.expect("login completes after permit release");

    // 10. Saturation (0 permits) across ALL branches concurrently -> all return 503 with 0 hashes
    // and ZERO DB row mutations.
    let users_before = count_rows(&ctx, "users").await;
    let prefs_before = count_rows(&ctx, "notification_preferences").await;
    let existing_before = reload(&ctx, existing.id).await;
    let locked_before = reload(&ctx, locked.id).await;

    identity::reset_argon2_call_counts();
    let _saturated = identity::drain_argon2_permits();
    let p_new = register_params("timing-503-new@example.test");
    let p_old = register_params(&existing.email);
    let (s_reg_new, s_reg_old, s_miss, s_lock, s_wrong, s_unv, s_susp, s_ok) = tokio::join!(
        identity::register(&ctx, &p_new),
        identity::register(&ctx, &p_old),
        identity::login(&ctx, "missing-503@example.test", TEST_PASSWORD, None),
        identity::login(&ctx, &locked.email, TEST_PASSWORD, None),
        identity::login(&ctx, &existing.email, "wrong horse battery staple", None),
        identity::login(&ctx, &unverified.email, TEST_PASSWORD, None),
        identity::login(&ctx, &suspended.email, TEST_PASSWORD, None),
        identity::login(&ctx, &existing.email, TEST_PASSWORD, None),
    );
    drop(_saturated);

    assert!(matches!(s_reg_new, Err(AppError::ServiceUnavailable(_))));
    assert!(matches!(s_reg_old, Err(AppError::ServiceUnavailable(_))));
    assert!(matches!(s_miss, Err(AppError::ServiceUnavailable(_))));
    assert!(matches!(s_lock, Err(AppError::ServiceUnavailable(_))));
    assert!(matches!(s_wrong, Err(AppError::ServiceUnavailable(_))));
    assert!(matches!(s_unv, Err(AppError::ServiceUnavailable(_))));
    assert!(matches!(s_susp, Err(AppError::ServiceUnavailable(_))));
    assert!(matches!(s_ok, Err(AppError::ServiceUnavailable(_))));
    assert_eq!(
        identity::argon2_call_counts(),
        (0, 0),
        "saturated 503 must not increment Argon2 counters"
    );
    assert_eq!(count_rows(&ctx, "users").await, users_before);
    assert_eq!(
        count_rows(&ctx, "notification_preferences").await,
        prefs_before
    );
    let existing_after = reload(&ctx, existing.id).await;
    assert_eq!(
        existing_after.failed_login_attempts,
        existing_before.failed_login_attempts
    );
    assert_eq!(existing_after.last_login_at, existing_before.last_login_at);
    let locked_after = reload(&ctx, locked.id).await;
    assert_eq!(locked_after.locked_until, locked_before.locked_until);
}

#[tokio::test]
#[serial]
async fn tc_auth_timing_01_http_bodies_identical_and_503_on_saturation() {
    request::<App, _, _>(|request, ctx| async move {
        let active = create_user(&ctx, "http-active@example.test", TEST_PASSWORD, true).await;
        let locked = create_user(&ctx, "http-locked@example.test", TEST_PASSWORD, true).await;
        execute(
            &ctx,
            "UPDATE users SET locked_until = now() + interval '15 minutes' WHERE id = $1",
            vec![locked.id.into()],
        )
        .await;
        let unverified =
            create_user(&ctx, "http-unverified@example.test", TEST_PASSWORD, false).await;
        let suspended =
            create_user(&ctx, "http-suspended@example.test", TEST_PASSWORD, true).await;
        execute(
            &ctx,
            "UPDATE users SET status = 'suspended', status_reason = 'test suspension' WHERE id = $1",
            vec![suspended.id.into()],
        )
        .await;

        let guest = crate::support::fetch_guest_csrf(&request).await;
        use crate::support::TestRequestSessionExt;

        // Warm dummy_hash before resetting counts.
        let _ = request
            .post("/api/v1/auth/login")
            .with_guest_csrf(&guest)
            .json(&json!({"email": "warmup@example.test", "password": TEST_PASSWORD}))
            .await;

        // Register: new vs existing email return identical 202 body + 1 hash each.
        identity::reset_argon2_call_counts();
        let r_new = request
            .post("/api/v1/auth/register")
            .with_guest_csrf(&guest)
            .json(&json!({"email": "http-new@example.test", "password": TEST_PASSWORD, "name": "New"}))
            .await;
        assert_eq!(identity::argon2_call_counts(), (1, 0));

        identity::reset_argon2_call_counts();
        let r_old = request
            .post("/api/v1/auth/register")
            .with_guest_csrf(&guest)
            .json(&json!({"email": active.email, "password": TEST_PASSWORD, "name": "Dup"}))
            .await;
        assert_eq!(identity::argon2_call_counts(), (1, 0));
        assert_eq!(r_new.status_code().as_u16(), 202);
        assert_eq!(r_old.status_code().as_u16(), 202);
        assert_eq!(r_new.text(), r_old.text(), "register 202 bodies must match");

        // Login: missing, locked, wrong password return identical 401 body + 1 verify each.
        let mut bodies_401 = Vec::new();
        for email_pass in [
            ("http-missing@example.test", TEST_PASSWORD),
            (locked.email.as_str(), TEST_PASSWORD),
            (active.email.as_str(), "wrong horse battery staple"),
        ] {
            identity::reset_argon2_call_counts();
            let resp = request
                .post("/api/v1/auth/login")
                .with_guest_csrf(&guest)
                .json(&json!({"email": email_pass.0, "password": email_pass.1}))
                .await;
            assert_eq!(resp.status_code().as_u16(), 401);
            assert_eq!(identity::argon2_call_counts(), (0, 1));
            bodies_401.push(resp.text());
        }
        assert_eq!(bodies_401[0], bodies_401[1]);
        assert_eq!(bodies_401[1], bodies_401[2]);

        // Unverified & suspended return 403 + 1 verify each.
        identity::reset_argon2_call_counts();
        let resp_unv = request
            .post("/api/v1/auth/login")
            .with_guest_csrf(&guest)
            .json(&json!({"email": unverified.email, "password": TEST_PASSWORD}))
            .await;
        assert_eq!(resp_unv.status_code().as_u16(), 403);
        assert_eq!(identity::argon2_call_counts(), (0, 1));

        identity::reset_argon2_call_counts();
        let resp_susp = request
            .post("/api/v1/auth/login")
            .with_guest_csrf(&guest)
            .json(&json!({"email": suspended.email, "password": TEST_PASSWORD}))
            .await;
        assert_eq!(resp_susp.status_code().as_u16(), 403);
        assert_eq!(identity::argon2_call_counts(), (0, 1));

        // Reset failed attempts before HTTP 503 saturation check.
        execute(
            &ctx,
            "UPDATE users SET failed_login_attempts = 0 WHERE id = $1",
            vec![active.id.into()],
        )
        .await;
        let users_before = count_rows(&ctx, "users").await;
        let active_before = reload(&ctx, active.id).await;

        identity::reset_argon2_call_counts();
        let _saturated = identity::drain_argon2_permits();
        let (h1, h2, h3, h4, h5) = tokio::join!(
            request
                .post("/api/v1/auth/register")
                .with_guest_csrf(&guest)
                .json(&json!({
                    "email": "http-503-new@example.test",
                    "password": TEST_PASSWORD,
                    "name": "Blocked"
                })),
            request
                .post("/api/v1/auth/register")
                .with_guest_csrf(&guest)
                .json(&json!({
                    "email": active.email,
                    "password": TEST_PASSWORD,
                    "name": "Blocked"
                })),
            request
                .post("/api/v1/auth/login")
                .with_guest_csrf(&guest)
                .json(&json!({
                    "email": "http-503-missing@example.test",
                    "password": TEST_PASSWORD
                })),
            request
                .post("/api/v1/auth/login")
                .with_guest_csrf(&guest)
                .json(&json!({
                    "email": locked.email,
                    "password": TEST_PASSWORD
                })),
            request
                .post("/api/v1/auth/login")
                .with_guest_csrf(&guest)
                .json(&json!({
                    "email": active.email,
                    "password": "wrong horse battery staple"
                })),
        );
        drop(_saturated);

        for resp in [h1, h2, h3, h4, h5] {
            assert_eq!(resp.status_code().as_u16(), 503, "{}", resp.text());
            let body: Value = serde_json::from_str(&resp.text()).expect("503 JSON");
            assert_eq!(body["error"], "service_unavailable", "{body}");
        }
        assert_eq!(identity::argon2_call_counts(), (0, 0));
        assert_eq!(count_rows(&ctx, "users").await, users_before);
        assert_eq!(reload(&ctx, active.id).await.failed_login_attempts, active_before.failed_login_attempts);
    })
    .await;
}

/// MA-T11-10: `TC-AUTH-TIMING-01` in add mode. With a valid context (a signed-in browser, the
/// flag on), an unknown email and a known email with a wrong password each run exactly one
/// Argon2 verification, answer the identical 401 body, and write one `account_add_denied` row
/// (`invalid_credentials`, no target) on the same code path.
#[tokio::test]
#[serial]
async fn ma_t11_10_add_mode_unknown_email_and_wrong_password_do_the_same_work() {
    request::<App, _, _>(|request, ctx| async move {
        enable_multi_account(&ctx).await;
        let active = create_user(&ctx, "ma-t11-10-active@example.test", TEST_PASSWORD, true).await;
        let known = create_user(&ctx, "ma-t11-10-known@example.test", TEST_PASSWORD, true).await;
        let session = create_session_for_user(&ctx, &active).await;
        let mut browser = Browser::with(Some(&session.secret), None);

        // Warm dummy_hash before counting.
        let _ = identity::login(&ctx, "ma-t11-10-warmup@example.test", TEST_PASSWORD, None).await;

        let mut bodies = Vec::new();
        for (email, password) in [
            ("ma-t11-10-missing@example.test", TEST_PASSWORD),
            (known.email.as_str(), "wrong horse battery staple"),
        ] {
            identity::reset_argon2_call_counts();
            let resp = browser
                .login_with(&request, email, password, Some("add_account"), None)
                .await;
            assert_error(&resp, 401, "invalid_credentials");
            assert_eq!(identity::argon2_call_counts(), (0, 1), "{email}");
            bodies.push(resp.text());
        }
        assert_eq!(bodies[0], bodies[1], "add-mode 401 bodies must match");

        let rows = audits(&ctx, "account_add_denied").await;
        assert_eq!(rows.len(), 2, "one denial row each");
        for row in &rows {
            assert_eq!(row.reason.as_deref(), Some("invalid_credentials"));
            assert_eq!(row.actor_user_id, Some(active.id));
            assert_eq!(row.target_user_id, None);
        }
    })
    .await;
}
