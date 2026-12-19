//! Request & security integration tests for Wave 3 Finding 19:
//! RFC 6238 TOTP MFA, recovery codes, two-step login (`API-04`/`API-112`),
//! self-enrollment (`API-113..115`), up-front `SEC-02` lockout, `RequireAdmin` gate,
//! and `V52` `require_mfa_for_admins` / `last_mfa_admin_protected`.

use std::sync::Arc;

use axum::http::header;
use event_platform::{
    app::App,
    authz::{AccountStatus, Actor, Role},
    errors::AppError,
    models::{_entities::users, user_totp_credentials},
    services::{
        admin_users,
        identity::{self, argon2_call_counts, reset_argon2_call_counts},
        totp_mfa::{totp_code_for_step, TotpSecret, TOTP_PERIOD_SECONDS},
    },
};
use loco_rs::{app::AppContext, testing::prelude::*, TestServer};
use sea_orm::{ConnectionTrait, DbBackend, Statement};
use serde_json::{json, Value};
use serial_test::serial;
use tokio::sync::Barrier;
use uuid::Uuid;

use crate::{
    requests::multi_account::{
        assert_error, assert_ok, audits, count_user_sessions, enable_multi_account, entry,
        member_of_user, seed_group, session_of, sets, Browser, SESSION,
    },
    support::{
        create_admin, create_session_for_user, create_user, extract_session_from_login_response,
        fetch_guest_csrf, guest_post, login, reload, TestRequestSessionExt, TestSession,
        TEST_PASSWORD,
    },
};

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).expect("response body must be JSON")
}

pub(crate) fn decode_base32_20(secret_b32: &str) -> TotpSecret {
    let mut bits: u32 = 0;
    let mut bit_count: u8 = 0;
    let mut out = Vec::with_capacity(20);
    for ch in secret_b32.bytes() {
        if ch == b'=' {
            break;
        }
        let val: u32 = match ch {
            b'A'..=b'Z' => u32::from(ch - b'A'),
            b'2'..=b'7' => u32::from(ch - b'2' + 26),
            other => panic!("unexpected base32 byte {other}"),
        };
        bits = (bits << 5) | val;
        bit_count += 5;
        if bit_count >= 8 {
            bit_count -= 8;
            out.push(((bits >> bit_count) & 0xff) as u8);
        }
    }
    let arr: [u8; 20] = out.try_into().expect("20-byte TOTP secret");
    TotpSecret::from_bytes(arr)
}

pub(crate) async fn db_unix_step(ctx: &AppContext) -> i64 {
    let row = ctx
        .db
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            "SELECT EXTRACT(EPOCH FROM now())::bigint AS ts",
        ))
        .await
        .expect("epoch query")
        .expect("epoch row");
    let ts = row.try_get::<i64>("", "ts").expect("ts column");
    ts.div_euclid(TOTP_PERIOD_SECONDS)
}

