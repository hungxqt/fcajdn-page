//! Public API-14/15 payload does not reveal selection counts or waitlist state.

use chrono::{Duration, Utc};
use event_platform::app::App;
use loco_rs::{testing::prelude::*, TestServer};
use serde_json::Value;
use serial_test::serial;

use crate::support::{create_admin, insert_event};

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
        let response = request.get(&format!("/api/v1/events/{event}")).await;
        assert_eq!(response.status_code().as_u16(), 200);
        let body: Value = serde_json::from_str(&response.text()).unwrap();
        assert!(body["registered_count"].is_null());
        assert!(body["seats_remaining"].is_null());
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
