//! Security of the registration endpoints (design 7.10, 7.12, OWASP API1 BOLA, API3 mass
//! assignment and excessive data exposure): object-level access on #15, #16 and #31, attendee
//! emails for admins only, no numeric ids or secrets in any view, no echo of submitted text, and
//! POST bodies that change nothing.

use std::collections::BTreeSet;

use event_platform::{
    app::App,
    authz::{AccountStatus, Actor, Role},
    models::_entities::{event_registrations, users},
    services::registrations::{self, AttendeeFilter},
};
use loco_rs::{app::AppContext, testing::prelude::*, TestServer};
use sea_orm::EntityTrait;
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

use crate::support::{
    create_admin, create_speaker, create_user, insert_event, login, row, TEST_PASSWORD,
};

const EVENTS: &str = "/api/v1/events";
const MINE: &str = "/api/v1/me/registrations";
const UNKNOWN: &str = "00000000-0000-4000-8000-000000000000";
const MARKER: &str = "SECRETTEXT";
const ATTENDEE_EMAIL: &str = "attendee-secret@example.test";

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

/// Register through the API; returns the registration id.
async fn register(request: &TestServer, token: &str, event: &str) -> String {
    let answer = send(
        request,
        "POST",
        &format!("{EVENTS}/{event}/registrations"),
        Some(token),
        None,
    )
    .await;
    assert_eq!(answer.status, 201, "{}", answer.text);
    answer.json()["id"].as_str().unwrap().to_string()
}

async fn registrations_of(ctx: &AppContext) -> Vec<event_registrations::Model> {
    let mut all = event_registrations::Entity::find()
        .all(&ctx.db)
        .await
        .unwrap();
    all.sort_by_key(|r| r.id);
    all
}

fn actor_of(user: &users::Model) -> Actor {
    Actor {
        id: user.id,
        pid: user.pid,
        role: user.role().unwrap(),
        status: user.account_status().unwrap(),
    }
}

// ---------------------------------------------------------------------------------------------
// BOLA
// ---------------------------------------------------------------------------------------------

/// Somebody else's registration answers like an unknown or malformed id on #15 and #16: same
/// status, same body, whoever asks (a plain user, a speaker, an admin). Nothing changes.
#[tokio::test]
#[serial]
async fn a_foreign_registration_is_indistinguishable_from_a_missing_one() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, _) = speaker(&request, &ctx, "owner@example.test").await;
        let (_, holder_token) = user(&request, &ctx, "holder@example.test").await;
        let (_, intruder_token) = user(&request, &ctx, "intruder@example.test").await;
        let (_, speaker_token) = speaker(&request, &ctx, "other@example.test").await;
        let (_, admin_token) = admin(&request, &ctx, "boss@example.test").await;
        let event = insert_event(&ctx, owner.id, Some(owner.id), "published", &[]).await;
        let id = register(&request, &holder_token, &event).await;
        let before = (registrations_of(&ctx).await, row(&ctx, &event).await);

        // Positive control: the holder reaches it.
        let own = send(
            &request,
            "GET",
            &format!("{MINE}/{id}"),
            Some(&holder_token),
            None,
        )
        .await;
        assert_eq!(own.status, 200, "{}", own.text);

        let mut bodies = BTreeSet::new();
        for (who, token) in [
            ("user", &intruder_token),
            ("speaker", &speaker_token),
            ("admin", &admin_token),
        ] {
            for (method, suffix) in [("GET", ""), ("POST", "/cancel")] {
                let foreign = send(
                    &request,
                    method,
                    &format!("{MINE}/{id}{suffix}"),
                    Some(token),
                    None,
                )
                .await;
                assert_eq!(foreign.status, 404, "{who} {method}: {}", foreign.text);
                assert_eq!(foreign.json()["error"], "not_found");
                for other in [UNKNOWN, "not-a-uuid"] {
                    let missing = send(
                        &request,
                        method,
                        &format!("{MINE}/{other}{suffix}"),
                        Some(token),
                        None,
                    )
                    .await;
                    assert_eq!(missing.status, 404);
                    assert_eq!(
                        foreign.text, missing.text,
                        "{who} {method}: same body as `{other}`"
                    );
                }
                assert!(!foreign.text.contains(&id), "the id is not echoed");
                bodies.insert(foreign.text.clone());
            }
        }
        assert_eq!(bodies.len(), 1, "one shared 404 body: {bodies:?}");
        assert_eq!(
            (registrations_of(&ctx).await, row(&ctx, &event).await),
            before,
            "no write got through"
        );
    })
    .await;
}

