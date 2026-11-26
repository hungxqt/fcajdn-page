//! Feature 3 HTTP request integration tests (`API-76` `GET /api/v1/events/{event_id}/calendar.ics`):
//! - `draft` -> `404` for guests, users, and Admins
//! - `online` & `hybrid` `published` event: `OptionalUser` + `can_view_online_url` redaction matrix
//! - `Cache-Control: private, no-store`, `Vary: Cookie`, `X-Content-Type-Options: nosniff`,
//!   `Content-Type: text/calendar; charset=utf-8`, `Content-Disposition: attachment`
//! - `SEQUENCE:<schedule_revision>` and `STATUS:CONFIRMED` vs `STATUS:CANCELLED` (omitting `online_url` on `cancelled`)
//! - Invalid sessions receive the guest calendar without a session cookie update.
//! - Suspended and deactivated accounts with valid sessions receive 403 without a cookie update.

use axum::http::{
    header::{
        CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_TYPE, COOKIE, SET_COOKIE, VARY,
        X_CONTENT_TYPE_OPTIONS,
    },
    HeaderValue,
};
use event_platform::app::App;
use loco_rs::testing::prelude::*;
use serde_json::Value;
use serial_test::serial;

use crate::support::{
    create_admin, create_user, execute, insert_event, login, registration_insert_sql, row,
    TestRequestSessionExt, TEST_PASSWORD,
};

const SECRET_MEET_URL: &str = "https://meet.example.test/secret-room-987654";

#[tokio::test]
#[serial]
async fn calendar_ics_rejects_suspended_and_deactivated_accounts_without_clearing_session() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "ics-status-admin@example.test").await;
        let event = insert_event(&ctx, admin.id, "published", &[]).await;
        let url = format!("/api/v1/events/{event}/calendar.ics");

        for (status, error) in [
            ("suspended", "account_suspended"),
            ("deactivated", "account_deactivated"),
        ] {
            let user = create_user(
                &ctx,
                &format!("ics-{status}@example.test"),
                TEST_PASSWORD,
                true,
            )
            .await;
            let token = login(&request, &user.email, TEST_PASSWORD).await;
            // Keep the session valid so the extractor observes the account status.
            execute(
                &ctx,
                "UPDATE users SET status = $1, status_reason = 'test', \
                 deactivated_at = CASE WHEN $1 = 'deactivated' THEN now() ELSE NULL END \
                 WHERE id = $2",
                vec![status.into(), user.id.into()],
            )
            .await;

            let response = request.get(&url).with_session(&token).await;
            assert_eq!(response.status_code(), 403, "{status}");
            assert_eq!(response.json::<Value>()["error"], error);
            assert!(response.maybe_header(SET_COOKIE).is_none(), "{status}");
        }
    })
    .await;
}

/// Unfold RFC 5545 `CRLF + SPACE` continuation lines so assertions inspect logical properties.
fn unfold_ics(raw: &str) -> String {
    assert!(raw.ends_with("\r\n"), "ICS must terminate with CRLF");
    raw.replace("\r\n ", "")
}