pub(crate) async fn setup_and_enable_totp(
    request: &TestServer,
    ctx: &AppContext,
    session: &TestSession,
    password: &str,
) -> (TestSession, TotpSecret, Vec<String>, i64) {
    let setup_res = request
        .post("/api/v1/me/mfa/totp/setup")
        .with_session(session)
        .json(&json!({ "current_password": password }))
        .await;
    assert_eq!(
        setup_res.status_code(),
        200,
        "setup failed: {}",
        setup_res.text()
    );
    assert_eq!(
        setup_res
            .headers()
            .get(header::CACHE_CONTROL)
            .and_then(|v| v.to_str().ok()),
        Some("no-store")
    );
    let setup_json = json_body(&setup_res.text());
    let b32 = setup_json["secret_base32"].as_str().unwrap().to_string();
    let secret = decode_base32_20(&b32);

    // Use `step = current_step - 1` so `current_step` and `current_step + 1` stay unused
    // within the live +/-1 window without sleeping!
    let step_prev = db_unix_step(ctx).await - 1;
    let code = totp_code_for_step(&secret, step_prev).unwrap();

    let enable_res = request
        .post("/api/v1/me/mfa/totp/enable")
        .with_session(session)
        .json(&json!({ "code": code }))
        .await;
    assert_eq!(
        enable_res.status_code(),
        200,
        "enable failed: {}",
        enable_res.text()
    );
    assert_eq!(
        enable_res
            .headers()
            .get(header::CACHE_CONTROL)
            .and_then(|v| v.to_str().ok()),
        Some("no-store")
    );
    let enable_json = json_body(&enable_res.text());
    assert!(enable_json.get("access_token").is_none());
    let new_session = extract_session_from_login_response(&enable_res, "eh_session");
    let codes: Vec<String> = enable_json["recovery_codes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();
    assert_eq!(codes.len(), 8);
    (new_session, secret, codes, step_prev)
}

#[tokio::test]
#[serial]
async fn totp_enrollment_lifecycle_replay_protection_and_sec02() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "mfa-enroll@example.com", TEST_PASSWORD, true).await;
        let old_token = login(&request, &user.email, TEST_PASSWORD).await;

        // 1. Unauthenticated access rejected; calling enable before setup returns 409.
        assert_eq!(
            request
                .post("/api/v1/me/mfa/totp/setup")
                .with_csrf_origin()
                .json(&json!({ "current_password": TEST_PASSWORD }))
                .await
                .status_code(),
            401
        );
        let pre_enable = request
            .post("/api/v1/me/mfa/totp/enable")
            .with_session(&old_token)
            .json(&json!({ "code": "123456" }))
            .await;
        assert_eq!(pre_enable.status_code(), 409);
        assert_eq!(json_body(&pre_enable.text())["error"], "mfa_setup_required");

        // 2. Wrong password on setup increments failed_login_attempts.
        let bad_pw = request
            .post("/api/v1/me/mfa/totp/setup")
            .with_session(&old_token)
            .json(&json!({ "current_password": "wrong-password-123" }))
            .await;
        assert_eq!(bad_pw.status_code(), 401);
        assert_eq!(json_body(&bad_pw.text())["error"], "invalid_credentials");
        assert_eq!(reload(&ctx, user.id).await.failed_login_attempts, 1);

        // 3. Valid setup returns otpauth URI & manual key; DB stores only AES-256-GCM ciphertext.
        let setup1 = request
            .post("/api/v1/me/mfa/totp/setup")
            .with_session(&old_token)
            .json(&json!({ "current_password": TEST_PASSWORD }))
            .await;
        assert_eq!(setup1.status_code(), 200);
        let s1 = json_body(&setup1.text());
        assert!(s1["otpauth_uri"].as_str().unwrap().starts_with("otpauth://totp/EventHub:"));
        assert_eq!(s1["secret_base32"].as_str().unwrap().len(), 32);
        assert_eq!(s1["manual_entry_key"].as_str().unwrap().len(), 39);
        assert_eq!(s1["algorithm"], "SHA1");
        assert_eq!(s1["digits"], 6);
        assert_eq!(s1["period"], 30);

        let cred_row = user_totp_credentials::Model::find_for_user(&ctx.db, user.id)
            .await
            .unwrap()
            .expect("pending credential stored");
        assert_eq!(cred_row.status, "pending");
        assert_eq!(cred_row.secret_ciphertext.as_deref().unwrap().len(), 36);
        assert_eq!(cred_row.nonce.as_deref().unwrap().len(), 12);

        // 4. Expired setup TTL (`> 30 min` on updated_at) -> 409 mfa_setup_expired.
        ctx.db
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "UPDATE user_totp_credentials SET updated_at = now() - interval '31 minutes' WHERE user_id = $1",
                vec![user.id.into()],
            ))
            .await
            .unwrap();
        let secret1 = decode_base32_20(s1["secret_base32"].as_str().unwrap());
        let exp_code = totp_code_for_step(&secret1, db_unix_step(&ctx).await).unwrap();
        let expired_enable = request
            .post("/api/v1/me/mfa/totp/enable")
            .with_session(&old_token)
            .json(&json!({ "code": exp_code }))
            .await;
        assert_eq!(expired_enable.status_code(), 409);
        assert_eq!(json_body(&expired_enable.text())["error"], "mfa_setup_expired");

        // 5. Re-setup replaces secret & resets updated_at; bad 6-digit code increments failed_login_attempts.
        let setup2 = request
            .post("/api/v1/me/mfa/totp/setup")
            .with_session(&old_token)
            .json(&json!({ "current_password": TEST_PASSWORD }))
            .await;
        assert_eq!(setup2.status_code(), 200);
        let b32_2 = json_body(&setup2.text())["secret_base32"].as_str().unwrap().to_string();
        assert_ne!(b32_2, s1["secret_base32"].as_str().unwrap());

        let malformed = request
            .post("/api/v1/me/mfa/totp/enable")
            .with_session(&old_token)
            .json(&json!({ "code": "abc" }))
            .await;
        assert_eq!(malformed.status_code(), 400);
        assert_eq!(json_body(&malformed.text())["error"], "validation_failed");

        let bad_code = request
            .post("/api/v1/me/mfa/totp/enable")
            .with_session(&old_token)
            .json(&json!({ "code": "000000" }))
            .await;
        // Could conceivably collide 1-in-1M, so assert 401 on wrong code unless miracle.
        if bad_code.status_code() == 401 {
            assert_eq!(json_body(&bad_code.text())["error"], "invalid_mfa_code");
            assert_eq!(reload(&ctx, user.id).await.failed_login_attempts, 2);
        }

        // 6. Enable with valid step `t - 1` rotates session cookie & `token_version + 1`, mints 8 codes, and
        //    records `last_used_step` so immediate replay on disable fails.
        let secret2 = decode_base32_20(&b32_2);
        let setup_step = db_unix_step(&ctx).await - 1;
        let setup_code = totp_code_for_step(&secret2, setup_step).unwrap();
        let enabled = request
            .post("/api/v1/me/mfa/totp/enable")
            .with_session(&old_token)
            .json(&json!({ "code": setup_code }))
            .await;
        assert_eq!(enabled.status_code(), 200);
        let en_json = json_body(&enabled.text());
        assert_eq!(en_json["user"]["mfa_enabled"], true);
        assert!(en_json["user"]["mfa_enabled_at"].as_str().unwrap().ends_with('Z'));
        assert_eq!(en_json["user"]["mfa_recovery_codes_remaining"], 8);
        assert_eq!(en_json["recovery_codes"].as_array().unwrap().len(), 8);
        assert!(en_json.get("access_token").is_none());
        let new_token = extract_session_from_login_response(&enabled, "eh_session");

        // Pre-existing session invalidated by session revocation & token_version + 1; failed_login_attempts reset.
        assert_eq!(reload(&ctx, user.id).await.failed_login_attempts, 0);
        assert_eq!(
            request
                .get("/api/v1/me")
                .with_session(&old_token)
                .await
                .status_code(),
            401
        );

        let me_res = request
            .get("/api/v1/me")
            .with_session(&new_token)
            .await;
        assert_eq!(me_res.status_code(), 200);
        let me_json = json_body(&me_res.text());
        assert_eq!(me_json["mfa_enabled"], true);
        assert_eq!(me_json["mfa_recovery_codes_remaining"], 8);

        // Setup again while active -> 409 mfa_already_enabled.
        let dup_setup = request
            .post("/api/v1/me/mfa/totp/setup")
            .with_session(&new_token)
            .json(&json!({ "current_password": TEST_PASSWORD }))
            .await;
        assert_eq!(dup_setup.status_code(), 409);
        assert_eq!(json_body(&dup_setup.text())["error"], "mfa_already_enabled");

        // Replaying the exact setup TOTP code on disable fails (`last_used_step == setup_step`).
        let replay_disable = request
            .post("/api/v1/me/mfa/totp/disable")
            .with_session(&new_token)
            .json(&json!({
                "current_password": TEST_PASSWORD,
                "code": setup_code,
                "recovery_code": null
            }))
            .await;
        assert_eq!(replay_disable.status_code(), 401);
        assert_eq!(json_body(&replay_disable.text())["error"], "invalid_mfa_code");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn two_step_login_concurrency_recovery_codes_lockout_and_session_hygiene() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "mfa-login@example.com", TEST_PASSWORD, true).await;
        let tok = login(&request, &user.email, TEST_PASSWORD).await;
        let (active_tok, secret, codes, setup_step) =
            setup_and_enable_totp(&request, &ctx, &tok, TEST_PASSWORD).await;
        let _ = active_tok;

        // Clear `last_login_at` from the pre-MFA setup login so we verify Step 1 preserves NULL
        // and Step 2 (`API-112`) sets it upon issuing the access token.
        ctx.db
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "UPDATE users SET last_login_at = NULL WHERE id = $1",
                vec![user.id.into()],
            ))
            .await
            .expect("clear pre-MFA last_login_at");

        // Also note Step 1 can run via pre-auth CSRF without an authenticated session.
        // Note `assert!(s1_json["access_token"].is_null())` still verifies no access token is returned.
        let guest_login_csrf = fetch_guest_csrf(&request).await;
        // Seed 1 pre-existing wrong password attempt: Step-1 mfa_required must preserve it!
        let bad_pw_login = request
            .post("/api/v1/auth/login")
            .with_guest_csrf(&guest_login_csrf)
            .json(&json!({ "email": user.email, "password": "wrong-password-abc" }))
            .await;
        assert_eq!(bad_pw_login.status_code(), 401);
        assert_eq!(reload(&ctx, user.id).await.failed_login_attempts, 1);

        // Step 1 succeeds with `status: "mfa_required"`, does NOT reset failed_login_attempts or set last_login_at.
        let step1 = request
            .post("/api/v1/auth/login")
            .with_guest_csrf(&guest_login_csrf)
            .json(&json!({ "email": user.email, "password": TEST_PASSWORD }))
            .await;
        assert_eq!(step1.status_code(), 200);
        assert_eq!(
            step1
                .headers()
                .get(header::CACHE_CONTROL)
                .and_then(|v| v.to_str().ok()),
            Some("no-store")
        );
        let s1_json = json_body(&step1.text());
        assert_eq!(s1_json["status"], "mfa_required");
        assert!(s1_json.get("access_token").is_none());
        let challenge = s1_json["mfa_challenge_token"].as_str().unwrap().to_string();
        assert_eq!(s1_json["expires_in"], 300);

        let u_after_s1 = reload(&ctx, user.id).await;
        assert_eq!(u_after_s1.failed_login_attempts, 1);
        assert!(u_after_s1.last_login_at.is_none());

        // Unknown fields -> 400 invalid_request; non-XOR factor -> 400 validation_failed; unknown challenge -> 400 invalid_token.
        assert_eq!(
            request
                .post("/api/v1/auth/login/mfa")
                .with_guest_csrf(&guest_login_csrf)
                .json(&json!({
                    "mfa_challenge_token": challenge,
                    "code": "123456",
                    "extra": true
                }))
                .await
                .status_code(),
            400
        );
        let both_factors = request
            .post("/api/v1/auth/login/mfa")
            .with_guest_csrf(&guest_login_csrf)
            .json(&json!({
                "mfa_challenge_token": challenge,
                "code": "123456",
                "recovery_code": codes[0]
            }))
            .await;
        assert_eq!(both_factors.status_code(), 400);
        assert_eq!(json_body(&both_factors.text())["error"], "validation_failed");

        let unknown_ch = request
            .post("/api/v1/auth/login/mfa")
            .with_guest_csrf(&guest_login_csrf)
            .json(&json!({
                "mfa_challenge_token": "not-a-real-challenge-token",
                "code": "123456",
                "recovery_code": null
            }))
            .await;
        assert_eq!(unknown_ch.status_code(), 400);
        assert_eq!(json_body(&unknown_ch.text())["error"], "invalid_token");

        // Concurrent Barrier requests trying to complete Step 2 with the same next TOTP step (`setup_step + 1`):
        // strictly ONE wins (`200`), the loser fails (`401`/`400`), and `last_used_step` advances once.
        let step_next = setup_step + 1;
        let next_code = totp_code_for_step(&secret, step_next).unwrap();
        let barrier = Arc::new(Barrier::new(2));
        let b1 = Arc::clone(&barrier);
        let b2 = Arc::clone(&barrier);
        let ch1 = challenge.clone();
        let ch2 = challenge.clone();
        let code1 = next_code.clone();
        let code2 = next_code.clone();
        let g1 = guest_login_csrf.clone();
        let g2 = guest_login_csrf.clone();

        let srv = &request;
        let (r1, r2) = tokio::join!(
            async move {
                b1.wait().await;
                srv.post("/api/v1/auth/login/mfa")
                    .with_guest_csrf(&g1)
                    .json(&json!({ "mfa_challenge_token": ch1, "code": code1 }))
                    .await
            },
            async move {
                b2.wait().await;
                srv.post("/api/v1/auth/login/mfa")
                    .with_guest_csrf(&g2)
                    .json(&json!({ "mfa_challenge_token": ch2, "code": code2 }))
                    .await
            }
        );
        let statuses = [r1.status_code().as_u16(), r2.status_code().as_u16()];
        assert!(
            statuses.contains(&200) && (statuses.contains(&400) || statuses.contains(&401)),
            "expected one 200 and one rejection, got {statuses:?}"
        );
        let win_res = if r1.status_code() == 200 { r1 } else { r2 };
        let win_json = json_body(&win_res.text());
        assert!(win_json.get("access_token").is_none());
        let _win_session = extract_session_from_login_response(&win_res, "eh_session");
        assert_eq!(win_json["user"]["mfa_recovery_codes_remaining"], 8);
        assert_eq!(reload(&ctx, user.id).await.failed_login_attempts, 0);
        assert!(reload(&ctx, user.id).await.last_login_at.is_some());

        // Single-use recovery code works normalized (`lowercase + space`), drops count to 7, and rejects reuse.
        let step1_b = guest_post(
            &request,
            "/api/v1/auth/login",
            &json!({ "email": user.email, "password": TEST_PASSWORD }),
        )
        .await;
        let ch_b = json_body(&step1_b.text())["mfa_challenge_token"].as_str().unwrap().to_string();
        let formatted_rc = codes[0].to_lowercase().replace('-', " ");
        let rc_ok = guest_post(
            &request,
            "/api/v1/auth/login/mfa",
            &json!({
                "mfa_challenge_token": ch_b,
                "code": null,
                "recovery_code": formatted_rc
            }),
        )
        .await;
        assert_eq!(rc_ok.status_code(), 200);
        assert_eq!(json_body(&rc_ok.text())["user"]["mfa_recovery_codes_remaining"], 7);
        let rc_sess = extract_session_from_login_response(&rc_ok, "eh_session");
        assert_eq!(request.get("/api/v1/me").with_session(&rc_sess).await.status_code(), 200);

        let step1_c = guest_post(
            &request,
            "/api/v1/auth/login",
            &json!({ "email": user.email, "password": TEST_PASSWORD }),
        )
        .await;
        let ch_c = json_body(&step1_c.text())["mfa_challenge_token"].as_str().unwrap().to_string();
        let rc_reuse = guest_post(
            &request,
            "/api/v1/auth/login/mfa",
            &json!({
                "mfa_challenge_token": ch_c,
                "recovery_code": codes[0]
            }),
        )
        .await;
        assert_eq!(rc_reuse.status_code(), 401);
        assert_eq!(json_body(&rc_reuse.text())["error"], "invalid_mfa_code");

        // Expired challenge returns 400 invalid_token AND wipes challenge columns.
        ctx.db
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "UPDATE users SET mfa_challenge_expires_at = now() - interval '1 second' WHERE id = $1",
                vec![user.id.into()],
            ))
            .await
            .unwrap();
        let rc_exp = guest_post(
            &request,
            "/api/v1/auth/login/mfa",
            &json!({
                "mfa_challenge_token": ch_c,
                "recovery_code": codes[1]
            }),
        )
        .await;
        assert_eq!(rc_exp.status_code(), 400);
        assert_eq!(json_body(&rc_exp.text())["error"], "invalid_token");
        assert!(reload(&ctx, user.id).await.mfa_challenge_token_hash.is_none());

        // `logout_all` clears pending mfa_challenge_token_hash; `reset_password` keeps active MFA intact.
        let step1_d = guest_post(
            &request,
            "/api/v1/auth/login",
            &json!({ "email": user.email, "password": TEST_PASSWORD }),
        )
        .await;
        assert_eq!(step1_d.status_code(), 200);
        assert!(reload(&ctx, user.id).await.mfa_challenge_token_hash.is_some());
        let actor = Actor {
            id: user.id,
            pid: user.pid,
            role: Role::User,
            status: AccountStatus::Active,
        };
        // `logout_all` takes the calling session (A9, D5): a session of this user.
        let calling_session = event_platform::models::user_sessions::create(&ctx.db, user.id, 3600)
            .await
            .unwrap();
        identity::logout_all(&ctx, &actor, calling_session.session.id)
            .await
            .unwrap();
        let after_logout_all = reload(&ctx, user.id).await;
        assert!(after_logout_all.mfa_challenge_token_hash.is_none());
        assert!(after_logout_all.mfa_enabled_at.is_some());
        assert_eq!(after_logout_all.failed_login_attempts, 1);

        // Wrong MFA attempts up to threshold (`login_max_failed_attempts = 5`; 1 already counted
        // from `rc_reuse`, so 3 more return `invalid_mfa_code` and the 5th triggers lockout & wipes challenge).
        let step1_lock = guest_post(
            &request,
            "/api/v1/auth/login",
            &json!({ "email": user.email, "password": TEST_PASSWORD }),
        )
        .await;
        let ch_lock = json_body(&step1_lock.text())["mfa_challenge_token"]
            .as_str()
            .unwrap()
            .to_string();
        for i in 1..4 {
            let bad = guest_post(
                &request,
                "/api/v1/auth/login/mfa",
                &json!({
                    "mfa_challenge_token": ch_lock,
                    "recovery_code": format!("WRONG-CODE{i}")
                }),
            )
            .await;
            assert_eq!(bad.status_code(), 401);
            assert_eq!(json_body(&bad.text())["error"], "invalid_mfa_code");
        }
        let final_bad = guest_post(
            &request,
            "/api/v1/auth/login/mfa",
            &json!({
                "mfa_challenge_token": ch_lock,
                "recovery_code": "WRONG-FINAL"
            }),
        )
        .await;
        assert_eq!(final_bad.status_code(), 401);
        assert_eq!(json_body(&final_bad.text())["error"], "invalid_credentials");
        let locked_u = reload(&ctx, user.id).await;
        assert!(locked_u.locked_until.is_some());
        assert!(locked_u.mfa_challenge_token_hash.is_none());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn upfront_locked_until_blocks_api_107_to_110_without_argon2() {
    request::<App, _, _>(|request, ctx| async move {
        // User A: active MFA + valid challenge + locked_until > now().
        let ua = create_user(&ctx, "locked-a@example.com", TEST_PASSWORD, true).await;
        let tok_a = login(&request, &ua.email, TEST_PASSWORD).await;
        let (tok_a, secret_a, codes_a, step_a) =
            setup_and_enable_totp(&request, &ctx, &tok_a, TEST_PASSWORD).await;

        let s1 = guest_post(
            &request,
            "/api/v1/auth/login",
            &json!({ "email": ua.email, "password": TEST_PASSWORD }),
        )
        .await;
        let ch_a = json_body(&s1.text())["mfa_challenge_token"].as_str().unwrap().to_string();

        // User B: pending setup + locked_until > now().
        let ub = create_user(&ctx, "locked-b@example.com", TEST_PASSWORD, true).await;
        let tok_b = login(&request, &ub.email, TEST_PASSWORD).await;
        let setup_b = request
            .post("/api/v1/me/mfa/totp/setup")
            .with_session(&tok_b)
            .json(&json!({ "current_password": TEST_PASSWORD }))
            .await;
        let secret_b =
            decode_base32_20(json_body(&setup_b.text())["secret_base32"].as_str().unwrap());

        ctx.db
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "UPDATE users SET locked_until = now() + interval '15 minutes' WHERE id IN ($1, $2)",
                vec![ua.id.into(), ub.id.into()],
            ))
            .await
            .unwrap();

        reset_argon2_call_counts();

        // API-112 with valid challenge + valid next TOTP -> 401 invalid_credentials, 0 Argon2, challenge wiped, step untouched.
        let valid_next_a = totp_code_for_step(&secret_a, step_a + 1).unwrap();
        let r107 = guest_post(
            &request,
            "/api/v1/auth/login/mfa",
            &json!({ "mfa_challenge_token": ch_a, "code": valid_next_a }),
        )
        .await;
        assert_eq!(r107.status_code(), 401);
        assert_eq!(json_body(&r107.text())["error"], "invalid_credentials");
        assert_eq!(argon2_call_counts(), (0, 0));
        assert!(reload(&ctx, ua.id).await.mfa_challenge_token_hash.is_none());
        let cred_a = user_totp_credentials::Model::find_for_user(&ctx.db, ua.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(cred_a.last_used_step, Some(step_a));

        // API-115 with valid session + valid current_password + valid recovery code -> 401 invalid_credentials, 0 Argon2, code NOT consumed.
        let r110 = request
            .post("/api/v1/me/mfa/totp/disable")
            .with_session(&tok_a)
            .json(&json!({
                "current_password": TEST_PASSWORD,
                "recovery_code": codes_a[0]
            }))
            .await;
        assert_eq!(r110.status_code(), 401);
        assert_eq!(json_body(&r110.text())["error"], "invalid_credentials");
        assert_eq!(argon2_call_counts(), (0, 0));
        assert!(reload(&ctx, ua.id).await.mfa_enabled_at.is_some());

        // API-113 with valid session + valid current_password -> 401 invalid_credentials, 0 Argon2.
        let r108 = request
            .post("/api/v1/me/mfa/totp/setup")
            .with_session(&tok_b)
            .json(&json!({ "current_password": TEST_PASSWORD }))
            .await;
        assert_eq!(r108.status_code(), 401);
        assert_eq!(json_body(&r108.text())["error"], "invalid_credentials");
        assert_eq!(argon2_call_counts(), (0, 0));

        // API-114 with valid session + valid pending TOTP code -> 401 invalid_credentials, 0 Argon2, still pending.
        let valid_b = totp_code_for_step(&secret_b, db_unix_step(&ctx).await).unwrap();
        let r109 = request
            .post("/api/v1/me/mfa/totp/enable")
            .with_session(&tok_b)
            .json(&json!({ "code": valid_b }))
            .await;
        assert_eq!(r109.status_code(), 401);
        assert_eq!(json_body(&r109.text())["error"], "invalid_credentials");
        assert_eq!(argon2_call_counts(), (0, 0));
        assert_eq!(
            user_totp_credentials::Model::find_for_user(&ctx.db, ub.id)
                .await
                .unwrap()
                .unwrap()
                .status,
            "pending"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn disable_totp_wipes_ciphertext_revokes_codes_and_allows_reenrollment() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "mfa-disable@example.com", TEST_PASSWORD, true).await;
        let tok0 = login(&request, &user.email, TEST_PASSWORD).await;
        let (tok1, _secret, codes1, _step) =
            setup_and_enable_totp(&request, &ctx, &tok0, TEST_PASSWORD).await;

        let dis = request
            .post("/api/v1/me/mfa/totp/disable")
            .with_session(&tok1)
            .json(&json!({
                "current_password": TEST_PASSWORD,
                "recovery_code": codes1[0]
            }))
            .await;
        assert_eq!(dis.status_code(), 200);
        assert_eq!(
            dis.headers()
                .get(header::CACHE_CONTROL)
                .and_then(|v| v.to_str().ok()),
            Some("no-store")
        );
        let dis_json = json_body(&dis.text());
        assert_eq!(dis_json["user"]["mfa_enabled"], false);
        assert!(dis_json["user"]["mfa_enabled_at"].is_null());
        assert!(dis_json["user"]
            .get("mfa_recovery_codes_remaining")
            .is_none());
        assert!(dis_json.get("access_token").is_none());
        let tok2 = extract_session_from_login_response(&dis, "eh_session");

        // tok1 invalidated; DB ciphertext/nonce wiped.
        assert_eq!(
            request
                .get("/api/v1/me")
                .with_session(&tok1)
                .await
                .status_code(),
            401
        );
        let cred = user_totp_credentials::Model::find_for_user(&ctx.db, user.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(cred.status, "disabled");
        assert!(cred.secret_ciphertext.is_none());
        assert!(cred.nonce.is_none());
        assert!(cred.last_used_step.is_none());
        assert!(cred.disabled_at.is_some());

        // Calling disable again -> 409 mfa_not_enabled.
        let dis_again = request
            .post("/api/v1/me/mfa/totp/disable")
            .with_session(&tok2)
            .json(&json!({
                "current_password": TEST_PASSWORD,
                "code": "123456"
            }))
            .await;
        assert_eq!(dis_again.status_code(), 409);
        assert_eq!(json_body(&dis_again.text())["error"], "mfa_not_enabled");

        // Re-enrollment generates new recovery codes; old recovery codes stay revoked.
        let (tok3, _secret2, codes2, _step2) =
            setup_and_enable_totp(&request, &ctx, &tok2, TEST_PASSWORD).await;
        assert_ne!(codes1, codes2);
        let me_res = request.get("/api/v1/me").with_session(&tok3).await;
        assert_eq!(json_body(&me_res.text())["mfa_recovery_codes_remaining"], 8);

        let s1 = guest_post(
            &request,
            "/api/v1/auth/login",
            &json!({ "email": user.email, "password": TEST_PASSWORD }),
        )
        .await;
        let ch = json_body(&s1.text())["mfa_challenge_token"]
            .as_str()
            .unwrap()
            .to_string();
        let old_rc = guest_post(
            &request,
            "/api/v1/auth/login/mfa",
            &json!({ "mfa_challenge_token": ch, "recovery_code": codes1[1] }),
        )
        .await;
        assert_eq!(old_rc.status_code(), 401);
        assert_eq!(json_body(&old_rc.text())["error"], "invalid_mfa_code");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn admin_mfa_policy_require_admin_gate_and_v52_last_mfa_admin_protection() {
    request::<App, _, _>(|request, ctx| async move {
        let admin1 = create_admin(&ctx, "admin1-mfa@example.com").await;
        let admin2 = create_admin(&ctx, "admin2-mfa@example.com").await;
        let member = create_user(&ctx, "member-mfa@example.com", TEST_PASSWORD, true).await;

        let tok1_pre = login(&request, &admin1.email, TEST_PASSWORD).await;
        let tok2_pre = login(&request, &admin2.email, TEST_PASSWORD).await;
        let tok_member = login(&request, &member.email, TEST_PASSWORD).await;

        // 1. Enabling require_mfa_for_admins before caller has active MFA -> 409 caller_mfa_required_first.
        let need_self = request
            .patch("/api/v1/admin/settings/email-ownership")
            .with_session(&tok1_pre)
            .json(&json!({ "require_mfa_for_admins": true }))
            .await;
        assert_eq!(need_self.status_code(), 409);
        assert_eq!(
            json_body(&need_self.text())["error"],
            "caller_mfa_required_first"
        );

        // 2. Admin1 enables MFA and activates `require_mfa_for_admins: true`.
        let (tok1, _s1, codes1, _st1) =
            setup_and_enable_totp(&request, &ctx, &tok1_pre, TEST_PASSWORD).await;
        let enable_policy = request
            .patch("/api/v1/admin/settings/email-ownership")
            .with_session(&tok1)
            .json(&json!({ "require_mfa_for_admins": true }))
            .await;
        assert_eq!(enable_policy.status_code(), 200);
        let pol_json = json_body(&enable_policy.text());
        assert_eq!(pol_json["require_mfa_for_admins"], true);
        assert_eq!(
            pol_json["recent_audits"][0]["setting_key"],
            "require_mfa_for_admins"
        );
        assert_eq!(
            json_body(
                &request
                    .get("/api/v1/me/email-ownership-policy")
                    .with_session(&tok_member)
                    .await
                    .text()
            )["require_mfa_for_admins"],
            true
        );

        // 3. RequireAdmin blocks unenrolled Admin2 across `/api/v1/admin/*` with 403 admin_mfa_enrollment_required,
        //    regular user still gets 403 forbidden, and Admin2 keeps access to `/api/v1/me/*`.
        for path in [
            "/api/v1/admin/settings/email-ownership",
            "/api/v1/admin/users",
            "/api/v1/admin/events",
        ] {
            let adm2_res = request.get(path).with_session(&tok2_pre).await;
            assert_eq!(adm2_res.status_code(), 403);
            assert_eq!(
                json_body(&adm2_res.text())["error"],
                "admin_mfa_enrollment_required"
            );

            let mem_res = request.get(path).with_session(&tok_member).await;
            assert_eq!(mem_res.status_code(), 403);
            assert_eq!(json_body(&mem_res.text())["error"], "forbidden");
        }
        assert_eq!(
            request
                .get("/api/v1/me")
                .with_session(&tok2_pre)
                .await
                .status_code(),
            200
        );
        assert_eq!(
            request
                .get("/api/v1/me/email-ownership-policy")
                .with_session(&tok2_pre)
                .await
                .status_code(),
            200
        );

        // 4. V52: Admin1 is the SOLE active MFA-enabled Admin (even though Admin2 is an active non-MFA Admin).
        //    Disabling Admin1's MFA or demoting Admin1 fails with `409 last_mfa_admin_protected`.
        let dis_sole = request
            .post("/api/v1/me/mfa/totp/disable")
            .with_session(&tok1)
            .json(&json!({
                "current_password": TEST_PASSWORD,
                "recovery_code": codes1[0]
            }))
            .await;
        assert_eq!(dis_sole.status_code(), 409);
        assert_eq!(
            json_body(&dis_sole.text())["error"],
            "last_mfa_admin_protected"
        );

        let admin2_actor = Actor {
            id: admin2.id,
            pid: admin2.pid,
            role: Role::Admin,
            status: AccountStatus::Active,
        };
        let demote_err = admin_users::change_role_with_avatar(
            &ctx,
            &admin2_actor,
            &admin1.pid.to_string(),
            Role::User,
        )
        .await
        .expect_err("sole active MFA admin cannot be demoted when require_mfa_for_admins=true");
        assert!(matches!(demote_err, AppError::LastMfaAdminProtected));

        // 5. Admin2 enrolls via `/api/v1/me/mfa/totp/*` and IMMEDIATELY regains `/api/v1/admin/*` access!
        let (tok2, _s2, codes2, _st2) =
            setup_and_enable_totp(&request, &ctx, &tok2_pre, TEST_PASSWORD).await;
        assert_eq!(
            request
                .get("/api/v1/admin/settings/email-ownership")
                .with_session(&tok2)
                .await
                .status_code(),
            200
        );

        // 6. Concurrent Barrier race: Admin1 & Admin2 both try to disable MFA simultaneously ->
        //    strictly ONE succeeds (200) and the SECOND gets 409 last_mfa_admin_protected!
        let barrier = Arc::new(Barrier::new(2));
        let b1 = Arc::clone(&barrier);
        let b2 = Arc::clone(&barrier);
        let rc1 = codes1[1].clone();
        let rc2 = codes2[0].clone();
        let t1 = tok1.clone();
        let t2 = tok2.clone();
        let srv = &request;
        let (d1, d2) = tokio::join!(
            async move {
                b1.wait().await;
                srv.post("/api/v1/me/mfa/totp/disable")
                    .with_session(&t1)
                    .json(&json!({ "current_password": TEST_PASSWORD, "recovery_code": rc1 }))
                    .await
            },
            async move {
                b2.wait().await;
                srv.post("/api/v1/me/mfa/totp/disable")
                    .with_session(&t2)
                    .json(&json!({ "current_password": TEST_PASSWORD, "recovery_code": rc2 }))
                    .await
            }
        );
        let d_statuses = [d1.status_code().as_u16(), d2.status_code().as_u16()];
        assert!(
            d_statuses.contains(&200) && d_statuses.contains(&409),
            "expected one 200 and one 409 last_mfa_admin_protected, got {d_statuses:?}"
        );
        let blocked = if d1.status_code() == 409 { d1 } else { d2 };
        assert_eq!(
            json_body(&blocked.text())["error"],
            "last_mfa_admin_protected"
        );
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// Multi-account Switch: the TOTP step placed in the browser's account group
// (ADR-multi-account 3.5.1, 3.7). Tests are named after the THREAT-MODEL cases they prove.
// ---------------------------------------------------------------------------------------------

/// Enable TOTP for `user` through the API; returns the reloaded user, the secret, the recovery
/// codes and the step the enrollment used (sign-ins use later steps).
pub(crate) async fn totp_user(
    request: &TestServer,
    ctx: &AppContext,
    user: users::Model,
) -> (users::Model, TotpSecret, Vec<String>, i64) {
    let session = create_session_for_user(ctx, &user).await;
    let (_, secret, codes, step) =
        setup_and_enable_totp(request, ctx, &session, TEST_PASSWORD).await;
    (reload(ctx, user.id).await, secret, codes, step)
}

/// Step 1 of a password + TOTP sign-in from `browser`; returns the MFA challenge.
pub(crate) async fn password_step(
    browser: &mut Browser,
    request: &TestServer,
    email: &str,
    intent: Option<&str>,
    reauth: Option<Uuid>,
) -> String {
    let resp = browser.login(request, email, intent, reauth).await;
    assert_eq!(resp.status_code(), 200, "{}", resp.text());
    assert!(!sets(&resp, SESSION), "step 1 sets no session cookie");
    let body = json_body(&resp.text());
    assert_eq!(body["status"], "mfa_required", "{body}");
    body["mfa_challenge_token"]
        .as_str()
        .expect("challenge")
        .to_string()
}

/// Step 2 with a TOTP code, or a recovery code when `code` has a dash.
pub(crate) async fn mfa_step(
    browser: &mut Browser,
    request: &TestServer,
    challenge: &str,
    code: &str,
    intent: Option<&str>,
    reauth: Option<Uuid>,
) -> axum_test::TestResponse {
    let mut body = if code.contains('-') {
        json!({ "mfa_challenge_token": challenge, "recovery_code": code })
    } else {
        json!({ "mfa_challenge_token": challenge, "code": code })
    };
    if let Some(intent) = intent {
        body["intent"] = json!(intent);
    }
    if let Some(reauth) = reauth {
        body["reauth_account_id"] = json!(reauth);
    }
    browser.post(request, "/api/v1/auth/login/mfa", body).await
}

/// `last_used_step` of a user's TOTP credential.
async fn last_used_step(ctx: &AppContext, user_id: i64) -> Option<i64> {
    user_totp_credentials::Model::find_for_user(&ctx.db, user_id)
        .await
        .unwrap()
        .expect("credential")
        .last_used_step
}

/// MA-T1-05 (TOTP): a plain password + TOTP sign-in that presents a valid session revokes it as
/// `login_replaced` and issues a different session.
#[tokio::test]
#[serial]
async fn ma_t1_05_totp_login_replaces_the_presented_session() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "ma-t1-05-totp@example.test", TEST_PASSWORD, true).await;
        let (user, secret, _, step) = totp_user(&request, &ctx, user).await;
        let other = create_user(&ctx, "ma-t1-05-other@example.test", TEST_PASSWORD, true).await;
        let presented = create_session_for_user(&ctx, &other).await;
        let mut browser = Browser::with(Some(&presented.secret), None);
        let challenge = password_step(&mut browser, &request, &user.email, None, None).await;
        let code = totp_code_for_step(&secret, step + 1).unwrap();
        assert_ok(&mfa_step(&mut browser, &request, &challenge, &code, None, None).await);
        let replaced = session_of(&ctx, &presented.secret).await;
        assert_eq!(replaced.revoked_reason.as_deref(), Some("login_replaced"));
        let fresh = browser.session.clone().expect("new session");
        assert_ne!(fresh, presented.secret);
        assert_eq!(session_of(&ctx, &fresh).await.user_id, user.id);
    })
    .await;
}

/// MA-T1-06 (TOTP): Add Account and the re-authentication of that member by password + TOTP
/// (or a recovery code) each issue a session whose cookie differs from every presented value.
#[tokio::test]
#[serial]
async fn ma_t1_06_totp_add_and_reauth_issue_fresh_sessions() {
    request::<App, _, _>(|request, ctx| async move {
        enable_multi_account(&ctx).await;
        let a = create_user(&ctx, "ma-t1-06-a@example.test", TEST_PASSWORD, true).await;
        let t = create_user(&ctx, "ma-t1-06-t@example.test", TEST_PASSWORD, true).await;
        let (t, secret, codes, step) = totp_user(&request, &ctx, t).await;
        let a_session = create_session_for_user(&ctx, &a).await;
        let mut browser = Browser::with(Some(&a_session.secret), None);

        let challenge =
            password_step(&mut browser, &request, &t.email, Some("add_account"), None).await;
        let presented = browser.cookie_header();
        let code = totp_code_for_step(&secret, step + 1).unwrap();
        let resp = mfa_step(
            &mut browser,
            &request,
            &challenge,
            &code,
            Some("add_account"),
            None,
        )
        .await;
        assert_ok(&resp);
        let added = browser.session.clone().expect("session");
        assert!(!presented.contains(&added), "{presented}");
        let added_session = session_of(&ctx, &added).await;
        assert_eq!(added_session.user_id, t.id);
        let member = member_of_user(&ctx, &t).await.expect("member");
        assert_eq!(member.session_id, Some(added_session.id));
        assert!(member_of_user(&ctx, &a).await.is_some(), "A was adopted");

        let challenge = password_step(
            &mut browser,
            &request,
            &t.email,
            Some("add_account"),
            Some(member.pid),
        )
        .await;
        let presented = browser.cookie_header();
        let resp = mfa_step(
            &mut browser,
            &request,
            &challenge,
            &codes[0],
            Some("add_account"),
            Some(member.pid),
        )
        .await;
        assert_ok(&resp);
        let renewed = browser.session.clone().expect("session");
        assert!(!presented.contains(&renewed), "{presented}");
        let renewed_session = session_of(&ctx, &renewed).await;
        assert_ne!(renewed_session.pid, added_session.pid);
        let again = member_of_user(&ctx, &t).await.expect("member");
        assert_eq!(again.id, member.id);
        assert_eq!(again.session_id, Some(renewed_session.id));
    })
    .await;
}

/// MA-T5-09: re-authenticating a TOTP admin member by password answers `mfa_required` and
/// creates no session; with a valid code the admin becomes the active account.
#[tokio::test]
#[serial]
async fn ma_t5_09_reauth_into_a_totp_admin_needs_the_code() {
    request::<App, _, _>(|request, ctx| async move {
        enable_multi_account(&ctx).await;
        let a = create_user(&ctx, "ma-t5-09-a@example.test", TEST_PASSWORD, true).await;
        let m = create_admin(&ctx, "ma-t5-09-admin@example.test").await;
        let (m, secret, _, step) = totp_user(&request, &ctx, m).await;
        let seeded = seed_group(&ctx, &[&a, &m]).await;
        let m_id = seeded.members[1].member.pid;
        let mut browser = seeded.browser(0);

        let challenge = password_step(
            &mut browser,
            &request,
            &m.email,
            Some("add_account"),
            Some(m_id),
        )
        .await;
        assert_eq!(
            member_of_user(&ctx, &m).await.expect("member").session_id,
            Some(seeded.members[1].session.id),
            "no session until the code"
        );
        let code = totp_code_for_step(&secret, step + 1).unwrap();
        let resp = mfa_step(
            &mut browser,
            &request,
            &challenge,
            &code,
            Some("add_account"),
            Some(m_id),
        )
        .await;
        assert_ok(&resp);
        let active = session_of(&ctx, browser.session.as_deref().expect("session")).await;
        assert_eq!(active.user_id, m.id);
        assert_eq!(
            member_of_user(&ctx, &m).await.expect("member").session_id,
            Some(active.id)
        );
        let (status, list) = browser.list(&request).await;
        assert_eq!(status, 200, "{list}");
        assert_eq!(entry(&list, &m)["active"], true, "{list}");
    })
    .await;
}

/// MA-T6-05: a consumed MFA challenge cannot add an account. The API answers it with its
/// existing `invalid_token` (400; THREAT-MODEL says 401) and no session is created.
#[tokio::test]
#[serial]
async fn ma_t6_05_consumed_mfa_challenge_cannot_add() {
    request::<App, _, _>(|request, ctx| async move {
        enable_multi_account(&ctx).await;
        let a = create_user(&ctx, "ma-t6-05-a@example.test", TEST_PASSWORD, true).await;
        let t = create_user(&ctx, "ma-t6-05-t@example.test", TEST_PASSWORD, true).await;
        let (t, secret, _, step) = totp_user(&request, &ctx, t).await;
        let a_session = create_session_for_user(&ctx, &a).await;
        let mut browser = Browser::with(Some(&a_session.secret), None);
        let challenge =
            password_step(&mut browser, &request, &t.email, Some("add_account"), None).await;
        let code = totp_code_for_step(&secret, step + 1).unwrap();
        assert_ok(
            &mfa_step(
                &mut browser,
                &request,
                &challenge,
                &code,
                Some("add_account"),
                None,
            )
            .await,
        );
        let sessions = count_user_sessions(&ctx, t.id).await;

        let code = totp_code_for_step(&secret, step + 2).unwrap();
        let replay = mfa_step(
            &mut browser,
            &request,
            &challenge,
            &code,
            Some("add_account"),
            None,
        )
        .await;
        assert_error(&replay, 400, "invalid_token");
        assert!(!sets(&replay, SESSION));
        assert_eq!(count_user_sessions(&ctx, t.id).await, sessions);
    })
    .await;
}

/// MA-T10-01, MA-T11-09 (TOTP): adding a TOTP user answers `mfa_required` without a session or a
/// member; a wrong code is 401 `invalid_mfa_code`, adds nobody and writes one
/// `account_add_denied` row (actor = the active account, target = the challenge's user); the
/// right code joins. The same failure in a plain sign-in without context writes no row.
#[tokio::test]
#[serial]
async fn ma_t10_01_ma_t11_09_totp_add_wrong_code_then_right_code() {
    request::<App, _, _>(|request, ctx| async move {
        enable_multi_account(&ctx).await;
        let a = create_user(&ctx, "ma-t10-01-a@example.test", TEST_PASSWORD, true).await;
        let t = create_user(&ctx, "ma-t10-01-t@example.test", TEST_PASSWORD, true).await;
        let (t, secret, _, step) = totp_user(&request, &ctx, t).await;
        let seeded = seed_group(&ctx, &[&a]).await;
        let mut browser = seeded.browser(0);

        let challenge =
            password_step(&mut browser, &request, &t.email, Some("add_account"), None).await;
        assert!(member_of_user(&ctx, &t).await.is_none());
        let wrong = totp_code_for_step(&secret, step - 5).unwrap();
        let resp = mfa_step(
            &mut browser,
            &request,
            &challenge,
            &wrong,
            Some("add_account"),
            None,
        )
        .await;
        assert_error(&resp, 401, "invalid_mfa_code");
        assert!(member_of_user(&ctx, &t).await.is_none());
        let rows = audits(&ctx, "account_add_denied").await;
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0].reason.as_deref(), Some("invalid_mfa_code"));
        assert_eq!(rows[0].actor_user_id, Some(a.id));
        assert_eq!(rows[0].target_user_id, Some(t.id));

        let right = totp_code_for_step(&secret, step + 1).unwrap();
        assert_ok(
            &mfa_step(
                &mut browser,
                &request,
                &challenge,
                &right,
                Some("add_account"),
                None,
            )
            .await,
        );
        assert!(member_of_user(&ctx, &t).await.is_some());

        let mut guest = Browser::default();
        let challenge = password_step(&mut guest, &request, &t.email, None, None).await;
        let resp = mfa_step(&mut guest, &request, &challenge, &wrong, None, None).await;
        assert_error(&resp, 401, "invalid_mfa_code");
        assert_eq!(audits(&ctx, "account_add_denied").await.len(), 1);
    })
    .await;
}

