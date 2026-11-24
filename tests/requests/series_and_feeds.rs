//! Integration tests for Finding 34 (Event Series & Scoped Topic/Series Subscriptions)
//! and Finding 36 (Public & Secret-Token Personal `.ics` Calendar Feeds).

use axum::http::header;
use event_platform::app::App;
use loco_rs::testing::prelude::*;
use serde_json::{json, Value};
use serial_test::serial;

use crate::support::{
    create_admin, create_user, login, valid_event_body, TestRequestSessionExt, TEST_PASSWORD,
};

fn json_body(text: &str) -> Value {
    if text.is_empty() {
        return Value::Null;
    }
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

#[tokio::test]
#[serial]
async fn series_filters_scoped_subscriptions_and_calendar_feeds_work_end_to_end() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "series-admin@example.test").await;
        let admin_sess = login(&request, &admin.email, TEST_PASSWORD).await;
        let user = create_user(&ctx, "series-user@example.test", TEST_PASSWORD, true).await;
        let user_sess = login(&request, &user.email, TEST_PASSWORD).await;

        // 1. Admin creates a series (`201`) and duplicate slug fails with `409`.
        let s_create = request
            .post("/api/v1/admin/series")
            .with_session(&admin_sess)
            .json(&json!({
                "slug": "da-nang-cloud",
                "title": "Da Nang Cloud Chapter",
                "description": "Monthly architecture nights.",
                "region": "Da Nang"
            }))
            .await;
        assert_eq!(s_create.status_code(), 201, "{}", s_create.text());
        let series_id = json_body(&s_create.text())["id"]
            .as_str()
            .unwrap()
            .to_string();

        let dup_series = request
            .post("/api/v1/admin/series")
            .with_session(&admin_sess)
            .json(&json!({
                "slug": "da-nang-cloud",
                "title": "Duplicate",
            }))
            .await;
        assert_eq!(dup_series.status_code(), 409, "{}", dup_series.text());

        // 2. Create & publish an event attached to this series with topic tags and online_url.
        let mut ev_body = valid_event_body();
        {
            let map = ev_body.as_object_mut().unwrap();
            map.insert("title".into(), json!("Serverless Da Nang Night"));
            map.insert(
                "location".into(),
                json!({
                    "type": "hybrid",
                    "venue_name": "Main Hall",
                    "venue_address": "123 Nguyen Hue",
                    "online_url": "https://secret-meet.example.test/room-42"
                }),
            );
            map.insert("series_id".into(), json!(series_id));
            map.insert("topic_tags".into(), json!(["Rust", "serverless"]));
            map.insert("qa_enabled".into(), json!(true));
            map.insert("qa_require_check_in".into(), json!(false));
        }
        let create_ev = request
            .post("/api/v1/admin/events")
            .with_session(&admin_sess)
            .json(&ev_body)
            .await;
        assert_eq!(create_ev.status_code(), 201, "{}", create_ev.text());
        let ev_id = json_body(&create_ev.text())["id"]
            .as_str()
            .unwrap()
            .to_string();

        let pub_ev = request
            .post(&format!("/api/v1/admin/events/{ev_id}/publish"))
            .with_session(&admin_sess)
            .await;
        assert_eq!(pub_ev.status_code(), 200, "{}", pub_ev.text());

        // 3. Public series detail & filtered event listing reflect normalized tags + series summary.
        let series_detail = request.get("/api/v1/series/da-nang-cloud").await;
        assert_eq!(series_detail.status_code(), 200, "{}", series_detail.text());
        let sd_json = json_body(&series_detail.text());
        assert_eq!(sd_json["public_event_count"], 1);
        assert_eq!(sd_json["events"].as_array().unwrap().len(), 1);
        assert_eq!(
            sd_json["events"][0]["topic_tags"],
            json!(["rust", "serverless"])
        );

        let filtered_events = request
            .get("/api/v1/events?series=da-nang-cloud&tag=rust")
            .await;
        assert_eq!(filtered_events.status_code(), 200);
        let fe_json = json_body(&filtered_events.text());
        assert_eq!(fe_json["data"].as_array().unwrap().len(), 1);
        assert_eq!(fe_json["data"][0]["id"], ev_id);

        // 4. Scoped series + tag subscriptions do not collide with global preferences.
        let sub1 = request
            .post("/api/v1/me/notification-preferences/subscriptions")
            .with_session(&user_sess)
            .json(&json!({ "series_id": series_id, "email_enabled": true }))
            .await;
        assert_eq!(sub1.status_code(), 200, "{}", sub1.text());

        let sub2 = request
            .post("/api/v1/me/notification-preferences/subscriptions")
            .with_session(&user_sess)
            .json(&json!({ "topic_tag": "Rust", "email_enabled": true }))
            .await;
        assert_eq!(sub2.status_code(), 200, "{}", sub2.text());
        let subs_list = json_body(&sub2.text())["data"].as_array().unwrap().clone();
        assert_eq!(subs_list.len(), 2);

        let global_prefs = request
            .get("/api/v1/me/notification-preferences")
            .with_session(&user_sess)
            .await;
        assert_eq!(global_prefs.status_code(), 200, "{}", global_prefs.text());

        let del_tag = request
            .delete("/api/v1/me/notification-preferences/subscriptions/tag:rust")
            .with_session(&user_sess)
            .await;
        assert_eq!(del_tag.status_code(), 204, "{}", del_tag.text());

        // 5. Public `.ics` calendar feed (`F36`) returns valid VCALENDAR without leaking online_url.
        let pub_ics = request
            .get("/api/v1/events/feed.ics?series=da-nang-cloud")
            .await;
        assert_eq!(pub_ics.status_code(), 200, "{}", pub_ics.text());
        assert!(pub_ics
            .header(header::CONTENT_TYPE)
            .to_str()
            .unwrap()
            .starts_with("text/calendar"));
        let pub_text = pub_ics.text();
        assert!(pub_text.contains("BEGIN:VCALENDAR"));
        assert!(pub_text.contains("Serverless Da Nang Night"));
        assert!(!pub_text.contains("secret-meet.example.test"));

        // 6. Personal `.ics` calendar feed rotation & access (`F36`).
        let meta0 = request
            .get("/api/v1/me/calendar-feed")
            .with_session(&user_sess)
            .await;
        assert_eq!(meta0.status_code(), 200);
        assert_eq!(json_body(&meta0.text())["has_token"], false);

        let rot1 = request
            .post("/api/v1/me/calendar-feed/rotate")
            .with_session(&user_sess)
            .await;
        assert_eq!(rot1.status_code(), 200, "{}", rot1.text());
        let rot1_json = json_body(&rot1.text());
        assert_eq!(rot1_json["has_token"], true);
        let feed_url1 = rot1_json["feed_url"].as_str().unwrap();
        let token_path1 = format!(
            "/api/v1/calendar/me/{}",
            feed_url1.split("/api/v1/calendar/me/").nth(1).unwrap()
        );

        let personal1 = request.get(&token_path1).await;
        assert_eq!(personal1.status_code(), 200, "{}", personal1.text());
        assert!(personal1.text().contains("BEGIN:VCALENDAR"));

        // Rotate again -> old token must return 404.
        let rot2 = request
            .post("/api/v1/me/calendar-feed/rotate")
            .with_session(&user_sess)
            .await;
        assert_eq!(rot2.status_code(), 200);
        let old_feed = request.get(&token_path1).await;
        assert_eq!(old_feed.status_code(), 404);
    })
    .await;
}
