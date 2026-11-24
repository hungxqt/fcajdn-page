//! HttpOnly opaque session cookies, DB revocation/expiration, session fixation rotation,
//! CSRF + Origin/Referer defense-in-depth, CORS modes, `Vary: Cookie`, cleanup task, and
//! `OptionalUser` / `RequireAdmin` / `CurrentUser` extractors.

use axum::{http::header, routing::get, Json, Router};
use event_platform::{
    app::App,
    extractors::current_user::{CurrentUser, OptionalUser, RequireAdmin},
    models::{
        _entities::{user_sessions, users},
        user_sessions as session_model,
    },
    services::{begin_locking_tx, identity, tokens},
    tasks::session_cleanup::SessionCleanup,
};
use loco_rs::{
    app::AppContext,
    task::{Task, Vars},
    testing::prelude::*,
    TestServer,
};
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ColumnTrait, EntityTrait, IntoActiveModel, PaginatorTrait,
    QueryFilter,
};
use serde_json::{json, Value};
use serial_test::serial;

use crate::support::{
    all_set_cookies, create_admin, create_session_for_user, create_user, execute,
    extract_cookie_value, extract_session_from_login_response, fetch_guest_csrf,
    find_set_cookie_header, guest_post, insert_event, login, plant_reset_token, reload,
    TestRequestSessionExt, TEST_ORIGIN, TEST_PASSWORD,
};

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

// ---- Login cookie contract & session store invariants ---------------------------------------

