//! Integration tests for the Attendee Networking Directory (`P2-F02`):
//!
//! - Per-event consent opt-in (`default = false`) & instant opt-out withdrawal
//! - Authorization matrix (confirmed attendee/speaker/co-speaker, verified staff/admin vs
//!   guest/pending/waitlisted/rejected/cancelled/revoked/suspended/deactivated, draft/cancelled/disabled gates)
//! - Always-available consent withdrawal even when event is disabled or cancelled
//! - Raw HTTP body PII negative assertions (`email`, `facebook_url`, `website_url`, `school_name`, masked links)
//! - Vietnamese-folded search (`f_vn_fold`) + role/experience/occupation/tag filters + no PII search oracle
//! - `per_page <= 24` cap, `429 rate_limited` anti-scraping limits, scoped avatar access
//! - `users.technical_interests`, personal data export, and `public.f_hard_delete_event` cleanup

use std::sync::Arc;

use axum::{
    body::Bytes,
    http::{header, HeaderName, HeaderValue},
};
use event_platform::{
    app::App,
    models::{_entities::users, event_directory_opt_ins::Model as DirectoryConsent},
    settings::{AppSettings, BucketRule},
};
use image::{codecs::png::PngEncoder, ColorType, ImageEncoder};
use loco_rs::testing::prelude::*;
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ConnectionTrait, EntityTrait, IntoActiveModel, Statement,
};
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

use crate::support::{
    create_admin, create_user, execute, insert_event, login, registration_insert_sql, row,
    TestRequestSessionExt, TestSession, TEST_PASSWORD,
};

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

fn overwrite_rate_limits(
    ctx: &loco_rs::app::AppContext,
    mutate: impl FnOnce(&mut event_platform::settings::HttpRateLimitSettings),
) {
    let mut custom = (*AppSettings::get(ctx).expect("settings")).clone();
    mutate(&mut custom.http_rate_limit);
    ctx.shared_store.insert(Arc::new(custom));
}

fn header_str(resp: &axum_test::TestResponse, name: HeaderName) -> Option<String> {
    resp.maybe_header(name)
        .and_then(|v| v.to_str().ok().map(ToString::to_string))
}

fn make_rgb_png(w: u32, h: u32, seed: u8) -> Vec<u8> {
    let mut rgb = vec![0u8; (w * h * 3) as usize];
    for (idx, chunk) in rgb.chunks_exact_mut(3).enumerate() {
        chunk[0] = ((idx as u8).wrapping_add(seed)).wrapping_mul(17);
        chunk[1] = 140;
        chunk[2] = 220;
    }
    let mut out = Vec::new();
    PngEncoder::new(&mut out)
        .write_image(&rgb, w, h, ColorType::Rgb8.into())
        .unwrap();
    out
}

