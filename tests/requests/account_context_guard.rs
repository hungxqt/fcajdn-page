//! Account-context guard (`X-Account-Context`, ADR-multi-account 3.6, INV-10) and the
//! `X-Account-Resolved` echo. Not behind the `multi_account_enabled` flag (PLAN D9).

use event_platform::{
    app::App,
    models::{_entities::user_sessions, users},
    services::tokens,
};
use loco_rs::{app::AppContext, testing::prelude::*, TestServer};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use serde_json::{json, Value};
use serial_test::serial;

use crate::support::{
    create_admin, create_user, execute, fetch_guest_csrf, insert_event, login, row,
    TestRequestSessionExt, TestSession, TEST_PASSWORD,
};

const CONTEXT: &str = "x-account-context";
const RESOLVED: &str = "x-account-resolved";

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

fn header(resp: &axum_test::TestResponse, name: &str) -> Option<String> {
    resp.maybe_header(name)
        .and_then(|v| v.to_str().ok().map(str::to_owned))
}

/// Assert a 409 `account_context_mismatch` with `reason`, `no-store`, and no data of `cookie_user`.
fn assert_mismatch(
    resp: &axum_test::TestResponse,
    reason: &str,
    cookie_user: Option<&users::Model>,
) {
    assert_eq!(resp.status_code(), 409, "{}", resp.text());
    let text = resp.text();
    let body = json_body(&text);
    assert_eq!(body["error"], "account_context_mismatch", "{text}");
    assert_eq!(body["errors"], json!({ "reason": reason }), "{text}");
    assert_eq!(header(resp, "cache-control").as_deref(), Some("no-store"));
    assert_eq!(
        header(resp, RESOLVED),
        None,
        "a refused request gets no echo"
    );
    if let Some(user) = cookie_user {
        assert!(!text.contains(&user.pid.to_string()), "{text}");
        assert!(!text.contains(&user.email), "{text}");
        assert!(!text.contains(&user.name), "{text}");
    }
}

async fn session_row(ctx: &AppContext, session: &TestSession) -> user_sessions::Model {
    user_sessions::Entity::find()
        .filter(user_sessions::Column::TokenHash.eq(tokens::hash(&session.secret)))
        .one(&ctx.db)
        .await
        .expect("query session")
        .expect("session exists")
}

async fn two_users(
    request: &TestServer,
    ctx: &AppContext,
    prefix: &str,
) -> (users::Model, users::Model, TestSession) {
    let a = create_user(
        ctx,
        &format!("{prefix}-a@example.test"),
        TEST_PASSWORD,
        true,
    )
    .await;
    let b = create_user(
        ctx,
        &format!("{prefix}-b@example.test"),
        TEST_PASSWORD,
        true,
    )
    .await;
    let b_sess = login(request, &b.email, TEST_PASSWORD).await;
    (a, b, b_sess)
}

/// MA-T3-01, MA-T11-08: cookie B, GET with A's context answers 409 `identity_changed` and names
/// no account.
#[tokio::test]
#[serial]
async fn ma_t3_01_get_with_another_account_context_is_409() {
    request::<App, _, _>(|request, ctx| async move {
        let (a, b, b_sess) = two_users(&request, &ctx, "ma-t3-01").await;
        let resp = request
            .get("/api/v1/me")
            .with_session(&b_sess)
            .add_header(CONTEXT, a.pid.to_string())
            .await;
        assert_mismatch(&resp, "identity_changed", Some(&b));

        let ok = request
            .get("/api/v1/me")
            .with_session(&b_sess)
            .add_header(CONTEXT, b.pid.to_string())
            .await;
        assert_eq!(ok.status_code(), 200, "{}", ok.text());
        assert_eq!(json_body(&ok.text())["id"], b.pid.to_string());
    })
    .await;
}

/// MA-T11-08: the 409 body carries only the error code, description and reason.
#[tokio::test]
#[serial]
async fn ma_t11_08_mismatch_body_names_no_account() {
    request::<App, _, _>(|request, ctx| async move {
        let (a, b, b_sess) = two_users(&request, &ctx, "ma-t11-08").await;
        let resp = request
            .get("/api/v1/me")
            .with_session(&b_sess)
            .add_header(CONTEXT, a.pid.to_string())
            .await;
        assert_mismatch(&resp, "identity_changed", Some(&b));
        let body = json_body(&resp.text());
        let mut keys: Vec<&str> = body
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(keys, ["description", "error", "errors"]);
        assert!(!resp.text().contains(&a.pid.to_string()));
    })
    .await;
}