#[tokio::test]
#[serial]
async fn login_sets_httponly_cookie_returns_csrf_and_stores_hashed_session() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "cookie-login@example.test", TEST_PASSWORD, true).await;
        let response = guest_post(
            &request,
            "/api/v1/auth/login",
            &json!({"email": "cookie-login@example.test", "password": TEST_PASSWORD}),
        )
        .await;
        assert_eq!(response.status_code(), 200, "{}", response.text());
        assert_eq!(
            response
                .maybe_header(header::CACHE_CONTROL)
                .and_then(|v| v.to_str().ok().map(str::to_owned))
                .as_deref(),
            Some("no-store")
        );

        let body = json_body(&response.text());
        assert!(body.get("access_token").is_none());
        assert!(body.get("refresh_token").is_none());
        assert!(body.get("token_type").is_none());
        assert_eq!(body["expires_in"], 86_400);
        assert!(
            body["csrf_token"]
                .as_str()
                .is_some_and(|s| s.starts_with("a.")),
            "expected session CSRF token: {body}"
        );

        let set_cookies = all_set_cookies(&response);
        let session_header = find_set_cookie_header(&set_cookies, "eh_session")
            .expect("Set-Cookie eh_session present");
        let lower = session_header.to_ascii_lowercase();
        assert!(lower.contains("httponly"), "{session_header}");
        assert!(lower.contains("samesite=lax"), "{session_header}");
        assert!(lower.contains("path=/"), "{session_header}");
        assert!(lower.contains("max-age=86400"), "{session_header}");
        assert!(
            !lower.contains("domain="),
            "must be host-only: {session_header}"
        );

        let raw_secret = extract_cookie_value(&set_cookies, "eh_session").unwrap();
        assert!(raw_secret.len() >= 43, "at least 256-bit base64url entropy");

        // DB stores SHA-256 hex digest, never the plaintext cookie secret.
        let stored = user_sessions::Entity::find()
            .filter(user_sessions::Column::UserId.eq(user.id))
            .one(&ctx.db)
            .await
            .unwrap()
            .expect("user_sessions row inserted");
        assert_eq!(stored.token_hash.len(), 64);
        assert_eq!(stored.token_hash, tokens::hash(&raw_secret));
        assert_ne!(stored.token_hash, raw_secret);
        assert!(stored.revoked_at.is_none());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn failed_login_sets_no_auth_cookie() {
    request::<App, _, _>(|request, ctx| async move {
        create_user(&ctx, "fail-cookie@example.test", TEST_PASSWORD, true).await;
        let response = guest_post(
            &request,
            "/api/v1/auth/login",
            &json!({"email": "fail-cookie@example.test", "password": "wrong password value"}),
        )
        .await;
        assert_eq!(response.status_code(), 401);
        let set_cookies = all_set_cookies(&response);
        assert!(
            find_set_cookie_header(&set_cookies, "eh_session").is_none(),
            "failed login must never set session cookie: {set_cookies:?}"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn login_rotates_prior_session_to_prevent_session_fixation() {
    request::<App, _, _>(|request, ctx| async move {
        create_user(&ctx, "fixation@example.test", TEST_PASSWORD, true).await;
        let s1 = login(&request, "fixation@example.test", TEST_PASSWORD).await;

        // Caller presents s1 while logging in again -> backend must revoke s1 and mint s2.
        let guest = fetch_guest_csrf(&request).await;
        let resp2 = request
            .post("/api/v1/auth/login")
            .add_header("origin", TEST_ORIGIN)
            .add_header("x-csrf-token", s1.csrf_token.clone())
            .add_header("cookie", s1.cookie_value())
            .json(&json!({"email": "fixation@example.test", "password": TEST_PASSWORD}))
            .await;
        assert_eq!(resp2.status_code(), 200, "{}", resp2.text());
        let s2 = extract_session_from_login_response(&resp2, "eh_session");
        assert_ne!(s1.secret, s2.secret);
        let _ = guest;

        let old_me = request.get("/api/v1/me").with_session(&s1).await;
        assert_eq!(old_me.status_code(), 401, "prior session must be revoked");

        let new_me = request.get("/api/v1/me").with_session(&s2).await;
        assert_eq!(new_me.status_code(), 200, "rotated session must work");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn logout_revokes_session_clears_cookie_and_rejects_reuse() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "logout@example.test", TEST_PASSWORD, true).await;
        let tab1 = login(&request, "logout@example.test", TEST_PASSWORD).await;
        let tab2_still_other_session = login(&request, "logout@example.test", TEST_PASSWORD).await;

        assert_eq!(
            request
                .get("/api/v1/me")
                .with_session(&tab1)
                .await
                .status_code(),
            200
        );

        let out = request
            .post("/api/v1/auth/logout")
            .with_session(&tab1)
            .await;
        assert_eq!(out.status_code(), 204, "{}", out.text());
        assert!(out.text().is_empty());

        let set_cookies = all_set_cookies(&out);
        let cleared = find_set_cookie_header(&set_cookies, "eh_session")
            .expect("logout must send Set-Cookie clearing eh_session");
        let lower = cleared.to_ascii_lowercase();
        assert!(lower.starts_with("eh_session=;"), "{cleared}");
        assert!(lower.contains("max-age=0"), "{cleared}");
        assert!(lower.contains("httponly"), "{cleared}");
        assert!(lower.contains("path=/"), "{cleared}");
        assert!(lower.contains("samesite=lax"), "{cleared}");

        let row = session_model::find_by_token_hash(&ctx.db, &tokens::hash(&tab1.secret))
            .await
            .unwrap()
            .expect("session row kept with revoked_at");
        assert!(row.revoked_at.is_some());
        assert_eq!(row.revoked_reason.as_deref(), Some("logout"));
        assert_eq!(row.user_id, user.id);

        // Old cookie can no longer authenticate even if replayed.
        let after = request.get("/api/v1/me").with_session(&tab1).await;
        assert_eq!(after.status_code(), 401);
        assert_eq!(json_body(&after.text())["error"], "unauthorized");

        // Separate session row remains active until explicitly revoked or logout-all.
        let other_me = request
            .get("/api/v1/me")
            .with_session(&tab2_still_other_session)
            .await;
        assert_eq!(other_me.status_code(), 200);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn expired_and_deleted_user_and_bearer_auth_are_401() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "expired-sess@example.test", TEST_PASSWORD, true).await;
        let sess = create_session_for_user(&ctx, &user).await;
        assert_eq!(
            request
                .get("/api/v1/me")
                .with_session(&sess)
                .await
                .status_code(),
            200
        );

        // Force expires_at into the past (maintaining expires_at > created_at constraint).
        execute(
            &ctx,
            "UPDATE user_sessions SET created_at = now() - interval '1 hour', expires_at = now() - interval '10 seconds' WHERE user_id = $1",
            vec![user.id.into()],
        )
        .await;
        let expired_resp = request.get("/api/v1/me").with_session(&sess).await;
        assert_eq!(expired_resp.status_code(), 401);
        assert_eq!(json_body(&expired_resp.text())["error"], "unauthorized");

        // Legacy Authorization: Bearer is ignored and rejected.
        let bearer_resp = request
            .get("/api/v1/me")
            .authorization_bearer("any.legacy.jwt")
            .await;
        assert_eq!(bearer_resp.status_code(), 401);
        assert_eq!(json_body(&bearer_resp.text())["error"], "unauthorized");

        // Deleted user cascades user_sessions and returns 401.
        let user2 = create_user(&ctx, "deleted-sess@example.test", TEST_PASSWORD, true).await;
        let sess2 = create_session_for_user(&ctx, &user2).await;
        users::Entity::delete_by_id(user2.id)
            .exec(&ctx.db)
            .await
            .unwrap();
        let gone_resp = request.get("/api/v1/me").with_session(&sess2).await;
        assert_eq!(gone_resp.status_code(), 401);
    })
    .await;
}

// ---- Account status revocation ---------------------------------------------------------------

#[tokio::test]
#[serial]
async fn suspending_through_the_service_revokes_sessions_and_reset_requests() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "suspend@example.test", TEST_PASSWORD, true).await;
        let sess = login(&request, "suspend@example.test", TEST_PASSWORD).await;

        let args = identity::request_password_reset_in_tx(&ctx, "suspend@example.test")
            .await
            .unwrap()
            .expect("request accepted");
        let reset_raw = plant_reset_token(&ctx, &user, 1).await;
        let before = reload(&ctx, user.id).await;
        assert_eq!(args.generation, before.password_reset_generation);
        assert!(before.reset_token.is_some());

        let tx = begin_locking_tx(&ctx.db).await.unwrap();
        identity::suspend_in_tx(&tx, user.id, None, "abuse")
            .await
            .unwrap();
        tx.commit().await.unwrap();

        let after = reload(&ctx, user.id).await;
        assert_eq!(after.status, "suspended");
        assert_eq!(after.token_version, before.token_version + 1);
        assert!(after.reset_token.is_none());

        // Old session cookie is revoked in DB -> 401 unauthorized.
        assert_eq!(
            request
                .get("/api/v1/me")
                .with_session(&sess)
                .await
                .status_code(),
            401
        );

        let reset = guest_post(
            &request,
            "/api/v1/auth/reset-password",
            &json!({"token": reset_raw, "password": "a brand new passphrase"}),
        )
        .await;
        assert_eq!(reset.status_code(), 400);
        assert_eq!(json_body(&reset.text())["error"], "invalid_token");

        let login_response = guest_post(
            &request,
            "/api/v1/auth/login",
            &json!({"email": "suspend@example.test", "password": TEST_PASSWORD}),
        )
        .await;
        assert_eq!(login_response.status_code(), 403);
        assert_eq!(
            json_body(&login_response.text())["error"],
            "account_suspended"
        );

        // After reactivation the revoked session stays dead; a new login works.
        let mut am = reload(&ctx, user.id).await.into_active_model();
        am.status = Set("active".to_string());
        am.status_reason = Set(None);
        am.update(&ctx.db).await.unwrap();
        assert_eq!(
            request
                .get("/api/v1/me")
                .with_session(&sess)
                .await
                .status_code(),
            401
        );
        let fresh = login(&request, "suspend@example.test", TEST_PASSWORD).await;
        assert_eq!(
            request
                .get("/api/v1/me")
                .with_session(&fresh)
                .await
                .status_code(),
            200
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn suspension_set_directly_blocks_a_still_active_session_with_403() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "direct@example.test", TEST_PASSWORD, true).await;
        let sess = login(&request, "direct@example.test", TEST_PASSWORD).await;
        let mut am = reload(&ctx, user.id).await.into_active_model();
        am.status = Set("suspended".to_string());
        am.status_reason = Set(Some("manual".to_string()));
        am.update(&ctx.db).await.unwrap();

        let response = request.get("/api/v1/me").with_session(&sess).await;
        assert_eq!(response.status_code(), 403);
        assert_eq!(json_body(&response.text())["error"], "account_suspended");
    })
    .await;
}