#[tokio::test]
#[serial]
#[allow(clippy::too_many_lines)]
async fn api76_calendar_ics_online_url_privacy_headers_sequence_and_cancelled_state() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "ics-adm@example.test").await;
        let admin_token = login(&request, &admin.email, TEST_PASSWORD).await;

        let u_reg = create_user(&ctx, "ics-reg@example.test", TEST_PASSWORD, true).await;
        let reg_token = login(&request, &u_reg.email, TEST_PASSWORD).await;
        let u_spk_app = create_user(&ctx, "ics-spka@example.test", TEST_PASSWORD, true).await;
        let spk_app_token = login(&request, &u_spk_app.email, TEST_PASSWORD).await;
        let u_spk_pend = create_user(&ctx, "ics-spkp@example.test", TEST_PASSWORD, true).await;
        let spk_pend_token = login(&request, &u_spk_pend.email, TEST_PASSWORD).await;
        let u_pend = create_user(&ctx, "ics-pend@example.test", TEST_PASSWORD, true).await;
        let pend_token = login(&request, &u_pend.email, TEST_PASSWORD).await;
        let u_rej = create_user(&ctx, "ics-rej@example.test", TEST_PASSWORD, true).await;
        let rej_token = login(&request, &u_rej.email, TEST_PASSWORD).await;
        let u_canc = create_user(&ctx, "ics-canc@example.test", TEST_PASSWORD, true).await;
        let canc_token = login(&request, &u_canc.email, TEST_PASSWORD).await;
        let u_other_ev = create_user(&ctx, "ics-other@example.test", TEST_PASSWORD, true).await;
        let other_ev_token = login(&request, &u_other_ev.email, TEST_PASSWORD).await;

        // 1. Draft event -> 404 on public `.ics` endpoint for everyone (including Admin).
        let draft_pid = insert_event(&ctx, admin.id, "draft", &[]).await;
        for maybe_tok in [None, Some(&reg_token), Some(&admin_token)] {
            let mut req = request.get(&format!("/api/v1/events/{draft_pid}/calendar.ics"));
            if let Some(t) = maybe_tok {
                req = req.with_session(t);
            }
            assert_eq!(req.await.status_code(), 404);
        }

        // 2. Published `online` event (`schedule_revision = 3`) + another published event for cross-event BOLA check.
        let online_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("title", "'Rust Online Summit; 2026, Edition'"),
                ("location_type", "'online'"),
                ("venue_name", "NULL"),
                ("online_url", &format!("'{SECRET_MEET_URL}'")),
                ("schedule_revision", "3"),
            ],
        )
        .await;
        let online_id = row(&ctx, &online_pid).await.id;

        let other_pid = insert_event(&ctx, admin.id, "published", &[]).await;
        let other_id = row(&ctx, &other_pid).await.id;
        execute(
            &ctx,
            &registration_insert_sql(other_id, u_other_ev.id, &[("status", "'registered'")]),
            vec![],
        )
        .await;

        for (uid, ptype, st) in [
            (u_reg.id, "'attendee'", "'registered'"),
            (u_spk_app.id, "'speaker'", "'approved'"),
            (u_spk_pend.id, "'speaker'", "'pending'"),
            (u_pend.id, "'attendee'", "'pending'"),
            (u_rej.id, "'attendee'", "'rejected'"),
            (u_canc.id, "'attendee'", "'cancelled'"),
        ] {
            let cancelled_at = if st == "'cancelled'" { "now()" } else { "NULL" };
            execute(
                &ctx,
                &registration_insert_sql(
                    online_id,
                    uid,
                    &[
                        ("participation_type", ptype),
                        ("status", st),
                        ("cancelled_at", cancelled_at),
                    ],
                ),
                vec![],
            )
            .await;
        }

        // An invalid session receives the guest calendar.
        let r_bad_tok = request
            .get(&format!("/api/v1/events/{online_pid}/calendar.ics"))
            .add_header(COOKIE, HeaderValue::from_static("eh_session=invalid-token"))
            .await;
        assert_eq!(r_bad_tok.status_code(), 200);
        assert!(r_bad_tok.maybe_header(SET_COOKIE).is_none());
        assert!(!unfold_ics(&r_bad_tok.text()).contains(SECRET_MEET_URL));
        let no_event = request
            .get("/api/v1/events/11111111-1111-4111-8111-111111111111/calendar.ics")
            .add_header(COOKIE, HeaderValue::from_static("eh_session=invalid-token"))
            .await;
        assert_eq!(no_event.status_code(), 404);
        assert!(no_event.maybe_header(SET_COOKIE).is_none());

        // Guests & unconfirmed / other-event users MUST NOT see `SECRET_MEET_URL`!
        for (label, maybe_tok) in [
            ("guest", None),
            ("attendee/pending", Some(&pend_token)),
            ("attendee/rejected", Some(&rej_token)),
            ("attendee/cancelled", Some(&canc_token)),
            ("speaker/pending", Some(&spk_pend_token)),
            ("registered-on-other-event", Some(&other_ev_token)),
        ] {
            let mut req = request.get(&format!("/api/v1/events/{online_pid}/calendar.ics"));
            if let Some(t) = maybe_tok {
                req = req.with_session(t);
            }
            let res = req.await;
            assert_eq!(res.status_code(), 200, "{label}");
            assert_eq!(
                res.maybe_header(CONTENT_TYPE)
                    .and_then(|v| v.to_str().ok().map(ToString::to_string))
                    .as_deref(),
                Some("text/calendar; charset=utf-8")
            );
            assert_eq!(
                res.maybe_header(CACHE_CONTROL)
                    .and_then(|v| v.to_str().ok().map(ToString::to_string))
                    .as_deref(),
                Some("private, no-store")
            );
            assert!(
                res.maybe_header(VARY)
                    .and_then(|v| v.to_str().ok().map(str::to_string))
                    .is_some_and(|s| s.split(',').any(|t| t.trim().eq_ignore_ascii_case("cookie"))),
                "expected Vary to include Cookie for {label}"
            );
            assert_eq!(
                res.maybe_header(X_CONTENT_TYPE_OPTIONS)
                    .and_then(|v| v.to_str().ok().map(ToString::to_string))
                    .as_deref(),
                Some("nosniff")
            );
            assert_eq!(
                res.maybe_header(CONTENT_DISPOSITION)
                    .and_then(|v| v.to_str().ok().map(ToString::to_string))
                    .as_deref(),
                Some(format!("attachment; filename=\"event-{online_pid}.ics\"").as_str())
            );

            let unfolded = unfold_ics(&res.text());
            assert!(
                !unfolded.contains(SECRET_MEET_URL),
                "{label} leaked online_url: {unfolded}"
            );
            assert!(
                unfolded.contains("LOCATION:Online (see the link in the app)\r\n"),
                "{unfolded}"
            );
            assert!(unfolded.contains("SEQUENCE:3\r\n"), "{unfolded}");
            assert!(unfolded.contains("STATUS:CONFIRMED\r\n"), "{unfolded}");
            assert!(
                unfolded.contains("SUMMARY:Rust Online Summit\\; 2026\\, Edition\r\n"),
                "{unfolded}"
            );
        }

        // Confirmed (`attendee/registered`, `speaker/approved`, and active `Admin`) DO receive `SECRET_MEET_URL`!
        for (label, tok) in [
            ("attendee/registered", &reg_token),
            ("speaker/approved", &spk_app_token),
            ("admin", &admin_token),
        ] {
            let res = request
                .get(&format!("/api/v1/events/{online_pid}/calendar.ics"))
                .with_session(tok)
                .await;
            assert_eq!(res.status_code(), 200, "{label}");
            let unfolded = unfold_ics(&res.text());
            assert!(
                unfolded.contains(SECRET_MEET_URL),
                "{label} missing online_url: {unfolded}"
            );
            assert!(
                unfolded.contains(&format!("LOCATION:{SECRET_MEET_URL}\r\n")),
                "{label}: {unfolded}"
            );
        }

        // 3. Cancelled event returns `STATUS:CANCELLED` and omits `online_url` even for formerly `registered` attendees and Admins!
        execute(
            &ctx,
            "UPDATE events SET status = 'cancelled', cancelled_at = now(), cancellation_reason = 'cancelled' WHERE id = $1",
            vec![online_id.into()],
        )
        .await;
        for tok in [&reg_token, &admin_token] {
            let res = request
                .get(&format!("/api/v1/events/{online_pid}/calendar.ics"))
                .with_session(tok)
                .await;
            assert_eq!(res.status_code(), 200);
            let unfolded = unfold_ics(&res.text());
            assert!(unfolded.contains("STATUS:CANCELLED\r\n"), "{unfolded}");
            assert!(
                !unfolded.contains(SECRET_MEET_URL),
                "cancelled event must omit online_url: {unfolded}"
            );
        }
    })
    .await;
}
