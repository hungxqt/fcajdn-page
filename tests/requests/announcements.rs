//! End-to-end HTTP integration tests for Wave 3 Finding 15 (`API-102..104`):
//! - `POST /api/v1/admin/events/{event_id}/announcements` (`API-102`)
//! - `GET /api/v1/admin/events/{event_id}/announcements` (`API-103`)
//! - `GET /api/v1/events/{event_id}/announcements` (`API-104`)
//! - Audience visibility scoping, outbox + SMTP delivery, `online_url` omission, `429 Retry-After`,
//!   feature flag disable (`409`), draft delete (`API-33`), `API-47` filtering, and `outbox_events` purge survival.

use std::sync::Arc;

use axum::http::header;
use event_platform::{app::App, settings::AppSettings};
use loco_rs::{app::AppContext, testing::prelude::*};
use serde_json::{json, Value};
use serial_test::serial;

use crate::support::{
    create_admin, create_user, execute, insert_event, login, registration_insert_sql, row,
    TEST_PASSWORD,
};

const UNKNOWN: &str = "00000000-0000-4000-8000-000000000000";
const PRIVATE_ONLINE_URL: &str = "https://meet.example.test/secret-room-f15";

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

fn header_str(resp: &axum_test::TestResponse, name: header::HeaderName) -> Option<String> {
    resp.maybe_header(name)
        .and_then(|v| v.to_str().ok().map(str::to_owned))
}

fn overwrite_announcement_settings(
    ctx: &AppContext,
    mutate: impl FnOnce(&mut event_platform::settings::AnnouncementSettings),
) {
    let mut next = (*AppSettings::get(ctx).expect("AppSettings")).clone();
    mutate(&mut next.announcements);
    ctx.shared_store.insert(Arc::new(next));
}

async fn insert_participation(
    ctx: &AppContext,
    event_id: i64,
    user_id: i64,
    participation_type: &str,
    status: &str,
) {
    let ty = format!("'{participation_type}'");
    let st = format!("'{status}'");
    let mut cols: Vec<(&str, &str)> = vec![("participation_type", &ty), ("status", &st)];
    if status == "cancelled" || status == "withdrawn" {
        cols.push(("cancelled_at", "now()"));
    }
    execute(
        ctx,
        &registration_insert_sql(event_id, user_id, &cols),
        vec![],
    )
    .await;
}