// ---- CSRF & Origin/Referer enforcement -------------------------------------------------------

#[tokio::test]
#[serial]
async fn csrf_and_origin_enforcement_matrix() {
    request::<App, _, _>(|request, ctx| async move {
        create_user(&ctx, "csrf-a@example.test", TEST_PASSWORD, true).await;
        create_user(&ctx, "csrf-b@example.test", TEST_PASSWORD, true).await;
        let sess_a = login(&request, "csrf-a@example.test", TEST_PASSWORD).await;
        let sess_b = login(&request, "csrf-b@example.test", TEST_PASSWORD).await;
        let guest = fetch_guest_csrf(&request).await;

        // 1. Missing both Origin & Referer on guest mutation (login CSRF defense).
        let no_origin_login = request
            .post("/api/v1/auth/login")
            .add_header("cookie", format!("{}={}", guest.cookie_name, guest.pre_id))
            .add_header("x-csrf-token", guest.csrf_token.clone())
            .json(&json!({"email": "csrf-a@example.test", "password": TEST_PASSWORD}))
            .await;
        assert_eq!(no_origin_login.status_code(), 403);
        assert_eq!(
            json_body(&no_origin_login.text())["error"],
            "csrf_origin_rejected"
        );

        // 2. Untrusted Origin / Origin: null / wildcard Origin.
        for bad_origin in ["https://evil.example", "null", "*"] {
            let resp = request
                .patch("/api/v1/me")
                .add_header("cookie", sess_a.cookie_value())
                .add_header("origin", bad_origin)
                .add_header("x-csrf-token", sess_a.csrf_token.clone())
                .json(&json!({"name": "Pwned"}))
                .await;
            assert_eq!(resp.status_code(), 403, "origin {bad_origin}");
            assert_eq!(json_body(&resp.text())["error"], "csrf_origin_rejected");
        }

        // 3. Untrusted Referer without Origin -> 403 csrf_origin_rejected.
        let bad_ref = request
            .patch("/api/v1/me")
            .add_header("cookie", sess_a.cookie_value())
            .add_header("referer", "https://evil.example/form.html")
            .add_header("x-csrf-token", sess_a.csrf_token.clone())
            .json(&json!({"name": "Pwned"}))
            .await;
        assert_eq!(bad_ref.status_code(), 403);
        assert_eq!(json_body(&bad_ref.text())["error"], "csrf_origin_rejected");

        // 4. Same-origin Referer without Origin + valid CSRF -> 200 OK.
        let ok_ref = request
            .patch("/api/v1/me")
            .add_header("cookie", sess_a.cookie_value())
            .add_header("referer", format!("{TEST_ORIGIN}/me/account"))
            .add_header("x-csrf-token", sess_a.csrf_token.clone())
            .json(&json!({"name": "Valid Ref"}))
            .await;
        assert_eq!(ok_ref.status_code(), 200, "{}", ok_ref.text());

        // 5. Missing X-CSRF-Token on /logout or /me -> 403 csrf_invalid.
        let missing_csrf = request
            .post("/api/v1/auth/logout")
            .add_header("cookie", sess_a.cookie_value())
            .add_header("origin", TEST_ORIGIN)
            .await;
        assert_eq!(missing_csrf.status_code(), 403);
        assert_eq!(json_body(&missing_csrf.text())["error"], "csrf_invalid");

        // 6. Pre-auth `p.` token cannot authorize an authenticated session cookie.
        let wrong_scope = request
            .patch("/api/v1/me")
            .add_header(
                "cookie",
                format!(
                    "{}; {}={}",
                    sess_a.cookie_value(),
                    guest.cookie_name,
                    guest.pre_id
                ),
            )
            .add_header("origin", TEST_ORIGIN)
            .add_header("x-csrf-token", guest.csrf_token.clone())
            .json(&json!({"name": "Scope Bypass"}))
            .await;
        assert_eq!(wrong_scope.status_code(), 403);
        assert_eq!(json_body(&wrong_scope.text())["error"], "csrf_invalid");

        // 7. Cross-session CSRF token (session B's token sent with session A's cookie) -> 403.
        let cross_sess = request
            .patch("/api/v1/me")
            .add_header("cookie", sess_a.cookie_value())
            .add_header("origin", TEST_ORIGIN)
            .add_header("x-csrf-token", sess_b.csrf_token.clone())
            .json(&json!({"name": "Cross Session"}))
            .await;
        assert_eq!(cross_sess.status_code(), 403);
        assert_eq!(json_body(&cross_sess.text())["error"], "csrf_invalid");

        // 8. Revoked session cookie + CSRF returns 401 unauthorized (so other tabs detect session end).
        let revoked_logout = request
            .post("/api/v1/auth/logout")
            .with_session(&sess_a)
            .await;
        assert_eq!(revoked_logout.status_code(), 204);
        let stale_mutation = request
            .patch("/api/v1/me")
            .with_session(&sess_a)
            .json(&json!({"name": "Stale Tab"}))
            .await;
        assert_eq!(stale_mutation.status_code(), 401);
        assert_eq!(json_body(&stale_mutation.text())["error"], "unauthorized");
    })
    .await;
}

