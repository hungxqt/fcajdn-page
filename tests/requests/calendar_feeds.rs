//! HTTP integration tests for P4-F07 Calendar Subscription:
//! - Public feed (`GET /api/v1/events/feed.ics`) with `ETag` / `If-None-Match` -> `304`,
//!   `VTIMEZONE` (`Asia/Ho_Chi_Minh`), `REFRESH-INTERVAL`, `ORGANIZER`, `STATUS:CANCELLED` within
//!   retention window (without `VALARM` or secret `online_url`), and `?alarm=` `VALARM` filtering.
//! - Personal feed (`GET /api/v1/me/calendar-feed`, `PATCH`, `DELETE`, `POST /rotate`, and
//!   `GET /api/v1/calendar/me/{token}.ics`) including soft-revoke + token invalidation,
//!   preference-before-token creation, 15-minute `last_fetched_at` write throttle, and
//!   `PersonalDataExportView.calendar_feed` omitting `token_hash` and raw `feed_url`.
//! - Single-event `.ics` (`ETag`/`304`, `Cache-Control: private, no-store`, `?alarm=`) and
//!   per-session `.ics` (`GET /api/v1/events/{event_id}/sessions/{submission_id}/calendar.ics`).

use axum::http::{header, HeaderValue};
use chrono::{Duration, SecondsFormat, Utc};
use event_platform::{
    app::App, models::_entities::user_calendar_feeds, models::events::EventStatus,
};
use loco_rs::testing::prelude::*;
use sea_orm::{ColumnTrait, ConnectionTrait, DbBackend, EntityTrait, QueryFilter, Statement};
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

use crate::support::{
    create_admin, create_user, insert_event, login, row as event_row, TestRequestSessionExt,
    TEST_PASSWORD,
};

fn header_str(resp: &axum_test::TestResponse, name: &str) -> Option<String> {
    resp.maybe_header(name)
        .and_then(|v| v.to_str().ok().map(str::to_owned))
}

fn unfold_ics(raw: &str) -> String {
    raw.replace("\r\n ", "")
}

