//! Phase 6 WS-D app fixes (docs/security-review.md): SEC-02 password-change lockout, SEC-03
//! control characters, SEC-05 page bound, SEC-06 log hygiene.

use event_platform::app::App;
use loco_rs::testing::prelude::*;
use serde_json::{json, Value};
use serial_test::serial;

use crate::support::{
    by_email, create_admin, create_speaker, create_user, log_capture, login, reload,
    valid_application, valid_event_body, TEST_PASSWORD,
};

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

// ---------------------------------------------------------------------------------------------
// SEC-02
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn wrong_current_password_counts_as_a_failed_login_and_locks_the_account() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "oracle@example.com", TEST_PASSWORD, true).await;
        let token = login(&request, "oracle@example.com", TEST_PASSWORD).await;
        let change = |current: &'static str| {
            let request = &request;
            let token = token.clone();
            async move {
                request
                    .post("/api/v1/me/password")
                    .authorization_bearer(&token)
                    .json(&json!({"current_password": current, "new_password": "a long new passphrase"}))
                    .await
            }
        };

        for _ in 0..5 {
            let wrong = change("not my password").await;
            assert_eq!(wrong.status_code(), 401);
            assert_eq!(json_body(&wrong.text())["error"], "invalid_credentials");
        }
        let locked = reload(&ctx, user.id).await;
        assert!(locked.locked_until.is_some(), "5 failures must lock the account");

        // The sixth call has the right password but the account is locked: same 401, nothing
        // changes (and no Argon2 verification runs).
        let sixth = change(TEST_PASSWORD).await;
        assert_eq!(sixth.status_code(), 401);
        assert_eq!(json_body(&sixth.text())["error"], "invalid_credentials");
        let after = reload(&ctx, user.id).await;
        assert_eq!(after.password, user.password, "password must be unchanged");
        assert_eq!(after.token_version, user.token_version);

        // /auth/login is locked too, with the correct password.
        let login_response = request
            .post("/api/v1/auth/login")
            .json(&json!({"email": "oracle@example.com", "password": TEST_PASSWORD}))
            .await;
        assert_eq!(login_response.status_code(), 401);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn failures_below_the_limit_do_not_lock_and_a_good_change_still_works() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "fewer@example.com", TEST_PASSWORD, true).await;
        let token = login(&request, "fewer@example.com", TEST_PASSWORD).await;
        for _ in 0..2 {
            let wrong = request
                .post("/api/v1/me/password")
                .authorization_bearer(&token)
                .json(&json!({"current_password": "nope nope nope", "new_password": "a long new passphrase"}))
                .await;
            assert_eq!(wrong.status_code(), 401);
        }
        let mid = reload(&ctx, user.id).await;
        assert_eq!(mid.failed_login_attempts, 2);
        assert!(mid.locked_until.is_none());
        let ok = request
            .post("/api/v1/me/password")
            .authorization_bearer(&token)
            .json(&json!({"current_password": TEST_PASSWORD, "new_password": "a long new passphrase"}))
            .await;
        assert_eq!(ok.status_code(), 200);
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// SEC-03
// ---------------------------------------------------------------------------------------------

fn assert_nul_rejected(status: u16, text: &str, field: &str, what: &str) {
    assert_eq!(status, 400, "{what}: {text}");
    let body = json_body(text);
    assert_eq!(body["error"], "validation_failed", "{what}: {text}");
    assert_eq!(
        body["errors"][field][0]["code"], "contains_nul",
        "{what}: {text}"
    );
}

