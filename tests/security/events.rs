//! Security of the event endpoints (design 7.10, 7.12, 11.13, OWASP API1 BOLA, API3 mass
//! assignment, API3 excessive data exposure): object-level access, ignored privileged input, no
//! echo of submitted text, no secrets or numeric ids in any view, and no `online_url` in lists.

use event_platform::{app::App, models::_entities::users};
use loco_rs::{app::AppContext, testing::prelude::*, TestServer};
use std::collections::BTreeSet;

use serde_json::{json, Value};
use serial_test::serial;

use crate::support::{
    create_admin, create_speaker, create_user, insert_event, login, row, valid_event_body,
    TEST_PASSWORD,
};

const BASE: &str = "/api/v1/events";
const ME: &str = "/api/v1/me/events";
const ADMIN_EVENTS: &str = "/api/v1/admin/events";
const ADMIN_USERS: &str = "/api/v1/admin/users";
const UNKNOWN: &str = "00000000-0000-4000-8000-000000000000";
const MARKER: &str = "SECRETTEXT";

struct Answer {
    status: u16,
    text: String,
}

impl Answer {
    fn json(&self) -> Value {
        serde_json::from_str(&self.text).unwrap_or_else(|e| panic!("not JSON ({e}): {}", self.text))
    }
}

async fn send(
    request: &TestServer,
    method: &str,
    path: &str,
    token: Option<&str>,
    body: Option<&Value>,
) -> Answer {
    let mut req = match method {
        "GET" => request.get(path),
        "POST" => request.post(path),
        "PATCH" => request.patch(path),
        "DELETE" => request.delete(path),
        other => panic!("method {other}"),
    };
    if let Some(token) = token {
        req = req.authorization_bearer(token);
    }
    if let Some(body) = body {
        req = req.json(body);
    }
    let response = req.await;
    Answer {
        status: response.status_code().as_u16(),
        text: response.text(),
    }
}

async fn user(request: &TestServer, ctx: &AppContext, email: &str) -> (users::Model, String) {
    let user = create_user(ctx, email, TEST_PASSWORD, true).await;
    (user, login(request, email, TEST_PASSWORD).await)
}

async fn speaker(request: &TestServer, ctx: &AppContext, email: &str) -> (users::Model, String) {
    let user = create_speaker(ctx, email).await;
    (user, login(request, email, TEST_PASSWORD).await)
}

async fn admin(request: &TestServer, ctx: &AppContext, email: &str) -> (users::Model, String) {
    let user = create_admin(ctx, email).await;
    (user, login(request, email, TEST_PASSWORD).await)
}

fn assert_marker_absent(answer: &Answer, what: &str) {
    assert!(
        !answer.text.to_lowercase().contains(&MARKER.to_lowercase()),
        "{what}: submitted text echoed in {}: {}",
        answer.status,
        answer.text
    );
}

// ---------------------------------------------------------------------------------------------
// BOLA
// ---------------------------------------------------------------------------------------------

