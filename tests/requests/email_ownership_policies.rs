//! Configurable email ownership requirement settings API-62..API-64 and end-to-end
//! enforcement transitions (v1.6, design 7.15, 8.20).

use std::sync::Arc;

use axum::http::{header::CACHE_CONTROL, HeaderValue};
use event_platform::{
    app::App,
    models::_entities::{
        account_verification_audits, email_ownership_policies, email_ownership_policy_audits,
    },
    services::identity,
    workers::auth_email::AuthEmailKind,
};
use loco_rs::{
    app::Hooks,
    boot::{BootResult, StartMode},
    environment::Environment,
    testing::prelude::*,
    TestServer,
};
use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter};
use serde_json::{json, Value};
use serial_test::serial;
use tokio::sync::Barrier;

use crate::{
    migration::harness::{boot_for_db, create_fresh_db, replace_db_in_url, DbCleanupGuard},
    support::{
        app_server, create_admin, create_legacy_verified_user, create_manual_verified_user,
        create_session_for_user, create_user, execute, fetch_guest_csrf, login,
        plant_ownership_token, plant_reset_token, reload, request_was_accepted_seconds_ago,
        TestRequestSessionExt, TestSession, TEST_PASSWORD,
    },
};

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

async fn patch_settings(
    request: &TestServer,
    session: &TestSession,
    body: Value,
) -> (u16, Option<String>, Value) {
    let response = request
        .patch("/api/v1/admin/settings/email-ownership")
        .with_session(session)
        .json(&body)
        .await;
    let cc = response
        .headers()
        .get(CACHE_CONTROL)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    (
        response.status_code().as_u16(),
        cc,
        json_body(&response.text()),
    )
}

async fn get_admin_settings(
    request: &TestServer,
    session: &TestSession,
) -> (u16, Option<String>, Value) {
    let response = request
        .get("/api/v1/admin/settings/email-ownership")
        .with_session(session)
        .await;
    let cc = response
        .headers()
        .get(CACHE_CONTROL)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    (
        response.status_code().as_u16(),
        cc,
        json_body(&response.text()),
    )
}

async fn get_me_policy(
    request: &TestServer,
    session: &TestSession,
) -> (u16, Option<String>, Value) {
    let response = request
        .get("/api/v1/me/email-ownership-policy")
        .with_session(session)
        .await;
    let cc = response
        .headers()
        .get(CACHE_CONTROL)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    (
        response.status_code().as_u16(),
        cc,
        json_body(&response.text()),
    )
}

fn sorted_keys(v: &Value) -> Vec<String> {
    let mut keys: Vec<String> = v
        .as_object()
        .expect("JSON object")
        .keys()
        .cloned()
        .collect();
    keys.sort();
    keys
}