fn build_multipart_avatar(filename: &str, bytes: &[u8]) -> Vec<u8> {
    const BOUNDARY: &str = "----F02DirAvatarBoundary8e7d6c";
    let mut body = Vec::with_capacity(bytes.len() + 256);
    body.extend_from_slice(
        format!(
            "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{filename}\"\r\nContent-Type: image/png\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(bytes);
    body.extend_from_slice(format!("\r\n--{BOUNDARY}--\r\n").as_bytes());
    body
}

async fn upload_test_avatar(request: &loco_rs::TestServer, session: &TestSession, seed: u8) {
    const BOUNDARY: &str = "----F02DirAvatarBoundary8e7d6c";
    let attempt_id = Uuid::new_v4().to_string();
    let png = make_rgb_png(64, 64, seed);
    let body = build_multipart_avatar("avatar.png", &png);
    let resp = request
        .put("/api/v1/me/avatar")
        .with_session(session)
        .add_header(header::IF_MATCH, HeaderValue::from_static("\"avatar-0\""))
        .add_header(
            HeaderName::from_static("upload-attempt-id"),
            HeaderValue::from_str(&attempt_id).unwrap(),
        )
        .content_type(&format!("multipart/form-data; boundary={BOUNDARY}"))
        .bytes(Bytes::from(body))
        .await;
    assert_eq!(resp.status_code(), 200, "avatar upload: {}", resp.text());
}

#[tokio::test]
#[serial]
#[allow(clippy::too_many_lines)]
async fn directory_authz_matrix_draft_cancelled_and_toggle_gates() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "dir-authz-adm@example.test").await;
        let admin_sess = login(&request, &admin.email, TEST_PASSWORD).await;

        let attendee = create_user(&ctx, "dir-authz-att@example.test", TEST_PASSWORD, true).await;
        let attendee_sess = login(&request, &attendee.email, TEST_PASSWORD).await;

        let speaker = create_user(&ctx, "dir-authz-spk@example.test", TEST_PASSWORD, true).await;
        let speaker_sess = login(&request, &speaker.email, TEST_PASSWORD).await;

        let co_speaker = create_user(&ctx, "dir-authz-cospk@example.test", TEST_PASSWORD, true).await;
        let co_speaker_sess = login(&request, &co_speaker.email, TEST_PASSWORD).await;

        let staff = create_user(&ctx, "dir-authz-staff@example.test", TEST_PASSWORD, true).await;
        let staff_sess = login(&request, &staff.email, TEST_PASSWORD).await;

        let outsider = create_user(&ctx, "dir-authz-out@example.test", TEST_PASSWORD, true).await;
        let outsider_sess = login(&request, &outsider.email, TEST_PASSWORD).await;

        let pending = create_user(&ctx, "dir-authz-pend@example.test", TEST_PASSWORD, true).await;
        let pending_sess = login(&request, &pending.email, TEST_PASSWORD).await;

        let waitlisted = create_user(&ctx, "dir-authz-wait@example.test", TEST_PASSWORD, true).await;
        let waitlisted_sess = login(&request, &waitlisted.email, TEST_PASSWORD).await;

        let rejected = create_user(&ctx, "dir-authz-rej@example.test", TEST_PASSWORD, true).await;
        let rejected_sess = login(&request, &rejected.email, TEST_PASSWORD).await;

        let revoked = create_user(&ctx, "dir-authz-rev@example.test", TEST_PASSWORD, true).await;
        let revoked_sess = login(&request, &revoked.email, TEST_PASSWORD).await;

        let cancelled_user =
            create_user(&ctx, "dir-authz-canc@example.test", TEST_PASSWORD, true).await;
        let cancelled_user_sess = login(&request, &cancelled_user.email, TEST_PASSWORD).await;

        let event_pid = insert_event(&ctx, admin.id, "published", &[]).await;
        let event = row(&ctx, &event_pid).await;
        let draft_pid = insert_event(&ctx, admin.id, "draft", &[]).await;
        let draft_event = row(&ctx, &draft_pid).await;

        execute(
            &ctx,
            &registration_insert_sql(event.id, attendee.id, &[]),
            vec![],
        )
        .await;
        execute(
            &ctx,
            &registration_insert_sql(
                event.id,
                speaker.id,
                &[("participation_type", "'speaker'"), ("status", "'approved'")],
            ),
            vec![],
        )
        .await;
        execute(
            &ctx,
            &registration_insert_sql(
                event.id,
                co_speaker.id,
                &[("participation_type", "'co_speaker'"), ("status", "'approved'")],
            ),
            vec![],
        )
        .await;
        execute(
            &ctx,
            &registration_insert_sql(event.id, pending.id, &[("status", "'pending'")]),
            vec![],
        )
        .await;
        execute(
            &ctx,
            &registration_insert_sql(
                event.id,
                waitlisted.id,
                &[
                    ("participation_type", "'speaker'"),
                    ("status", "'revision_requested'"),
                ],
            ),
            vec![],
        )
        .await;
        execute(
            &ctx,
            &registration_insert_sql(event.id, rejected.id, &[("status", "'rejected'")]),
            vec![],
        )
        .await;
        execute(
            &ctx,
            &registration_insert_sql(
                event.id,
                revoked.id,
                &[
                    ("status", "'revoked'"),
                    ("cancelled_from_status", "'registered'"),
                    ("cancelled_by", "'admin'"),
                    ("cancelled_at", "now()"),
                    ("cancel_reason", "'Revoked by admin'"),
                ],
            ),
            vec![],
        )
        .await;
        execute(
            &ctx,
            &registration_insert_sql(
                event.id,
                cancelled_user.id,
                &[("status", "'cancelled'"), ("cancelled_at", "now()")],
            ),
            vec![],
        )
        .await;
        execute(
            &ctx,
            &registration_insert_sql(draft_event.id, attendee.id, &[]),
            vec![],
        )
        .await;

        ctx.db
            .execute_raw(Statement::from_sql_and_values(
                sea_orm::DbBackend::Postgres,
                "INSERT INTO event_staff_assignments (pid, event_id, event_pid, user_id, staff_role, status, granted_by)
                 VALUES (gen_random_uuid(), $1, $2, $3, 'check_in_staff', 'active', $4)",
                vec![
                    event.id.into(),
                    event.pid.into(),
                    staff.id.into(),
                    admin.id.into(),
                ],
            ))
            .await
            .expect("assign event staff");

        // Guests rejected with 401.
        let guest_dir = request
            .get(&format!("/api/v1/events/{event_pid}/directory"))
            .await;
        assert_eq!(guest_dir.status_code(), 401);

        let guest_put = request
            .put(&format!("/api/v1/events/{event_pid}/directory/me"))
            .with_csrf_origin()
            .json(&json!({ "opted_in": true }))
            .await;
        assert!(matches!(guest_put.status_code().as_u16(), 401 | 403));

        // Unconfirmed / non-participant roles rejected with 403 directory_ineligible.
        for (label, sess) in [
            ("outsider", &outsider_sess),
            ("pending", &pending_sess),
            ("waitlisted", &waitlisted_sess),
            ("rejected", &rejected_sess),
            ("revoked", &revoked_sess),
            ("cancelled", &cancelled_user_sess),
        ] {
            let res = request
                .get(&format!("/api/v1/events/{event_pid}/directory"))
                .with_session(sess)
                .await;
            assert_eq!(res.status_code(), 403, "{label}: {}", res.text());
            assert_eq!(json_body(&res.text())["error"], "directory_ineligible");

            let put_res = request
                .put(&format!("/api/v1/events/{event_pid}/directory/me"))
                .with_session(sess)
                .json(&json!({
                    "opted_in": true,
                    "show_linkedin": true,
                    "show_github": true,
                    "focus_tags": []
                }))
                .await;
            assert_eq!(put_res.status_code(), 403, "{label} put: {}", put_res.text());
            assert_eq!(json_body(&put_res.text())["error"], "directory_ineligible");
        }

        // Eligible users succeed (`200`).
        for (label, sess) in [
            ("attendee", &attendee_sess),
            ("speaker", &speaker_sess),
            ("co_speaker", &co_speaker_sess),
            ("staff", &staff_sess),
            ("admin", &admin_sess),
        ] {
            let res = request
                .get(&format!("/api/v1/events/{event_pid}/directory"))
                .with_session(sess)
                .await;
            assert_eq!(res.status_code(), 200, "{label}: {}", res.text());
            assert_eq!(
                header_str(&res, header::CACHE_CONTROL).as_deref(),
                Some("private, no-store")
            );
        }

        // Draft event returns 404 to non-admin, 403 directory_disabled to admin.
        let draft_att = request
            .get(&format!("/api/v1/events/{draft_pid}/directory"))
            .with_session(&attendee_sess)
            .await;
        assert_eq!(draft_att.status_code(), 404);
        let draft_adm = request
            .get(&format!("/api/v1/events/{draft_pid}/directory"))
            .with_session(&admin_sess)
            .await;
        assert_eq!(draft_adm.status_code(), 403);
        assert_eq!(json_body(&draft_adm.text())["error"], "directory_disabled");

        // Attendee opts in first, then organizer disables directory via admin PATCH.
        let opt_in_res = request
            .put(&format!("/api/v1/events/{event_pid}/directory/me"))
            .with_session(&attendee_sess)
            .json(&json!({
                "opted_in": true,
                "show_linkedin": true,
                "show_github": true,
                "focus_tags": ["aws-serverless"]
            }))
            .await;
        assert_eq!(opt_in_res.status_code(), 200, "{}", opt_in_res.text());

        let disable_res = request
            .patch(&format!("/api/v1/admin/events/{event_pid}"))
            .with_session(&admin_sess)
            .json(&json!({ "networking_directory_enabled": false }))
            .await;
        assert_eq!(disable_res.status_code(), 200, "{}", disable_res.text());
        assert_eq!(
            json_body(&disable_res.text())["networking_directory_enabled"],
            false
        );

        let disabled_browse = request
            .get(&format!("/api/v1/events/{event_pid}/directory"))
            .with_session(&speaker_sess)
            .await;
        assert_eq!(disabled_browse.status_code(), 403);
        assert_eq!(
            json_body(&disabled_browse.text())["error"],
            "directory_disabled"
        );

        let disabled_opt_in = request
            .put(&format!("/api/v1/events/{event_pid}/directory/me"))
            .with_session(&speaker_sess)
            .json(&json!({
                "opted_in": true,
                "show_linkedin": true,
                "show_github": true,
                "focus_tags": []
            }))
            .await;
        assert_eq!(disabled_opt_in.status_code(), 403);
        assert_eq!(
            json_body(&disabled_opt_in.text())["error"],
            "directory_disabled"
        );

        // Opt-out MUST STILL WORK even while disabled!
        let withdraw_while_disabled = request
            .delete(&format!("/api/v1/events/{event_pid}/directory/me"))
            .with_session(&attendee_sess)
            .await;
        assert_eq!(
            withdraw_while_disabled.status_code(),
            200,
            "{}",
            withdraw_while_disabled.text()
        );
        assert_eq!(json_body(&withdraw_while_disabled.text())["opted_in"], false);

        // Cancelled event hides directory & blocks new opt-ins while keeping PUT(opted_in=false) working.
        let _reenable = request
            .patch(&format!("/api/v1/admin/events/{event_pid}"))
            .with_session(&admin_sess)
            .json(&json!({ "networking_directory_enabled": true }))
            .await;
        let _reopt = request
            .put(&format!("/api/v1/events/{event_pid}/directory/me"))
            .with_session(&attendee_sess)
            .json(&json!({
                "opted_in": true,
                "show_linkedin": true,
                "show_github": true,
                "focus_tags": ["rust-backend"]
            }))
            .await;

        let cancel_ev = request
            .post(&format!("/api/v1/admin/events/{event_pid}/cancel"))
            .with_session(&admin_sess)
            .json(&json!({ "reason": "Weather cancellation" }))
            .await;
        assert_eq!(cancel_ev.status_code(), 200, "{}", cancel_ev.text());

        let cancel_browse = request
            .get(&format!("/api/v1/events/{event_pid}/directory"))
            .with_session(&speaker_sess)
            .await;
        assert_eq!(cancel_browse.status_code(), 403);
        assert_eq!(json_body(&cancel_browse.text())["error"], "directory_disabled");

        let withdraw_cancelled_put = request
            .put(&format!("/api/v1/events/{event_pid}/directory/me"))
            .with_session(&attendee_sess)
            .json(&json!({
                "opted_in": false,
                "show_linkedin": false,
                "show_github": false,
                "focus_tags": []
            }))
            .await;
        assert_eq!(withdraw_cancelled_put.status_code(), 200);
        assert_eq!(json_body(&withdraw_cancelled_put.text())["opted_in"], false);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn directory_linkedin_requires_new_consent_after_an_invalid_or_missing_link() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "dir-link-consent-admin@example.test").await;
        let member = create_user(&ctx, "dir-link-consent@example.test", TEST_PASSWORD, true).await;
        let session = login(&request, &member.email, TEST_PASSWORD).await;
        let valid_link = "https://www.linkedin.com/in/directory-member";
        let patch_profile = |url| {
            request
                .patch("/api/v1/me")
                .with_session(&session)
                .json(&json!({"linkedin_url": url}))
        };
        let share = json!({"opted_in": true, "show_linkedin": true});
        let omit = json!({"opted_in": true});

        for (withdrawn, broken_link, input) in [
            (false, Some("https://n/a"), &share),
            (false, None, &omit),
            (true, None, &share),
            (true, Some("https://n/a"), &omit),
        ] {
            let event_pid = insert_event(&ctx, admin.id, "published", &[]).await;
            let event = row(&ctx, &event_pid).await;
            execute(
                &ctx,
                &registration_insert_sql(event.id, member.id, &[]),
                vec![],
            )
            .await;

            let list_path = format!("/api/v1/events/{event_pid}/directory");
            let consent_path = format!("{list_path}/me");
            let put = |input: &Value| {
                request
                    .put(&consent_path)
                    .with_session(&session)
                    .json(input)
            };
            let stored = || DirectoryConsent::find_by_event_user(&ctx.db, event.id, member.id);
            assert!(stored().await.unwrap().is_none());

            if withdrawn {
                assert_eq!(patch_profile(valid_link).await.status_code(), 200);
                let active = put(&share).await;
                assert_eq!(active.status_code(), 200, "{}", active.text());
                assert_eq!(json_body(&active.text())["show_linkedin"], true);
                let reply = request.delete(&consent_path).with_session(&session).await;
                assert_eq!(reply.status_code(), 200, "{}", reply.text());
                let inactive = stored().await.unwrap().unwrap();
                assert!(!inactive.opted_in);
                assert!(inactive.show_linkedin);
            }

            execute(
                &ctx,
                "UPDATE users SET linkedin_url = $1 WHERE id = $2",
                vec![broken_link.map(str::to_owned).into(), member.id.into()],
            )
            .await;
            let initial = request.get(&consent_path).with_session(&session).await;
            assert_eq!(initial.status_code(), 200, "{}", initial.text());
            let initial = json_body(&initial.text());
            assert_eq!(initial["opted_in"], false);
            assert_eq!(initial["show_linkedin"], false);
            assert_eq!(initial["profile_preview"]["linkedin_url"], Value::Null);
            assert_eq!(initial["profile_preview"]["has_linkedin_url"], false);

            let opt_in = put(input).await;
            assert_eq!(opt_in.status_code(), 200, "{}", opt_in.text());
            let opt_in = json_body(&opt_in.text());
            assert_eq!(opt_in["opted_in"], true);
            assert_eq!(opt_in["show_linkedin"], false);
            assert!(!stored().await.unwrap().unwrap().show_linkedin);

            let repair = patch_profile(valid_link).await;
            assert_eq!(repair.status_code(), 200, "{}", repair.text());
            let list = || async {
                let response = request.get(&list_path).with_session(&session).await;
                assert_eq!(response.status_code(), 200, "{}", response.text());
                let data = json_body(&response.text());
                assert_eq!(data["data"].as_array().unwrap().len(), 1);
                data["data"][0]["linkedin_url"].clone()
            };
            assert_eq!(list().await, Value::Null);
            let unchanged = put(&omit).await;
            assert_eq!(unchanged.status_code(), 200, "{}", unchanged.text());
            assert_eq!(json_body(&unchanged.text())["show_linkedin"], false);
            assert_eq!(list().await, Value::Null);

            let enabled = put(&share).await;
            assert_eq!(enabled.status_code(), 200, "{}", enabled.text());
            assert_eq!(list().await, valid_link);
            let unchanged = put(&omit).await;
            assert_eq!(unchanged.status_code(), 200, "{}", unchanged.text());
            assert_eq!(json_body(&unchanged.text())["show_linkedin"], true);

            let disabled = put(&json!({"opted_in": true, "show_linkedin": false})).await;
            assert_eq!(disabled.status_code(), 200, "{}", disabled.text());
            assert_eq!(list().await, Value::Null);
        }
    })
    .await;
}

