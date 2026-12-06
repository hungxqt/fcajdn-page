//! Endpoints #11 to #13 and the signup opt-in (design 8.4, 7.2, 10.6, TC-AUTH-05).

use axum::{
    body::Bytes,
    http::{header, Method},
};
use event_platform::{
    app::App,
    models::_entities::{notification_preferences, users},
    services::unsubscribe_tokens,
    settings::AppSettings,
};
use loco_rs::{app::AppContext, testing::prelude::*, TestServer};
use sea_orm::{ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter};
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

use crate::support::{
    by_email, create_user, execute, fetch_guest_csrf, log_capture, login, TestRequestSessionExt,
    TestSession, TEST_PASSWORD,
};

const PREFS: &str = "/api/v1/me/notification-preferences";
const UNSUBSCRIBE: &str = "/api/v1/notification-preferences/unsubscribe";
const UNSUBSCRIBE_ONE_CLICK: &str = "/api/v1/notification-preferences/unsubscribe-one-click";
const REGISTER: &str = "/api/v1/auth/register";

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

async fn user_token(
    request: &TestServer,
    ctx: &AppContext,
    email: &str,
) -> (users::Model, TestSession) {
    let user = create_user(ctx, email, TEST_PASSWORD, true).await;
    let token = login(request, email, TEST_PASSWORD).await;
    (user, token)
}

async fn get_prefs(request: &TestServer, token: &TestSession) -> (u16, Value) {
    let r = request.get(PREFS).with_session(token).await;
    (r.status_code().as_u16(), json_body(&r.text()))
}

async fn put_prefs(request: &TestServer, token: &TestSession, body: &Value) -> (u16, Value) {
    let r = request.put(PREFS).with_session(token).json(body).await;
    (r.status_code().as_u16(), json_body(&r.text()))
}

async fn unsubscribe(request: &TestServer, body: &Value) -> (u16, Value) {
    let guest = fetch_guest_csrf(request).await;
    let r = request
        .post(UNSUBSCRIBE)
        .with_guest_csrf(&guest)
        .json(body)
        .await;
    (r.status_code().as_u16(), json_body(&r.text()))
}

async fn rows(ctx: &AppContext, user_id: i64) -> Vec<notification_preferences::Model> {
    notification_preferences::Entity::find()
        .filter(notification_preferences::Column::UserId.eq(user_id))
        .all(&ctx.db)
        .await
        .unwrap()
}

fn secret(ctx: &AppContext) -> String {
    AppSettings::get(ctx)
        .unwrap()
        .notifications
        .unsubscribe_token_secret
        .expose()
        .to_string()
}

fn enable(enabled: bool) -> Value {
    json!({"preferences": [{"type": "event_published", "email_enabled": enabled}]})
}

// ---------------------------------------------------------------------------------------------
// signup storage (N9, TC-AUTH-05)
// ---------------------------------------------------------------------------------------------

async fn register(request: &TestServer, email: &str, extra: Value) -> (u16, Value) {
    let mut body = json!({"email": email, "password": TEST_PASSWORD, "name": "Lan Nguyen"});
    if let (Some(obj), Some(more)) = (body.as_object_mut(), extra.as_object()) {
        obj.extend(more.clone());
    }
    let guest = fetch_guest_csrf(request).await;
    let r = request
        .post(REGISTER)
        .with_guest_csrf(&guest)
        .json(&body)
        .await;
    (r.status_code().as_u16(), json_body(&r.text()))
}