#[tokio::test]
#[serial]
#[allow(clippy::too_many_lines)]
async fn announcement_endpoints_lifecycle_scoping_delivery_and_purge_survival() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "ann-adm@example.test").await;
        let admin_token = login(&request, "ann-adm@example.test", TEST_PASSWORD).await;

        let att_ok = create_user(&ctx, "ann-att@example.test", TEST_PASSWORD, true).await;
        let att_token = login(&request, "ann-att@example.test", TEST_PASSWORD).await;

        let spk_ok = create_user(&ctx, "ann-spk@example.test", TEST_PASSWORD, true).await;
        let spk_token = login(&request, "ann-spk@example.test", TEST_PASSWORD).await;

        let pending = create_user(&ctx, "ann-pend@example.test", TEST_PASSWORD, true).await;
        let pending_token = login(&request, "ann-pend@example.test", TEST_PASSWORD).await;

        let waitlisted = create_user(&ctx, "ann-wait@example.test", TEST_PASSWORD, true).await;
        let waitlisted_token = login(&request, "ann-wait@example.test", TEST_PASSWORD).await;

        let rejected = create_user(&ctx, "ann-rej@example.test", TEST_PASSWORD, true).await;
        let rejected_token = login(&request, "ann-rej@example.test", TEST_PASSWORD).await;

        let cancelled = create_user(&ctx, "ann-canc@example.test", TEST_PASSWORD, true).await;
        let cancelled_token = login(&request, "ann-canc@example.test", TEST_PASSWORD).await;

        let revoked_spk = create_user(&ctx, "ann-rev@example.test", TEST_PASSWORD, true).await;
        let revoked_spk_token = login(&request, "ann-rev@example.test", TEST_PASSWORD).await;

        let _outsider = create_user(&ctx, "ann-out@example.test", TEST_PASSWORD, true).await;
        let outsider_token = login(&request, "ann-out@example.test", TEST_PASSWORD).await;

        let draft_pid = insert_event(&ctx, admin.id, "draft", &[]).await;
        let event_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("title", "'Hội thảo Kiến trúc Hệ thống'"),
                ("location_type", "'hybrid'"),
                ("online_url", &format!("'{PRIVATE_ONLINE_URL}'")),
            ],
        )
        .await;
        let ev = row(&ctx, &event_pid).await;

        insert_participation(&ctx, ev.id, att_ok.id, "attendee", "registered").await;
        insert_participation(&ctx, ev.id, spk_ok.id, "speaker", "approved").await;
        insert_participation(&ctx, ev.id, pending.id, "attendee", "pending").await;
        insert_participation(&ctx, ev.id, waitlisted.id, "attendee", "waitlisted").await;
        insert_participation(&ctx, ev.id, rejected.id, "attendee", "rejected").await;
        insert_participation(&ctx, ev.id, cancelled.id, "attendee", "cancelled").await;
        insert_participation(&ctx, ev.id, revoked_spk.id, "speaker", "revoked").await;

        // 1. Auth & role gates
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/events/{event_pid}/announcements"))
                .json(&json!({ "audience": "all_confirmed", "subject": "Xin chào", "body_markdown": "Nội dung thông báo dài." }))
                .await
                .status_code(),
            401
        );
        assert_eq!(
            request
                .get(&format!("/api/v1/admin/events/{event_pid}/announcements"))
                .await
                .status_code(),
            401
        );
        assert_eq!(
            request
                .get(&format!("/api/v1/events/{event_pid}/announcements"))
                .await
                .status_code(),
            401
        );
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/events/{event_pid}/announcements"))
                .authorization_bearer(&att_token)
                .json(&json!({ "audience": "all_confirmed", "subject": "Xin chào", "body_markdown": "Nội dung thông báo dài." }))
                .await
                .status_code(),
            403
        );
        assert_eq!(
            request
                .get(&format!("/api/v1/admin/events/{event_pid}/announcements"))
                .authorization_bearer(&att_token)
                .await
                .status_code(),
            403
        );

        // 2. Draft behavior & API-33 delete draft compatibility
        let draft_post = request
            .post(&format!("/api/v1/admin/events/{draft_pid}/announcements"))
            .authorization_bearer(&admin_token)
            .json(&json!({
                "audience": "all_confirmed",
                "subject": "Nháp không gửi",
                "body_markdown": "Nội dung thử nghiệm bản nháp."
            }))
            .await;
        assert_eq!(draft_post.status_code(), 409);
        let draft_body = json_body(&draft_post.text());
        assert_eq!(draft_body["error"], "announcement_unavailable");
        assert_eq!(draft_body["errors"]["reason"], "event_not_published");

        assert_eq!(
            request
                .get(&format!("/api/v1/events/{draft_pid}/announcements"))
                .authorization_bearer(&att_token)
                .await
                .status_code(),
            404
        );
        assert_eq!(
            request
                .delete(&format!("/api/v1/admin/events/{draft_pid}"))
                .authorization_bearer(&admin_token)
                .await
                .status_code(),
            204
        );

        // Unknown event -> 404
        assert_eq!(
            request
                .get(&format!("/api/v1/admin/events/{UNKNOWN}/announcements"))
                .authorization_bearer(&admin_token)
                .await
                .status_code(),
            404
        );
        assert_eq!(
            request
                .get(&format!("/api/v1/events/{UNKNOWN}/announcements"))
                .authorization_bearer(&att_token)
                .await
                .status_code(),
            404
        );

        // 3. Validation errors (400 ValidationFailed)
        let bad_aud = request
            .post(&format!("/api/v1/admin/events/{event_pid}/announcements"))
            .authorization_bearer(&admin_token)
            .json(&json!({
                "audience": "waitlisted",
                "subject": "Tiêu đề hợp lệ",
                "body_markdown": "Nội dung đủ dài trên mười ký tự."
            }))
            .await;
        assert_eq!(bad_aud.status_code(), 400);
        assert!(json_body(&bad_aud.text())["errors"]["audience"].is_array());

        let bad_subj = request
            .post(&format!("/api/v1/admin/events/{event_pid}/announcements"))
            .authorization_bearer(&admin_token)
            .json(&json!({
                "audience": "all_confirmed",
                "subject": "ab",
                "body_markdown": "short"
            }))
            .await;
        assert_eq!(bad_subj.status_code(), 400);

        let unknown_field = request
            .post(&format!("/api/v1/admin/events/{event_pid}/announcements"))
            .authorization_bearer(&admin_token)
            .json(&json!({
                "audience": "all_confirmed",
                "subject": "Tiêu đề hợp lệ",
                "body_markdown": "Nội dung đủ dài trên mười ký tự.",
                "unexpected": true
            }))
            .await;
        assert_eq!(unknown_field.status_code(), 400);

        // 4. Disable rate-limit cooldown temporarily to publish 4 targeted announcements (including completed event)
        overwrite_announcement_settings(&ctx, |s| {
            s.min_interval_seconds = 0;
            s.max_per_event_24h = 10;
        });

        let r1 = request
            .post(&format!("/api/v1/admin/events/{event_pid}/announcements"))
            .authorization_bearer(&admin_token)
            .json(&json!({
                "audience": "all_confirmed",
                "subject": "Thông báo chung #1",
                "body_markdown": "Xin chào mọi người, sự kiện sắp diễn ra.",
                "send_email": true
            }))
            .await;
        assert_eq!(r1.status_code(), 201, "{}", r1.text());
        assert_eq!(header_str(&r1, header::CACHE_CONTROL).as_deref(), Some("no-store"));
        let b1 = json_body(&r1.text());
        assert_eq!(b1["audience"], "all_confirmed");
        assert_eq!(b1["email_dispatched"], true);
        assert_eq!(b1["delivery"]["total"], 2);
        assert_eq!(b1["delivery"]["sent"], 2);
        assert_eq!(b1["author"]["name"], "Test User");

        let r2 = request
            .post(&format!("/api/v1/admin/events/{event_pid}/announcements"))
            .authorization_bearer(&admin_token)
            .json(&json!({
                "audience": "confirmed_attendees",
                "subject": "Hướng dẫn check-in cho người tham dự",
                "body_markdown": "Quầy check-in mở trước 30 phút.",
                "send_email": true
            }))
            .await;
        assert_eq!(r2.status_code(), 201, "{}", r2.text());
        assert_eq!(json_body(&r2.text())["delivery"]["sent"], 1);

        let r3 = request
            .post(&format!("/api/v1/admin/events/{event_pid}/announcements"))
            .authorization_bearer(&admin_token)
            .json(&json!({
                "audience": "approved_speakers",
                "subject": "Lưu ý kỹ thuật dành riêng cho diễn giả",
                "body_markdown": "Kiểm tra kết nối HDMI và âm thanh trước giờ khai mạc.",
                "send_email": false
            }))
            .await;
        assert_eq!(r3.status_code(), 201, "{}", r3.text());
        let b3 = json_body(&r3.text());
        assert_eq!(b3["email_dispatched"], false);
        assert!(b3["delivery"].is_null());

        // Mark event completed -> API-102 continues working for post-event wrap-up announcements
        execute(
            &ctx,
            "UPDATE events SET status = 'completed', completed_at = now() WHERE id = $1",
            vec![ev.id.into()],
        )
        .await;
        let r4 = request
            .post(&format!("/api/v1/admin/events/{event_pid}/announcements"))
            .authorization_bearer(&admin_token)
            .json(&json!({
                "audience": "all_confirmed",
                "subject": "Cảm ơn đã tham dự sự kiện",
                "body_markdown": "Tài liệu tổng hợp đã được cập nhật trong chương trình.",
                "send_email": true
            }))
            .await;
        assert_eq!(r4.status_code(), 201, "{}", r4.text());
        assert_eq!(json_body(&r4.text())["delivery"]["sent"], 2);

        // Stub mailer captured 5 emails (2 + 1 + 0 + 2), none containing online_url
        let sent_msgs = ctx.mailer.as_ref().unwrap().deliveries().messages.clone();
        assert_eq!(sent_msgs.len(), 5);
        for msg in &sent_msgs {
            assert!(!msg.contains(PRIVATE_ONLINE_URL));
        }

        // 5. Participant visibility (API-104)
        for token in [
            &pending_token,
            &waitlisted_token,
            &rejected_token,
            &cancelled_token,
            &revoked_spk_token,
            &outsider_token,
        ] {
            let denied = request
                .get(&format!("/api/v1/events/{event_pid}/announcements"))
                .authorization_bearer(token)
                .await;
            assert_eq!(denied.status_code(), 403);
            assert_eq!(json_body(&denied.text())["error"], "announcement_ineligible");
        }

        let att_list = request
            .get(&format!("/api/v1/events/{event_pid}/announcements"))
            .authorization_bearer(&att_token)
            .await;
        assert_eq!(att_list.status_code(), 200);
        assert_eq!(header_str(&att_list, header::CACHE_CONTROL).as_deref(), Some("no-store"));
        let att_json = json_body(&att_list.text());
        let att_items = att_json["data"].as_array().unwrap();
        assert_eq!(att_items.len(), 3, "att sees all_confirmed + confirmed_attendees only");
        assert_eq!(att_items[0]["subject"], "Cảm ơn đã tham dự sự kiện");
        assert_eq!(att_items[1]["subject"], "Hướng dẫn check-in cho người tham dự");
        assert_eq!(att_items[2]["subject"], "Thông báo chung #1");
        assert!(att_items[0].get("delivery").is_none());
        assert!(att_items[0].get("author").is_none());
        assert_eq!(att_items[0]["author_name"], "Test User");

        let spk_list = request
            .get(&format!("/api/v1/events/{event_pid}/announcements"))
            .authorization_bearer(&spk_token)
            .await;
        assert_eq!(spk_list.status_code(), 200);
        let spk_json = json_body(&spk_list.text());
        let spk_items = spk_json["data"].as_array().unwrap();
        assert_eq!(spk_items.len(), 3, "spk sees all_confirmed + approved_speakers only");
        assert_eq!(spk_items[1]["subject"], "Lưu ý kỹ thuật dành riêng cho diễn giả");

        // 6. Admin pagination (API-103) + API-47 filter + outbox purge survival
        let p1 = request
            .get(&format!("/api/v1/admin/events/{event_pid}/announcements?page=1&page_size=2"))
            .authorization_bearer(&admin_token)
            .await;
        assert_eq!(p1.status_code(), 200);
        assert_eq!(header_str(&p1, header::CACHE_CONTROL).as_deref(), Some("no-store"));
        let p1_json = json_body(&p1.text());
        assert_eq!(p1_json["data"].as_array().unwrap().len(), 2);
        assert_eq!(p1_json["meta"]["total_items"], 4);
        assert_eq!(p1_json["meta"]["total_pages"], 2);
        assert_eq!(p1_json["data"][0]["subject"], "Cảm ơn đã tham dự sự kiện");
        assert_eq!(p1_json["data"][1]["subject"], "Lưu ý kỹ thuật dành riêng cho diễn giả");
        assert!(p1_json["data"][1]["delivery"].is_null());

        let api47 = request
            .get("/api/v1/admin/email-notifications")
            .add_query_param("status", "all")
            .add_query_param("notification_type", "event_announcement")
            .add_query_param("event_id", &event_pid)
            .authorization_bearer(&admin_token)
            .await;
        assert_eq!(api47.status_code(), 200);
        assert_eq!(json_body(&api47.text())["data"].as_array().unwrap().len(), 5);

        // Simulate outbox_events retention purge (`ON DELETE SET NULL` on event_announcements.outbox_event_id)
        execute(
            &ctx,
            "DELETE FROM outbox_events WHERE aggregate_type = 'event_announcement'",
            vec![],
        )
        .await;
        let after_purge = request
            .get(&format!("/api/v1/admin/events/{event_pid}/announcements?page=2&page_size=2"))
            .authorization_bearer(&admin_token)
            .await;
        assert_eq!(after_purge.status_code(), 200);
        let ap_json = json_body(&after_purge.text());
        assert_eq!(ap_json["data"][0]["delivery"]["sent"], 1);
        assert_eq!(ap_json["data"][1]["delivery"]["sent"], 2);

        // 7. Cancelled event blocks API-102 (409) while keeping historical API-103 & API-104 readable
        execute(
            &ctx,
            "UPDATE events SET status = 'cancelled', cancelled_at = now(), cancellation_reason = 'Storm' WHERE id = $1",
            vec![ev.id.into()],
        )
        .await;
        let canc_post = request
            .post(&format!("/api/v1/admin/events/{event_pid}/announcements"))
            .authorization_bearer(&admin_token)
            .json(&json!({
                "audience": "all_confirmed",
                "subject": "Không thể gửi sau hủy",
                "body_markdown": "Nội dung sẽ bị từ chối vì sự kiện đã hủy."
            }))
            .await;
        assert_eq!(canc_post.status_code(), 409);
        assert_eq!(json_body(&canc_post.text())["errors"]["reason"], "event_cancelled");

        assert_eq!(
            request
                .get(&format!("/api/v1/events/{event_pid}/announcements"))
                .authorization_bearer(&att_token)
                .await
                .status_code(),
            200
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn announcement_rate_limits_retry_after_and_feature_flag() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "ann-rl-adm@example.test").await;
        let admin_token = login(&request, "ann-rl-adm@example.test", TEST_PASSWORD).await;
        let att = create_user(&ctx, "ann-rl-att@example.test", TEST_PASSWORD, true).await;
        let att_token = login(&request, "ann-rl-att@example.test", TEST_PASSWORD).await;

        let event_pid = insert_event(&ctx, admin.id, "published", &[]).await;
        let ev = row(&ctx, &event_pid).await;
        insert_participation(&ctx, ev.id, att.id, "attendee", "registered").await;

        // 1. Feature flag disabled -> 409 feature_disabled on POST, 200 on GET
        overwrite_announcement_settings(&ctx, |s| {
            s.enabled = false;
        });
        let disabled = request
            .post(&format!("/api/v1/admin/events/{event_pid}/announcements"))
            .authorization_bearer(&admin_token)
            .json(&json!({
                "audience": "all_confirmed",
                "subject": "Đang tắt tính năng",
                "body_markdown": "Thông báo khi tính năng đang tạm khóa.",
                "send_email": false
            }))
            .await;
        assert_eq!(disabled.status_code(), 409);
        assert_eq!(
            json_body(&disabled.text())["errors"]["reason"],
            "feature_disabled"
        );
        assert_eq!(
            request
                .get(&format!("/api/v1/events/{event_pid}/announcements"))
                .authorization_bearer(&att_token)
                .await
                .status_code(),
            200
        );

        // 2. Cooldown limit (`min_interval_seconds = 300`, `max_per_event_24h = 3`) -> 429 + Retry-After
        overwrite_announcement_settings(&ctx, |s| {
            s.enabled = true;
            s.max_per_event_24h = 3;
            s.min_interval_seconds = 300;
        });
        let ok1 = request
            .post(&format!("/api/v1/admin/events/{event_pid}/announcements"))
            .authorization_bearer(&admin_token)
            .json(&json!({
                "audience": "all_confirmed",
                "subject": "Thông báo lần đầu",
                "body_markdown": "Nội dung thông báo đầu tiên cho sự kiện.",
                "send_email": false
            }))
            .await;
        assert_eq!(ok1.status_code(), 201);

        let cooldown = request
            .post(&format!("/api/v1/admin/events/{event_pid}/announcements"))
            .authorization_bearer(&admin_token)
            .json(&json!({
                "audience": "all_confirmed",
                "subject": "Thông báo quá sớm",
                "body_markdown": "Nội dung bị chặn do cooldown 300 giây.",
                "send_email": false
            }))
            .await;
        assert_eq!(cooldown.status_code(), 429);
        assert_eq!(
            header_str(&cooldown, header::CACHE_CONTROL).as_deref(),
            Some("no-store")
        );
        let retry_after: u64 = header_str(&cooldown, header::RETRY_AFTER)
            .expect("Retry-After header")
            .parse()
            .expect("integer Retry-After");
        assert!((1..=300).contains(&retry_after));
        let cd_body = json_body(&cooldown.text());
        assert_eq!(cd_body["error"], "announcement_rate_limited");
        assert_eq!(cd_body["errors"]["reason"], "cooldown");

        // 3. Rolling 24h cap (`max_per_event_24h = 2`, `min_interval_seconds = 0`)
        overwrite_announcement_settings(&ctx, |s| {
            s.enabled = true;
            s.max_per_event_24h = 2;
            s.min_interval_seconds = 0;
        });
        let ok2 = request
            .post(&format!("/api/v1/admin/events/{event_pid}/announcements"))
            .authorization_bearer(&admin_token)
            .json(&json!({
                "audience": "all_confirmed",
                "subject": "Thông báo thứ hai",
                "body_markdown": "Nội dung thông báo thứ hai trong ngày.",
                "send_email": false
            }))
            .await;
        assert_eq!(ok2.status_code(), 201);

        let capped = request
            .post(&format!("/api/v1/admin/events/{event_pid}/announcements"))
            .authorization_bearer(&admin_token)
            .json(&json!({
                "audience": "all_confirmed",
                "subject": "Thông báo vượt trần",
                "body_markdown": "Thông báo thứ ba vượt giới hạn 24 giờ.",
                "send_email": false
            }))
            .await;
        assert_eq!(capped.status_code(), 429);
        let cap_retry: u64 = header_str(&capped, header::RETRY_AFTER)
            .expect("Retry-After header")
            .parse()
            .expect("integer Retry-After");
        assert!(cap_retry >= 1);
        let cap_body = json_body(&capped.text());
        assert_eq!(cap_body["error"], "announcement_rate_limited");
        assert_eq!(cap_body["errors"]["reason"], "window_cap");
        assert_eq!(cap_body["errors"]["limit"], 2);
        assert_eq!(cap_body["errors"]["window_seconds"], 86400);

        // Age first announcement past 24 hours -> window frees one slot
        execute(
            &ctx,
            "UPDATE event_announcements SET created_at = now() - interval '25 hours' \
             WHERE id = (SELECT id FROM event_announcements WHERE event_id = $1 ORDER BY created_at ASC LIMIT 1)",
            vec![ev.id.into()],
        )
        .await;
        let ok3 = request
            .post(&format!("/api/v1/admin/events/{event_pid}/announcements"))
            .authorization_bearer(&admin_token)
            .json(&json!({
                "audience": "all_confirmed",
                "subject": "Thông báo sau 24 giờ",
                "body_markdown": "Nội dung được phép gửi lại sau khi cửa sổ trượt mở.",
                "send_email": false
            }))
            .await;
        assert_eq!(ok3.status_code(), 201);
    })
    .await;
}