/// #31: an event the viewer cannot see (unknown, malformed, somebody's draft) is one shared 404;
/// a published event the viewer cannot manage is one shared 403 (a plain user and another
/// speaker alike).
#[tokio::test]
#[serial]
async fn attendee_list_has_one_404_body_and_one_403_body() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, owner_token) = speaker(&request, &ctx, "owner@example.test").await;
        let (_, other_token) = speaker(&request, &ctx, "other@example.test").await;
        let (_, plain_token) = user(&request, &ctx, "plain@example.test").await;
        let published = insert_event(&ctx, owner.id, Some(owner.id), "published", &[]).await;
        let draft = insert_event(&ctx, owner.id, Some(owner.id), "draft", &[]).await;
        let list = |event: &str| format!("{EVENTS}/{event}/registrations");

        // Positive control.
        let own = send(&request, "GET", &list(&published), Some(&owner_token), None).await;
        assert_eq!(own.status, 200, "{}", own.text);
        let own_draft = send(&request, "GET", &list(&draft), Some(&owner_token), None).await;
        assert_eq!(own_draft.status, 200);

        let mut not_found = BTreeSet::new();
        for token in [&other_token, &plain_token] {
            for event in [draft.as_str(), UNKNOWN, "not-a-uuid"] {
                let answer = send(&request, "GET", &list(event), Some(token), None).await;
                assert_eq!(answer.status, 404, "{event}: {}", answer.text);
                assert_eq!(answer.json()["error"], "not_found");
                not_found.insert(answer.text);
            }
        }
        assert_eq!(not_found.len(), 1, "one shared 404 body: {not_found:?}");

        let mut forbidden = BTreeSet::new();
        for token in [&other_token, &plain_token] {
            let answer = send(&request, "GET", &list(&published), Some(token), None).await;
            assert_eq!(answer.status, 403, "{}", answer.text);
            assert_eq!(answer.json()["error"], "forbidden");
            forbidden.insert(answer.text);
        }
        assert_eq!(forbidden.len(), 1, "one shared 403 body: {forbidden:?}");
        let (guest_status, _) = {
            let a = send(&request, "GET", &list(&published), None, None).await;
            (a.status, a.text)
        };
        assert_eq!(guest_status, 401);
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// Attendee email
// ---------------------------------------------------------------------------------------------

/// The attendee's email reaches an admin and nobody else: not the owner speaker on #31, and not
/// on any other route the owner, another speaker, the attendee or a guest can call.
#[tokio::test]
#[serial]
async fn attendee_email_is_visible_to_admins_only() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, owner_token) = speaker(&request, &ctx, "owner@example.test").await;
        let (_, other_token) = speaker(&request, &ctx, "other@example.test").await;
        let (_, admin_token) = admin(&request, &ctx, "boss@example.test").await;
        let (attendee, attendee_token) = user(&request, &ctx, ATTENDEE_EMAIL).await;
        let event = insert_event(&ctx, owner.id, Some(owner.id), "published", &[]).await;
        let reg = register(&request, &attendee_token, &event).await;

        // Positive control: the admin sees it.
        let list = format!("{EVENTS}/{event}/registrations");
        let seen = send(&request, "GET", &list, Some(&admin_token), None).await;
        assert_eq!(seen.status, 200, "{}", seen.text);
        assert_eq!(seen.json()["data"][0]["attendee"]["email"], ATTENDEE_EMAIL);

        // The owner speaker gets the attendee, with a null email.
        let owner_view = send(&request, "GET", &list, Some(&owner_token), None).await;
        assert_eq!(owner_view.status, 200);
        let item = &owner_view.json()["data"][0];
        assert_eq!(item["attendee"]["id"], attendee.pid.to_string());
        assert!(item["attendee"]["email"].is_null());

        let routes: Vec<(&str, String, &str)> = vec![
            ("GET", list.clone(), &owner_token),
            ("GET", list.clone(), &other_token),
            ("GET", list.clone(), &attendee_token),
            ("GET", format!("{EVENTS}/{event}"), &owner_token),
            ("GET", format!("{EVENTS}/{event}"), &other_token),
            ("GET", EVENTS.to_string(), &owner_token),
            ("GET", "/api/v1/me/events".to_string(), &owner_token),
            ("GET", MINE.to_string(), &attendee_token),
            ("GET", format!("{MINE}/{reg}"), &attendee_token),
            ("GET", format!("{MINE}/{reg}"), &owner_token),
            ("GET", "/api/v1/me".to_string(), &owner_token),
        ];
        for (method, path, token) in routes {
            let answer = send(&request, method, &path, Some(token), None).await;
            assert!(
                !answer.text.to_lowercase().contains("attendee-secret"),
                "{method} {path}: the attendee email leaked: {}",
                answer.text
            );
        }
        // A guest on the public event routes.
        for path in [format!("{EVENTS}/{event}"), EVENTS.to_string()] {
            let answer = send(&request, "GET", &path, None, None).await;
            assert!(!answer.text.to_lowercase().contains("attendee-secret"));
        }
    })
    .await;
}