#[tokio::test]
#[serial]
#[allow(clippy::too_many_lines)]
async fn public_feed_conditional_etag_cancelled_events_timezone_and_alarm() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "cal-pub-adm@example.test").await;

        let pub_pid = insert_event(
            &ctx,
            admin.id,
            EventStatus::Published.as_str(),
            &[
                ("title", "'Da Nang Cloud Meetup'"),
                ("starts_at", "now() + interval '5 days'"),
                ("ends_at", "now() + interval '5 days 3 hours'"),
                ("location_type", "'in_person'"),
                ("venue_name", "'Community Hub'"),
            ],
        )
        .await;

        let recent_cancelled_pid = insert_event(
            &ctx,
            admin.id,
            EventStatus::Cancelled.as_str(),
            &[
                ("title", "'Cancelled Online Session'"),
                ("starts_at", "now() + interval '2 days'"),
                ("ends_at", "now() + interval '2 days 2 hours'"),
                ("location_type", "'online'"),
                ("online_url", "'https://meet.secret.test/cancelled-room'"),
                ("cancelled_at", "now() - interval '1 day'"),
                ("cancellation_reason", "'Storm safety closure'"),
            ],
        )
        .await;

        let old_cancelled_pid = insert_event(
            &ctx,
            admin.id,
            EventStatus::Cancelled.as_str(),
            &[
                ("title", "'Archived Old Cancelled Event'"),
                ("published_at", "now() - interval '55 days'"),
                ("starts_at", "now() - interval '50 days'"),
                ("ends_at", "now() - interval '50 days' + interval '2 hours'"),
                ("cancelled_at", "now() - interval '45 days'"),
                ("cancellation_reason", "'Expired retention window'"),
            ],
        )
        .await;

        // Backdate old cancelled event updated_at cleanly so ETag & retention stay realistic.
        ctx.db
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "UPDATE events SET updated_at = now() - interval '45 days' WHERE pid = $1::uuid",
                vec![Uuid::parse_str(&old_cancelled_pid).unwrap().into()],
            ))
            .await
            .unwrap();

        let draft_pid = insert_event(
            &ctx,
            admin.id,
            EventStatus::Draft.as_str(),
            &[("title", "'Hidden Draft Event'")],
        )
        .await;

        let resp = request.get("/api/v1/events/feed.ics").await;
        assert_eq!(resp.status_code(), 200);
        let etag = header_str(&resp, "etag").expect("public feed must set ETag");
        assert!(header_str(&resp, "last-modified").is_some());
        let cc = header_str(&resp, "cache-control").unwrap_or_default();
        assert!(cc.contains("public, max-age="), "cache-control={cc}");

        let unfolded = unfold_ics(&resp.text());
        assert!(unfolded.contains("BEGIN:VTIMEZONE"));
        assert!(unfolded.contains("TZID:Asia/Ho_Chi_Minh"));
        assert!(unfolded.contains("X-WR-TIMEZONE:Asia/Ho_Chi_Minh"));
        assert!(unfolded.contains("REFRESH-INTERVAL;VALUE=DURATION:PT1H"));
        assert!(unfolded.contains("X-PUBLISHED-TTL:PT1H"));
        assert!(unfolded.contains("ORGANIZER;CN=\"FCAJ Da Nang\":mailto:"));
        assert!(unfolded.contains(&format!("UID:event-{pub_pid}@")));
        assert!(unfolded.contains(&format!("UID:event-{recent_cancelled_pid}@")));
        assert!(unfolded.contains("STATUS:CONFIRMED"));
        assert!(unfolded.contains("STATUS:CANCELLED"));
        assert!(unfolded.contains("Storm safety closure"));
        assert!(!unfolded.contains("https://meet.secret.test/cancelled-room"));
        assert!(!unfolded.contains(&old_cancelled_pid));
        assert!(!unfolded.contains(&draft_pid));

        // Deterministic ETag + If-None-Match -> 304 Not Modified.
        let not_modified = request
            .get("/api/v1/events/feed.ics")
            .add_header(header::IF_NONE_MATCH, HeaderValue::from_str(&etag).unwrap())
            .await;
        assert_eq!(not_modified.status_code(), 304);
        assert!(not_modified.text().is_empty());
        assert_eq!(
            header_str(&not_modified, "etag").as_deref(),
            Some(etag.as_str())
        );

        // ?alarm=30 adds VALARM on confirmed events (and skips cancelled events).
        let alarm_resp = request.get("/api/v1/events/feed.ics?alarm=30").await;
        assert_eq!(alarm_resp.status_code(), 200);
        let alarm_etag = header_str(&alarm_resp, "etag").unwrap();
        assert_ne!(alarm_etag, etag);
        let alarm_body = unfold_ics(&alarm_resp.text());
        assert_eq!(alarm_body.matches("BEGIN:VALARM").count(), 1);
        assert!(alarm_body.contains("TRIGGER:-PT30M"));

        // Invalid ?alarm=10 -> 400 validation_failed.
        let bad_alarm = request.get("/api/v1/events/feed.ics?alarm=10").await;
        assert_eq!(bad_alarm.status_code(), 400);
        assert_eq!(bad_alarm.json::<Value>()["error"], "validation_failed");
    })
    .await;
}

