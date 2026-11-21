//! The curated registration contract no longer accepts speaker-to-attendee fallback requests.

use event_platform::app::App;
use loco_rs::testing::prelude::*;
use serde_json::json;
use serial_test::serial;

use super::v17_kit::{post, published, user};

#[tokio::test]
#[serial]
async fn legacy_fallback_fields_are_rejected() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, _, token) = user(&request, &ctx, "fallback-legacy@example.test").await;
        let event = published(&ctx, &[]).await;
        let response = post(
            &request,
            Some(&token),
            &format!("/api/v1/events/{event}/speaker-submissions"),
            Some(json!({
                "topic_title": "Independent speaker proposal",
                "attendee_fallback_requested": true,
                "attendee_fallback_reason": "Legacy field must not be accepted"
            })),
        )
        .await;

        assert_eq!(response.status, 400, "{}", response.body);
        assert_eq!(response.code(), "invalid_request");
    })
    .await;
}
