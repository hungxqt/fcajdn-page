//! Public API-14/15 payload: seats left are shown while registration is open or not yet open;
//! selection counts and waitlist state stay hidden.

use chrono::{Duration, Utc};
use event_platform::app::App;
use loco_rs::{testing::prelude::*, TestServer};
use serde_json::Value;
use serial_test::serial;

use crate::support::{create_admin, insert_event, login, TestRequestSessionExt, TEST_PASSWORD};

async fn public_body(request: &TestServer, event: &str) -> Value {
    let response = request.get(&format!("/api/v1/events/{event}")).await;
    assert_eq!(response.status_code().as_u16(), 200, "{}", response.text());
    serde_json::from_str(&response.text()).unwrap()
}

#[tokio::test]
#[serial]
async fn public_event_payload_masks_counts_and_exposes_opening_time() {
    request::<App, _, _>(|request: TestServer, ctx| async move {
        let owner = create_admin(&ctx, "public-payload-owner@example.com").await;
        let opens_at = (Utc::now() + Duration::hours(1)).to_rfc3339();
        let closes_at = (Utc::now() + Duration::hours(2)).to_rfc3339();
        let event = insert_event(
            &ctx,
            owner.id,
            "published",
            &[
                ("registration_opens_at", &format!("'{}'", opens_at)),
                ("registration_closes_at", &format!("'{}'", closes_at)),
            ],
        )
        .await;
        let body = public_body(&request, &event).await;
        assert!(body["registered_count"].is_null());
        // Registration opens later: the seats left are already public, the count is not.
        assert_eq!(body["seats_remaining"], 10);
        assert!(body["registration_opens_at"].is_string());
        assert_eq!(body["registration_window"]["is_open"], false);
        assert!(body.get("venue_capacity_limit").is_none());
        assert!(body["registration_window"]
            .get("waitlist_available")
            .is_none());
        assert!(body["viewer"].get("can_join_waitlist").is_none());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn public_seats_remaining_follow_the_registration_window() {
    request::<App, _, _>(|request: TestServer, ctx| async move {
        let owner = create_admin(&ctx, "public-seats-owner@example.com").await;
        let admin = login(&request, "public-seats-owner@example.com", TEST_PASSWORD).await;

        // Open registration: seats left are capacity minus confirmed attendees.
        let open = insert_event(&ctx, owner.id, "published", &[("registered_count", "3")]).await;
        let body = public_body(&request, &open).await;
        assert_eq!(body["capacity"], 10);
        assert_eq!(body["seats_remaining"], 7);
        assert!(body["registered_count"].is_null());

        // Approvals above the capacity never show a negative number.
        let over = insert_event(&ctx, owner.id, "published", &[("registered_count", "12")]).await;
        assert_eq!(public_body(&request, &over).await["seats_remaining"], 0);

        // Once registration closes, the event starts, or it is cancelled or completed, the public
        // payload no longer suggests that seats can still be taken.
        let deadline_passed = (Utc::now() - Duration::minutes(5)).to_rfc3339();
        let closed = insert_event(
            &ctx,
            owner.id,
            "published",
            &[
                ("registered_count", "3"),
                ("registration_closes_at", &format!("'{deadline_passed}'")),
            ],
        )
        .await;
        let started = insert_event(
            &ctx,
            owner.id,
            "published",
            &[
                ("starts_at", "now() - interval '30 minutes'"),
                ("ends_at", "now() + interval '2 hours'"),
            ],
        )
        .await;
        let cancelled = insert_event(&ctx, owner.id, "cancelled", &[]).await;
        let completed = insert_event(&ctx, owner.id, "completed", &[]).await;
        for (label, event) in [
            ("closed", &closed),
            ("started", &started),
            ("cancelled", &cancelled),
            ("completed", &completed),
        ] {
            let body = public_body(&request, event).await;
            assert!(body["seats_remaining"].is_null(), "{label}: {body}");
            assert!(body["registered_count"].is_null(), "{label}: {body}");
        }

        // Admins keep both numbers after registration closes.
        let response = request
            .get(&format!("/api/v1/events/{closed}"))
            .with_session(&admin)
            .await;
        assert_eq!(response.status_code(), 200, "{}", response.text());
        let body: Value = serde_json::from_str(&response.text()).unwrap();
        assert_eq!(body["registered_count"], 3);
        assert_eq!(body["seats_remaining"], 7);
    })
    .await;
}