#[tokio::test]
#[serial]
#[allow(clippy::too_many_lines)]
async fn personal_feed_preferences_soft_revoke_throttle_and_export() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "cal-priv-adm@example.test").await;
        let member = create_user(&ctx, "cal-priv-usr@example.test", TEST_PASSWORD, true).await;
        let member_tok = login(&request, &member.email, TEST_PASSWORD).await;

        let ev_pid = insert_event(
            &ctx,
            admin.id,
            EventStatus::Published.as_str(),
            &[
                ("title", "'Private Online Workshop'"),
                ("starts_at", "now() + interval '3 days'"),
                ("ends_at", "now() + interval '3 days 2 hours'"),
                ("location_type", "'online'"),
                ("online_url", "'https://meet.example.test/member-only-room'"),
                ("capacity", "50"),
            ],
        )
        .await;

        let reg = request
            .post(&format!("/api/v1/events/{ev_pid}/registrations"))
            .with_session(&member_tok)
            .json(&json!({ "reason": "Subscribing to calendar feed." }))
            .await;
        assert_eq!(reg.status_code(), 201);
        let reg_id = reg.json::<Value>()["id"].as_str().unwrap().to_string();
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/registrations/{reg_id}/approve"))
                .with_session(&login(&request, &admin.email, TEST_PASSWORD).await)
                .json(&json!({}))
                .await
                .status_code(),
            200
        );

        // 1. Initial GET metadata without token.
        assert_eq!(
            request.get("/api/v1/me/calendar-feed").await.status_code(),
            401
        );
        let initial = request
            .get("/api/v1/me/calendar-feed")
            .with_session(&member_tok)
            .await;
        assert_eq!(initial.status_code(), 200);
        let init_json = initial.json::<Value>();
        assert_eq!(init_json["has_token"], false);
        assert_eq!(init_json["include_volunteer_shifts"], true);
        assert!(init_json["reminder_minutes"].is_null());

        // 2. PATCH preferences before minting a token creates a preference-only revoked row.
        let bad_patch = request
            .patch("/api/v1/me/calendar-feed")
            .with_session(&member_tok)
            .json(&json!({ "reminder_minutes": 45 }))
            .await;
        assert_eq!(bad_patch.status_code(), 400);

        let patched_pre = request
            .patch("/api/v1/me/calendar-feed")
            .with_session(&member_tok)
            .json(&json!({
                "include_volunteer_shifts": false,
                "reminder_minutes": 15
            }))
            .await;
        assert_eq!(patched_pre.status_code(), 200, "{}", patched_pre.text());
        let patched_json = patched_pre.json::<Value>();
        assert_eq!(patched_json["has_token"], false);
        assert_eq!(patched_json["include_volunteer_shifts"], false);
        assert_eq!(patched_json["reminder_minutes"], 15);
        assert!(patched_json["rotated_at"].is_null());
        assert!(patched_json["revoked_at"].is_string());

        // 3. POST /rotate activates token while preserving preferences.
        let rotated = request
            .post("/api/v1/me/calendar-feed/rotate")
            .with_session(&member_tok)
            .await;
        assert_eq!(rotated.status_code(), 200, "{}", rotated.text());
        let rot_json = rotated.json::<Value>();
        assert_eq!(rot_json["has_token"], true);
        assert!(rot_json["revoked_at"].is_null());
        assert_eq!(rot_json["include_volunteer_shifts"], false);
        assert_eq!(rot_json["reminder_minutes"], 15);
        let feed_url = rot_json["feed_url"].as_str().unwrap().to_string();
        let feed_path = format!(
            "/api/v1/calendar/me/{}",
            feed_url.split("/api/v1/calendar/me/").nth(1).unwrap()
        );

        // 4. Personal feed returns 200 with private, no-cache, ETag, online_url, VALARM -PT15M.
        let first_poll = request.get(&feed_path).await;
        assert_eq!(first_poll.status_code(), 200);
        assert_eq!(
            header_str(&first_poll, "cache-control").as_deref(),
            Some("private, no-cache")
        );
        let etag1 = header_str(&first_poll, "etag").unwrap();
        let body1 = unfold_ics(&first_poll.text());
        assert!(body1.contains("https://meet.example.test/member-only-room"));
        assert!(body1.contains("TRIGGER:-PT15M"));

        let row_after_first = user_calendar_feeds::Entity::find()
            .filter(user_calendar_feeds::Column::UserId.eq(member.id))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        let first_fetched_at = row_after_first
            .last_fetched_at
            .expect("first fetch stamps last_fetched_at");

        // Second poll with If-None-Match -> 304 and 15m throttle prevents write amplification.
        let poll_304 = request
            .get(&feed_path)
            .add_header(
                header::IF_NONE_MATCH,
                HeaderValue::from_str(&etag1).unwrap(),
            )
            .await;
        assert_eq!(poll_304.status_code(), 304);
        let row_after_second = user_calendar_feeds::Entity::find()
            .filter(user_calendar_feeds::Column::UserId.eq(member.id))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(row_after_second.last_fetched_at, Some(first_fetched_at));

        // 5. Updating reminder_minutes changes ETag -> stale If-None-Match yields fresh 200.
        let updated_pref = request
            .patch("/api/v1/me/calendar-feed")
            .with_session(&member_tok)
            .json(&json!({ "reminder_minutes": 60 }))
            .await;
        assert_eq!(updated_pref.status_code(), 200);
        let poll_after_pref = request
            .get(&feed_path)
            .add_header(
                header::IF_NONE_MATCH,
                HeaderValue::from_str(&etag1).unwrap(),
            )
            .await;
        assert_eq!(poll_after_pref.status_code(), 200);
        assert!(unfold_ics(&poll_after_pref.text()).contains("TRIGGER:-PT60M"));

        // 6. Data export includes safe calendar_feed metadata (never token_hash / feed_url).
        let export_resp = request
            .post("/api/v1/me/data-export")
            .with_session(&member_tok)
            .json(&json!({ "current_password": TEST_PASSWORD }))
            .await;
        assert_eq!(export_resp.status_code(), 200);
        let export_json = export_resp.json::<Value>();
        assert_eq!(export_json["calendar_feed"]["has_active_token"], true);
        assert_eq!(export_json["calendar_feed"]["reminder_minutes"], 60);
        assert!(export_json["calendar_feed"].get("token_hash").is_none());
        assert!(export_json["calendar_feed"].get("feed_url").is_none());

        // 7. DELETE /api/v1/me/calendar-feed soft-revokes (keeps DB row + preferences, invalidates URL).
        let revoked = request
            .delete("/api/v1/me/calendar-feed")
            .with_session(&member_tok)
            .await;
        assert_eq!(revoked.status_code(), 200, "{}", revoked.text());
        let rev_json = revoked.json::<Value>();
        assert_eq!(rev_json["has_token"], false);
        assert!(rev_json["feed_url"].is_null());
        assert!(rev_json["rotated_at"].is_null());
        assert!(rev_json["revoked_at"].is_string());
        assert_eq!(rev_json["reminder_minutes"], 60);

        let rev_row = user_calendar_feeds::Entity::find()
            .filter(user_calendar_feeds::Column::UserId.eq(member.id))
            .one(&ctx.db)
            .await
            .unwrap()
            .expect("soft-revoked row must remain without physical DELETE");
        assert!(rev_row.token_hash.is_none());
        assert!(rev_row.revoked_at.is_some());

        // Revoked token URL immediately returns 404.
        assert_eq!(request.get(&feed_path).await.status_code(), 404);

        // Idempotent second DELETE preserves soft-revoked state.
        let second_rev = request
            .delete("/api/v1/me/calendar-feed")
            .with_session(&member_tok)
            .await;
        assert_eq!(second_rev.status_code(), 200);
        assert_eq!(second_rev.json::<Value>()["has_token"], false);

        // Rotating again reactivates the feed while keeping saved preferences intact.
        let reactivated = request
            .post("/api/v1/me/calendar-feed/rotate")
            .with_session(&member_tok)
            .await;
        assert_eq!(reactivated.status_code(), 200);
        let react_json = reactivated.json::<Value>();
        assert_eq!(react_json["has_token"], true);
        assert!(react_json["revoked_at"].is_null());
        assert_eq!(react_json["reminder_minutes"], 60);
        let new_feed_url = react_json["feed_url"].as_str().unwrap();
        let new_feed_path = format!(
            "/api/v1/calendar/me/{}",
            new_feed_url.split("/api/v1/calendar/me/").nth(1).unwrap()
        );
        assert_eq!(request.get(&new_feed_path).await.status_code(), 200);
        assert_eq!(request.get(&feed_path).await.status_code(), 404);
    })
    .await;
}