#[tokio::test]
#[serial]
async fn api62_api63_api64_defaults_authz_and_cache_control() {
    request::<App, _, _>(|request, ctx| async move {
        // Fresh database starts with zero rows in email_ownership_policies -> default (true, true).
        assert!(email_ownership_policies::Entity::find()
            .all(&ctx.db)
            .await
            .unwrap()
            .is_empty());

        let admin = create_admin(&ctx, "pol-admin@example.com").await;
        let regular = create_user(&ctx, "pol-user@example.com", TEST_PASSWORD, true).await;
        let manual =
            create_manual_verified_user(&ctx, "pol-manual@example.com", TEST_PASSWORD).await;
        let suspended_admin = create_admin(&ctx, "pol-sus-admin@example.com").await;
        let unverified_admin =
            create_user(&ctx, "pol-unv-admin@example.com", TEST_PASSWORD, false).await;
        execute(
            &ctx,
            "UPDATE users SET role = 'admin' WHERE id = $1",
            vec![unverified_admin.id.into()],
        )
        .await;

        let admin_token = login(&request, &admin.email, TEST_PASSWORD).await;
        let regular_token = login(&request, &regular.email, TEST_PASSWORD).await;
        let manual_token = login(&request, &manual.email, TEST_PASSWORD).await;
        let sus_admin_token = login(&request, &suspended_admin.email, TEST_PASSWORD).await;
        execute(
            &ctx,
            "UPDATE users SET status = 'suspended', status_reason = 'audit' WHERE id = $1",
            vec![suspended_admin.id.into()],
        )
        .await;

        // Active session row for the unverified admin so it reaches our extractor/service.
        let jwt = create_session_for_user(&ctx, &unverified_admin).await;
        let guest = fetch_guest_csrf(&request).await;

        // 1. Anonymous rejected with 401 across all 3 endpoints.
        assert_eq!(
            request
                .get("/api/v1/admin/settings/email-ownership")
                .await
                .status_code(),
            401
        );
        assert_eq!(
            request
                .patch("/api/v1/admin/settings/email-ownership")
                .with_guest_csrf(&guest)
                .json(&json!({"require_email_ownership_for_password_reset": false}))
                .await
                .status_code(),
            401
        );
        assert_eq!(
            request
                .get("/api/v1/me/email-ownership-policy")
                .await
                .status_code(),
            401
        );

        // 2. Regular non-admin -> 403 forbidden on admin endpoints; 200 on /me/email-ownership-policy.
        let (st, _, b) = get_admin_settings(&request, &regular_token).await;
        assert_eq!(st, 403);
        assert_eq!(b["error"], "forbidden");
        let (st, _, b) = patch_settings(
            &request,
            &regular_token,
            json!({"require_email_ownership_for_password_reset": false}),
        )
        .await;
        assert_eq!(st, 403);
        assert_eq!(b["error"], "forbidden");

        let (st, cc, me_pol) = get_me_policy(&request, &regular_token).await;
        assert_eq!(st, 200);
        assert_eq!(cc.as_deref(), Some("no-store"));
        assert_eq!(
            sorted_keys(&me_pol),
            vec![
                "require_email_ownership_for_event_emails",
                "require_email_ownership_for_password_reset",
                "require_mfa_for_admins",
            ]
        );
        assert_eq!(
            me_pol,
            json!({
                "require_email_ownership_for_password_reset": true,
                "require_email_ownership_for_event_emails": true,
                "require_mfa_for_admins": false,
            })
        );

        // Manual verified non-admin also reads API-64 while UserView keys on /api/v1/me stay unchanged.
        let (st, cc, man_pol) = get_me_policy(&request, &manual_token).await;
        assert_eq!(st, 200);
        assert_eq!(cc.as_deref(), Some("no-store"));
        assert_eq!(man_pol, me_pol);
        let me_res = request.get("/api/v1/me").with_session(&manual_token).await;
        assert_eq!(me_res.status_code(), 200);
        assert_eq!(
            sorted_keys(&json_body(&me_res.text())),
            vec![
                "avatar",
                "avatar_version",
                "created_at",
                "default_speaker_bio",
                "email",
                "email_ownership",
                "email_verified",
                "github_url",
                "has_password",
                "headline",
                "id",
                "linkedin_url",
                "mfa_enabled",
                "mfa_enabled_at",
                "name",
                "pending_email_change",
                "personalization_enabled",
                "profile",
                "role",
                "status",
                "technical_interests",
                "verification",
                "website_url",
            ]
        );

        // 3. Suspended admin -> 403 account_suspended on all 3 endpoints.
        for (st, _, b) in [
            get_admin_settings(&request, &sus_admin_token).await,
            patch_settings(
                &request,
                &sus_admin_token,
                json!({"require_email_ownership_for_event_emails": false}),
            )
            .await,
            get_me_policy(&request, &sus_admin_token).await,
        ] {
            assert_eq!(st, 403);
            assert_eq!(b["error"], "account_suspended");
        }

        // 4. Unverified admin -> 403 email_not_verified on GET & PATCH admin settings.
        let (st, _, b) = get_admin_settings(&request, &jwt).await;
        assert_eq!(st, 403);
        assert_eq!(b["error"], "email_not_verified");
        let (st, _, b) = patch_settings(
            &request,
            &jwt,
            json!({"require_email_ownership_for_password_reset": false}),
        )
        .await;
        assert_eq!(st, 403);
        assert_eq!(b["error"], "email_not_verified");

        // 5. Verified active admin GET returns default (true, true), null metadata, empty audits, no-store.
        let (st, cc, body) = get_admin_settings(&request, &admin_token).await;
        assert_eq!(st, 200);
        assert_eq!(cc.as_deref(), Some("no-store"));
        assert_eq!(
            body,
            json!({
                "require_email_ownership_for_password_reset": true,
                "require_email_ownership_for_event_emails": true,
                "require_mfa_for_admins": false,
                "updated_at": null,
                "updated_by_user_id": null,
                "recent_audits": [],
            })
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn api63_validation_noop_audits_all_combinations_and_secret_hygiene() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "admin-val@example.com").await;
        let user = create_user(&ctx, "viewer-val@example.com", TEST_PASSWORD, true).await;
        let admin_tok = login(&request, &admin.email, TEST_PASSWORD).await;
        let user_tok = login(&request, &user.email, TEST_PASSWORD).await;

        // 1. Invalid payloads.
        let (st, _, empty_body) = patch_settings(&request, &admin_tok, json!({})).await;
        assert_eq!(st, 400);
        assert_eq!(empty_body["error"], "validation_failed");
        assert_eq!(
            empty_body["errors"]["body"][0]["code"],
            "at_least_one_setting_required"
        );

        for bad in [
            json!({"require_email_ownership_for_password_reset": "true"}),
            json!({"require_email_ownership_for_password_reset": 1}),
            json!({"require_email_ownership_for_password_reset": null}),
            json!({"require_email_ownership_for_event_emails": "false"}),
            json!({"require_email_ownership_for_event_emails": 0}),
            json!({"require_email_ownership_for_event_emails": null}),
            json!({"require_email_ownership_for_password_reset": false, "extra": true}),
        ] {
            let (st, _, b) = patch_settings(&request, &admin_tok, bad.clone()).await;
            assert_eq!(st, 400, "bad payload {bad}: {b}");
            assert_eq!(b["error"], "invalid_request", "bad payload {bad}: {b}");
        }

        // Non-JSON / malformed body -> 400 invalid_request.
        let bad_json = request
            .patch("/api/v1/admin/settings/email-ownership")
            .with_session(&admin_tok)
            .text("{not valid json")
            .add_header(
                axum::http::header::CONTENT_TYPE,
                HeaderValue::from_static("application/json"),
            )
            .await;
        assert_eq!(bad_json.status_code(), 400);
        assert_eq!(json_body(&bad_json.text())["error"], "invalid_request");

        // 2. Initial no-op PATCH ({ password_reset: true } when default is true): 0 audit rows, NULL updated_at/by.
        let (st, _, b) = patch_settings(
            &request,
            &admin_tok,
            json!({"require_email_ownership_for_password_reset": true}),
        )
        .await;
        assert_eq!(st, 200);
        assert!(b["updated_at"].is_null());
        assert!(b["updated_by_user_id"].is_null());
        assert_eq!(b["recent_audits"].as_array().unwrap().len(), 0);
        assert!(email_ownership_policy_audits::Entity::find()
            .all(&ctx.db)
            .await
            .unwrap()
            .is_empty());

        // 3. Cycle through all 4 combinations, checking exact audits, timestamps, and /me/email-ownership-policy.
        let transitions = [
            // (F, T) via single-field update
            (
                json!({"require_email_ownership_for_password_reset": false}),
                false,
                true,
                1usize,
            ),
            // No-op repeat of (F, T) -> no new audit row
            (
                json!({"require_email_ownership_for_password_reset": false, "require_email_ownership_for_event_emails": true}),
                false,
                true,
                1usize,
            ),
            // (F, F) via single-field update
            (
                json!({"require_email_ownership_for_event_emails": false}),
                false,
                false,
                2usize,
            ),
            // (T, F) via single-field update
            (
                json!({"require_email_ownership_for_password_reset": true}),
                true,
                false,
                3usize,
            ),
            // No-op repeat of (T, F) -> no new audit row
            (
                json!({"require_email_ownership_for_event_emails": false}),
                true,
                false,
                3usize,
            ),
            // (T, T) via single-field update
            (
                json!({"require_email_ownership_for_event_emails": true}),
                true,
                true,
                4usize,
            ),
        ];

        let mut prev_updated_at: Option<String> = None;
        let mut prev_audit_count = 0usize;
        for (payload, exp_reset, exp_event, exp_audit_count) in transitions {
            let (st, cc, b) = patch_settings(&request, &admin_tok, payload).await;
            assert_eq!(st, 200);
            assert_eq!(cc.as_deref(), Some("no-store"));
            assert_eq!(b["require_email_ownership_for_password_reset"], exp_reset);
            assert_eq!(b["require_email_ownership_for_event_emails"], exp_event);
            assert_eq!(b["updated_by_user_id"], admin.pid.to_string());
            let upd = b["updated_at"].as_str().unwrap().to_string();
            assert!(upd.ends_with('Z'));
            if exp_audit_count == prev_audit_count {
                assert_eq!(prev_updated_at.as_deref(), Some(upd.as_str()));
            }
            prev_updated_at = Some(upd);
            prev_audit_count = exp_audit_count;

            let audits = b["recent_audits"].as_array().unwrap();
            assert_eq!(audits.len(), exp_audit_count);
            for a in audits {
                assert_ne!(a["old_value"], a["new_value"]);
                assert_eq!(a["actor_user_id"], admin.pid.to_string());
                assert_eq!(a["actor_name"], "Test User");
                assert_eq!(a["actor_email"], admin.email);
                assert!(a["created_at"].as_str().unwrap().ends_with('Z'));
                // Hygiene: never leak credential/secret fields.
                let dumped = a.to_string();
                assert!(!dumped.contains(admin.password.as_deref().expect("admin password hash")));
                assert!(!dumped.contains(&admin.api_key));
                assert!(!dumped.contains(TEST_PASSWORD));
            }

            // /api/v1/me/email-ownership-policy reflects exact effective values with no admin metadata.
            let (mst, _, mb) = get_me_policy(&request, &user_tok).await;
            assert_eq!(mst, 200);
            assert_eq!(
                mb,
                json!({
                    "require_email_ownership_for_password_reset": exp_reset,
                    "require_email_ownership_for_event_emails": exp_event,
                    "require_mfa_for_admins": false,
                })
            );
        }

        // Updating BOTH at once inserts 2 distinct audit rows (only for changed keys).
        let (st, _, both) = patch_settings(
            &request,
            &admin_tok,
            json!({
                "require_email_ownership_for_password_reset": false,
                "require_email_ownership_for_event_emails": false,
            }),
        )
        .await;
        assert_eq!(st, 200);
        assert_eq!(both["recent_audits"].as_array().unwrap().len(), 6);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn persists_across_separate_app_contexts_and_handles_concurrent_admin_updates() {
    let boot_a = boot_test::<App>().await.unwrap();
    let mut cfg_b = App::load_config(&Environment::Test).await.unwrap();
    cfg_b.database.dangerously_recreate = false;
    cfg_b.database.auto_migrate = false;
    cfg_b.database.dangerously_truncate = false;
    let boot_b: BootResult = App::boot(StartMode::ServerOnly, &Environment::Test, cfg_b)
        .await
        .unwrap();

    let server_a = app_server(&boot_a);
    let server_b = app_server(&boot_b);

    let admin_a = create_admin(&boot_a.app_context, "persist-a@example.com").await;
    let admin_b = create_admin(&boot_a.app_context, "persist-b@example.com").await;
    let viewer = create_user(
        &boot_a.app_context,
        "persist-user@example.com",
        TEST_PASSWORD,
        true,
    )
    .await;

    let tok_a = login(&server_a, &admin_a.email, TEST_PASSWORD).await;
    let tok_b = login(&server_b, &admin_b.email, TEST_PASSWORD).await;
    let tok_v = login(&server_b, &viewer.email, TEST_PASSWORD).await;

    // 1. Update on instance A is immediately read on separate instance B (DB-backed, no stale cache).
    let (st, _, _) = patch_settings(
        &server_a,
        &tok_a,
        json!({"require_email_ownership_for_password_reset": false}),
    )
    .await;
    assert_eq!(st, 200);

    let (st_b, _, admin_view_b) = get_admin_settings(&server_b, &tok_b).await;
    assert_eq!(st_b, 200);
    assert_eq!(
        admin_view_b["require_email_ownership_for_password_reset"],
        false
    );
    assert_eq!(
        admin_view_b["require_email_ownership_for_event_emails"],
        true
    );
    assert_eq!(admin_view_b["updated_by_user_id"], admin_a.pid.to_string());

    let (st_v, _, me_view_b) = get_me_policy(&server_b, &tok_v).await;
    assert_eq!(st_v, 200);
    assert_eq!(
        me_view_b["require_email_ownership_for_password_reset"],
        false
    );
    assert_eq!(me_view_b["require_email_ownership_for_event_emails"], true);

    // 2. Concurrent partial updates across instance A and instance B: zero lost updates.
    let barrier = Arc::new(Barrier::new(2));
    let b1 = Arc::clone(&barrier);
    let b2 = Arc::clone(&barrier);

    let sa = &server_a;
    let sb = &server_b;
    let ta = &tok_a;
    let tb = &tok_b;

    let (r1, r2) = tokio::join!(
        async move {
            b1.wait().await;
            patch_settings(
                sa,
                ta,
                json!({"require_email_ownership_for_password_reset": true}),
            )
            .await
        },
        async move {
            b2.wait().await;
            patch_settings(
                sb,
                tb,
                json!({"require_email_ownership_for_event_emails": false}),
            )
            .await
        }
    );
    assert_eq!(r1.0, 200);
    assert_eq!(r2.0, 200);

    let (_, _, final_a) = get_admin_settings(&server_a, &tok_a).await;
    let (_, _, final_b) = get_admin_settings(&server_b, &tok_b).await;
    assert_eq!(final_a["require_email_ownership_for_password_reset"], true);
    assert_eq!(final_a["require_email_ownership_for_event_emails"], false);
    assert_eq!(final_b["require_email_ownership_for_password_reset"], true);
    assert_eq!(final_b["require_email_ownership_for_event_emails"], false);
    assert_eq!(final_a["recent_audits"].as_array().unwrap().len(), 3);

    // 3. Revoked session (and bumped token_version) is rejected and does not modify state.
    execute(
        &boot_a.app_context,
        "UPDATE users SET token_version = token_version + 1 WHERE id = $1",
        vec![admin_a.id.into()],
    )
    .await;
    event_platform::models::user_sessions::revoke_all_for_user(
        &boot_a.app_context.db,
        admin_a.id,
        "test_revocation",
    )
    .await
    .unwrap();
    let (st, _, b) = patch_settings(
        &server_a,
        &tok_a,
        json!({"require_email_ownership_for_event_emails": true}),
    )
    .await;
    assert_eq!(st, 401);
    assert_eq!(b["error"], "unauthorized");

    // Demoting admin_b in DB -> 403 forbidden.
    execute(
        &boot_b.app_context,
        "UPDATE users SET role = 'user' WHERE id = $1",
        vec![admin_b.id.into()],
    )
    .await;
    let (st, _, b) = patch_settings(
        &server_b,
        &tok_b,
        json!({"require_email_ownership_for_event_emails": true}),
    )
    .await;
    assert_eq!(st, 403);
    assert_eq!(b["error"], "forbidden");
}

#[tokio::test]
#[serial]
async fn password_reset_policy_transitions_unverified_suspended_manual_legacy_and_voluntary_ownership(
) {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "reset-pol-admin@example.com").await;
        let admin_tok = login(&request, &admin.email, TEST_PASSWORD).await;

        let verified = create_user(&ctx, "reset-pol-ver@example.com", TEST_PASSWORD, true).await;
        let unverified = create_user(&ctx, "reset-pol-unv@example.com", TEST_PASSWORD, false).await;
        let manual =
            create_manual_verified_user(&ctx, "reset-pol-man@example.com", TEST_PASSWORD).await;
        let legacy =
            create_legacy_verified_user(&ctx, "reset-pol-leg@example.com", TEST_PASSWORD).await;
        let suspended = create_user(&ctx, "reset-pol-sus@example.com", TEST_PASSWORD, true).await;
        execute(
            &ctx,
            "UPDATE users SET status = 'suspended', status_reason = 'locked' WHERE id = $1",
            vec![suspended.id.into()],
        )
        .await;

        // Clear any creation timestamps so cooldown never interferes.
        for u in [&verified, &unverified, &manual, &legacy, &suspended] {
            request_was_accepted_seconds_ago(&ctx, u.id, AuthEmailKind::PasswordReset, 3600).await;
        }

        // Switch require_email_ownership_for_password_reset -> FALSE (keep event emails TRUE).
        let (st, _, _) = patch_settings(
            &request,
            &admin_tok,
            json!({"require_email_ownership_for_password_reset": false}),
        )
        .await;
        assert_eq!(st, 200);

        let guest = fetch_guest_csrf(&request).await;
        // 1. Account-unverified and suspended users STILL cannot request or redeem resets.
        for blocked in [&unverified, &suspended] {
            let gen_before = reload(&ctx, blocked.id).await.password_reset_generation;
            let forgot = request
                .post("/api/v1/auth/forgot-password")
                .with_guest_csrf(&guest)
                .json(&json!({"email": blocked.email}))
                .await;
            assert_eq!(forgot.status_code(), 202);
            let after = reload(&ctx, blocked.id).await;
            assert_eq!(after.password_reset_generation, gen_before);
            assert!(after.reset_token.is_none());

            let planted = plant_reset_token(&ctx, blocked, 0).await;
            let reset = request
                .post("/api/v1/auth/reset-password")
                .with_guest_csrf(&guest)
                .json(&json!({"token": planted, "password": "brand new passphrase 88"}))
                .await;
            assert_eq!(reset.status_code(), 400);
            assert_eq!(json_body(&reset.text())["error"], "invalid_token");
        }

        // 2. Verified, manual, and legacy active users CAN request and redeem resets when OFF,
        // without fabricating email_ownership_verified_at / verification audits!
        for (target, label) in [(&manual, "man"), (&legacy, "leg"), (&verified, "ver")] {
            let gen_before = reload(&ctx, target.id).await.password_reset_generation;
            let tv_before = reload(&ctx, target.id).await.token_version;
            let audits_before = account_verification_audits::Entity::find()
                .filter(account_verification_audits::Column::TargetUserId.eq(target.id))
                .all(&ctx.db)
                .await
                .unwrap()
                .len();

            let forgot = request
                .post("/api/v1/auth/forgot-password")
                .with_guest_csrf(&guest)
                .json(&json!({"email": target.email}))
                .await;
            assert_eq!(forgot.status_code(), 202);
            let after_forgot = reload(&ctx, target.id).await;
            assert_eq!(after_forgot.password_reset_generation, gen_before + 1);
            // ForegroundBlocking worker in tests issued reset_token & sent stub email.
            assert!(after_forgot.reset_token.is_some());

            // Plant known token matching issued state and redeem via POST /api/v1/auth/reset-password.
            let raw = plant_reset_token(&ctx, &after_forgot, 0).await;
            let new_pw = format!("new secret passphrase {label}");
            let reset = request
                .post("/api/v1/auth/reset-password")
                .with_guest_csrf(&guest)
                .json(&json!({"token": raw, "password": new_pw}))
                .await;
            assert_eq!(reset.status_code(), 200, "{}", reset.text());

            let after_reset = reload(&ctx, target.id).await;
            assert_ne!(after_reset.password, target.password);
            assert_eq!(after_reset.token_version, tv_before + 1);
            assert_eq!(after_reset.password_reset_generation, gen_before + 2);
            assert!(after_reset.reset_token.is_none());
            // Preserves account verification & ownership state verbatim!
            assert_eq!(after_reset.email_verified_at, target.email_verified_at);
            assert_eq!(
                after_reset.email_ownership_verified_at,
                target.email_ownership_verified_at
            );
            assert_eq!(
                after_reset.account_verification_method,
                target.account_verification_method
            );
            let audits_after = account_verification_audits::Entity::find()
                .filter(account_verification_audits::Column::TargetUserId.eq(target.id))
                .all(&ctx.db)
                .await
                .unwrap()
                .len();
            assert_eq!(audits_after, audits_before);
        }

        // 3. Voluntary email ownership verification (API-58/59) still works under (F, T) and (F, F).
        let (st, _, _) = patch_settings(
            &request,
            &admin_tok,
            json!({"require_email_ownership_for_event_emails": false}),
        )
        .await;
        assert_eq!(st, 200);
        let manual_fresh_tok = login(&request, &manual.email, "new secret passphrase man").await;
        let own_req = request
            .post("/api/v1/me/email-ownership/requests")
            .with_session(&manual_fresh_tok)
            .json(&json!({"current_password": "new secret passphrase man"}))
            .await;
        assert_eq!(own_req.status_code(), 202);
        let raw_own = plant_ownership_token(&ctx, &reload(&ctx, manual.id).await, 0).await;
        let own_conf = request
            .post("/api/v1/me/email-ownership/confirm")
            .with_session(&manual_fresh_tok)
            .json(&json!({"token": raw_own}))
            .await;
        assert_eq!(own_conf.status_code(), 200, "{}", own_conf.text());
        assert_eq!(
            json_body(&own_conf.text())["email_ownership"]["status"],
            "proven"
        );
        assert!(reload(&ctx, manual.id)
            .await
            .email_ownership_verified_at
            .is_some());

        // 4. Live OFF -> ON transition blocks outstanding reset token issued for unproven legacy user.
        request_was_accepted_seconds_ago(&ctx, legacy.id, AuthEmailKind::PasswordReset, 3600).await;
        let legacy_tok = plant_reset_token(&ctx, &reload(&ctx, legacy.id).await, 0).await;
        let (st, _, _) = patch_settings(
            &request,
            &admin_tok,
            json!({"require_email_ownership_for_password_reset": true}),
        )
        .await;
        assert_eq!(st, 200);

        let blocked_redeem = request
            .post("/api/v1/auth/reset-password")
            .with_guest_csrf(&guest)
            .json(&json!({"token": legacy_tok, "password": "should fail on toggle true"}))
            .await;
        assert_eq!(blocked_redeem.status_code(), 400);
        assert_eq!(json_body(&blocked_redeem.text())["error"], "invalid_token");

        // Verified user's reset STILL succeeds when ON and token was minted for them.
        let ver_tok = plant_reset_token(&ctx, &reload(&ctx, verified.id).await, 0).await;
        let ok_redeem = request
            .post("/api/v1/auth/reset-password")
            .with_guest_csrf(&guest)
            .json(&json!({"token": ver_tok, "password": "verified user passes in ON mode"}))
            .await;
        assert_eq!(ok_redeem.status_code(), 200);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn policy_db_error_fails_closed_for_requests_and_reset_password() {
    let base_url = crate::migration::harness::base_postgres_url().await;
    const FAIL_DB: &str = "event_platform_test_policy_fail_closed";
    let mut guard = DbCleanupGuard::new(base_url.clone(), FAIL_DB);
    let db = create_fresh_db(&base_url, FAIL_DB).await;
    let db_url = replace_db_in_url(&base_url, FAIL_DB);

    <migration::Migrator as migration::MigratorTrait>::up(&db, None)
        .await
        .unwrap();
    let boot = boot_for_db(&db_url).await;
    let server = app_server(&boot);
    let user = create_user(
        &boot.app_context,
        "fail-closed@example.com",
        TEST_PASSWORD,
        true,
    )
    .await;
    let tok = login(&server, &user.email, TEST_PASSWORD).await;
    let raw_reset = plant_reset_token(&boot.app_context, &user, 0).await;

    // Simulate missing/broken email_ownership_policies table while users table still works.
    db.execute_unprepared("DROP TABLE email_ownership_policies")
        .await
        .unwrap();

    // 1. GET /api/v1/me/email-ownership-policy fails closed with 5xx, NEVER 200.
    let res = server
        .get("/api/v1/me/email-ownership-policy")
        .with_session(&tok)
        .await;
    assert!(
        res.status_code().as_u16() >= 500,
        "expected 5xx fail-closed, got {} {}",
        res.status_code(),
        res.text()
    );

    // 1b. POST /api/v1/auth/reset-password also fails closed with 5xx (never bypasses ownership).
    let guest = fetch_guest_csrf(&server).await;
    let http_reset = server
        .post("/api/v1/auth/reset-password")
        .with_guest_csrf(&guest)
        .json(&json!({"token": raw_reset, "password": "new pw should fail closed 123"}))
        .await;
    assert!(
        http_reset.status_code().as_u16() >= 500,
        "expected 5xx fail-closed on /auth/reset-password, got {} {}",
        http_reset.status_code(),
        http_reset.text()
    );

    // 2. reset_password & request_password_reset propagate error instead of bypassing checks.
    assert!(identity::reset_password(
        &boot.app_context,
        &raw_reset,
        "new pw should fail closed 123"
    )
    .await
    .is_err());
    assert!(
        identity::request_password_reset_in_tx(&boot.app_context, &user.email)
            .await
            .is_err()
    );
    assert_eq!(
        reload(&boot.app_context, user.id).await.password,
        user.password
    );

    drop(boot);
    drop(db);
    guard.cleanup_now().await;
}