/// MA-T3-02: cookie B with B's valid CSRF token; PATCH with A's context is refused and B's
/// profile is unchanged.
#[tokio::test]
#[serial]
async fn ma_t3_02_mutation_with_another_account_context_is_409_and_changes_nothing() {
    request::<App, _, _>(|request, ctx| async move {
        let (a, b, b_sess) = two_users(&request, &ctx, "ma-t3-02").await;
        let resp = request
            .patch("/api/v1/me")
            .with_session(&b_sess)
            .add_header(CONTEXT, a.pid.to_string())
            .json(&json!({ "name": "Changed By Stale Tab" }))
            .await;
        assert_mismatch(&resp, "identity_changed", Some(&b));
        let reloaded = crate::support::reload(&ctx, b.id).await;
        assert_eq!(reloaded.name, b.name);
    })
    .await;
}

/// MA-T3-03: a signed-in cookie with an `anonymous` context answers 409 `signed_in`; bootstrap
/// and csrf are exempt.
#[tokio::test]
#[serial]
async fn ma_t3_03_anonymous_context_with_a_session_is_409_except_discovery() {
    request::<App, _, _>(|request, ctx| async move {
        let (_a, b, b_sess) = two_users(&request, &ctx, "ma-t3-03").await;
        let resp = request
            .get("/api/v1/me")
            .with_session(&b_sess)
            .add_header(CONTEXT, "anonymous")
            .await;
        assert_mismatch(&resp, "signed_in", Some(&b));

        for path in ["/api/v1/auth/bootstrap", "/api/v1/auth/csrf"] {
            let ok = request
                .get(path)
                .with_session(&b_sess)
                .add_header(CONTEXT, "anonymous")
                .await;
            assert_eq!(ok.status_code(), 200, "{path}: {}", ok.text());
            assert_eq!(
                header(&ok, RESOLVED),
                None,
                "{path} is exempt from the echo"
            );
        }
    })
    .await;
}

/// MA-T3-04: no session and A's context answers 409 `signed_out`; logout passes (idempotent).
#[tokio::test]
#[serial]
async fn ma_t3_04_user_context_without_a_session_is_409_but_logout_passes() {
    request::<App, _, _>(|request, ctx| async move {
        let a = create_user(&ctx, "ma-t3-04-a@example.test", TEST_PASSWORD, true).await;
        let resp = request
            .get("/api/v1/events")
            .add_header(CONTEXT, a.pid.to_string())
            .await;
        assert_mismatch(&resp, "signed_out", None);

        let guest = fetch_guest_csrf(&request).await;
        let logout = request
            .post("/api/v1/auth/logout")
            .with_guest_csrf(&guest)
            .add_header(CONTEXT, a.pid.to_string())
            .await;
        assert_eq!(logout.status_code(), 204, "{}", logout.text());
    })
    .await;
}

/// MA-T3-05: cookie B; logout with A's context is refused and B stays signed in.
#[tokio::test]
#[serial]
async fn ma_t3_05_logout_with_another_account_context_keeps_the_session() {
    request::<App, _, _>(|request, ctx| async move {
        let (a, b, b_sess) = two_users(&request, &ctx, "ma-t3-05").await;
        let resp = request
            .post("/api/v1/auth/logout")
            .with_session(&b_sess)
            .add_header(CONTEXT, a.pid.to_string())
            .await;
        assert_mismatch(&resp, "identity_changed", Some(&b));

        let me = request
            .get("/api/v1/me")
            .with_session(&b_sess)
            .add_header(CONTEXT, b.pid.to_string())
            .await;
        assert_eq!(me.status_code(), 200, "B is still signed in: {}", me.text());
        assert!(session_row(&ctx, &b_sess).await.revoked_at.is_none());
    })
    .await;
}

/// MA-T3-06: malformed contexts answer 400 `invalid_account_context`.
#[tokio::test]
#[serial]
async fn ma_t3_06_malformed_account_context_is_400() {
    request::<App, _, _>(|request, ctx| async move {
        let (_a, b, b_sess) = two_users(&request, &ctx, "ma-t3-06").await;
        let pid = b.pid.to_string();
        let too_long = format!("{pid}0");
        assert_eq!(too_long.len(), 37);
        for bad in ["x".to_string(), too_long, pid.to_ascii_uppercase()] {
            let resp = request
                .get("/api/v1/me")
                .with_session(&b_sess)
                .add_header(CONTEXT, bad.clone())
                .await;
            assert_eq!(resp.status_code(), 400, "{bad}: {}", resp.text());
            assert_eq!(json_body(&resp.text())["error"], "invalid_account_context");
            assert_eq!(header(&resp, "cache-control").as_deref(), Some("no-store"));
        }
        let twice = request
            .get("/api/v1/me")
            .with_session(&b_sess)
            .add_header(CONTEXT, pid.clone())
            .add_header(CONTEXT, pid.clone())
            .await;
        assert_eq!(
            twice.status_code(),
            400,
            "two header values: {}",
            twice.text()
        );
        assert_eq!(json_body(&twice.text())["error"], "invalid_account_context");
    })
    .await;
}