// ---- CORS modes & Vary: Cookie ---------------------------------------------------------------

#[tokio::test]
#[serial]
async fn cors_and_vary_cookie_behave_per_environment_mode() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "cors-admin@example.test").await;
        let draft_pid = insert_event(&ctx, admin.id, "draft", &[]).await;
        let pub_pid = insert_event(&ctx, admin.id, "published", &[]).await;

        // `test.yaml` enables cross-origin CORS for http://localhost:5173 (no wildcards).
        let preflight_ok = request
            .method(axum::http::Method::OPTIONS, "/api/v1/auth/login")
            .add_header("origin", "http://localhost:5173")
            .add_header("access-control-request-method", "POST")
            .add_header(
                "access-control-request-headers",
                "content-type,x-csrf-token",
            )
            .await;
        assert!(
            preflight_ok.status_code() == 200 || preflight_ok.status_code() == 204,
            "preflight status {}",
            preflight_ok.status_code()
        );
        assert_eq!(
            preflight_ok
                .maybe_header(header::ACCESS_CONTROL_ALLOW_ORIGIN)
                .and_then(|v| v.to_str().ok().map(str::to_owned))
                .as_deref(),
            Some("http://localhost:5173")
        );
        assert_eq!(
            preflight_ok
                .maybe_header(header::ACCESS_CONTROL_ALLOW_CREDENTIALS)
                .and_then(|v| v.to_str().ok().map(str::to_owned))
                .as_deref(),
            Some("true")
        );

        let preflight_evil = request
            .method(axum::http::Method::OPTIONS, "/api/v1/auth/login")
            .add_header("origin", "https://evil.example")
            .add_header("access-control-request-method", "POST")
            .await;
        assert!(
            preflight_evil
                .maybe_header(header::ACCESS_CONTROL_ALLOW_ORIGIN)
                .is_none(),
            "untrusted origin must not receive ACAO"
        );

        // Vary: Cookie on auth/csrf, /me, public events/program/calendar.ics, draft banner.
        let csrf_resp = request.get("/api/v1/auth/csrf").await;
        assert!(csrf_resp
            .maybe_header(header::VARY)
            .and_then(|v| v
                .to_str()
                .ok()
                .map(|s| s.to_ascii_lowercase().contains("cookie")))
            .unwrap_or(false));

        let ev_resp = request.get(&format!("/api/v1/events/{pub_pid}")).await;
        assert_eq!(ev_resp.status_code(), 200);
        assert!(ev_resp
            .maybe_header(header::VARY)
            .and_then(|v| v
                .to_str()
                .ok()
                .map(|s| s.to_ascii_lowercase().contains("cookie")))
            .unwrap_or(false));

        let prog_resp = request
            .get(&format!("/api/v1/events/{pub_pid}/program"))
            .await;
        assert_eq!(prog_resp.status_code(), 200);
        assert!(prog_resp
            .maybe_header(header::VARY)
            .and_then(|v| v
                .to_str()
                .ok()
                .map(|s| s.to_ascii_lowercase().contains("cookie")))
            .unwrap_or(false));

        let ics_resp = request
            .get(&format!("/api/v1/events/{pub_pid}/calendar.ics"))
            .await;
        assert_eq!(ics_resp.status_code(), 200);
        assert!(ics_resp
            .maybe_header(header::VARY)
            .and_then(|v| v
                .to_str()
                .ok()
                .map(|s| s.to_ascii_lowercase().contains("cookie")))
            .unwrap_or(false));

        // Draft banner missing -> public vs admin checked safely without caching private errors across users.
        let admin_sess = create_session_for_user(&ctx, &admin).await;
        let banner_admin = request
            .get(&format!(
                "/api/v1/events/{draft_pid}/banner/00000000-0000-4000-8000-000000000000"
            ))
            .with_session(&admin_sess)
            .await;
        assert!(banner_admin
            .maybe_header(header::VARY)
            .and_then(|v| v
                .to_str()
                .ok()
                .map(|s| s.to_ascii_lowercase().contains("cookie")))
            .unwrap_or(false));
    })
    .await;

    // Boot same-origin mode (allow_cross_origin_cors = false): omit ACAO even for localhost:5173.
    let boot = boot_test::<App>().await.unwrap();
    let mut ctx = boot.app_context.clone();
    let mut settings = (*event_platform::settings::AppSettings::get(&ctx).unwrap()).clone();
    settings.auth_session.allow_cross_origin_cors = false;
    let store = loco_rs::app::SharedStore::default();
    store.insert(std::sync::Arc::new(settings));
    ctx.shared_store = std::sync::Arc::new(store);
    let router = event_platform::middleware::auth_security::wrap_cors(
        &ctx,
        <App as loco_rs::app::Hooks>::after_routes(
            <App as loco_rs::app::Hooks>::routes(&ctx)
                .to_router::<App>(ctx.clone(), axum::Router::new())
                .unwrap(),
            &ctx,
        )
        .await
        .unwrap(),
    );
    let server = TestServer::builder()
        .mock_transport()
        .build(router)
        .unwrap();
    let resp = server
        .get("/api/v1/auth/csrf")
        .add_header("origin", "http://localhost:5173")
        .await;
    assert_eq!(resp.status_code(), 200);
    assert!(
        resp.maybe_header(header::ACCESS_CONTROL_ALLOW_ORIGIN)
            .is_none(),
        "same-origin mode must not emit Access-Control-Allow-Origin"
    );
}

