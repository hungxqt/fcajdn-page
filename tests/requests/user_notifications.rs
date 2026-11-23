//! Integration tests for persistent in-app notification center (`Finding 25`, `API-125..127`).

use axum::http::header;
use event_platform::{
    app::App,
    models::{
        _entities::{email_notifications, user_notifications},
        email_suppressions::{self, SuppressionReason, SuppressionSource},
    },
    services::{begin_locking_tx, outbox},
    settings::AppSettings,
    tasks::purge_history,
};
use loco_rs::testing::prelude::*;
use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter};
use serde_json::{json, Value};
use serial_test::serial;

use crate::support::{
    auth_header, create_admin, create_manual_verified_user, create_user, insert_event, login,
    row as event_row, TEST_PASSWORD,
};

#[tokio::test]
#[serial]
async fn outbox_bridges_suppressed_and_unproven_users_and_owner_inbox_apis_work() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "bell-admin@example.test").await;
        let normal_user = create_user(&ctx, "bell-normal@example.test", TEST_PASSWORD, true).await;
        let manual_user =
            create_manual_verified_user(&ctx, "bell-manual@example.test", TEST_PASSWORD).await;
        let suppressed_user =
            create_user(&ctx, "bell-suppressed@example.test", TEST_PASSWORD, true).await;

        // Suppress suppressed_user before event creation.
        {
            let tx = begin_locking_tx(&ctx.db).await.unwrap();
            email_suppressions::Model::upsert_active_in_tx(
                &tx,
                &suppressed_user.email,
                SuppressionReason::HardBounce,
                SuppressionSource::Smtp5xx,
                Some("550 mailbox unavailable"),
            )
            .await
            .unwrap();
            tx.commit().await.unwrap();
        }

        // Opt all 3 into event_published emails via PUT /api/v1/me/notification-preferences.
        let normal_token = login(&request, &normal_user.email, TEST_PASSWORD).await;
        let manual_token = login(&request, &manual_user.email, TEST_PASSWORD).await;
        let suppressed_token = login(&request, &suppressed_user.email, TEST_PASSWORD).await;
        let admin_token = login(&request, &admin.email, TEST_PASSWORD).await;

        for tok in [&normal_token, &manual_token, &suppressed_token] {
            let (hk, hv) = auth_header(tok);
            let res = request
                .put("/api/v1/me/notification-preferences")
                .add_header(hk, hv)
                .json(&json!({
                    "preferences": [
                        { "type": "event_published", "email_enabled": true }
                    ]
                }))
                .await;
            assert_eq!(res.status_code(), 200, "{}", res.text());
        }

        let ev_pid = insert_event(
            &ctx,
            admin.id,
            "draft",
            &[
                ("title", "'Rust & Cloud Native Sharing'"),
                ("online_url", "'https://meet.internal/secret-room-link'"),
                ("location_type", "'hybrid'"),
            ],
        )
        .await;
        let (ak, av) = auth_header(&admin_token);
        let pub_res = request
            .post(&format!("/api/v1/admin/events/{ev_pid}/publish"))
            .add_header(ak.clone(), av.clone())
            .await;
        assert_eq!(pub_res.status_code(), 200, "{}", pub_res.text());

        // Under ForegroundBlocking test config, outbox runs inline!
        // Verify ALL 3 users got user_notifications, while ONLY normal_user got an email_notification row!
        let ev = event_row(&ctx, &ev_pid).await;
        let email_rows = email_notifications::Entity::find()
            .filter(email_notifications::Column::EventId.eq(ev.id))
            .all(&ctx.db)
            .await
            .unwrap();
        assert_eq!(email_rows.len(), 1);
        assert_eq!(email_rows[0].user_id, normal_user.id);

        for uid in [normal_user.id, manual_user.id, suppressed_user.id] {
            let in_app = user_notifications::Entity::find()
                .filter(user_notifications::Column::UserId.eq(uid))
                .filter(user_notifications::Column::EventId.eq(ev.id))
                .all(&ctx.db)
                .await
                .unwrap();
            assert_eq!(
                in_app.len(),
                1,
                "expected 1 in-app notification for user {uid}"
            );
            assert!(!in_app[0].body.contains("secret-room-link"));
            assert!(!in_app[0].body.contains("example.test"));
            assert_eq!(in_app[0].target_path, format!("/events/{ev_pid}"));
        }

        // Apply as suppressed_user to confirm single-recipient dual-CTE also preserves title/links cleanly.
        let (sk, sv) = auth_header(&suppressed_token);
        let apply_res = request
            .post(&format!("/api/v1/events/{ev_pid}/registrations"))
            .add_header(sk.clone(), sv.clone())
            .json(&json!({
                "reason": "Want to learn Rust async architecture in production.",
            }))
            .await;
        assert_eq!(apply_res.status_code(), 201, "{}", apply_res.text());
        let reg_id = apply_res.json::<Value>()["id"]
            .as_str()
            .unwrap()
            .to_string();

        // Suppressed user now has 2 unread in-app notifications (`event_published` + `attendee_application_received`).
        let inbox = request
            .get("/api/v1/me/notifications?unread_only=true")
            .add_header(sk.clone(), sv.clone())
            .await;
        assert_eq!(inbox.status_code(), 200, "{}", inbox.text());
        assert_eq!(
            inbox.maybe_header(header::CACHE_CONTROL).unwrap(),
            "no-store"
        );
        let inbox_json: Value = inbox.json();
        assert_eq!(inbox_json["unread_count"], 2);
        let items = inbox_json["data"].as_array().unwrap();
        assert_eq!(items.len(), 2);
        // Check single_recipient regex didn't strip r/n/t from title!
        let app_notif = items
            .iter()
            .find(|n| n["notification_type"] == "attendee_application_received")
            .expect("application received notification");
        assert!(app_notif["body"]
            .as_str()
            .unwrap()
            .contains("Rust & Cloud Native Sharing"));
        assert!(!app_notif["body"]
            .as_str()
            .unwrap()
            .contains("secret-room-link"));

        let notif_pid = app_notif["id"].as_str().unwrap().to_string();

        // BL-06 owner-only isolation: Admin AND another regular user get 404 on mark-read.
        assert_eq!(
            request
                .post(&format!("/api/v1/me/notifications/{notif_pid}/read"))
                .add_header(ak.clone(), av.clone())
                .await
                .status_code(),
            404
        );
        let (nk, nv) = auth_header(&normal_token);
        assert_eq!(
            request
                .post(&format!("/api/v1/me/notifications/{notif_pid}/read"))
                .add_header(nk.clone(), nv.clone())
                .await
                .status_code(),
            404
        );
        // Guest -> 401
        assert_eq!(
            request.get("/api/v1/me/notifications").await.status_code(),
            401
        );

        // API-126 mark-read is idempotent and updates unread_count.
        let read1 = request
            .post(&format!("/api/v1/me/notifications/{notif_pid}/read"))
            .add_header(sk.clone(), sv.clone())
            .await;
        assert_eq!(read1.status_code(), 200, "{}", read1.text());
        assert_eq!(read1.json::<Value>()["unread_count"], 1);
        assert_eq!(read1.json::<Value>()["notification"]["read"], true);

        let read2 = request
            .post(&format!("/api/v1/me/notifications/{notif_pid}/read"))
            .add_header(sk.clone(), sv.clone())
            .await;
        assert_eq!(read2.status_code(), 200);
        assert_eq!(read2.json::<Value>()["unread_count"], 1);

        // Approve registration (single_recipient with review_note — must NEVER leak review_note).
        let approve_res = request
            .post(&format!("/api/v1/admin/registrations/{reg_id}/approve"))
            .add_header(ak, av)
            .json(&json!({ "review_note": "INTERNAL-PRIVATE-NOTE-XYZ" }))
            .await;
        assert_eq!(approve_res.status_code(), 200, "{}", approve_res.text());

        let inbox2 = request
            .get("/api/v1/me/notifications")
            .add_header(sk.clone(), sv.clone())
            .await
            .json::<Value>();
        assert_eq!(inbox2["unread_count"], 2);
        let reviewed_notif = inbox2["data"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["notification_type"] == "attendee_application_reviewed")
            .unwrap();
        assert!(!reviewed_notif["body"]
            .as_str()
            .unwrap()
            .contains("INTERNAL-PRIVATE-NOTE-XYZ"));

        // API-127 mark all read affects only caller.
        let read_all = request
            .post("/api/v1/me/notifications/read-all")
            .add_header(sk, sv)
            .await;
        assert_eq!(read_all.status_code(), 200);
        assert_eq!(read_all.json::<Value>()["updated_count"], 2);
        assert_eq!(read_all.json::<Value>()["unread_count"], 0);

        let manual_inbox = request
            .get("/api/v1/me/notifications")
            .add_header(auth_header(&manual_token).0, auth_header(&manual_token).1)
            .await
            .json::<Value>();
        assert_eq!(manual_inbox["unread_count"], 1);

        // Dual-tier retention purge: read > 90d & unread > 180d are purged; fresher ones kept.
        let settings = AppSettings::get(&ctx).unwrap();
        ctx.db
            .execute_unprepared(&format!(
                "UPDATE user_notifications SET created_at = now() - interval '95 days'
                 WHERE user_id = {} AND read_at IS NOT NULL",
                suppressed_user.id
            ))
            .await
            .unwrap();
        let report = purge_history::purge(&ctx.db, &settings.notifications, 100)
            .await
            .unwrap();
        assert_eq!(report.user_notifications, 3);
        let remaining_manual = user_notifications::Entity::find()
            .filter(user_notifications::Column::UserId.eq(manual_user.id))
            .all(&ctx.db)
            .await
            .unwrap();
        assert_eq!(remaining_manual.len(), 1);
        let _ = outbox::BatchStep::Done;
    })
    .await;
}