/// MA-T3-08: cookie B; renew with A's context is refused and B's expiry is unchanged.
#[tokio::test]
#[serial]
async fn ma_t3_08_renew_with_another_account_context_keeps_expiry() {
    request::<App, _, _>(|request, ctx| async move {
        let (a, b, b_sess) = two_users(&request, &ctx, "ma-t3-08").await;
        let before = session_row(&ctx, &b_sess).await;
        let resp = request
            .post("/api/v1/auth/renew")
            .with_session(&b_sess)
            .add_header(CONTEXT, a.pid.to_string())
            .await;
        assert_mismatch(&resp, "identity_changed", Some(&b));
        let after = session_row(&ctx, &b_sess).await;
        assert_eq!(after.expires_at, before.expires_at);
        assert_eq!(after.last_seen_at, before.last_seen_at);
    })
    .await;
}

/// MA-T3-21: header-less requests get `X-Account-Resolved`; requests with the header get none.
#[tokio::test]
#[serial]
async fn ma_t3_21_header_less_requests_get_the_resolved_echo() {
    request::<App, _, _>(|request, ctx| async move {
        let (_a, b, b_sess) = two_users(&request, &ctx, "ma-t3-21").await;
        let echoed = request.get("/api/v1/me").with_session(&b_sess).await;
        assert_eq!(echoed.status_code(), 200, "{}", echoed.text());
        assert_eq!(header(&echoed, RESOLVED), Some(b.pid.to_string()));

        let declared = request
            .get("/api/v1/me")
            .with_session(&b_sess)
            .add_header(CONTEXT, b.pid.to_string())
            .await;
        assert_eq!(declared.status_code(), 200);
        assert_eq!(header(&declared, RESOLVED), None);

        let guest = request.get("/api/v1/events").await;
        assert_eq!(guest.status_code(), 200, "{}", guest.text());
        assert_eq!(header(&guest, RESOLVED).as_deref(), Some("anonymous"));

        let guest_declared = request
            .get("/api/v1/events")
            .add_header(CONTEXT, "anonymous")
            .await;
        assert_eq!(guest_declared.status_code(), 200);
        assert_eq!(header(&guest_declared, RESOLVED), None);

        // Errors from handlers carry the echo too (the guard passed).
        let unauthorized = request.get("/api/v1/me").await;
        assert_eq!(unauthorized.status_code(), 401);
        assert_eq!(
            header(&unauthorized, RESOLVED).as_deref(),
            Some("anonymous")
        );

        // Discovery routes never echo.
        let boot = request
            .get("/api/v1/auth/bootstrap")
            .with_session(&b_sess)
            .await;
        assert_eq!(boot.status_code(), 200);
        assert_eq!(header(&boot, RESOLVED), None);
    })
    .await;
}

/// The kiosk lock still applies after the guard when the context matches.
#[tokio::test]
#[serial]
async fn kiosk_lock_is_still_enforced_with_a_matching_context() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "ma-guard-kiosk@example.test").await;
        let admin_sess = login(&request, &admin.email, TEST_PASSWORD).await;
        let ev_pid = insert_event(&ctx, admin.id, "published", &[]).await;
        let ev = row(&ctx, &ev_pid).await;
        let session = session_row(&ctx, &admin_sess).await;
        execute(
            &ctx,
            "UPDATE user_sessions SET kiosk_locked_event_id = $1 WHERE id = $2",
            vec![ev.id.into(), session.id.into()],
        )
        .await;

        let locked = request
            .get("/api/v1/me")
            .with_session(&admin_sess)
            .add_header(CONTEXT, admin.pid.to_string())
            .await;
        assert_eq!(locked.status_code(), 403, "{}", locked.text());
        assert_eq!(json_body(&locked.text())["error"], "kiosk_session_locked");

        let mismatch = request
            .get("/api/v1/me")
            .with_session(&admin_sess)
            .add_header(CONTEXT, "anonymous")
            .await;
        assert_mismatch(&mismatch, "signed_in", Some(&admin));

        let boot = request
            .get("/api/v1/auth/bootstrap")
            .with_session(&admin_sess)
            .add_header(CONTEXT, admin.pid.to_string())
            .await;
        assert_eq!(boot.status_code(), 200, "{}", boot.text());
    })
    .await;
}