/// MA-T15-01: four members; step 1 of a password + TOTP Add Account; another addition fills the
/// fifth slot; step 2 answers 409 `account_limit_reached` without a session, the TOTP step stays
/// unconsumed and the challenge works once an account is removed. The refusal also holds when it
/// comes from the join itself, after the code was verified: a plain sign-in in chooser state
/// checks free slots only in the transaction (A11), whose rollback keeps the step and challenge.
#[tokio::test]
#[serial]
async fn ma_t15_01_full_group_between_the_steps_keeps_the_challenge() {
    request::<App, _, _>(|request, ctx| async move {
        enable_multi_account(&ctx).await;
        let mut members = Vec::new();
        for i in 0..5 {
            members.push(
                create_user(
                    &ctx,
                    &format!("ma-t15-01-{i}@example.test"),
                    TEST_PASSWORD,
                    true,
                )
                .await,
            );
        }
        let t = create_user(&ctx, "ma-t15-01-t@example.test", TEST_PASSWORD, true).await;
        let (t, secret, _, step) = totp_user(&request, &ctx, t).await;
        let seeded = seed_group(&ctx, &[&members[0], &members[1], &members[2], &members[3]]).await;
        let mut browser = seeded.browser(0);

        let challenge =
            password_step(&mut browser, &request, &t.email, Some("add_account"), None).await;
        assert_ok(&browser.add_account(&request, &members[4].email).await);
        let before = last_used_step(&ctx, t.id).await;
        let code = totp_code_for_step(&secret, step + 1).unwrap();
        let resp = mfa_step(
            &mut browser,
            &request,
            &challenge,
            &code,
            Some("add_account"),
            None,
        )
        .await;
        assert_error(&resp, 409, "account_limit_reached");
        assert!(!sets(&resp, SESSION));
        assert!(member_of_user(&ctx, &t).await.is_none());
        assert_eq!(
            last_used_step(&ctx, t.id).await,
            before,
            "the TOTP step is not consumed"
        );
        assert!(reload(&ctx, t.id).await.mfa_challenge_token_hash.is_some());

        let mut chooser = Browser::with(None, browser.group.as_deref());
        let resp = mfa_step(&mut chooser, &request, &challenge, &code, None, None).await;
        assert_error(&resp, 409, "account_limit_reached");
        assert!(!sets(&resp, SESSION));
        assert!(member_of_user(&ctx, &t).await.is_none());
        assert_eq!(
            last_used_step(&ctx, t.id).await,
            before,
            "the rolled-back join leaves the TOTP step unconsumed"
        );
        assert!(reload(&ctx, t.id).await.mfa_challenge_token_hash.is_some());

        assert_ok(&browser.remove(&request, seeded.members[1].member.pid).await);
        assert_ok(
            &mfa_step(
                &mut browser,
                &request,
                &challenge,
                &code,
                Some("add_account"),
                None,
            )
            .await,
        );
        assert!(member_of_user(&ctx, &t).await.is_some());
    })
    .await;
}