// ---- SessionCleanup task ---------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn session_cleanup_task_deletes_expired_and_old_revoked_sessions_only() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context;
    let user = create_user(&ctx, "cleanup@example.test", TEST_PASSWORD, true).await;

    let active = create_session_for_user(&ctx, &user).await;
    let old_expired = create_session_for_user(&ctx, &user).await;
    let recent_expired = create_session_for_user(&ctx, &user).await;
    let old_revoked = create_session_for_user(&ctx, &user).await;

    execute(
        &ctx,
        "UPDATE user_sessions SET created_at = now() - interval '10 days', expires_at = now() - interval '9 days' WHERE token_hash = $1",
        vec![tokens::hash(&old_expired.secret).into()],
    )
    .await;
    execute(
        &ctx,
        "UPDATE user_sessions SET created_at = now() - interval '1 day', expires_at = now() - interval '2 hours' WHERE token_hash = $1",
        vec![tokens::hash(&recent_expired.secret).into()],
    )
    .await;
    execute(
        &ctx,
        "UPDATE user_sessions SET created_at = now() - interval '10 days', revoked_at = now() - interval '9 days', revoked_reason = 'logout' WHERE token_hash = $1",
        vec![tokens::hash(&old_revoked.secret).into()],
    )
    .await;

    SessionCleanup.run(&ctx, &Vars::default()).await.unwrap();

    let count = user_sessions::Entity::find()
        .filter(user_sessions::Column::UserId.eq(user.id))
        .count(&ctx.db)
        .await
        .unwrap();
    assert_eq!(count, 2, "active + within-retention recent_expired kept");
    assert!(
        session_model::find_by_token_hash(&ctx.db, &tokens::hash(&active.secret))
            .await
            .unwrap()
            .is_some()
    );
    assert!(
        session_model::find_by_token_hash(&ctx.db, &tokens::hash(&recent_expired.secret))
            .await
            .unwrap()
            .is_some()
    );
    assert!(
        session_model::find_by_token_hash(&ctx.db, &tokens::hash(&old_expired.secret))
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        session_model::find_by_token_hash(&ctx.db, &tokens::hash(&old_revoked.secret))
            .await
            .unwrap()
            .is_none()
    );
}