/// Another speaker's draft, and a plain user's view of it, answer exactly like an unknown id on
/// every route: same status, same body. Nothing changes in the database.
#[tokio::test]
#[serial]
async fn a_foreign_draft_is_indistinguishable_from_a_missing_event() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, owner_token) = speaker(&request, &ctx, "owner@example.test").await;
        let (_, intruder_token) = speaker(&request, &ctx, "intruder@example.test").await;
        let (_, plain_token) = user(&request, &ctx, "plain@example.test").await;
        let pid = insert_event(&ctx, owner.id, Some(owner.id), "draft", &[]).await;
        let before = row(&ctx, &pid).await;

        let patch_body = json!({"title": "Hijacked title"});
        let cancel_body = json!({"reason": "Hijacked"});
        let routes: Vec<(&str, String, Option<&Value>)> = vec![
            ("GET", format!("{BASE}/{pid}"), None),
            ("PATCH", format!("{BASE}/{pid}"), Some(&patch_body)),
            ("DELETE", format!("{BASE}/{pid}"), None),
            ("POST", format!("{BASE}/{pid}/publish"), None),
            ("POST", format!("{BASE}/{pid}/cancel"), Some(&cancel_body)),
        ];
        // The owner can reach it (positive control).
        let own = send(
            &request,
            "GET",
            &format!("{BASE}/{pid}"),
            Some(&owner_token),
            None,
        )
        .await;
        assert_eq!(own.status, 200, "{}", own.text);

        // Every 404 body, over all routes, actors and unknown ids, must be one and the same.
        let mut bodies = BTreeSet::new();
        for (method, path, body) in &routes {
            let missing_path = path.replace(&pid, UNKNOWN);
            for (who, token) in [("speaker", &intruder_token), ("user", &plain_token)] {
                let foreign = send(&request, method, path, Some(token), *body).await;
                let missing = send(&request, method, &missing_path, Some(token), *body).await;
                assert_eq!(
                    foreign.status, 404,
                    "{who} {method} {path}: 404, not 403: {}",
                    foreign.text
                );
                assert_eq!(missing.status, 404, "{who} {method} {missing_path}");
                assert_eq!(
                    foreign.text, missing.text,
                    "{who} {method} {path}: same body as an unknown id"
                );
                assert_eq!(foreign.json()["error"], "not_found");
                bodies.insert(foreign.text.clone());
                bodies.insert(missing.text.clone());
            }
            // A guest cannot see a draft either (GET only; writes need a token).
            if *method == "GET" {
                let foreign = send(&request, method, path, None, None).await;
                let missing = send(&request, method, &missing_path, None, None).await;
                assert_eq!((foreign.status, &foreign.text), (404, &missing.text));
                bodies.insert(foreign.text.clone());
            }
        }
        assert_eq!(bodies.len(), 1, "one shared 404 body: {bodies:?}");
        assert_eq!(row(&ctx, &pid).await, before, "no write got through");
    })
    .await;
}

/// A published event of someone else is visible, so writes on it are 403 (never 404 and never a
/// change), with one shared body for every forbidden write.
#[tokio::test]
#[serial]
async fn a_foreign_published_event_is_forbidden_not_hidden() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, _) = speaker(&request, &ctx, "owner@example.test").await;
        let (_, intruder_token) = speaker(&request, &ctx, "intruder@example.test").await;
        let pid = insert_event(&ctx, owner.id, Some(owner.id), "published", &[]).await;
        let before = row(&ctx, &pid).await;

        let patch_body = json!({"title": "Hijacked title"});
        let cancel_body = json!({"reason": "Hijacked"});
        let mut bodies = BTreeSet::new();
        for (method, path, body) in [
            ("PATCH", format!("{BASE}/{pid}"), Some(&patch_body)),
            ("DELETE", format!("{BASE}/{pid}"), None),
            ("POST", format!("{BASE}/{pid}/publish"), None),
            ("POST", format!("{BASE}/{pid}/cancel"), Some(&cancel_body)),
        ] {
            let answer = send(&request, method, &path, Some(&intruder_token), body).await;
            assert_eq!(answer.status, 403, "{method} {path}: {}", answer.text);
            assert_eq!(answer.json()["error"], "forbidden");
            bodies.insert(answer.text.clone());
        }
        assert_eq!(bodies.len(), 1, "one shared 403 body: {bodies:?}");
        assert_eq!(row(&ctx, &pid).await, before);
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// mass assignment
// ---------------------------------------------------------------------------------------------

/// Privileged keys in a create body are ignored: the draft is created as a draft, with zero
/// registrations, no timestamps, the actor as creator and a server-made id.
#[tokio::test]
#[serial]
async fn privileged_fields_in_a_create_body_are_ignored() {
    request::<App, _, _>(|request, ctx| async move {
        let (lan, token) = speaker(&request, &ctx, "lan@example.test").await;
        let (boss, _) = admin(&request, &ctx, "boss@example.test").await;
        let forged_id = "11111111-1111-4111-8111-111111111111";

        let mut body = valid_event_body();
        let extra = json!({
            "status": "published",
            "registered_count": 40,
            "published_at": "2020-01-01T00:00:00Z",
            "cancelled_at": "2020-01-01T00:00:00Z",
            "completed_at": "2020-01-01T00:00:00Z",
            "cancellation_reason": "forged",
            "created_by": boss.pid.to_string(),
            "id": forged_id,
            "pid": forged_id,
        });
        body.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());

        let created = send(&request, "POST", BASE, Some(&token), Some(&body)).await;
        assert_eq!(created.status, 201, "{}", created.text);
        let view = created.json();
        let pid = view["id"].as_str().unwrap().to_string();
        assert_ne!(pid, forged_id);
        assert_eq!(view["status"], "draft");
        assert_eq!(view["registered_count"], 0);

        let stored = row(&ctx, &pid).await;
        assert_eq!(stored.status, "draft");
        assert_eq!(stored.registered_count, 0);
        assert!(stored.published_at.is_none());
        assert!(stored.cancelled_at.is_none());
        assert!(stored.completed_at.is_none());
        assert!(stored.cancellation_reason.is_none());
        assert_eq!(stored.created_by, lan.id, "created_by is the actor");
        assert_eq!(stored.speaker_id, Some(lan.id));
        assert_eq!(stored.pid.to_string(), pid);
        assert_ne!(stored.pid.to_string(), forged_id);
    })
    .await;
}