/// The service decides: an owner speaker's actor gets `email: None` from `list_attendees` itself,
/// an admin actor gets `Some`, whichever controller calls it.
#[tokio::test]
#[serial]
async fn list_attendees_applies_the_email_policy_itself() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, _) = speaker(&request, &ctx, "owner@example.test").await;
        let (boss, _) = admin(&request, &ctx, "boss@example.test").await;
        let (_, attendee_token) = user(&request, &ctx, ATTENDEE_EMAIL).await;
        let event = insert_event(&ctx, owner.id, Some(owner.id), "published", &[]).await;
        register(&request, &attendee_token, &event).await;
        let page = event_platform::extractors::listing::PageParams::default();
        let filter = || AttendeeFilter::parse(None, None).unwrap();

        let as_owner =
            registrations::list_attendees(&ctx, &actor_of(&owner), &event, filter(), &page)
                .await
                .unwrap();
        assert_eq!(as_owner.page.len(), 1);
        assert_eq!(as_owner.page[0].email, None);
        assert!(!format!("{:?}", as_owner.page).contains("attendee-secret"));

        let as_admin =
            registrations::list_attendees(&ctx, &actor_of(&boss), &event, filter(), &page)
                .await
                .unwrap();
        assert_eq!(as_admin.page[0].email.as_deref(), Some(ATTENDEE_EMAIL));

        // An owner demoted to user can no longer list attendees: `can_manage` uses the actor's
        // current role.
        let owner_as_user = Actor {
            role: Role::User,
            status: AccountStatus::Active,
            ..actor_of(&owner)
        };
        let denied =
            registrations::list_attendees(&ctx, &owner_as_user, &event, filter(), &page).await;
        assert!(denied.is_err(), "a demoted owner cannot list attendees");
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// Excessive data exposure
// ---------------------------------------------------------------------------------------------

fn is_uuid(value: &Value) -> bool {
    value.as_str().is_some_and(|s| Uuid::parse_str(s).is_ok())
}

/// Every `id` / `*_id` key carries a UUID (or null) and no secret-looking key exists anywhere.
fn assert_clean(value: &Value, at: &str) {
    const FORBIDDEN: &[&str] = &[
        "password",
        "api_key",
        "token",
        "token_version",
        "reset_token",
        "email_verification_token",
        "magic_link_token",
        "user_id",
        "event_id",
        "speaker_id",
        "created_by",
        "pid",
    ];
    match value {
        Value::Object(map) => {
            for (key, v) in map {
                assert!(!FORBIDDEN.contains(&key.as_str()), "{at}: key `{key}`");
                if key == "id" || key.ends_with("_id") {
                    assert!(
                        v.is_null() || is_uuid(v),
                        "{at}: `{key}` is not a UUID: {v}"
                    );
                }
                assert_clean(v, &format!("{at}.{key}"));
            }
        }
        Value::Array(items) => {
            for (i, v) in items.iter().enumerate() {
                assert_clean(v, &format!("{at}[{i}]"));
            }
        }
        _ => {}
    }
}