// ---- OptionalUser, RequireAdmin, CurrentUser on a test-only router ---------------------------

fn extractor_router(ctx: &AppContext) -> TestServer {
    async fn viewer(OptionalUser(viewer): OptionalUser) -> Json<Value> {
        Json(match viewer {
            None => json!({"guest": true}),
            Some(c) => json!({"guest": false, "pid": c.actor.pid, "role": c.actor.role.as_str()}),
        })
    }
    async fn admin(RequireAdmin(c): RequireAdmin) -> Json<Value> {
        Json(json!({"pid": c.actor.pid, "is_admin": c.actor.is_admin()}))
    }
    async fn member(c: CurrentUser) -> Json<Value> {
        Json(json!({"pid": c.actor.pid, "status": c.actor.status.as_str()}))
    }
    let router = Router::new()
        .route("/viewer", get(viewer))
        .route("/admin", get(admin))
        .route("/member", get(member))
        .with_state(ctx.clone());
    TestServer::new(router).unwrap()
}

#[tokio::test]
#[serial]
async fn optional_user_is_a_guest_without_cookie_and_never_downgrades_invalid_session() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context;
    let server = extractor_router(&ctx);
    let user = create_user(&ctx, "viewer@example.test", TEST_PASSWORD, true).await;
    let session = create_session_for_user(&ctx, &user).await;

    // No session cookie (even with pre-auth CSRF cookie) -> guest.
    let guest = server
        .get("/viewer")
        .add_header("cookie", "eh_csrf_pre=guest-nonce")
        .await;
    assert_eq!(guest.status_code(), 200);
    assert_eq!(json_body(&guest.text()), json!({"guest": true}));

    let member = server.get("/viewer").with_session(&session).await;
    assert_eq!(member.status_code(), 200);
    let body = json_body(&member.text());
    assert_eq!(body["guest"], false);
    assert_eq!(body["pid"], user.pid.to_string());
    assert_eq!(body["role"], "user");

    // Malformed / unknown session cookie -> 401 (never downgraded to guest).
    for bad in ["garbage", "eh_session=", "eh_session=unknown_secret_value"] {
        let resp = server.get("/viewer").add_header("cookie", bad).await;
        if bad == "garbage" {
            // No `eh_session` cookie -> guest.
            assert_eq!(resp.status_code(), 200);
        } else {
            assert_eq!(resp.status_code(), 401, "{bad}");
            assert_eq!(json_body(&resp.text())["error"], "unauthorized");
        }
    }

    // Revoked session cookie -> 401 (no downgrade to guest).
    session_model::revoke_by_token_hash(&ctx.db, &tokens::hash(&session.secret), "test")
        .await
        .unwrap();
    let revoked = server.get("/viewer").with_session(&session).await;
    assert_eq!(revoked.status_code(), 401);

    // Active session of suspended user -> 403 account_suspended (not guest).
    let active_sess = create_session_for_user(&ctx, &user).await;
    let mut am = reload(&ctx, user.id).await.into_active_model();
    am.status = Set("suspended".to_string());
    am.status_reason = Set(Some("test".to_string()));
    am.update(&ctx.db).await.unwrap();
    let suspended = server.get("/viewer").with_session(&active_sess).await;
    assert_eq!(suspended.status_code(), 403);
    assert_eq!(json_body(&suspended.text())["error"], "account_suspended");
}

