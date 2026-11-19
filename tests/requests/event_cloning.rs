//! Integration tests for Finding 9:
//! - `API-91`: `POST /api/v1/admin/events/{event_id}/clone`

use axum::http::header;
use chrono::{DateTime, Duration, SecondsFormat, Utc};
use event_platform::app::App;
use loco_rs::testing::prelude::*;
use serde_json::{json, Value};
use serial_test::serial;

use crate::support::{create_admin, create_user, execute, insert_event, login, row, TEST_PASSWORD};

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

#[tokio::test]
#[serial]
async fn api91_clone_event_validates_preserves_duration_shifts_deadlines_and_resets_counters() {
    request::<App, _, _>(|request, ctx| async move {
        let admin1 = create_admin(&ctx, "clone-admin1@example.test").await;
        let admin2 = create_admin(&ctx, "clone-admin2@example.test").await;
        let admin2_tok = login(&request, &admin2.email, TEST_PASSWORD).await;
        let member = create_user(&ctx, "clone-member@example.test", TEST_PASSWORD, true).await;
        let member_tok = login(&request, &member.email, TEST_PASSWORD).await;

        let base_start = Utc::now() + Duration::days(30);
        let base_end = base_start + Duration::hours(4);
        let reg_close = base_start - Duration::days(3);
        let cancel_dl = base_start - Duration::days(1);
        let spk_close = base_start - Duration::days(5);
        let mat_close = base_start - Duration::hours(12);

        let src_pid = insert_event(
            &ctx,
            admin1.id,
            "published",
            &[
                ("title", "'Rust Conf 2026'"),
                ("description", "'Deep dive sessions'"),
                ("timezone", "'Asia/Ho_Chi_Minh'"),
                ("location_type", "'hybrid'"),
                ("venue_name", "'Saigon Hall'"),
                ("venue_address", "'123 Nguyen Hue'"),
                ("online_url", "'https://meet.example.test/rust'"),
                ("capacity", "40"),
                ("max_speakers", "6"),
                ("registered_count", "5"),
                ("general_registered_count", "4"),
                ("extra_registered_count", "1"),
                ("allocated_extra_count", "2"),
                ("approved_speaker_count", "2"),
                ("schedule_revision", "3"),
                ("banner_version", "4"),
                (
                    "starts_at",
                    &format!("'{}'", base_start.to_rfc3339_opts(SecondsFormat::Secs, true)),
                ),
                (
                    "ends_at",
                    &format!("'{}'", base_end.to_rfc3339_opts(SecondsFormat::Secs, true)),
                ),
                (
                    "registration_closes_at",
                    &format!("'{}'", reg_close.to_rfc3339_opts(SecondsFormat::Secs, true)),
                ),
                (
                    "cancellation_deadline",
                    &format!("'{}'", cancel_dl.to_rfc3339_opts(SecondsFormat::Secs, true)),
                ),
                (
                    "speaker_application_closes_at",
                    &format!("'{}'", spk_close.to_rfc3339_opts(SecondsFormat::Secs, true)),
                ),
                (
                    "speaker_materials_closes_at",
                    &format!("'{}'", mat_close.to_rfc3339_opts(SecondsFormat::Secs, true)),
                ),
            ],
        )
        .await;

        let new_start = Utc::now() + Duration::days(90);

        // 1. Auth & Not Found guards.
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/events/{src_pid}/clone"))
                .json(&json!({ "starts_at": new_start.to_rfc3339_opts(SecondsFormat::Secs, true) }))
                .await
                .status_code(),
            401
        );
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/events/{src_pid}/clone"))
                .authorization_bearer(&member_tok)
                .json(&json!({ "starts_at": new_start.to_rfc3339_opts(SecondsFormat::Secs, true) }))
                .await
                .status_code(),
            403
        );
        assert_eq!(
            request
                .post("/api/v1/admin/events/00000000-0000-0000-0000-000000000000/clone")
                .authorization_bearer(&admin2_tok)
                .json(&json!({ "starts_at": new_start.to_rfc3339_opts(SecondsFormat::Secs, true) }))
                .await
                .status_code(),
            404
        );

        // 2. Validation failures: past starts_at, ends_at <= starts_at, short title.
        let past_res = request
            .post(&format!("/api/v1/admin/events/{src_pid}/clone"))
            .authorization_bearer(&admin2_tok)
            .json(&json!({
                "starts_at": (Utc::now() - Duration::hours(1)).to_rfc3339_opts(SecondsFormat::Secs, true)
            }))
            .await;
        assert_eq!(past_res.status_code(), 400, "{}", past_res.text());

        let bad_end = request
            .post(&format!("/api/v1/admin/events/{src_pid}/clone"))
            .authorization_bearer(&admin2_tok)
            .json(&json!({
                "starts_at": new_start.to_rfc3339_opts(SecondsFormat::Secs, true),
                "ends_at": new_start.to_rfc3339_opts(SecondsFormat::Secs, true)
            }))
            .await;
        assert_eq!(bad_end.status_code(), 400, "{}", bad_end.text());

        let short_title = request
            .post(&format!("/api/v1/admin/events/{src_pid}/clone"))
            .authorization_bearer(&admin2_tok)
            .json(&json!({
                "title": "ab",
                "starts_at": new_start.to_rfc3339_opts(SecondsFormat::Secs, true)
            }))
            .await;
        assert_eq!(short_title.status_code(), 400, "{}", short_title.text());

        // 3. Clone without title/ends_at: derives " (Bản sao)" title, 4h duration, shifted deadlines, reset state.
        let clone1 = request
            .post(&format!("/api/v1/admin/events/{src_pid}/clone"))
            .authorization_bearer(&admin2_tok)
            .json(&json!({
                "starts_at": new_start.to_rfc3339_opts(SecondsFormat::Secs, true)
            }))
            .await;
        assert_eq!(clone1.status_code(), 201, "{}", clone1.text());
        assert_eq!(
            clone1.header(header::CACHE_CONTROL).to_str().unwrap(),
            "no-store"
        );
        let body1 = json_body(&clone1.text());
        let cloned1_pid = body1["id"].as_str().unwrap().to_string();
        assert_ne!(cloned1_pid, src_pid);
        assert_eq!(
            clone1.header(header::LOCATION).to_str().unwrap(),
            format!("/api/v1/admin/events/{cloned1_pid}")
        );
        assert_eq!(body1["title"], "Rust Conf 2026 (Bản sao)");
        assert_eq!(body1["description"], "Deep dive sessions");
        assert_eq!(body1["status"], "draft");
        assert_eq!(body1["timezone"], "Asia/Ho_Chi_Minh");
        assert_eq!(body1["location"]["type"], "hybrid");
        assert_eq!(body1["location"]["venue_name"], "Saigon Hall");
        assert_eq!(body1["location"]["online_url"], "https://meet.example.test/rust");
        assert_eq!(body1["capacity"], 40);
        assert_eq!(body1["max_speakers"], 6);
        assert_eq!(body1["total_registered_count"], 0);
        assert_eq!(body1["general_registered_count"], 0);
        assert_eq!(body1["extra_registered_count"], 0);
        assert_eq!(body1["allocated_extra_count"], 0);
        assert_eq!(body1["approved_speaker_count"], 0);
        assert_eq!(body1["banner_version"], "0");
        assert!(body1["banner"].is_null());
        assert!(body1["published_at"].is_null());
        assert!(body1["cancelled_at"].is_null());

        let c_start: DateTime<Utc> = body1["starts_at"].as_str().unwrap().parse().unwrap();
        let c_end: DateTime<Utc> = body1["ends_at"].as_str().unwrap().parse().unwrap();
        assert_eq!((c_end - c_start).num_seconds(), 4 * 3600);

        let c_reg: DateTime<Utc> = body1["registration_closes_at"]
            .as_str()
            .unwrap()
            .parse()
            .unwrap();
        let c_cancel: DateTime<Utc> = body1["cancellation_deadline"]
            .as_str()
            .unwrap()
            .parse()
            .unwrap();
        let c_spk: DateTime<Utc> = body1["speaker_application_window"]["closes_at"]
            .as_str()
            .unwrap()
            .parse()
            .unwrap();
        let c_mat: DateTime<Utc> = body1["speaker_materials_closes_at"]
            .as_str()
            .unwrap()
            .parse()
            .unwrap();
        assert_eq!((c_start - c_reg).num_days(), 3);
        assert_eq!((c_start - c_cancel).num_days(), 1);
        assert_eq!((c_start - c_spk).num_days(), 5);
        assert_eq!((c_start - c_mat).num_hours(), 12);

        let cloned1_db = row(&ctx, &cloned1_pid).await;
        assert_eq!(cloned1_db.created_by, admin2.id);
        assert_eq!(cloned1_db.schedule_revision, 0);

        // 4. Cloning cancelled and completed events produces draft copies; long source titles clamp at 200 chars.
        let long_title = "X".repeat(198);
        let cancelled_pid = insert_event(
            &ctx,
            admin1.id,
            "cancelled",
            &[
                ("title", &format!("'{long_title}'")),
                ("cancelled_at", "now()"),
                ("cancellation_reason", "'Weather'"),
            ],
        )
        .await;
        let clone_can = request
            .post(&format!("/api/v1/admin/events/{cancelled_pid}/clone"))
            .authorization_bearer(&admin2_tok)
            .json(&json!({
                "starts_at": (Utc::now() + Duration::days(60)).to_rfc3339_opts(SecondsFormat::Secs, true),
                "ends_at": (Utc::now() + Duration::days(60) + Duration::hours(2)).to_rfc3339_opts(SecondsFormat::Secs, true)
            }))
            .await;
        assert_eq!(clone_can.status_code(), 201, "{}", clone_can.text());
        let b_can = json_body(&clone_can.text());
        assert_eq!(b_can["status"], "draft");
        assert!(b_can["cancellation_reason"].is_null());
        let cloned_title = b_can["title"].as_str().unwrap();
        assert!(cloned_title.ends_with(" (Bản sao)"), "{cloned_title}");
        assert!(cloned_title.chars().count() <= 200);

        // Completed event with explicit custom title.
        let completed_pid = insert_event(
            &ctx,
            admin1.id,
            "published",
            &[
                ("starts_at", "now() - interval '5 days'"),
                ("ends_at", "now() - interval '4 days'"),
            ],
        )
        .await;
        execute(
            &ctx,
            "UPDATE events SET status = 'completed', completed_at = now() WHERE pid = $1",
            vec![uuid::Uuid::parse_str(&completed_pid).unwrap().into()],
        )
        .await;
        let clone_comp = request
            .post(&format!("/api/v1/admin/events/{completed_pid}/clone"))
            .authorization_bearer(&admin2_tok)
            .json(&json!({
                "title": "Season 2 Edition",
                "starts_at": (Utc::now() + Duration::days(75)).to_rfc3339_opts(SecondsFormat::Secs, true)
            }))
            .await;
        assert_eq!(clone_comp.status_code(), 201, "{}", clone_comp.text());
        let b_comp = json_body(&clone_comp.text());
        assert_eq!(b_comp["status"], "draft");
        assert_eq!(b_comp["title"], "Season 2 Edition");
    })
    .await;
}
