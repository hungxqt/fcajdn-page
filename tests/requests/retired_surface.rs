//! Task 10.A: the retired waitlist, capacity-adjustment and extra-slot routes answer 404, and no
//! live payload carries a retired key.

use event_platform::app::App;
use loco_rs::testing::prelude::*;
use serde_json::{json, Value};
use serial_test::serial;

use crate::support::{create_admin, create_user, insert_event, login, TEST_PASSWORD};

const RETIRED_KEYS: [&str; 8] = [
    "waitlist",
    "extra_slot",
    "extra_registered",
    "allocated_extra",
    "capacity_source",
    "queue_category",
    "priority_rank",
    "stalled_pending",
];

fn collect_keys(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (key, inner) in map {
                out.push(key.clone());
                collect_keys(inner, out);
            }
        }
        Value::Array(items) => items.iter().for_each(|item| collect_keys(item, out)),
        _ => {}
    }
}

fn assert_no_retired_keys(label: &str, body: &Value) {
    let mut keys = Vec::new();
    collect_keys(body, &mut keys);
    for key in keys {
        assert!(
            !RETIRED_KEYS.iter().any(|retired| key.contains(retired)),
            "{label} carries the retired key {key}"
        );
    }
}

#[tokio::test]
#[serial]
async fn retired_waitlist_capacity_and_extra_slot_routes_are_404() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "retired-admin@example.com").await;
        let admin_token = login(&request, "retired-admin@example.com", TEST_PASSWORD).await;
        create_user(&ctx, "retired-user@example.com", TEST_PASSWORD, true).await;
        let user_token = login(&request, "retired-user@example.com", TEST_PASSWORD).await;
        let event = insert_event(&ctx, admin.id, "published", &[]).await;
        let id = "00000000-0000-4000-8000-000000000001";

        let cases: Vec<(&str, String, Value)> = vec![
            (
                "POST",
                format!("/api/v1/events/{event}/waitlist"),
                json!({}),
            ),
            ("GET", "/api/v1/admin/waitlist".to_string(), Value::Null),
            (
                "POST",
                format!("/api/v1/admin/waitlist/{id}/promote"),
                json!({}),
            ),
            (
                "POST",
                format!("/api/v1/admin/waitlist/{id}/reject"),
                json!({}),
            ),
            (
                "GET",
                format!("/api/v1/admin/events/{event}/capacity"),
                Value::Null,
            ),
            (
                "PATCH",
                format!("/api/v1/admin/events/{event}/capacity"),
                json!({ "capacity": 5 }),
            ),
            (
                "GET",
                format!("/api/v1/admin/events/{event}/extra-slots"),
                Value::Null,
            ),
            (
                "POST",
                format!("/api/v1/admin/events/{event}/extra-slots"),
                json!({}),
            ),
            (
                "POST",
                format!("/api/v1/admin/events/{event}/waitlist/promote-next"),
                json!({}),
            ),
            (
                "POST",
                format!("/api/v1/admin/extra-slots/{id}/revoke"),
                json!({}),
            ),
        ];
        for (method, path, body) in cases {
            for token in [&admin_token, &user_token] {
                let builder = match method {
                    "GET" => request.get(&path),
                    "POST" => request.post(&path).json(&body),
                    "PATCH" => request.patch(&path).json(&body),
                    other => panic!("method {other}"),
                };
                let response = builder.authorization_bearer(token).await;
                assert_eq!(
                    response.status_code(),
                    404,
                    "{method} {path} must be retired: {}",
                    response.text()
                );
            }
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn live_payloads_carry_no_retired_key() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "payload-admin@example.com").await;
        let admin_token = login(&request, "payload-admin@example.com", TEST_PASSWORD).await;
        create_user(&ctx, "payload-user@example.com", TEST_PASSWORD, true).await;
        let user_token = login(&request, "payload-user@example.com", TEST_PASSWORD).await;
        // Capacity 1 and two applicants: the second stays pending on a full event.
        create_user(&ctx, "payload-second@example.com", TEST_PASSWORD, true).await;
        let second_token = login(&request, "payload-second@example.com", TEST_PASSWORD).await;
        let event = insert_event(&ctx, admin.id, "published", &[("capacity", "1")]).await;

        let mut registration_ids = Vec::new();
        for token in [&user_token, &second_token] {
            let response = request
                .post(&format!("/api/v1/events/{event}/registrations"))
                .authorization_bearer(token)
                .json(&json!({ "reason": "I want to learn practical cloud skills." }))
                .await;
            assert_eq!(response.status_code(), 201, "{}", response.text());
            let body: Value = serde_json::from_str(&response.text()).unwrap();
            assert_eq!(body["status"], "pending");
            assert_no_retired_keys("apply response", &body);
            registration_ids.push(body["id"].as_str().unwrap().to_string());
        }
        let approved = request
            .post(&format!(
                "/api/v1/admin/registrations/{}/approve",
                registration_ids[0]
            ))
            .authorization_bearer(&admin_token)
            .await;
        assert_eq!(approved.status_code(), 200, "{}", approved.text());

        let mut paths: Vec<(String, &str)> = vec![
            ("/api/v1/events".to_string(), "admin"),
            (format!("/api/v1/events/{event}"), "admin"),
            ("/api/v1/admin/events".to_string(), "admin"),
            (format!("/api/v1/admin/events/{event}"), "admin"),
            (
                format!("/api/v1/admin/events/{event}/registrations"),
                "admin",
            ),
            (
                format!("/api/v1/admin/events/{event}/finalize-preview"),
                "admin",
            ),
            ("/api/v1/admin/registrations".to_string(), "admin"),
            (
                "/api/v1/admin/registrations?status=registered".to_string(),
                "admin",
            ),
            (
                format!("/api/v1/admin/registrations/{}", registration_ids[1]),
                "admin",
            ),
            ("/api/v1/admin/participation-tracking".to_string(), "admin"),
            ("/api/v1/admin/ops/health".to_string(), "admin"),
            ("/api/v1/me/registrations".to_string(), "user"),
            (format!("/api/v1/events/{event}"), "user"),
            (format!("/api/v1/events/{event}"), "guest"),
        ];
        for (path, who) in paths.drain(..) {
            let mut builder = request.get(&path);
            match who {
                "admin" => builder = builder.authorization_bearer(&admin_token),
                "user" => builder = builder.authorization_bearer(&user_token),
                _ => {}
            }
            let response = builder.await;
            assert_eq!(response.status_code(), 200, "{path}: {}", response.text());
            let body: Value = serde_json::from_str(&response.text()).unwrap();
            assert_no_retired_keys(&format!("{who} GET {path}"), &body);
        }
    })
    .await;
}
