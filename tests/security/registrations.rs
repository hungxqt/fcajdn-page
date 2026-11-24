//! Security of the registration endpoints (design 7.10, 7.12, OWASP API1 BOLA, API3 mass
//! assignment and excessive data exposure): object-level access on #15, #16 and #31, attendee
//! emails for admins only, no numeric ids or secrets in any view, no echo of submitted text, and
//! POST bodies that change nothing.

use std::collections::BTreeSet;

use event_platform::{
    app::App,
    authz::{AccountStatus, Actor, Role},
    errors::AppError,
    models::_entities::{event_participations, users},
    services::registrations::{self, AttendeeFilter},
};
use loco_rs::{app::AppContext, testing::prelude::*, TestServer};
use sea_orm::EntityTrait;
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

use crate::support::{
    create_admin, create_user, fetch_guest_csrf, insert_event, login, row, TestRequestSessionExt,
    TestSession, TEST_PASSWORD,
};

const EVENTS: &str = "/api/v1/events";
const ADMIN_EVENTS: &str = "/api/v1/admin/events";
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
    session: Option<&TestSession>,
    body: Option<&Value>,
) -> Answer {
    let mut req = match method {
        "GET" => request.get(path),
        "POST" => request.post(path),
        other => panic!("method {other}"),
    };
    if let Some(session) = session {
        req = req.with_session(session);
    } else if method != "GET" {
        let guest = fetch_guest_csrf(request).await;
        req = req.with_guest_csrf(&guest);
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

async fn user(request: &TestServer, ctx: &AppContext, email: &str) -> (users::Model, TestSession) {
    let user = create_user(ctx, email, TEST_PASSWORD, true).await;
    (user, login(request, email, TEST_PASSWORD).await)
}

async fn admin(request: &TestServer, ctx: &AppContext, email: &str) -> (users::Model, TestSession) {
    let user = create_admin(ctx, email).await;
    (user, login(request, email, TEST_PASSWORD).await)
}

/// Submit an attendee application through the API; returns the registration id (`pending`).
async fn register(request: &TestServer, session: &TestSession, event: &str) -> String {
    let answer = send(
        request,
        "POST",
        &format!("{EVENTS}/{event}/registrations"),
        Some(session),
        Some(&json!({ "reason": "Attending for production security review." })),
    )
    .await;
    assert_eq!(answer.status, 201, "{}", answer.text);
    answer.json()["id"].as_str().unwrap().to_string()
}

/// Approve a pending attendee application through API-50.
async fn approve_reg(request: &TestServer, admin_session: &TestSession, reg_id: &str) {
    let answer = send(
        request,
        "POST",
        &format!("/api/v1/admin/registrations/{reg_id}/approve"),
        Some(admin_session),
        None,
    )
    .await;
    assert_eq!(answer.status, 200, "{}", answer.text);
}

async fn registrations_of(ctx: &AppContext) -> Vec<event_participations::Model> {
    let mut all = event_participations::Entity::find()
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
        let (owner, _) = admin(&request, &ctx, "owner@example.test").await;
        let (_, holder_token) = user(&request, &ctx, "holder@example.test").await;
        let (_, intruder_token) = user(&request, &ctx, "intruder@example.test").await;
        let (_, admin_token) = admin(&request, &ctx, "boss@example.test").await;
        let event = insert_event(&ctx, owner.id, "published", &[]).await;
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
        for (who, token) in [("user", &intruder_token), ("admin", &admin_token)] {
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

/// #31 (v1.3 admin-only): an unknown or malformed id gives admins one shared 404; non-admins
/// get one shared 403 across published/draft/unknown events, and guests get 401.
#[tokio::test]
#[serial]
async fn attendee_list_has_one_404_body_and_one_403_body() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, owner_token) = admin(&request, &ctx, "owner@example.test").await;
        let (_, other_user_token) = user(&request, &ctx, "other@example.test").await;
        let (_, plain_token) = user(&request, &ctx, "plain@example.test").await;
        let published = insert_event(&ctx, owner.id, "published", &[]).await;
        let draft = insert_event(&ctx, owner.id, "draft", &[]).await;
        let list = |event: &str| format!("{ADMIN_EVENTS}/{event}/registrations");

        // Positive control: an admin sees both published and draft attendee lists.
        let own = send(&request, "GET", &list(&published), Some(&owner_token), None).await;
        assert_eq!(own.status, 200, "{}", own.text);
        let own_draft = send(&request, "GET", &list(&draft), Some(&owner_token), None).await;
        assert_eq!(own_draft.status, 200);

        let mut not_found = BTreeSet::new();
        for event in [UNKNOWN, "not-a-uuid"] {
            let answer = send(&request, "GET", &list(event), Some(&owner_token), None).await;
            assert_eq!(answer.status, 404, "{event}: {}", answer.text);
            assert_eq!(answer.json()["error"], "not_found");
            not_found.insert(answer.text);
        }
        assert_eq!(not_found.len(), 1, "one shared 404 body: {not_found:?}");

        let mut forbidden = BTreeSet::new();
        for token in [&other_user_token, &plain_token] {
            for event in [published.as_str(), draft.as_str(), UNKNOWN] {
                let answer = send(&request, "GET", &list(event), Some(token), None).await;
                assert_eq!(answer.status, 403, "{event}: {}", answer.text);
                assert_eq!(answer.json()["error"], "forbidden");
                forbidden.insert(answer.text);
            }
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

/// Attendee emails appear on the admin attendee list and never leak onto public event or
/// self-service registration endpoints for other users or guests.
#[tokio::test]
#[serial]
async fn attendee_email_is_visible_to_admins_only() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, owner_token) = admin(&request, &ctx, "owner@example.test").await;
        let (_, other_token) = user(&request, &ctx, "other@example.test").await;
        let (_, admin_token) = admin(&request, &ctx, "boss@example.test").await;
        let (attendee, attendee_token) = user(&request, &ctx, ATTENDEE_EMAIL).await;
        let event = insert_event(&ctx, owner.id, "published", &[]).await;
        let reg = register(&request, &attendee_token, &event).await;
        approve_reg(&request, &admin_token, &reg).await;

        // Positive control: the admins see the attendee email on the admin route.
        let list = format!("{ADMIN_EVENTS}/{event}/registrations");
        for tok in [&admin_token, &owner_token] {
            let seen = send(&request, "GET", &list, Some(tok), None).await;
            assert_eq!(seen.status, 200, "{}", seen.text);
            let item = &seen.json()["data"][0];
            assert_eq!(item["attendee"]["id"], attendee.pid.to_string());
            assert_eq!(item["attendee"]["email"], ATTENDEE_EMAIL);
        }

        let routes: Vec<(&str, String, &TestSession)> = vec![
            ("GET", list.clone(), &other_token),
            ("GET", list.clone(), &attendee_token),
            ("GET", format!("{EVENTS}/{event}"), &other_token),
            ("GET", format!("{EVENTS}/{event}"), &attendee_token),
            ("GET", EVENTS.to_string(), &other_token),
            ("GET", MINE.to_string(), &attendee_token),
            ("GET", format!("{MINE}/{reg}"), &attendee_token),
            ("GET", format!("{MINE}/{reg}"), &other_token),
            ("GET", "/api/v1/me".to_string(), &other_token),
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

/// The service enforces admin-only access on `list_attendees` and includes `Some(email)` for admins.
#[tokio::test]
#[serial]
async fn list_attendees_applies_the_email_policy_itself() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, _) = admin(&request, &ctx, "owner@example.test").await;
        let (plain_user, _) = user(&request, &ctx, "plain@example.test").await;
        let (boss, boss_token) = admin(&request, &ctx, "boss@example.test").await;
        let (_, attendee_token) = user(&request, &ctx, ATTENDEE_EMAIL).await;
        let event = insert_event(&ctx, owner.id, "published", &[]).await;
        let reg = register(&request, &attendee_token, &event).await;
        approve_reg(&request, &boss_token, &reg).await;
        let page = event_platform::extractors::listing::PageParams::default();
        let filter = || AttendeeFilter::parse(None, None).unwrap();

        let as_user =
            registrations::list_attendees(&ctx, &actor_of(&plain_user), &event, filter(), &page)
                .await;
        assert!(
            matches!(as_user, Err(AppError::Forbidden)),
            "non-admin user must be forbidden: {as_user:?}"
        );

        let as_admin =
            registrations::list_attendees(&ctx, &actor_of(&boss), &event, filter(), &page)
                .await
                .unwrap();
        assert_eq!(as_admin.page.len(), 1);
        assert_eq!(as_admin.page[0].email.as_deref(), Some(ATTENDEE_EMAIL));

        // An admin demoted to user can no longer list attendees.
        let owner_as_user = Actor {
            role: Role::User,
            status: AccountStatus::Active,
            ..actor_of(&owner)
        };
        let denied =
            registrations::list_attendees(&ctx, &owner_as_user, &event, filter(), &page).await;
        assert!(
            matches!(denied, Err(AppError::Forbidden)),
            "a demoted admin cannot list attendees: {denied:?}"
        );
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
        let (owner, owner_token) = admin(&request, &ctx, "owner@example.test").await;
        let (_, admin_token) = admin(&request, &ctx, "boss@example.test").await;
        let (_, token) = user(&request, &ctx, "holder@example.test").await;
        let event = insert_event(&ctx, owner.id, "published", &[]).await;

        let created = send(
            &request,
            "POST",
            &format!("{EVENTS}/{event}/registrations"),
            Some(&token),
            Some(&json!({ "reason": "Attending for production security review." })),
        )
        .await;
        assert_eq!(created.status, 201, "{}", created.text);
        let id = created.json()["id"].as_str().unwrap().to_string();
        assert_clean(&created.json(), "register");
        assert!(created.json()["application"].get("reviewed_by").is_none());

        let approved = send(
            &request,
            "POST",
            &format!("/api/v1/admin/registrations/{id}/approve"),
            Some(&admin_token),
            Some(&json!({ "review_note": "Approved after security check." })),
        )
        .await;
        assert_eq!(approved.status, 200, "{}", approved.text);
        assert_clean(&approved.json(), "approve");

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
                "attendees as creator admin",
                send(
                    &request,
                    "GET",
                    &format!("{ADMIN_EVENTS}/{event}/registrations"),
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
                    &format!("{ADMIN_EVENTS}/{event}/registrations"),
                    Some(&admin_token),
                    None,
                )
                .await,
            ),
            (
                "admin registrations list",
                send(
                    &request,
                    "GET",
                    "/api/v1/admin/registrations?status=registered",
                    Some(&admin_token),
                    None,
                )
                .await,
            ),
            (
                "admin registration show",
                send(
                    &request,
                    "GET",
                    &format!("/api/v1/admin/registrations/{id}"),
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
// No echo of submitted text & TC-APP-18 reason/review_note privacy
// ---------------------------------------------------------------------------------------------

/// Rejected input (bad query values, bad ids, junk bodies, bad reason/review_note) is never echoed.
#[tokio::test]
#[serial]
async fn submitted_text_is_never_echoed() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, owner_token) = admin(&request, &ctx, "owner@example.test").await;
        let (_, token) = user(&request, &ctx, "holder@example.test").await;
        let event = insert_event(&ctx, owner.id, "published", &[]).await;
        let id = register(&request, &token, &event).await;
        let junk = json!({"status": MARKER, "note": MARKER, "user_id": MARKER});
        let too_long_reason = json!({"reason": format!("{MARKER}{}", "a".repeat(1005))});
        let too_long_note = json!({"review_note": format!("{MARKER}{}", "a".repeat(1005))});

        let attendees = format!("{ADMIN_EVENTS}/{event}/registrations");
        let cases: Vec<(String, &str, Option<&TestSession>, Option<&Value>)> = vec![
            (format!("{MINE}?status={MARKER}"), "GET", Some(&token), None),
            (format!("{MINE}?time={MARKER}"), "GET", Some(&token), None),
            (
                format!("{MINE}?event_id={MARKER}"),
                "GET",
                Some(&token),
                None,
            ),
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
                format!("{EVENTS}/{event}/registrations"),
                "POST",
                Some(&token),
                Some(&too_long_reason),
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
                format!("{ADMIN_EVENTS}/{MARKER}/registrations"),
                "GET",
                Some(&owner_token),
                None,
            ),
            (
                format!("/api/v1/admin/registrations?event_id={MARKER}"),
                "GET",
                Some(&owner_token),
                None,
            ),
            (
                format!("/api/v1/admin/registrations?status={MARKER}"),
                "GET",
                Some(&owner_token),
                None,
            ),
            (
                format!("/api/v1/admin/registrations?sort={MARKER}"),
                "GET",
                Some(&owner_token),
                None,
            ),
            (
                format!("/api/v1/admin/registrations/{id}/reject"),
                "POST",
                Some(&owner_token),
                Some(&too_long_note),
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

/// TC-APP-18: private `reason` and `review_note` must never leak on public API-14/15/16 or to
/// peer users on API-19/20.
#[tokio::test]
#[serial]
async fn tc_app_18_reason_and_review_note_never_leak_to_public_or_peers() {
    request::<App, _, _>(|request, ctx| async move {
        let secret_reason = "Confidential attendee motivation SECRET_REASON_MARKER";
        let secret_note = "Confidential admin review note SECRET_REVIEW_NOTE_MARKER";

        let (owner, owner_token) = admin(&request, &ctx, "owner@example.test").await;
        let (_, u1_token) = user(&request, &ctx, "u1@example.test").await;
        let (_, u2_token) = user(&request, &ctx, "u2@example.test").await;
        let event = insert_event(
            &ctx,
            owner.id,
            "published",
            &[
                ("location_type", "'hybrid'"),
                ("venue_name", "'Hall A'"),
                ("online_url", "'https://meet.example.com/secret'"),
            ],
        )
        .await;

        let apply_resp = send(
            &request,
            "POST",
            &format!("{EVENTS}/{event}/registrations"),
            Some(&u1_token),
            Some(&json!({ "reason": secret_reason })),
        )
        .await;
        assert_eq!(apply_resp.status, 201);
        let reg_id = apply_resp.json()["id"].as_str().unwrap().to_string();

        // While pending, online_url must remain omitted (`null`).
        let pending_detail = send(
            &request,
            "GET",
            &format!("{EVENTS}/{event}"),
            Some(&u1_token),
            None,
        )
        .await;
        assert_eq!(pending_detail.status, 200);
        assert!(pending_detail.json()["location"]["online_url"].is_null());
        assert!(!pending_detail.text.contains("meet.example.com/secret"));

        // Rejecting or approving with a private note must never surface on public routes.
        let approve_resp = send(
            &request,
            "POST",
            &format!("/api/v1/admin/registrations/{reg_id}/approve"),
            Some(&owner_token),
            Some(&json!({ "review_note": secret_note })),
        )
        .await;
        assert_eq!(approve_resp.status, 200);

        for (label, tok) in [
            ("guest", None),
            ("owner_user", Some(&u1_token)),
            ("peer_user", Some(&u2_token)),
            ("admin", Some(&owner_token)),
        ] {
            for path in [
                EVENTS.to_string(),
                format!("{EVENTS}/{event}"),
                format!("{EVENTS}/{event}/program"),
            ] {
                let r = send(&request, "GET", &path, tok, None).await;
                assert_eq!(r.status, 200, "{label} {path}: {}", r.text);
                assert!(!r.text.contains("SECRET_REASON_MARKER"), "{label} {path}");
                assert!(
                    !r.text.contains("SECRET_REVIEW_NOTE_MARKER"),
                    "{label} {path}"
                );
                if path == format!("{EVENTS}/{event}") && matches!(label, "guest" | "peer_user") {
                    assert!(
                        r.json()["location"]["online_url"].is_null(),
                        "{label} must not see online_url"
                    );
                    assert!(!r.text.contains("meet.example.com/secret"), "{label}");
                }
            }
        }

        // Peer cannot read u1's registration detail (`POST /cancel` authz is verified above).
        let peer_det = send(
            &request,
            "GET",
            &format!("{MINE}/{reg_id}"),
            Some(&u2_token),
            None,
        )
        .await;
        assert_eq!(peer_det.status, 404);
        assert!(!peer_det.text.contains("SECRET_REASON_MARKER"));
        assert!(!peer_det.text.contains("SECRET_REVIEW_NOTE_MARKER"));
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// Mass assignment
// ---------------------------------------------------------------------------------------------

/// A POST body on apply only uses `reason`: `status`, `user_id`, `event_id`, `reviewed_by`, etc.
/// are ignored; the row starts as `pending` for the caller on the path's event.
#[tokio::test]
#[serial]
async fn privileged_fields_in_a_register_body_are_ignored() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, _) = admin(&request, &ctx, "owner@example.test").await;
        let (victim, _) = user(&request, &ctx, "victim@example.test").await;
        let (actor, token) = user(&request, &ctx, "holder@example.test").await;
        let event = insert_event(&ctx, owner.id, "published", &[]).await;
        let other_event = insert_event(&ctx, owner.id, "published", &[]).await;
        let forged = "11111111-1111-4111-8111-111111111111";
        let other = row(&ctx, &other_event).await;

        let body = json!({
            "reason": "Attending for production security review.",
            "status": "registered",
            "user_id": victim.id,
            "event_id": other.id,
            "registered_at": "2000-01-01T00:00:00Z",
            "cancelled_at": "2000-01-01T00:00:00Z",
            "reviewed_by": owner.id,
            "reviewed_at": "2000-01-01T00:00:00Z",
            "id": forged,
            "pid": forged,
            "registered_count": 1,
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
        assert_eq!(view["status"], "pending");
        assert!(view["registered_at"].is_null());

        let rows = registrations_of(&ctx).await;
        assert_eq!(rows.len(), 1, "exactly one registration");
        let stored = &rows[0];
        let target = row(&ctx, &event).await;
        assert_eq!(stored.user_id, actor.id, "the caller, not the body's user");
        assert_eq!(
            stored.event_id, target.id,
            "the path's event, not the body's"
        );
        assert_eq!(stored.status, "pending");
        assert!(stored.cancelled_at.is_none());
        assert_ne!(stored.pid.to_string(), forged);
        assert_eq!(stored.pid.to_string(), view["id"].as_str().unwrap());
        assert!(
            stored.registered_at.timestamp() > 1_700_000_000,
            "applied_at is server time"
        );
        assert_eq!(target.registered_count, 0);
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
        let (owner, owner_token) = admin(&request, &ctx, "owner@example.test").await;
        let (victim, victim_token) = user(&request, &ctx, "victim@example.test").await;
        let (actor, token) = user(&request, &ctx, "holder@example.test").await;
        let event = insert_event(&ctx, owner.id, "published", &[]).await;
        let victim_reg = register(&request, &victim_token, &event).await;
        let own_reg = register(&request, &token, &event).await;
        approve_reg(&request, &owner_token, &victim_reg).await;
        approve_reg(&request, &owner_token, &own_reg).await;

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