#[tokio::test]
#[serial]
async fn require_admin_allows_admins_only() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context;
    let server = extractor_router(&ctx);
    let plain = create_user(&ctx, "plain@example.test", TEST_PASSWORD, true).await;
    let admin = create_admin(&ctx, "admin@example.test").await;
    let plain_sess = create_session_for_user(&ctx, &plain).await;
    let admin_sess = create_session_for_user(&ctx, &admin).await;

    let anonymous = server.get("/admin").await;
    assert_eq!(anonymous.status_code(), 401);
    assert_eq!(json_body(&anonymous.text())["error"], "unauthorized");

    let forbidden = server.get("/admin").with_session(&plain_sess).await;
    assert_eq!(forbidden.status_code(), 403);
    assert_eq!(json_body(&forbidden.text())["error"], "forbidden");

    let ok = server.get("/admin").with_session(&admin_sess).await;
    assert_eq!(ok.status_code(), 200);
    assert_eq!(json_body(&ok.text())["is_admin"], true);

    session_model::revoke_all_for_user(&ctx.db, admin.id, "demoted")
        .await
        .unwrap();
    let revoked = server.get("/admin").with_session(&admin_sess).await;
    assert_eq!(revoked.status_code(), 401);
}

#[tokio::test]
#[serial]
async fn current_user_builds_the_actor_from_the_stored_role_and_status() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context;
    let server = extractor_router(&ctx);
    let user = create_user(&ctx, "actor@example.test", TEST_PASSWORD, true).await;
    let sess = create_session_for_user(&ctx, &user).await;
    let response = server.get("/member").with_session(&sess).await;
    assert_eq!(response.status_code(), 200);
    let body = json_body(&response.text());
    assert_eq!(body["pid"], user.pid.to_string());
    assert_eq!(body["status"], "active");
}