/// The same keys in a PATCH body change nothing, on a draft and on a published event.
#[tokio::test]
#[serial]
async fn privileged_fields_in_a_patch_body_are_ignored() {
    request::<App, _, _>(|request, ctx| async move {
        let (lan, token) = speaker(&request, &ctx, "lan@example.test").await;
        let (boss, _) = admin(&request, &ctx, "boss@example.test").await;
        let forged_id = "11111111-1111-4111-8111-111111111111";

        for status in ["draft", "published"] {
            let pid = insert_event(
                &ctx,
                lan.id,
                Some(lan.id),
                status,
                &[("capacity", "10"), ("registered_count", "3")],
            )
            .await;
            let before = row(&ctx, &pid).await;
            let body = json!({
                "title": "Honest edit",
                "status": "completed",
                "registered_count": 10,
                "published_at": "2020-01-01T00:00:00Z",
                "cancelled_at": "2020-01-01T00:00:00Z",
                "completed_at": "2020-01-01T00:00:00Z",
                "cancellation_reason": "forged",
                "created_by": boss.pid.to_string(),
                "id": forged_id,
                "pid": forged_id,
            });
            let answer = send(
                &request,
                "PATCH",
                &format!("{BASE}/{pid}"),
                Some(&token),
                Some(&body),
            )
            .await;
            assert_eq!(answer.status, 200, "{status}: {}", answer.text);

            let after = row(&ctx, &pid).await;
            assert_eq!(after.title, "Honest edit", "the real field applies");
            assert_eq!(after.status, before.status, "{status}");
            assert_eq!(after.registered_count, 3, "{status}");
            assert_eq!(after.published_at, before.published_at, "{status}");
            assert!(after.cancelled_at.is_none() && after.completed_at.is_none());
            assert!(after.cancellation_reason.is_none());
            assert_eq!(after.created_by, before.created_by);
            assert_eq!(after.pid, before.pid);
            assert_eq!(answer.json()["id"], pid);
        }
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// no echo of submitted text
// ---------------------------------------------------------------------------------------------

/// Rejected writes name the field and a code, never the submitted value.
#[tokio::test]
#[serial]
async fn submitted_text_is_never_echoed_in_write_errors() {
    request::<App, _, _>(|request, ctx| async move {
        let (admin_user, admin_token) = admin(&request, &ctx, "boss@example.test").await;
        let (lan, token) = speaker(&request, &ctx, "lan@example.test").await;
        let pid = insert_event(&ctx, lan.id, Some(lan.id), "published", &[]).await;
        let draft = insert_event(&ctx, lan.id, Some(lan.id), "draft", &[]).await;
        let marker_long = MARKER.repeat(100);

        // Each variant breaks exactly one rule with the marker as the offending value.
        let variants: Vec<(&str, Value)> = vec![
            ("timezone", json!({"timezone": format!("{MARKER}/Nowhere")})),
            ("title length", json!({"title": marker_long.clone()})),
            ("description length", json!({"description": MARKER.repeat(3000)})),
            ("starts_at", json!({"starts_at": MARKER})),
            ("capacity", json!({"capacity": MARKER})),
            ("capacity null", json!({"capacity": null, "title": MARKER})),
            (
                "location type",
                json!({"location": {"type": format!("{MARKER}type")}}),
            ),
            (
                "online_url",
                json!({"location": {"type": "online", "online_url": format!("http://{MARKER}.test")}}),
            ),
            (
                "venue_name",
                json!({"location": {"type": "in_person", "venue_name": marker_long}}),
            ),
            ("speaker_id", json!({"speaker_id": MARKER})),
        ];

        for (name, patch) in &variants {
            // PATCH by the admin (speaker_id is admin-only) on a published event and a draft.
            for target in [&pid, &draft] {
                let answer = send(
                    &request,
                    "PATCH",
                    &format!("{BASE}/{target}"),
                    Some(&admin_token),
                    Some(patch),
                )
                .await;
                assert!(answer.status >= 400, "{name}: {}", answer.text);
                assert_marker_absent(&answer, &format!("PATCH {name}"));
            }

            // POST create with the same breakage merged into a valid body.
            let mut body = valid_event_body();
            body.as_object_mut()
                .unwrap()
                .extend(patch.as_object().unwrap().clone());
            for who in [&token, &admin_token] {
                let answer = send(&request, "POST", BASE, Some(who), Some(&body)).await;
                assert!(answer.status >= 400, "create {name}: {}", answer.text);
                assert_marker_absent(&answer, &format!("create {name}"));
            }
        }

        // Cancel with a reason that is too long, and with a wrong type.
        for reason in [json!(MARKER.repeat(500)), json!({"reason": {"x": MARKER}})] {
            let body = if reason.is_object() {
                reason
            } else {
                json!({"reason": reason})
            };
            let answer = send(
                &request,
                "POST",
                &format!("{BASE}/{pid}/cancel"),
                Some(&token),
                Some(&body),
            )
            .await;
            assert_marker_absent(&answer, "cancel");
        }

        // Garbage bodies and paths.
        let broken = request
            .post(BASE)
            .authorization_bearer(&token)
            .content_type("application/json")
            .bytes(format!("{{\"title\": \"{MARKER}").into())
            .await;
        assert!(broken.status_code().as_u16() >= 400);
        assert!(!broken.text().contains(MARKER), "{}", broken.text());
        for path in [
            format!("{BASE}/{MARKER}"),
            format!("{ADMIN_USERS}/{MARKER}"),
        ] {
            let answer = send(&request, "GET", &path, Some(&admin_token), None).await;
            assert_eq!(answer.status, 404, "{path}");
            assert_marker_absent(&answer, &path);
        }
        // Publish and cancel are POST routes: a malformed pid must reach the handler.
        for (path, body) in [
            (format!("{BASE}/{MARKER}/publish"), json!({})),
            (format!("{BASE}/{MARKER}/cancel"), json!({"reason": "x"})),
        ] {
            let answer = send(&request, "POST", &path, Some(&admin_token), Some(&body)).await;
            assert!(
                answer.status == 400 || answer.status == 404,
                "{path}: {}",
                answer.status
            );
            assert_marker_absent(&answer, &path);
        }

        // List filters with the marker as value.
        for (key, list) in [
            ("q", BASE),
            ("status", BASE),
            ("sort", BASE),
            ("location_type", BASE),
            ("speaker_id", BASE),
            ("from", BASE),
            ("to", BASE),
            ("page", BASE),
            ("status", ME),
            ("sort", ADMIN_EVENTS),
            ("speaker_id", ADMIN_EVENTS),
            ("from", ADMIN_EVENTS),
        ] {
            let answer = request
                .get(list)
                .authorization_bearer(&admin_token)
                .add_query_param(key, MARKER)
                .await;
            let answer = Answer {
                status: answer.status_code().as_u16(),
                text: answer.text(),
            };
            // `q` is a valid search text; its result is an empty list that does not echo it.
            assert_marker_absent(&answer, &format!("list {list}?{key}"));
        }

        // No write got through the rejected requests.
        let stored = row(&ctx, &pid).await;
        assert_eq!(stored.status, "published");
        assert_ne!(stored.title, MARKER);
        let _ = admin_user;
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// no secrets and no numeric ids
// ---------------------------------------------------------------------------------------------

const SECRET_KEY_PARTS: [&str; 8] = [
    "password", "hash", "secret", "token", "api_key", "pid", "otp", "salt",
];

/// Recursively: no key that looks like a secret, no key `id`/`*_id`/`*_by` holding a number
/// (ids are UUID strings or null), and no value in `forbidden_text`.
fn assert_clean(value: &Value, forbidden_text: &[&str], path: &str) {
    match value {
        Value::Object(map) => {
            for (key, v) in map {
                let lower = key.to_lowercase();
                for part in SECRET_KEY_PARTS {
                    assert!(!lower.contains(part), "{path}.{key}: secret-looking key");
                }
                if lower == "id" || lower.ends_with("_id") || lower.ends_with("_by") {
                    assert!(
                        v.is_null() || v.as_str().is_some_and(|s| uuid::Uuid::parse_str(s).is_ok()),
                        "{path}.{key}: id must be a UUID string, got {v}"
                    );
                }
                assert_clean(v, forbidden_text, &format!("{path}.{key}"));
            }
        }
        Value::Array(items) => {
            for (i, v) in items.iter().enumerate() {
                assert_clean(v, forbidden_text, &format!("{path}[{i}]"));
            }
        }
        Value::String(s) => {
            for text in forbidden_text {
                assert!(!s.contains(text), "{path}: `{text}` leaked");
            }
        }
        _ => {}
    }
}

#[tokio::test]
#[serial]
async fn views_carry_no_secrets_and_no_numeric_ids() {
    request::<App, _, _>(|request, ctx| async move {
        let (boss, admin_token) = admin(&request, &ctx, "boss@example.test").await;
        let (lan, lan_token) = speaker(&request, &ctx, "lan@example.test").await;
        let (_, plain_token) = user(&request, &ctx, "plain@example.test").await;
        let pid = insert_event(&ctx, boss.id, Some(lan.id), "published", &[]).await;
        let draft = insert_event(&ctx, boss.id, Some(lan.id), "draft", &[]).await;
        // `created_by` (the admin) must not show up, nor any numeric id of any user.
        let numeric = [lan.id.to_string(), boss.id.to_string()];
        let forbidden: Vec<&str> = vec![
            "boss@example.test",
            "lan@example.test",
            "plain@example.test",
            lan.password.as_str(),
        ];

        // EventView for guest, plain user, owner and admin; the draft for owner and admin.
        let views = [
            (format!("{BASE}/{pid}"), None),
            (format!("{BASE}/{pid}"), Some(plain_token.as_str())),
            (format!("{BASE}/{pid}"), Some(lan_token.as_str())),
            (format!("{BASE}/{pid}"), Some(admin_token.as_str())),
            (format!("{BASE}/{draft}"), Some(lan_token.as_str())),
            (format!("{BASE}/{draft}"), Some(admin_token.as_str())),
        ];
        for (path, token) in &views {
            let answer = send(&request, "GET", path, *token, None).await;
            assert_eq!(answer.status, 200, "{path}: {}", answer.text);
            let body = answer.json();
            assert_clean(&body, &forbidden, path);
            assert!(body.get("created_by").is_none(), "{path}");
            for number in &numeric {
                assert!(
                    !answer.text.contains(&format!(":{number},")),
                    "{path}: numeric id {number}"
                );
            }
        }

        // Write responses are the same view.
        let created = send(
            &request,
            "POST",
            BASE,
            Some(&lan_token),
            Some(&valid_event_body()),
        )
        .await;
        assert_eq!(created.status, 201, "{}", created.text);
        assert_clean(&created.json(), &forbidden, "POST /events");

        // Summary views of the three lists.
        for (list, token) in [
            (BASE, None),
            (BASE, Some(plain_token.as_str())),
            (ME, Some(lan_token.as_str())),
            (ADMIN_EVENTS, Some(admin_token.as_str())),
        ] {
            let answer = send(&request, "GET", list, token, None).await;
            assert_eq!(answer.status, 200, "{list}: {}", answer.text);
            let body = answer.json();
            assert!(!body["data"].as_array().unwrap().is_empty(), "{list}");
            assert_clean(&body, &forbidden, list);
        }

        // The admin user detail (it shows the email of the user it is about, nothing secret).
        let detail = send(
            &request,
            "GET",
            &format!("{ADMIN_USERS}/{}", lan.pid),
            Some(&admin_token),
            None,
        )
        .await;
        assert_eq!(detail.status, 200, "{}", detail.text);
        let body = detail.json();
        assert!(body["managed_event_count"].is_number());
        assert_clean(
            &body,
            &["plain@example.test", lan.password.as_str()],
            "detail",
        );
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// online_url
// ---------------------------------------------------------------------------------------------

/// The join link of an online or hybrid event never appears in a list, whoever asks and whatever
/// the status, and never in the detail for anyone who cannot manage the event.
#[tokio::test]
#[serial]
async fn online_url_never_leaks_in_a_list() {
    request::<App, _, _>(|request, ctx| async move {
        let (boss, admin_token) = admin(&request, &ctx, "boss@example.test").await;
        let (lan, lan_token) = speaker(&request, &ctx, "lan@example.test").await;
        let (_, plain_token) = user(&request, &ctx, "plain@example.test").await;
        let url = format!("https://meet.example.test/{MARKER}");
        let literal = format!("'{url}'");
        for (status, kind) in [
            ("published", "online"),
            ("published", "hybrid"),
            ("draft", "online"),
            ("cancelled", "online"),
            ("completed", "hybrid"),
        ] {
            let kind_literal = format!("'{kind}'");
            let mut extra: Vec<(&str, &str)> = vec![
                ("location_type", kind_literal.as_str()),
                ("online_url", literal.as_str()),
            ];
            if kind == "online" {
                extra.push(("venue_name", "NULL"));
            }
            insert_event(&ctx, boss.id, Some(lan.id), status, &extra).await;
        }

        for (list, token) in [
            (BASE, None),
            (BASE, Some(plain_token.as_str())),
            (BASE, Some(lan_token.as_str())),
            (BASE, Some(admin_token.as_str())),
            (ME, Some(lan_token.as_str())),
            (ADMIN_EVENTS, Some(admin_token.as_str())),
        ] {
            for status in ["published", "completed", "cancelled", "draft"] {
                let answer = {
                    let mut req = request.get(list).add_query_param("status", status);
                    if let Some(token) = token {
                        req = req.authorization_bearer(token);
                    }
                    let response = req.await;
                    Answer {
                        status: response.status_code().as_u16(),
                        text: response.text(),
                    }
                };
                assert!(
                    !answer.text.contains(MARKER) && !answer.text.contains("meet.example"),
                    "{list}?status={status}: online_url leaked: {}",
                    answer.text
                );
                // The scan must really see the seeded events: 2 published, and 1 each of the
                // others. The public list refuses `status=draft` (400, nothing to scan).
                if list == BASE && status == "draft" {
                    assert_eq!(answer.status, 400, "{}", answer.text);
                } else {
                    assert_eq!(
                        answer.status, 200,
                        "{list}?status={status}: {}",
                        answer.text
                    );
                    let data = answer.json()["data"].as_array().unwrap().clone();
                    let expected = if status == "published" { 2 } else { 1 };
                    assert_eq!(
                        data.len(),
                        expected,
                        "{list}?status={status}: seeded events"
                    );
                    for item in &data {
                        assert!(item.get("online_url").is_none_or(Value::is_null));
                        assert!(item
                            .get("location")
                            .is_none_or(|l| { l.get("online_url").is_none_or(Value::is_null) }));
                    }
                }
            }
        }

        // The detail: hidden from guests and plain users, shown to the owner and the admin.
        let pid = insert_event(
            &ctx,
            boss.id,
            Some(lan.id),
            "published",
            &[
                ("location_type", "'online'"),
                ("venue_name", "NULL"),
                ("online_url", literal.as_str()),
            ],
        )
        .await;
        let path = format!("{BASE}/{pid}");
        for (who, token) in [("guest", None), ("user", Some(plain_token.as_str()))] {
            let answer = send(&request, "GET", &path, token, None).await;
            assert_eq!(answer.status, 200, "{who}");
            assert!(!answer.text.contains(MARKER), "{who}: {}", answer.text);
        }
        for (who, token) in [("owner", &lan_token), ("admin", &admin_token)] {
            let answer = send(&request, "GET", &path, Some(token), None).await;
            assert!(answer.text.contains(MARKER), "{who} sees the link");
        }
    })
    .await;
}