#[tokio::test]
#[serial]
async fn signup_with_opt_in_stores_an_enabled_preference() {
    request::<App, _, _>(|request, ctx| async move {
        let (status, _) = register(
            &request,
            "optin@example.com",
            json!({"subscribe_event_announcements": true}),
        )
        .await;
        assert_eq!(status, 202);
        let user = by_email(&ctx, "optin@example.com").await;
        let stored = rows(&ctx, user.id).await;
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].notification_type, "event_published");
        assert!(stored[0].email_enabled);
        assert!(stored[0].consented_at.is_some());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn signup_without_opt_in_stores_no_row_and_the_response_is_identical() {
    request::<App, _, _>(|request, ctx| async move {
        let yes = register(
            &request,
            "same-yes@example.com",
            json!({"subscribe_event_announcements": true}),
        )
        .await;
        let no = register(
            &request,
            "same-no@example.com",
            json!({"subscribe_event_announcements": false}),
        )
        .await;
        let omitted = register(&request, "same-omit@example.com", json!({})).await;
        assert_eq!(
            yes, no,
            "TC-AUTH-05: the response must not reveal the choice"
        );
        assert_eq!(no, omitted);
        for email in ["same-no@example.com", "same-omit@example.com"] {
            let user = by_email(&ctx, email).await;
            assert!(rows(&ctx, user.id).await.is_empty(), "{email}");
        }
        let user = by_email(&ctx, "same-yes@example.com").await;
        assert_eq!(rows(&ctx, user.id).await.len(), 1);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn signup_of_an_existing_email_changes_no_preference() {
    request::<App, _, _>(|request, ctx| async move {
        let existing = create_user(&ctx, "taken@example.com", TEST_PASSWORD, true).await;
        let existing_email = register(
            &request,
            "taken@example.com",
            json!({"subscribe_event_announcements": true}),
        )
        .await;
        let new_email = register(
            &request,
            "fresh@example.com",
            json!({"subscribe_event_announcements": true}),
        )
        .await;
        assert_eq!(existing_email.0, 202);
        assert_eq!(
            existing_email, new_email,
            "TC-AUTH-05: an existing email must answer exactly like a new one"
        );
        assert!(rows(&ctx, existing.id).await.is_empty());
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// #11 GET
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn get_requires_authentication() {
    request::<App, _, _>(|request, _ctx| async move {
        let guest = fetch_guest_csrf(&request).await;
        let r = request.get(PREFS).await;
        assert_eq!(r.status_code().as_u16(), 401);
        let r = request
            .put(PREFS)
            .with_guest_csrf(&guest)
            .json(&enable(true))
            .await;
        assert_eq!(r.status_code().as_u16(), 401);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn get_lists_every_type_with_defaults_where_there_is_no_row() {
    request::<App, _, _>(|request, ctx| async move {
        let (user, token) = user_token(&request, &ctx, "fresh@example.com").await;
        let (status, body) = get_prefs(&request, &token).await;
        assert_eq!(status, 200);
        assert_eq!(
            body,
            json!({"data": [
                {"type": "event_published", "email_enabled": false, "consented_at": null},
                {"type": "post_event_followup", "email_enabled": true, "consented_at": null},
                {"type": "volunteer_updates", "email_enabled": true, "consented_at": null},
                {"type": "topic_request_status_changed", "email_enabled": true, "consented_at": null}
            ]})
        );
        assert!(
            rows(&ctx, user.id).await.is_empty(),
            "GET must not create rows"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn get_shows_the_stored_row_and_only_my_own() {
    request::<App, _, _>(|request, ctx| async move {
        let (user, token) = user_token(&request, &ctx, "mine@example.com").await;
        let other = create_user(&ctx, "other@example.com", TEST_PASSWORD, true).await;
        execute(
            &ctx,
            "INSERT INTO notification_preferences (user_id, notification_type, email_enabled, consented_at) \
             VALUES ($1, 'event_published', true, '2026-01-02 03:04:05+00')",
            vec![user.id.into()],
        )
        .await;
        execute(
            &ctx,
            "INSERT INTO notification_preferences (user_id, notification_type, email_enabled) \
             VALUES ($1, 'event_published', false)",
            vec![other.id.into()],
        )
        .await;
        let (status, body) = get_prefs(&request, &token).await;
        assert_eq!(status, 200);
        assert_eq!(
            body["data"][0],
            json!({"type": "event_published", "email_enabled": true,
                   "consented_at": "2026-01-02T03:04:05Z"})
        );
        assert_eq!(body["data"].as_array().unwrap().len(), 4);
        assert_eq!(
            body["data"][1],
            json!({"type": "post_event_followup", "email_enabled": true, "consented_at": null})
        );
        assert_eq!(
            body["data"][2],
            json!({"type": "volunteer_updates", "email_enabled": true, "consented_at": null})
        );
        assert_eq!(
            body["data"][3],
            json!({"type": "topic_request_status_changed", "email_enabled": true, "consented_at": null})
        );
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// #12 PUT
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn put_enables_returns_the_full_list_and_stamps_consent_once() {
    request::<App, _, _>(|request, ctx| async move {
        let (user, token) = user_token(&request, &ctx, "enable@example.com").await;

        let (status, body) = put_prefs(&request, &token, &enable(true)).await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(body["data"].as_array().unwrap().len(), 4);
        assert_eq!(body["data"][0]["type"], "event_published");
        assert_eq!(body["data"][0]["email_enabled"], true);
        assert!(body["data"][0]["consented_at"].is_string());
        let first = rows(&ctx, user.id).await.remove(0);
        assert!(first.email_enabled);
        let consented = first.consented_at.expect("consented_at");

        // Enabling again changes nothing (idempotent PUT): consent time is not moved.
        let (status, again) = put_prefs(&request, &token, &enable(true)).await;
        assert_eq!(status, 200);
        assert_eq!(again, body);
        assert_eq!(rows(&ctx, user.id).await[0].consented_at, Some(consented));

        // Disabling keeps the time of the last opt-in.
        let (status, off) = put_prefs(&request, &token, &enable(false)).await;
        assert_eq!(status, 200);
        assert_eq!(off["data"][0]["email_enabled"], false);
        assert_eq!(
            off["data"][0]["consented_at"],
            body["data"][0]["consented_at"]
        );
        let disabled = rows(&ctx, user.id).await.remove(0);
        assert!(!disabled.email_enabled);
        assert_eq!(disabled.consented_at, Some(consented));

        // Turning it on again is a new consent.
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        let (status, _) = put_prefs(&request, &token, &enable(true)).await;
        assert_eq!(status, 200);
        let renewed = rows(&ctx, user.id).await.remove(0);
        assert!(renewed.email_enabled);
        assert!(renewed.consented_at.unwrap() > consented);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn put_false_without_a_row_creates_a_disabled_row_without_consent() {
    request::<App, _, _>(|request, ctx| async move {
        let (user, token) = user_token(&request, &ctx, "offfirst@example.com").await;
        let (status, body) = put_prefs(&request, &token, &enable(false)).await;
        assert_eq!(status, 200);
        assert_eq!(
            body["data"][0],
            json!({"type": "event_published", "email_enabled": false, "consented_at": null})
        );
        let stored = rows(&ctx, user.id).await;
        assert_eq!(stored.len(), 1);
        assert!(!stored[0].email_enabled && stored[0].consented_at.is_none());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn put_empty_list_is_200_and_changes_nothing() {
    request::<App, _, _>(|request, ctx| async move {
        let (user, token) = user_token(&request, &ctx, "empty@example.com").await;
        let (status, body) = put_prefs(&request, &token, &json!({"preferences": []})).await;
        assert_eq!(status, 200);
        assert_eq!(
            body["data"],
            json!([
                {"type": "event_published", "email_enabled": false, "consented_at": null},
                {"type": "post_event_followup", "email_enabled": true, "consented_at": null},
                {"type": "volunteer_updates", "email_enabled": true, "consented_at": null},
                {"type": "topic_request_status_changed", "email_enabled": true, "consented_at": null}
            ])
        );
        assert!(rows(&ctx, user.id).await.is_empty());

        // With an existing row it is returned untouched.
        put_prefs(&request, &token, &enable(true)).await;
        let before = rows(&ctx, user.id).await.remove(0);
        let (status, body) = put_prefs(&request, &token, &json!({"preferences": []})).await;
        assert_eq!(status, 200);
        assert_eq!(body["data"][0]["email_enabled"], true);
        assert_eq!(rows(&ctx, user.id).await.remove(0), before);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn put_rejects_an_unknown_type_and_applies_nothing() {
    request::<App, _, _>(|request, ctx| async move {
        let (user, token) = user_token(&request, &ctx, "unknown@example.com").await;
        let body = json!({"preferences": [
            {"type": "event_published", "email_enabled": true},
            {"type": "newsletter", "email_enabled": true}
        ]});
        let (status, err) = put_prefs(&request, &token, &body).await;
        assert_eq!(status, 400, "{err}");
        assert_eq!(err["error"], "validation_failed");
        assert_eq!(err["errors"]["type"][0]["code"], "unknown_type");
        assert!(rows(&ctx, user.id).await.is_empty(), "all or nothing");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn put_rejects_a_duplicate_type_and_applies_nothing() {
    request::<App, _, _>(|request, ctx| async move {
        let (user, token) = user_token(&request, &ctx, "dup@example.com").await;
        let body = json!({"preferences": [
            {"type": "event_published", "email_enabled": true},
            {"type": "event_published", "email_enabled": false}
        ]});
        let (status, err) = put_prefs(&request, &token, &body).await;
        assert_eq!(status, 400, "{err}");
        assert_eq!(err["error"], "validation_failed");
        assert_eq!(err["errors"]["type"][0]["code"], "duplicate_type");
        assert!(rows(&ctx, user.id).await.is_empty());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn put_missing_or_mistyped_fields_are_invalid_request() {
    request::<App, _, _>(|request, ctx| async move {
        let (user, token) = user_token(&request, &ctx, "shape@example.com").await;
        for body in [
            json!({}),
            json!({"preferences": null}),
            json!({"preferences": "event_published"}),
            json!({"preferences": [{"type": "event_published"}]}),
            json!({"preferences": [{"email_enabled": true}]}),
            json!({"preferences": [{"type": "event_published", "email_enabled": null}]}),
            json!({"preferences": [{"type": "event_published", "email_enabled": "yes"}]}),
            json!({"preferences": [{"type": null, "email_enabled": true}]}),
        ] {
            let (status, err) = put_prefs(&request, &token, &body).await;
            assert_eq!(status, 400, "{body}: {err}");
            assert_eq!(err["error"], "invalid_request", "{body}: {err}");
        }
        assert!(rows(&ctx, user.id).await.is_empty());
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// #13 unsubscribe
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn unsubscribe_disables_keeps_consent_and_is_idempotent() {
    request::<App, _, _>(|request, ctx| async move {
        let (user, token) = user_token(&request, &ctx, "unsub@example.com").await;
        put_prefs(&request, &token, &enable(true)).await;
        let consented = rows(&ctx, user.id).await[0].consented_at;
        assert!(consented.is_some());

        let link = unsubscribe_tokens::issue(&secret(&ctx), user.pid, "event_published");
        // The endpoint is public: no bearer token is sent.
        for _ in 0..2 {
            let (status, body) = unsubscribe(&request, &json!({"token": link})).await;
            assert_eq!(status, 200, "{body}");
            assert_eq!(
                body,
                json!({"type": "event_published", "email_enabled": false})
            );
            let stored = rows(&ctx, user.id).await;
            assert_eq!(stored.len(), 1);
            assert!(!stored[0].email_enabled);
            assert_eq!(stored[0].consented_at, consented, "consent time is kept");
        }
        // Visible through #11 as well.
        let (_, body) = get_prefs(&request, &token).await;
        assert_eq!(body["data"][0]["email_enabled"], false);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn unsubscribe_without_a_row_creates_a_disabled_row() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "norow@example.com", TEST_PASSWORD, true).await;
        let link = unsubscribe_tokens::issue(&secret(&ctx), user.pid, "event_published");
        let (status, body) = unsubscribe(&request, &json!({"token": link})).await;
        assert_eq!(status, 200, "{body}");
        let stored = rows(&ctx, user.id).await;
        assert_eq!(stored.len(), 1);
        assert!(!stored[0].email_enabled && stored[0].consented_at.is_none());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn unsubscribe_rejects_every_bad_token_with_invalid_token() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "badtok@example.com", TEST_PASSWORD, true).await;
        execute(
            &ctx,
            "INSERT INTO notification_preferences (user_id, notification_type, email_enabled, consented_at) \
             VALUES ($1, 'event_published', true, now())",
            vec![user.id.into()],
        )
        .await;
        let good = unsubscribe_tokens::issue(&secret(&ctx), user.pid, "event_published");
        let (payload, tag) = good.split_once('.').unwrap();
        let flipped = {
            let mut t = tag.to_string();
            let last = if t.ends_with('A') { 'B' } else { 'A' };
            t.pop();
            t.push(last);
            t
        };
        let cases = [
            ("tampered tag", format!("{payload}.{flipped}")),
            ("missing tag", payload.to_string()),
            ("empty", String::new()),
            ("garbage", "not a token".to_string()),
            ("two dots", format!("{good}.x")),
            ("oversized", "a".repeat(2000)),
            (
                "wrong secret",
                unsubscribe_tokens::issue("another-secret-another-secret-00", user.pid, "event_published"),
            ),
            (
                "type outside the catalogue",
                unsubscribe_tokens::issue(&secret(&ctx), user.pid, "newsletter"),
            ),
            (
                "unknown user",
                unsubscribe_tokens::issue(&secret(&ctx), Uuid::new_v4(), "event_published"),
            ),
        ];
        for (name, token) in cases {
            let (status, body) = unsubscribe(&request, &json!({"token": token})).await;
            assert_eq!(status, 400, "{name}: {body}");
            assert_eq!(body["error"], "invalid_token", "{name}: {body}");
            assert!(
                !body.to_string().contains(&token) || token.is_empty(),
                "{name}: the token is never echoed"
            );
        }
        // None of them changed anything.
        let stored = rows(&ctx, user.id).await;
        assert_eq!(stored.len(), 1);
        assert!(stored[0].email_enabled);
        let total = notification_preferences::Entity::find().count(&ctx.db).await.unwrap();
        assert_eq!(total, 1, "an unknown user gets no row");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn unsubscribe_without_a_token_field_is_invalid_request() {
    request::<App, _, _>(|request, _ctx| async move {
        for body in [json!({}), json!({"token": null}), json!({"token": 5})] {
            let (status, err) = unsubscribe(&request, &body).await;
            assert_eq!(status, 400, "{body}");
            assert_eq!(err["error"], "invalid_request", "{body}: {err}");
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn a_token_only_unsubscribes_its_own_user() {
    request::<App, _, _>(|request, ctx| async move {
        let a = create_user(&ctx, "tok-a@example.com", TEST_PASSWORD, true).await;
        let b = create_user(&ctx, "tok-b@example.com", TEST_PASSWORD, true).await;
        for id in [a.id, b.id] {
            execute(
                &ctx,
                "INSERT INTO notification_preferences (user_id, notification_type, email_enabled, consented_at) \
                 VALUES ($1, 'event_published', true, now())",
                vec![id.into()],
            )
            .await;
        }
        let link = unsubscribe_tokens::issue(&secret(&ctx), a.pid, "event_published");
        let (status, _) = unsubscribe(&request, &json!({"token": link})).await;
        assert_eq!(status, 200);
        assert!(!rows(&ctx, a.id).await[0].email_enabled);
        assert!(rows(&ctx, b.id).await[0].email_enabled);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn api112_one_click_form_urlencoded_and_charset_opt_out_idempotency_and_headers() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "oc-form@example.com", TEST_PASSWORD, true).await;
        execute(
            &ctx,
            "INSERT INTO notification_preferences (user_id, notification_type, email_enabled, consented_at) \
             VALUES ($1, 'event_published', true, now() - interval '1 day')",
            vec![user.id.into()],
        )
        .await;
        let before = rows(&ctx, user.id).await.pop().unwrap();
        let token = unsubscribe_tokens::issue(&secret(&ctx), user.pid, "event_published");

        // API-13 also emits Cache-Control: no-store.
        let guest = fetch_guest_csrf(&request).await;
        let r13 = request
            .post(UNSUBSCRIBE)
            .with_guest_csrf(&guest)
            .json(&json!({"token": token}))
            .await;
        assert_eq!(r13.status_code(), 200);
        assert_eq!(
            r13.headers()
                .get(header::CACHE_CONTROL)
                .and_then(|v| v.to_str().ok()),
            Some("no-store")
        );

        // Re-enable to exercise API-117 cleanly.
        execute(
            &ctx,
            "UPDATE notification_preferences SET email_enabled = true WHERE user_id = $1",
            vec![user.id.into()],
        )
        .await;

        let url = format!("{UNSUBSCRIBE_ONE_CLICK}?token={token}");
        let r1 = request
            .post(&url)
            .content_type("application/x-www-form-urlencoded; charset=utf-8")
            .bytes(Bytes::from_static(b"list-unsubscribe=One-Click&extra=ignored"))
            .await;
        assert_eq!(r1.status_code(), 200, "{}", r1.text());
        assert_eq!(
            r1.headers()
                .get(header::CACHE_CONTROL)
                .and_then(|v| v.to_str().ok()),
            Some("no-store")
        );
        assert_eq!(
            json_body(&r1.text()),
            json!({
                "type": "event_published",
                "email_enabled": false
            })
        );

        let after_first = rows(&ctx, user.id).await.pop().unwrap();
        assert!(!after_first.email_enabled);
        assert_eq!(after_first.consented_at, before.consented_at);

        // Idempotent repeat POST keeps email_enabled = false and consented_at unchanged.
        let r2 = request
            .post(&url)
            .content_type("application/x-www-form-urlencoded")
            .bytes(Bytes::from_static(b"List-Unsubscribe=One-Click"))
            .await;
        assert_eq!(r2.status_code(), 200, "{}", r2.text());
        assert_eq!(
            r2.headers()
                .get(header::CACHE_CONTROL)
                .and_then(|v| v.to_str().ok()),
            Some("no-store")
        );
        let after_second = rows(&ctx, user.id).await.pop().unwrap();
        assert!(!after_second.email_enabled);
        assert_eq!(after_second.consented_at, before.consented_at);
    })
    .await;
}

fn multipart_body(boundary: &str, parts: &[(&str, &str)]) -> Vec<u8> {
    let mut out = String::new();
    for (name, value) in parts {
        out.push_str(&format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
        ));
    }
    out.push_str(&format!("--{boundary}--\r\n"));
    out.into_bytes()
}

#[tokio::test]
#[serial]
async fn api112_one_click_multipart_accepts_up_to_8_parts_and_rejects_more() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "oc-mp@example.com", TEST_PASSWORD, true).await;
        execute(
            &ctx,
            "INSERT INTO notification_preferences (user_id, notification_type, email_enabled, consented_at) \
             VALUES ($1, 'event_published', true, now())",
            vec![user.id.into()],
        )
        .await;
        let token = unsubscribe_tokens::issue(&secret(&ctx), user.pid, "event_published");
        let url = format!("{UNSUBSCRIBE_ONE_CLICK}?token={token}");
        let boundary = "TESTBOUNDARY123";
        let ct = format!("multipart/form-data; boundary={boundary}");

        // 9 parts must be rejected with 400 invalid_request without mutating DB.
        let mut too_many = vec![("List-Unsubscribe", "One-Click")];
        for _ in 0..8 {
            too_many.push(("extra", "v"));
        }
        let r_many = request
            .post(&url)
            .content_type(&ct)
            .bytes(Bytes::from(multipart_body(boundary, &too_many)))
            .await;
        assert_eq!(r_many.status_code(), 400, "{}", r_many.text());
        assert_eq!(json_body(&r_many.text())["error"], "invalid_request");
        assert!(rows(&ctx, user.id).await[0].email_enabled);

        // 2 parts (<= 8) succeeds.
        let ok_body = multipart_body(
            boundary,
            &[("List-Unsubscribe", "One-Click"), ("other", "x")],
        );
        let r_ok = request
            .post(&url)
            .content_type(&ct)
            .bytes(Bytes::from(ok_body))
            .await;
        assert_eq!(r_ok.status_code(), 200, "{}", r_ok.text());
        assert_eq!(
            r_ok.headers()
                .get(header::CACHE_CONTROL)
                .and_then(|v| v.to_str().ok()),
            Some("no-store")
        );
        assert!(!rows(&ctx, user.id).await[0].email_enabled);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn api112_one_click_rejects_get_head_oversized_and_invalid_bodies_without_mutating() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "oc-rej@example.com", TEST_PASSWORD, true).await;
        execute(
            &ctx,
            "INSERT INTO notification_preferences (user_id, notification_type, email_enabled, consented_at) \
             VALUES ($1, 'event_published', true, now())",
            vec![user.id.into()],
        )
        .await;
        let token = unsubscribe_tokens::issue(&secret(&ctx), user.pid, "event_published");
        let url = format!("{UNSUBSCRIBE_ONE_CLICK}?token={token}");

        // GET and HEAD return 405 Method Not Allowed (scanners / pre-fetchers never opt out users).
        let r_get = request.get(&url).await;
        assert_eq!(r_get.status_code(), 405);
        let r_head = request.method(Method::HEAD, &url).await;
        assert_eq!(r_head.status_code(), 405);

        // > 8192 bytes returns 413 payload_too_large.
        let mut oversized = b"List-Unsubscribe=One-Click&pad=".to_vec();
        oversized.resize(8193, b'a');
        let r_big = request
            .post(&url)
            .content_type("application/x-www-form-urlencoded")
            .bytes(Bytes::from(oversized))
            .await;
        assert_eq!(r_big.status_code(), 413, "{}", r_big.text());
        assert_eq!(json_body(&r_big.text())["error"], "payload_too_large");

        // Bad Content-Types / malformed or wrong bodies return 400 invalid_request.
        let r_json = request
            .post(&url)
            .json(&json!({"List-Unsubscribe": "One-Click"}))
            .await;
        assert_eq!(r_json.status_code(), 400);
        assert_eq!(json_body(&r_json.text())["error"], "invalid_request");

        for body in [
            b"".as_slice(),
            b"foo=bar",
            b"List-Unsubscribe=one-click",
            b"List-Unsubscribe=Two-Click",
        ] {
            let r_bad = request
                .post(&url)
                .content_type("application/x-www-form-urlencoded")
                .bytes(Bytes::copy_from_slice(body))
                .await;
            assert_eq!(r_bad.status_code(), 400, "{:?}: {}", body, r_bad.text());
            assert_eq!(json_body(&r_bad.text())["error"], "invalid_request");
        }

        // Missing ?token= query returns 400 invalid_request.
        let r_no_tok = request
            .post(UNSUBSCRIBE_ONE_CLICK)
            .content_type("application/x-www-form-urlencoded")
            .bytes(Bytes::from_static(b"List-Unsubscribe=One-Click"))
            .await;
        assert_eq!(r_no_tok.status_code(), 400);
        assert_eq!(json_body(&r_no_tok.text())["error"], "invalid_request");

        assert!(
            rows(&ctx, user.id).await[0].email_enabled,
            "rejected one-click probes must not opt the user out"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn api112_one_click_rejects_invalid_tokens_and_leaks_zero_tokens_in_logs_or_nginx() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "oc-tok@example.com", TEST_PASSWORD, true).await;
        execute(
            &ctx,
            "INSERT INTO notification_preferences (user_id, notification_type, email_enabled, consented_at) \
             VALUES ($1, 'event_published', true, now())",
            vec![user.id.into()],
        )
        .await;

        let valid = unsubscribe_tokens::issue(&secret(&ctx), user.pid, "event_published");
        let unknown_user = unsubscribe_tokens::issue(&secret(&ctx), Uuid::new_v4(), "event_published");
        let tampered = format!("{valid}x");
        let oversized = "a".repeat(600);

        for (label, tok) in [
            ("unknown_user", unknown_user),
            ("tampered", tampered),
            ("oversized", oversized),
            ("empty", String::new()),
        ] {
            let r = request
                .post(&format!("{UNSUBSCRIBE_ONE_CLICK}?token={tok}"))
                .content_type("application/x-www-form-urlencoded")
                .bytes(Bytes::from_static(b"List-Unsubscribe=One-Click"))
                .await;
            assert_eq!(r.status_code(), 400, "{label}: {}", r.text());
            assert_eq!(json_body(&r.text())["error"], "invalid_token", "{label}");
        }
        assert!(rows(&ctx, user.id).await[0].email_enabled);

        // TRACE logging never records the ?token= credential.
        log_capture::start();
        let r_ok = request
            .post(&format!("{UNSUBSCRIBE_ONE_CLICK}?token={valid}"))
            .content_type("application/x-www-form-urlencoded")
            .bytes(Bytes::from_static(b"List-Unsubscribe=One-Click"))
            .await;
        let logs = log_capture::stop();
        assert_eq!(r_ok.status_code(), 200);
        assert!(
            !logs.contains(&valid),
            "TRACE logs leaked one-click unsubscribe token"
        );

        // Static security regression: nginx access logs use $uri, never $request_uri or $args.
        let nginx_tpl = include_str!("../../deploy/nginx/nginx.conf.template");
        for line in nginx_tpl
            .lines()
            .filter(|l| l.trim_start().starts_with("log_format") || l.contains("$uri"))
        {
            assert!(!line.contains("$request_uri"), "{line}");
            assert!(!line.contains("$args"), "{line}");
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn post_event_followup_defaults_enabled_and_supports_opt_out_and_unsubscribe() {
    request::<App, _, _>(|request, ctx| async move {
        let (user, token) = user_token(&request, &ctx, "followup-pref@example.com").await;

        // Default catalogue includes post_event_followup as opt-out (enabled = true) without a DB row.
        let (status, initial) = get_prefs(&request, &token).await;
        assert_eq!(status, 200);
        assert_eq!(
            initial["data"][1],
            json!({"type": "post_event_followup", "email_enabled": true, "consented_at": null})
        );

        // User disables post_event_followup via PUT.
        let (status, updated) = put_prefs(
            &request,
            &token,
            &json!({"preferences": [{"type": "post_event_followup", "email_enabled": false}]}),
        )
        .await;
        assert_eq!(status, 200, "{updated}");
        assert_eq!(updated["data"][1]["email_enabled"], false);

        // User re-enables post_event_followup via PUT.
        let (status, reenabled) = put_prefs(
            &request,
            &token,
            &json!({"preferences": [{"type": "post_event_followup", "email_enabled": true}]}),
        )
        .await;
        assert_eq!(status, 200, "{reenabled}");
        assert_eq!(reenabled["data"][1]["email_enabled"], true);

        // One-click unsubscribe token for post_event_followup disables it idempotently.
        let token_one_click =
            unsubscribe_tokens::issue(&secret(&ctx), user.pid, "post_event_followup");
        let url_one_click =
            format!("/api/v1/notification-preferences/unsubscribe-one-click?token={token_one_click}");
        let r_one = request
            .post(&url_one_click)
            .content_type("application/x-www-form-urlencoded; charset=utf-8")
            .bytes(Bytes::from_static(b"List-Unsubscribe=One-Click"))
            .await;
        assert_eq!(r_one.status_code(), 200, "{}", r_one.text());

        let (status, after_unsub) = get_prefs(&request, &token).await;
        assert_eq!(status, 200);
        assert_eq!(after_unsub["data"][1]["email_enabled"], false);

        // Standard unsubscribe endpoint with post_event_followup token is also idempotent.
        let (st_unsub, body_unsub) = unsubscribe(
            &request,
            &json!({"token": unsubscribe_tokens::issue(&secret(&ctx), user.pid, "post_event_followup")}),
        )
        .await;
        assert_eq!(st_unsub, 200, "{body_unsub}");
        assert_eq!(body_unsub["type"], "post_event_followup");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn volunteer_updates_defaults_enabled_and_supports_opt_out_and_unsubscribe() {
    request::<App, _, _>(|request, ctx| async move {
        let (user, token) = user_token(&request, &ctx, "volunteer-pref@example.com").await;

        let (status, initial) = get_prefs(&request, &token).await;
        assert_eq!(status, 200);
        assert_eq!(
            initial["data"][2],
            json!({"type": "volunteer_updates", "email_enabled": true, "consented_at": null})
        );

        let (status, updated) = put_prefs(
            &request,
            &token,
            &json!({"preferences": [{"type": "volunteer_updates", "email_enabled": false}]}),
        )
        .await;
        assert_eq!(status, 200, "{updated}");
        assert_eq!(updated["data"][2]["email_enabled"], false);

        let (status, reenabled) = put_prefs(
            &request,
            &token,
            &json!({"preferences": [{"type": "volunteer_updates", "email_enabled": true}]}),
        )
        .await;
        assert_eq!(status, 200, "{reenabled}");
        assert_eq!(reenabled["data"][2]["email_enabled"], true);

        let token_one_click =
            unsubscribe_tokens::issue(&secret(&ctx), user.pid, "volunteer_updates");
        let url_one_click =
            format!("/api/v1/notification-preferences/unsubscribe-one-click?token={token_one_click}");
        let r_one = request
            .post(&url_one_click)
            .content_type("application/x-www-form-urlencoded; charset=utf-8")
            .bytes(Bytes::from_static(b"List-Unsubscribe=One-Click"))
            .await;
        assert_eq!(r_one.status_code(), 200, "{}", r_one.text());

        let (status, after_unsub) = get_prefs(&request, &token).await;
        assert_eq!(status, 200);
        assert_eq!(after_unsub["data"][2]["email_enabled"], false);

        let (st_unsub, body_unsub) = unsubscribe(
            &request,
            &json!({"token": unsubscribe_tokens::issue(&secret(&ctx), user.pid, "volunteer_updates")}),
        )
        .await;
        assert_eq!(st_unsub, 200, "{body_unsub}");
        assert_eq!(body_unsub["type"], "volunteer_updates");
    })
    .await;
}