#[tokio::test]
#[serial]
#[allow(clippy::too_many_lines)]
async fn directory_opt_in_immediacy_pii_negative_and_profile_tags() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "dir-pii-adm@example.test").await;
        let mut alice = create_user(&ctx, "secret.alice@corp.test", TEST_PASSWORD, true).await;
        let mut am = alice.clone().into_active_model();
        am.name = Set("Nguyễn Phương Thảo".to_string());
        am.headline = Set(Some("Cloud Architect".to_string()));
        am.job_title = Set(Some("Platform Engineer".to_string()));
        am.company_name = Set(Some("DaNang Cloud Co".to_string()));
        am.school_name = Set(Some("Secret University Campus".to_string()));
        am.linkedin_url = Set(Some("https://www.linkedin.com/in/pub-alice".to_string()));
        am.github_url = Set(Some("https://github.com/alice-gh".to_string()));
        am.facebook_url = Set(Some("https://www.facebook.com/secret.fb.alice".to_string()));
        am.website_url = Set(Some("https://secret-alice-site.example".to_string()));
        alice = am.update(&ctx.db).await.expect("update alice");
        let alice_sess = login(&request, &alice.email, TEST_PASSWORD).await;

        let bob = create_user(&ctx, "dir-pii-bob@example.test", TEST_PASSWORD, true).await;
        let bob_sess = login(&request, &bob.email, TEST_PASSWORD).await;

        let event_a_pid = insert_event(&ctx, admin.id, "published", &[]).await;
        let event_a = row(&ctx, &event_a_pid).await;
        let event_b_pid = insert_event(&ctx, admin.id, "published", &[]).await;
        let event_b = row(&ctx, &event_b_pid).await;

        execute(
            &ctx,
            &registration_insert_sql(event_a.id, alice.id, &[]),
            vec![],
        )
        .await;
        execute(
            &ctx,
            &registration_insert_sql(event_a.id, bob.id, &[]),
            vec![],
        )
        .await;
        execute(
            &ctx,
            &registration_insert_sql(event_b.id, bob.id, &[]),
            vec![],
        )
        .await;

        // Before opting in, default opt-in is false and directory returns 0 members.
        let initial_dir = request
            .get(&format!("/api/v1/events/{event_a_pid}/directory"))
            .with_session(&bob_sess)
            .await;
        assert_eq!(initial_dir.status_code(), 200);
        let initial_json = json_body(&initial_dir.text());
        assert_eq!(initial_json["data"].as_array().unwrap().len(), 0);
        assert_eq!(initial_json["my_consent"]["opted_in"], false);

        // Alice opts in with show_linkedin=false, show_github=true, save_tags_to_profile=true.
        let put_res = request
            .put(&format!("/api/v1/events/{event_a_pid}/directory/me"))
            .with_session(&alice_sess)
            .json(&json!({
                "opted_in": true,
                "show_linkedin": false,
                "show_github": true,
                "focus_tags": ["  AWS Serverless  ", "rust_backend", "aws-serverless"],
                "networking_note": "  Happy to chat about CDK and ECS!  ",
                "save_tags_to_profile": true
            }))
            .await;
        assert_eq!(put_res.status_code(), 200, "{}", put_res.text());
        let put_json = json_body(&put_res.text());
        assert_eq!(put_json["opted_in"], true);
        assert_eq!(
            put_json["focus_tags"],
            json!(["aws-serverless", "rust-backend"])
        );
        assert_eq!(
            put_json["networking_note"],
            "Happy to chat about CDK and ECS!"
        );

        // Verify profile technical_interests persisted cleanly.
        let me_res = request.get("/api/v1/me").with_session(&alice_sess).await;
        assert_eq!(me_res.status_code(), 200);
        assert_eq!(
            json_body(&me_res.text())["technical_interests"],
            json!(["aws-serverless", "rust-backend"])
        );

        // Bob fetches Event A directory: RAW response text MUST NEVER contain PII or masked links!
        let dir_a = request
            .get(&format!("/api/v1/events/{event_a_pid}/directory"))
            .with_session(&bob_sess)
            .await;
        assert_eq!(dir_a.status_code(), 200);
        let raw_body = dir_a.text();
        assert!(raw_body.contains("Nguyễn Phương Thảo"));
        assert!(raw_body.contains("https://github.com/alice-gh"));
        for forbidden in [
            "secret.alice@corp.test",
            "\"email\"",
            "facebook_url",
            "secret.fb.alice",
            "website_url",
            "secret-alice-site.example",
            "school_name",
            "Secret University Campus",
            "pub-alice",
            "checked_in_at",
            "registration_id",
        ] {
            assert!(
                !raw_body.contains(forbidden),
                "RAW directory JSON leaked forbidden field/value `{forbidden}`:\n{raw_body}"
            );
        }

        // Cross-event isolation: Alice is NOT in Event B.
        let dir_b = request
            .get(&format!("/api/v1/events/{event_b_pid}/directory"))
            .with_session(&bob_sess)
            .await;
        assert_eq!(dir_b.status_code(), 200);
        assert_eq!(
            json_body(&dir_b.text())["data"].as_array().unwrap().len(),
            0
        );

        // A malformed legacy link cannot establish new consent or leak into either preview.
        let update_linkedin = |url: &'static str| {
            let ctx = &ctx;
            let user_id = alice.id;
            async move {
                execute(
                    ctx,
                    "UPDATE users SET linkedin_url = $1 WHERE id = $2",
                    vec![url.into(), user_id.into()],
                )
                .await;
            }
        };
        let consent_path = format!("/api/v1/events/{event_a_pid}/directory/me");
        let set_consent = |show_linkedin| {
            request
                .put(&consent_path)
                .with_session(&alice_sess)
                .json(&json!({
                    "opted_in": true,
                    "show_linkedin": show_linkedin,
                    "show_github": true,
                    "focus_tags": ["aws-serverless"]
                }))
        };
        let dir_path = format!("/api/v1/events/{event_a_pid}/directory");
        let directory = || request.get(&dir_path).with_session(&bob_sess);
        update_linkedin("https://n/a").await;
        let invalid = set_consent(true).await;
        assert_eq!(invalid.status_code(), 200, "{}", invalid.text());
        let consent = json_body(&invalid.text());
        assert_eq!(consent["show_linkedin"], false);
        assert_eq!(consent["profile_preview"]["has_linkedin_url"], false);
        assert_eq!(consent["profile_preview"]["linkedin_url"], Value::Null);

        update_linkedin("https://vn.linkedin.com/in/pub-alice/?trk=test").await;
        let before_consent = directory().await;
        assert_eq!(
            json_body(&before_consent.text())["data"][0]["linkedin_url"],
            Value::Null
        );
        assert_eq!(set_consent(true).await.status_code(), 200);
        let with_consent = directory().await;
        assert_eq!(
            json_body(&with_consent.text())["data"][0]["linkedin_url"],
            "https://www.linkedin.com/in/pub-alice"
        );

        update_linkedin("https://linkedin.com/company/example").await;
        let old_link = directory().await;
        assert_eq!(
            json_body(&old_link.text())["data"][0]["linkedin_url"],
            Value::Null
        );
        let withdrawn_link = set_consent(false).await;
        assert_eq!(json_body(&withdrawn_link.text())["show_linkedin"], false);
        update_linkedin("https://www.linkedin.com/in/pub-alice").await;
        let after_repair = directory().await;
        assert_eq!(
            json_body(&after_repair.text())["data"][0]["linkedin_url"],
            Value::Null
        );

        // Suspended user disappears immediately.
        let mut sus_am = users::Entity::find_by_id(alice.id)
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap()
            .into_active_model();
        sus_am.status = Set("suspended".to_string());
        sus_am.status_reason = Set(Some("Moderation check".to_string()));
        sus_am.update(&ctx.db).await.unwrap();

        let dir_after_suspend = request
            .get(&format!("/api/v1/events/{event_a_pid}/directory"))
            .with_session(&bob_sess)
            .await;
        assert_eq!(dir_after_suspend.status_code(), 200);
        assert_eq!(
            json_body(&dir_after_suspend.text())["data"]
                .as_array()
                .unwrap()
                .len(),
            0
        );

        // Reactivate Alice and confirm immediate opt-out removes her from Event A without DELETE privilege errors.
        let mut react_am = users::Entity::find_by_id(alice.id)
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap()
            .into_active_model();
        react_am.status = Set("active".to_string());
        react_am.status_reason = Set(None);
        react_am.update(&ctx.db).await.unwrap();

        let withdraw = request
            .delete(&format!("/api/v1/events/{event_a_pid}/directory/me"))
            .with_session(&alice_sess)
            .await;
        assert_eq!(withdraw.status_code(), 200);
        assert_eq!(json_body(&withdraw.text())["opted_in"], false);

        let dir_after_withdraw = request
            .get(&format!("/api/v1/events/{event_a_pid}/directory"))
            .with_session(&bob_sess)
            .await;
        assert_eq!(
            json_body(&dir_after_withdraw.text())["data"]
                .as_array()
                .unwrap()
                .len(),
            0
        );
    })
    .await;
}