/// Registration and attendee views expose only UUID ids (no numeric id, no `user_id` /
/// `event_id`) and no secret, for the attendee, the owner and an admin.
#[tokio::test]
#[serial]
async fn registration_views_carry_no_numeric_ids_or_secrets() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, owner_token) = speaker(&request, &ctx, "owner@example.test").await;
        let (_, admin_token) = admin(&request, &ctx, "boss@example.test").await;
        let (_, token) = user(&request, &ctx, "holder@example.test").await;
        let event = insert_event(&ctx, owner.id, Some(owner.id), "published", &[]).await;

        let created = send(
            &request,
            "POST",
            &format!("{EVENTS}/{event}/registrations"),
            Some(&token),
            None,
        )
        .await;
        assert_eq!(created.status, 201);
        let id = created.json()["id"].as_str().unwrap().to_string();
        assert_clean(&created.json(), "register");

        let mut answers = vec![
            (
                "list",
                send(&request, "GET", MINE, Some(&token), None).await,
            ),
            (
                "show",
                send(&request, "GET", &format!("{MINE}/{id}"), Some(&token), None).await,
            ),
            (
                "attendees as owner",
                send(
                    &request,
                    "GET",
                    &format!("{EVENTS}/{event}/registrations"),
                    Some(&owner_token),
                    None,
                )
                .await,
            ),
            (
                "attendees as admin",
                send(
                    &request,
                    "GET",
                    &format!("{EVENTS}/{event}/registrations"),
                    Some(&admin_token),
                    None,
                )
                .await,
            ),
        ];
        answers.push((
            "cancel",
            send(
                &request,
                "POST",
                &format!("{MINE}/{id}/cancel"),
                Some(&token),
                None,
            )
            .await,
        ));
        for (what, answer) in answers {
            assert_eq!(answer.status, 200, "{what}: {}", answer.text);
            assert_clean(&answer.json(), what);
        }
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// No echo of submitted text
// ---------------------------------------------------------------------------------------------

/// Rejected input (bad query values, bad ids, junk bodies) is never echoed back.
#[tokio::test]
#[serial]
async fn submitted_text_is_never_echoed() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, owner_token) = speaker(&request, &ctx, "owner@example.test").await;
        let (_, token) = user(&request, &ctx, "holder@example.test").await;
        let event = insert_event(&ctx, owner.id, Some(owner.id), "published", &[]).await;
        let id = register(&request, &token, &event).await;
        let junk = json!({"status": MARKER, "note": MARKER, "user_id": MARKER});

        let attendees = format!("{EVENTS}/{event}/registrations");
        let cases: Vec<(String, &str, Option<&str>, Option<&Value>)> = vec![
            (format!("{MINE}?status={MARKER}"), "GET", Some(&token), None),
            (format!("{MINE}?time={MARKER}"), "GET", Some(&token), None),
            (format!("{MINE}?sort={MARKER}"), "GET", Some(&token), None),
            (format!("{MINE}?page={MARKER}"), "GET", Some(&token), None),
            (format!("{MINE}/{MARKER}"), "GET", Some(&token), None),
            (
                format!("{MINE}/{MARKER}/cancel"),
                "POST",
                Some(&token),
                Some(&junk),
            ),
            (
                format!("{MINE}/{id}/cancel?x={MARKER}"),
                "POST",
                Some(&token),
                Some(&junk),
            ),
            (
                format!("{EVENTS}/{MARKER}/registrations"),
                "POST",
                Some(&token),
                Some(&junk),
            ),
            (
                format!("{EVENTS}/{event}/registrations"),
                "POST",
                Some(&token),
                Some(&junk),
            ),
            (
                format!("{attendees}?status={MARKER}"),
                "GET",
                Some(&owner_token),
                None,
            ),
            (
                format!("{attendees}?sort={MARKER}"),
                "GET",
                Some(&owner_token),
                None,
            ),
            (
                format!("{EVENTS}/{MARKER}/registrations"),
                "GET",
                Some(&owner_token),
                None,
            ),
        ];
        for (path, method, token, body) in cases {
            let answer = send(&request, method, &path, token, body).await;
            assert!(
                !answer.text.to_lowercase().contains(&MARKER.to_lowercase()),
                "{method} {path}: submitted text echoed in {}: {}",
                answer.status,
                answer.text
            );
        }
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// Mass assignment
// ---------------------------------------------------------------------------------------------