#[tokio::test]
#[serial]
#[allow(clippy::too_many_lines)]
async fn single_event_and_session_ics_support_etag_304_and_alarm() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "cal-sess-adm@example.test").await;
        let speaker = create_user(&ctx, "cal-sess-spk@example.test", TEST_PASSWORD, true).await;
        let admin_tok = login(&request, &admin.email, TEST_PASSWORD).await;
        let spk_tok = login(&request, &speaker.email, TEST_PASSWORD).await;

        let ev_pid = insert_event(
            &ctx,
            admin.id,
            EventStatus::Published.as_str(),
            &[
                ("title", "'Rust Systems Day'"),
                ("starts_at", "now() + interval '4 days'"),
                ("ends_at", "now() + interval '5 days'"),
                ("speaker_applications_enabled", "true"),
                ("max_speakers", "5"),
            ],
        )
        .await;
        let ev = event_row(&ctx, &ev_pid).await;

        // Approved scheduled submission + unscheduled approved submission + pending submission.
        let sub_sched = request
            .post(&format!("/api/v1/events/{ev_pid}/speaker-submissions"))
            .with_session(&spk_tok)
            .json(&json!({
                "topic_title": "Zero-Copy Parsers in Rust",
                "topic_description": "Borrowing buffers safely.",
                "estimated_duration_minutes": 45
            }))
            .await;
        assert_eq!(sub_sched.status_code(), 201);
        let sched_id = sub_sched.json::<Value>()["id"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(
            request
                .post(&format!(
                    "/api/v1/admin/speaker-submissions/{sched_id}/approve"
                ))
                .with_session(&admin_tok)
                .json(&json!({}))
                .await
                .status_code(),
            200
        );
        let fmt = |dt: chrono::DateTime<chrono::FixedOffset>| {
            dt.with_timezone(&Utc)
                .to_rfc3339_opts(SecondsFormat::Secs, true)
        };
        assert_eq!(
            request
                .patch(&format!(
                    "/api/v1/admin/speaker-submissions/{sched_id}/schedule"
                ))
                .with_session(&admin_tok)
                .json(&json!({
                    "session_starts_at": fmt(ev.starts_at + Duration::minutes(15)),
                    "session_ends_at": fmt(ev.starts_at + Duration::minutes(60)),
                    "session_room": "Hall Alpha"
                }))
                .await
                .status_code(),
            200
        );

        let speaker2 = create_user(&ctx, "cal-sess-spk2@example.test", TEST_PASSWORD, true).await;
        let spk2_tok = login(&request, &speaker2.email, TEST_PASSWORD).await;
        let sub_unsched = request
            .post(&format!("/api/v1/events/{ev_pid}/speaker-submissions"))
            .with_session(&spk2_tok)
            .json(&json!({ "topic_title": "Unscheduled Talk" }))
            .await;
        assert_eq!(sub_unsched.status_code(), 201);
        let unsched_id = sub_unsched.json::<Value>()["id"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(
            request
                .post(&format!(
                    "/api/v1/admin/speaker-submissions/{unsched_id}/approve"
                ))
                .with_session(&admin_tok)
                .json(&json!({}))
                .await
                .status_code(),
            200
        );

        // Single-event .ics keeps private, no-store while supporting ETag + 304 + ?alarm=30.
        let ev_ics = request
            .get(&format!("/api/v1/events/{ev_pid}/calendar.ics?alarm=30"))
            .await;
        assert_eq!(ev_ics.status_code(), 200);
        assert_eq!(
            header_str(&ev_ics, "cache-control").as_deref(),
            Some("private, no-store")
        );
        let ev_etag = header_str(&ev_ics, "etag").unwrap();
        assert!(unfold_ics(&ev_ics.text()).contains("TRIGGER:-PT30M"));

        let ev_304 = request
            .get(&format!("/api/v1/events/{ev_pid}/calendar.ics?alarm=30"))
            .add_header(
                header::IF_NONE_MATCH,
                HeaderValue::from_str(&ev_etag).unwrap(),
            )
            .await;
        assert_eq!(ev_304.status_code(), 304);

        // Scheduled talk .ics returns 200, ETag, Hall Alpha, and supports 304 + ?alarm=1440.
        let sess_url =
            format!("/api/v1/events/{ev_pid}/sessions/{sched_id}/calendar.ics?alarm=1440");
        let sess_resp = request.get(&sess_url).await;
        assert_eq!(sess_resp.status_code(), 200, "{}", sess_resp.text());
        let sess_etag = header_str(&sess_resp, "etag").unwrap();
        let sess_body = unfold_ics(&sess_resp.text());
        assert!(sess_body.contains(&format!("UID:session-{sched_id}@")));
        assert!(sess_body.contains("SUMMARY:Zero-Copy Parsers in Rust"));
        assert!(sess_body.contains("Hall Alpha"));
        assert!(sess_body.contains("TRIGGER:-PT1440M"));

        let sess_304 = request
            .get(&sess_url)
            .add_header(
                header::IF_NONE_MATCH,
                HeaderValue::from_str(&sess_etag).unwrap(),
            )
            .await;
        assert_eq!(sess_304.status_code(), 304);

        // Unscheduled submission -> 404; invalid alarm -> 400.
        assert_eq!(
            request
                .get(&format!(
                    "/api/v1/events/{ev_pid}/sessions/{unsched_id}/calendar.ics"
                ))
                .await
                .status_code(),
            404
        );
        assert_eq!(
            request
                .get(&format!(
                    "/api/v1/events/{ev_pid}/sessions/{sched_id}/calendar.ics?alarm=99"
                ))
                .await
                .status_code(),
            400
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn personal_feed_includes_approved_volunteer_shifts_and_briefing_note() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "cal-vol-adm@example.test").await;
        let volunteer = create_user(&ctx, "cal-vol-mem@example.test", TEST_PASSWORD, true).await;
        let admin_tok = login(&request, &admin.email, TEST_PASSWORD).await;
        let vol_tok = login(&request, &volunteer.email, TEST_PASSWORD).await;

        let ev_pid = insert_event(
            &ctx,
            admin.id,
            EventStatus::Published.as_str(),
            &[
                ("title", "'Community Ops Summit'"),
                ("starts_at", "now() + interval '5 days'"),
                ("ends_at", "now() + interval '5 days 4 hours'"),
            ],
        )
        .await;

        let role_res = request
            .post(&format!("/api/v1/admin/events/{ev_pid}/volunteer-roles"))
            .with_session(&admin_tok)
            .json(&json!({
                "title": "Registration Desk",
                "description": "Check in attendees",
                "capacity": 2,
                "display_order": 1
            }))
            .await;
        assert_eq!(role_res.status_code(), 201, "{}", role_res.text());
        let role_id = role_res.json::<Value>()["id"].as_str().unwrap().to_string();

        let apply_res = request
            .post(&format!("/api/v1/events/{ev_pid}/volunteer-applications"))
            .with_session(&vol_tok)
            .json(&json!({ "role_id": role_id, "motivation": "Happy to help" }))
            .await;
        assert_eq!(apply_res.status_code(), 201, "{}", apply_res.text());
        let assign_id = apply_res.json::<Value>()["id"]
            .as_str()
            .unwrap()
            .to_string();

        let approve_res = request
            .post(&format!(
                "/api/v1/admin/events/{ev_pid}/volunteer-assignments/{assign_id}/review"
            ))
            .with_session(&admin_tok)
            .json(&json!({
                "decision": "approve",
                "briefing_note": "Meet at Lobby Desk 08:30"
            }))
            .await;
        assert_eq!(approve_res.status_code(), 200, "{}", approve_res.text());

        let rotated = request
            .post("/api/v1/me/calendar-feed/rotate")
            .with_session(&vol_tok)
            .await;
        assert_eq!(rotated.status_code(), 200, "{}", rotated.text());
        let feed_url = rotated.json::<Value>()["feed_url"]
            .as_str()
            .unwrap()
            .to_string();
        let feed_path = format!(
            "/api/v1/calendar/me/{}",
            feed_url.split("/api/v1/calendar/me/").nth(1).unwrap()
        );

        let feed_resp = request.get(&feed_path).await;
        assert_eq!(feed_resp.status_code(), 200, "{}", feed_resp.text());
        let body = unfold_ics(&feed_resp.text());
        assert!(
            body.contains(&format!("UID:volunteer-{assign_id}@")),
            "{body}"
        );
        assert!(body.contains("Volunteer: Registration Desk"), "{body}");
        assert!(body.contains("Meet at Lobby Desk 08:30"), "{body}");

        // Disabling include_volunteer_shifts omits volunteer VEVENTs.
        let toggle_off = request
            .patch("/api/v1/me/calendar-feed")
            .with_session(&vol_tok)
            .json(&json!({ "include_volunteer_shifts": false }))
            .await;
        assert_eq!(toggle_off.status_code(), 200);
        let feed_off = request.get(&feed_path).await;
        assert_eq!(feed_off.status_code(), 200);
        let body_off = unfold_ics(&feed_off.text());
        assert!(
            !body_off.contains(&format!("UID:volunteer-{assign_id}@")),
            "{body_off}"
        );
    })
    .await;
}