#[tokio::test]
#[serial]
#[allow(clippy::too_many_lines)]
async fn directory_search_filters_facets_pagination_export_and_hard_delete() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "dir-srch-adm@example.test").await;
        let admin_sess = login(&request, &admin.email, TEST_PASSWORD).await;

        let mut u1 = create_user(&ctx, "oracle-match-1@example.test", TEST_PASSWORD, true).await;
        let mut am1 = u1.clone().into_active_model();
        am1.name = Set("Trần Văn Minh Khôi".to_string());
        am1.occupation_status = Set(Some("student".to_string()));
        am1.school_name = Set(Some("Da Nang Tech".to_string()));
        am1.job_title = Set(None);
        am1.cloud_experience_band = Set(Some("lt_1".to_string()));
        u1 = am1.update(&ctx.db).await.unwrap();
        let s1 = login(&request, &u1.email, TEST_PASSWORD).await;

        let mut u2 = create_user(&ctx, "oracle-match-2@example.test", TEST_PASSWORD, true).await;
        let mut am2 = u2.clone().into_active_model();
        am2.name = Set("Lê Hoàng Nam".to_string());
        am2.occupation_status = Set(Some("working".to_string()));
        am2.cloud_experience_band = Set(Some("gt_5".to_string()));
        am2.company_name = Set(Some("Cloud Studio".to_string()));
        u2 = am2.update(&ctx.db).await.unwrap();
        let s2 = login(&request, &u2.email, TEST_PASSWORD).await;

        let u3 = create_user(&ctx, "oracle-match-3@example.test", TEST_PASSWORD, true).await;
        let s3 = login(&request, &u3.email, TEST_PASSWORD).await;

        let event_pid = insert_event(&ctx, admin.id, "published", &[]).await;
        let event = row(&ctx, &event_pid).await;

        execute(&ctx, &registration_insert_sql(event.id, u1.id, &[]), vec![]).await;
        execute(
            &ctx,
            &registration_insert_sql(
                event.id,
                u2.id,
                &[("participation_type", "'speaker'"), ("status", "'approved'")],
            ),
            vec![],
        )
        .await;
        execute(&ctx, &registration_insert_sql(event.id, u3.id, &[]), vec![]).await;

        for (sess, tags) in [
            (&s1, json!(["aws-serverless"])),
            (&s2, json!(["containers-eks", "aws-serverless"])),
            (&s3, json!(["databases"])),
        ] {
            let res = request
                .put(&format!("/api/v1/events/{event_pid}/directory/me"))
                .with_session(sess)
                .json(&json!({
                    "opted_in": true,
                    "show_linkedin": true,
                    "show_github": true,
                    "focus_tags": tags
                }))
                .await;
            assert_eq!(res.status_code(), 200);
        }

        // Vietnamese folded search matches diacritics.
        let vn_search = request
            .get(&format!("/api/v1/events/{event_pid}/directory?q=van%20minh%20khoi"))
            .with_session(&s1)
            .await;
        assert_eq!(vn_search.status_code(), 200);
        let vn_items = json_body(&vn_search.text())["data"].as_array().unwrap().clone();
        assert_eq!(vn_items.len(), 1);
        assert_eq!(vn_items[0]["name"], "Trần Văn Minh Khôi");

        // Search-oracle prevention: searching by email address must return 0 matches.
        let oracle_search = request
            .get(&format!("/api/v1/events/{event_pid}/directory?q=oracle-match-1"))
            .with_session(&s2)
            .await;
        assert_eq!(oracle_search.status_code(), 200);
        assert_eq!(
            json_body(&oracle_search.text())["data"].as_array().unwrap().len(),
            0
        );

        // Role, occupation, experience, and tag filters + facets.
        let spk_filter = request
            .get(&format!("/api/v1/events/{event_pid}/directory?role=speaker&experience=gt_5&tag=aws-serverless"))
            .with_session(&s1)
            .await;
        assert_eq!(spk_filter.status_code(), 200);
        let spk_json = json_body(&spk_filter.text());
        assert_eq!(spk_json["data"].as_array().unwrap().len(), 1);
        assert_eq!(spk_json["data"][0]["name"], "Lê Hoàng Nam");
        assert_eq!(spk_json["facets"]["total_opted_in"], 3);
        assert_eq!(spk_json["facets"]["speaker_count"], 1);
        assert_eq!(spk_json["facets"]["attendee_count"], 2);
        assert_eq!(spk_json["facets"]["student_count"], 1);

        // per_page cap > 24 rejected with 400 validation_failed.
        let too_many = request
            .get(&format!("/api/v1/events/{event_pid}/directory?per_page=25"))
            .with_session(&s1)
            .await;
        assert_eq!(too_many.status_code(), 400);

        // Pagination slice with per_page=2&page=2 returns 1 item.
        let page2 = request
            .get(&format!("/api/v1/events/{event_pid}/directory?per_page=2&page=2"))
            .with_session(&s1)
            .await;
        assert_eq!(page2.status_code(), 200);
        let page2_json = json_body(&page2.text());
        assert_eq!(page2_json["data"].as_array().unwrap().len(), 1);
        assert_eq!(page2_json["meta"]["total_items"], 3);
        assert_eq!(page2_json["meta"]["total_pages"], 2);

        // Tag suggestions endpoint works cleanly with Cache-Control: public, max-age=3600.
        let sugg_res = request.get("/api/v1/tags/suggestions").await;
        assert_eq!(sugg_res.status_code(), 200);
        assert_eq!(
            header_str(&sugg_res, header::CACHE_CONTROL).as_deref(),
            Some("public, max-age=3600")
        );
        assert!(!json_body(&sugg_res.text())["tags"].as_array().unwrap().is_empty());

        // Data export includes directory_opt_ins.
        let export_res = request
            .post("/api/v1/me/data-export")
            .with_session(&s1)
            .json(&json!({ "current_password": TEST_PASSWORD }))
            .await;
        assert_eq!(export_res.status_code(), 200, "{}", export_res.text());
        let export_json = json_body(&export_res.text());
        assert_eq!(
            export_json["directory_opt_ins"].as_array().unwrap().len(),
            1
        );

        // Hard delete removes event and directory opt-in rows cleanly.
        let del_res = request
            .delete(&format!("/api/v1/admin/events/{event_pid}"))
            .with_session(&admin_sess)
            .await;
        assert_eq!(del_res.status_code(), 204, "{}", del_res.text());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn directory_rate_limit_and_scoped_avatar_security() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "dir-rl-adm@example.test").await;
        let target = create_user(&ctx, "dir-rl-tgt@example.test", TEST_PASSWORD, true).await;
        let target_sess = login(&request, &target.email, TEST_PASSWORD).await;
        let viewer = create_user(&ctx, "dir-rl-vwr@example.test", TEST_PASSWORD, true).await;
        let viewer_sess = login(&request, &viewer.email, TEST_PASSWORD).await;
        let outsider = create_user(&ctx, "dir-rl-out@example.test", TEST_PASSWORD, true).await;
        let outsider_sess = login(&request, &outsider.email, TEST_PASSWORD).await;

        let event_pid = insert_event(&ctx, admin.id, "published", &[]).await;
        let event = row(&ctx, &event_pid).await;
        execute(
            &ctx,
            &registration_insert_sql(event.id, target.id, &[]),
            vec![],
        )
        .await;
        execute(
            &ctx,
            &registration_insert_sql(event.id, viewer.id, &[]),
            vec![],
        )
        .await;

        // Upload avatar only if MinIO test endpoint responds; regardless, verify scoped authz/404 guards.
        let avatar_uploaded = if reqwest::Client::new()
            .get("http://localhost:9000/minio/health/live")
            .send()
            .await
            .is_ok()
        {
            upload_test_avatar(&request, &target_sess, 42).await;
            true
        } else {
            false
        };

        // Target is NOT opted in yet -> avatar endpoint MUST return 404.
        let av_before_opt_in = request
            .get(&format!(
                "/api/v1/events/{event_pid}/directory/{}/avatar",
                target.pid
            ))
            .with_session(&viewer_sess)
            .await;
        assert_eq!(av_before_opt_in.status_code(), 404);

        // Outsider calling avatar endpoint -> 403 directory_ineligible.
        let av_outsider = request
            .get(&format!(
                "/api/v1/events/{event_pid}/directory/{}/avatar",
                target.pid
            ))
            .with_session(&outsider_sess)
            .await;
        assert_eq!(av_outsider.status_code(), 403);
        assert_eq!(
            json_body(&av_outsider.text())["error"],
            "directory_ineligible"
        );

        // Target opts in.
        let opt_res = request
            .put(&format!("/api/v1/events/{event_pid}/directory/me"))
            .with_session(&target_sess)
            .json(&json!({
                "opted_in": true,
                "show_linkedin": true,
                "show_github": true,
                "focus_tags": ["aws-serverless"]
            }))
            .await;
        assert_eq!(opt_res.status_code(), 200);

        if avatar_uploaded {
            let av_ok = request
                .get(&format!(
                    "/api/v1/events/{event_pid}/directory/{}/avatar",
                    target.pid
                ))
                .with_session(&viewer_sess)
                .await;
            assert_eq!(av_ok.status_code(), 200);
            assert_eq!(
                header_str(&av_ok, header::CONTENT_TYPE).as_deref(),
                Some("image/webp")
            );
            assert_eq!(
                header_str(&av_ok, header::CACHE_CONTROL).as_deref(),
                Some("private, no-store")
            );
        }

        // Anti-scrape rate limit on DirectoryBrowse -> 429 rate_limited + Retry-After + no-store.
        overwrite_rate_limits(&ctx, |rl| {
            rl.enabled = true;
            rl.enforce_unresolved_ip = false;
            rl.directory_browse = BucketRule::new(60, 2);
        });

        for attempt in 0..2 {
            let r = request
                .get(&format!("/api/v1/events/{event_pid}/directory"))
                .with_session(&viewer_sess)
                .await;
            assert_eq!(r.status_code(), 200, "burst attempt {attempt}");
        }
        let limited = request
            .get(&format!("/api/v1/events/{event_pid}/directory"))
            .with_session(&viewer_sess)
            .await;
        assert_eq!(limited.status_code(), 429);
        assert_eq!(json_body(&limited.text())["error"], "rate_limited");
        assert!(limited.maybe_header(header::RETRY_AFTER).is_some());
        assert_eq!(
            header_str(&limited, header::CACHE_CONTROL).as_deref(),
            Some("no-store")
        );
    })
    .await;
}