/// A POST body on register is ignored: the row belongs to the caller and the event in the path,
/// is `registered` with a fresh server-made id and time, and nobody else gets a registration.
#[tokio::test]
#[serial]
async fn privileged_fields_in_a_register_body_are_ignored() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, _) = speaker(&request, &ctx, "owner@example.test").await;
        let (victim, _) = user(&request, &ctx, "victim@example.test").await;
        let (actor, token) = user(&request, &ctx, "holder@example.test").await;
        let event = insert_event(&ctx, owner.id, Some(owner.id), "published", &[]).await;
        let other_event = insert_event(&ctx, owner.id, Some(owner.id), "published", &[]).await;
        let forged = "11111111-1111-4111-8111-111111111111";
        let other = row(&ctx, &other_event).await;

        let body = json!({
            "status": "cancelled",
            "user_id": victim.id,
            "event_id": other.id,
            "registered_at": "2000-01-01T00:00:00Z",
            "cancelled_at": "2000-01-01T00:00:00Z",
            "id": forged,
            "pid": forged,
            "registered_count": 0,
        });
        let answer = send(
            &request,
            "POST",
            &format!("{EVENTS}/{event}/registrations"),
            Some(&token),
            Some(&body),
        )
        .await;
        assert_eq!(answer.status, 201, "{}", answer.text);
        let view = answer.json();
        assert_ne!(view["id"], forged);
        assert_eq!(view["status"], "registered");

        let rows = registrations_of(&ctx).await;
        assert_eq!(rows.len(), 1, "exactly one registration");
        let stored = &rows[0];
        let target = row(&ctx, &event).await;
        assert_eq!(stored.user_id, actor.id, "the caller, not the body's user");
        assert_eq!(
            stored.event_id, target.id,
            "the path's event, not the body's"
        );
        assert_eq!(stored.status, "registered");
        assert!(stored.cancelled_at.is_none());
        assert_ne!(stored.pid.to_string(), forged);
        assert_eq!(stored.pid.to_string(), view["id"].as_str().unwrap());
        assert!(
            stored.registered_at.timestamp() > 1_700_000_000,
            "registered_at is server time"
        );
        assert_eq!(target.registered_count, 1);
        assert_eq!(row(&ctx, &other_event).await.registered_count, 0);
    })
    .await;
}

/// A POST body on cancel is ignored too: only the caller's own registration is cancelled, and a
/// victim's registration stays as it was.
#[tokio::test]
#[serial]
async fn privileged_fields_in_a_cancel_body_are_ignored() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, _) = speaker(&request, &ctx, "owner@example.test").await;
        let (victim, victim_token) = user(&request, &ctx, "victim@example.test").await;
        let (actor, token) = user(&request, &ctx, "holder@example.test").await;
        let event = insert_event(&ctx, owner.id, Some(owner.id), "published", &[]).await;
        let victim_reg = register(&request, &victim_token, &event).await;
        let own_reg = register(&request, &token, &event).await;

        let body = json!({
            "status": "registered",
            "user_id": victim.id,
            "registration_id": victim_reg,
            "id": victim_reg,
        });
        let answer = send(
            &request,
            "POST",
            &format!("{MINE}/{own_reg}/cancel"),
            Some(&token),
            Some(&body),
        )
        .await;
        assert_eq!(answer.status, 200, "{}", answer.text);
        assert_eq!(answer.json()["status"], "cancelled");
        assert_eq!(answer.json()["id"], own_reg);

        let rows = registrations_of(&ctx).await;
        let by_user = |id: i64| rows.iter().find(|r| r.user_id == id).unwrap();
        assert_eq!(by_user(actor.id).status, "cancelled");
        assert_eq!(
            by_user(victim.id).status,
            "registered",
            "the victim is untouched"
        );
        assert!(by_user(victim.id).cancelled_at.is_none());
        assert_eq!(row(&ctx, &event).await.registered_count, 1);
        let mismatches =
            event_platform::models::events::Model::registration_counter_mismatches(&ctx.db)
                .await
                .unwrap();
        assert!(mismatches.is_empty(), "{mismatches:?}");
    })
    .await;
}