#[tokio::test]
#[serial]
async fn nul_in_free_text_is_validation_failed_not_500() {
    request::<App, _, _>(|request, ctx| async move {
        create_user(&ctx, "nul@example.com", TEST_PASSWORD, true).await;
        let user_token = login(&request, "nul@example.com", TEST_PASSWORD).await;
        create_speaker(&ctx, "nulspeaker@example.com").await;
        let speaker_token = login(&request, "nulspeaker@example.com", TEST_PASSWORD).await;
        create_admin(&ctx, "nuladmin@example.com").await;
        let admin_token = login(&request, "nuladmin@example.com", TEST_PASSWORD).await;
        let fake_id = "00000000-0000-4000-8000-000000000000";

        // (what, method, path, token, body, expected field)
        type Case = (
            String,
            &'static str,
            String,
            Option<String>,
            Value,
            &'static str,
        );
        let mut cases: Vec<Case> = vec![
            (
                "register name".into(),
                "POST",
                "/api/v1/auth/register".into(),
                None,
                json!({"email": "n1@example.com", "password": TEST_PASSWORD, "name": "ab\u{0}cd"}),
                "name",
            ),
            (
                "login email".into(),
                "POST",
                "/api/v1/auth/login".into(),
                None,
                json!({"email": "a\u{0}b@example.com", "password": "x"}),
                "email",
            ),
            (
                "me name".into(),
                "PATCH",
                "/api/v1/me".into(),
                Some(user_token.clone()),
                json!({"name": "ab\u{0}cd"}),
                "name",
            ),
            (
                "profile bio".into(),
                "PATCH",
                "/api/v1/me/speaker-profile".into(),
                Some(speaker_token.clone()),
                json!({"bio": "x\u{0}y"}),
                "bio",
            ),
            (
                "profile expertise item".into(),
                "PATCH",
                "/api/v1/me/speaker-profile".into(),
                Some(speaker_token.clone()),
                json!({"expertise": ["Rust", "Po\u{0}stgres"]}),
                "expertise",
            ),
            (
                "admin reject note".into(),
                "POST",
                format!("/api/v1/admin/speaker-applications/{fake_id}/reject"),
                Some(admin_token.clone()),
                json!({"note": "n\u{0}ote"}),
                "note",
            ),
            (
                "admin approve note".into(),
                "POST",
                format!("/api/v1/admin/speaker-applications/{fake_id}/approve"),
                Some(admin_token.clone()),
                json!({"note": "n\u{0}ote"}),
                "note",
            ),
            (
                "admin suspend reason".into(),
                "POST",
                format!("/api/v1/admin/users/{fake_id}/suspend"),
                Some(admin_token.clone()),
                json!({"reason": "r\u{0}eason"}),
                "reason",
            ),
            (
                "admin revoke reason".into(),
                "POST",
                format!("/api/v1/admin/users/{fake_id}/revoke-speaker"),
                Some(admin_token.clone()),
                json!({"reason": "r\u{0}eason"}),
                "reason",
            ),
            (
                "event cancel reason".into(),
                "POST",
                format!("/api/v1/events/{fake_id}/cancel"),
                Some(admin_token.clone()),
                json!({"reason": "r\u{0}eason"}),
                "reason",
            ),
        ];
        for field in ["headline", "bio", "motivation"] {
            let mut body = valid_application();
            body[field] = json!("ab\u{0}cd ab\u{0}cd");
            cases.push((
                format!("application {field}"),
                "POST",
                "/api/v1/me/speaker-applications".into(),
                Some(user_token.clone()),
                body,
                field,
            ));
        }
        let mut body = valid_application();
        body["expertise"] = json!(["Rust", "Po\u{0}stgres"]);
        cases.push((
            "application expertise item".into(),
            "POST",
            "/api/v1/me/speaker-applications".into(),
            Some(user_token.clone()),
            body,
            "expertise",
        ));
        let mut body = valid_application();
        body["links"] = json!([{"label": "Bl\u{0}og", "url": "https://lan.dev"}]);
        cases.push((
            "application link label".into(),
            "POST",
            "/api/v1/me/speaker-applications".into(),
            Some(user_token.clone()),
            body,
            "label",
        ));
        type Mutator = Box<dyn Fn(&mut Value)>;
        let mutators: Vec<(&str, Mutator)> = vec![
            ("title", Box::new(|b| b["title"] = json!("Ti\u{0}tle here"))),
            (
                "description",
                Box::new(|b| b["description"] = json!("de\u{0}sc")),
            ),
            (
                "venue_name",
                Box::new(|b| b["location"]["venue_name"] = json!("Ro\u{0}om")),
            ),
            (
                "venue_address",
                Box::new(|b| b["location"]["venue_address"] = json!("Ma\u{0}in")),
            ),
        ];
        for (what, mutate) in &mutators {
            let mut body = valid_event_body();
            mutate(&mut body);
            cases.push((
                format!("event create {what}"),
                "POST",
                "/api/v1/events".into(),
                Some(speaker_token.clone()),
                body,
                *what,
            ));
            let mut patch = json!({});
            match *what {
                "title" => patch["title"] = json!("Ti\u{0}tle here"),
                "description" => patch["description"] = json!("de\u{0}sc"),
                "venue_name" => {
                    patch["location"] = json!({"type": "in_person", "venue_name": "Ro\u{0}om"})
                }
                _ => patch["location"] = json!({"type": "in_person", "venue_address": "Ma\u{0}in"}),
            }
            cases.push((
                format!("event patch {what}"),
                "PATCH",
                format!("/api/v1/events/{fake_id}"),
                Some(speaker_token.clone()),
                patch,
                *what,
            ));
        }

        for (what, method, path, token, body, field) in cases {
            let mut req = match method {
                "POST" => request.post(&path),
                _ => request.patch(&path),
            };
            if let Some(t) = &token {
                req = req.authorization_bearer(t);
            }
            let response = req.json(&body).await;
            assert_nul_rejected(
                response.status_code().as_u16(),
                &response.text(),
                field,
                &what,
            );
        }

        // Query: the `q` search term (admin users list).
        let response = request
            .get("/api/v1/admin/users?q=ab%00cd")
            .authorization_bearer(&admin_token)
            .await;
        assert_nul_rejected(
            response.status_code().as_u16(),
            &response.text(),
            "q",
            "admin q",
        );
        let response = request.get("/api/v1/events?q=ab%00cd").await;
        assert_nul_rejected(
            response.status_code().as_u16(),
            &response.text(),
            "q",
            "events q",
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn control_characters_are_stripped_and_newlines_kept_in_multiline_fields() {
    request::<App, _, _>(|request, ctx| async move {
        let response = request
            .post("/api/v1/auth/register")
            .json(&json!({
                "email": "ctrl@example.com",
                "password": TEST_PASSWORD,
                "name": "Lan,\r\n\r\nSECURITY\u{1b}[31m ALERT\t"
            }))
            .await;
        assert_eq!(response.status_code(), 202);
        let stored = by_email(&ctx, "ctrl@example.com").await;
        assert_eq!(stored.name, "Lan,SECURITY[31m ALERT");
        assert!(!stored.name.chars().any(char::is_control));

        create_speaker(&ctx, "multi@example.com").await;
        let token = login(&request, "multi@example.com", TEST_PASSWORD).await;
        let mut body = valid_event_body();
        body["title"] = json!("Two\nlines\r\ntitle");
        body["description"] = json!("line one\r\nline two\rthree\u{7}\nfour");
        let created = request
            .post("/api/v1/events")
            .authorization_bearer(&token)
            .json(&body)
            .await;
        assert_eq!(created.status_code(), 201, "{}", created.text());
        let event = json_body(&created.text());
        assert_eq!(event["title"], "Twolinestitle");
        assert_eq!(event["description"], "line one\nline twothree\nfour");
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// SEC-05
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn huge_page_is_validation_failed_not_a_panic() {
    request::<App, _, _>(|request, _ctx| async move {
        for page in ["9223372036854775807", "18446744073709551615", "1000001"] {
            let response = request
                .get(&format!("/api/v1/events?page={page}&page_size=100"))
                .await;
            assert_eq!(response.status_code(), 400, "page={page}");
            let body = json_body(&response.text());
            assert_eq!(body["error"], "validation_failed");
            assert_eq!(body["errors"]["page"][0]["code"], "range");
        }
        let edge = request
            .get("/api/v1/events?page=1000000&page_size=100")
            .await;
        assert_eq!(edge.status_code(), 200);
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// SEC-06
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn request_log_has_the_path_but_no_query_string_and_no_user_agent() {
    request::<App, _, _>(|request, _ctx| async move {
        log_capture::start();
        let response = request
            .get("/api/v1/events?page=abc&token=SECRETMARKER123")
            .add_header("user-agent", "UAMARKER/9.9 (test)")
            .add_header("x-request-id", "corr-sec06")
            .await;
        let logs = log_capture::stop();
        assert_eq!(response.status_code(), 400);
        assert!(
            logs.contains("http.path=/api/v1/events"),
            "request span missing: {logs}"
        );
        assert!(logs.contains("corr-sec06"), "request_id lost: {logs}");
        assert!(
            !logs.contains("SECRETMARKER123"),
            "query string logged: {logs}"
        );
        assert!(!logs.contains("UAMARKER"), "user agent logged: {logs}");
    })
    .await;
}
