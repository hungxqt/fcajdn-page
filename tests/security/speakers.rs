//! Security of the speaker endpoints (design 7.12, 11.13, OWASP API1 BOLA and API3 mass
//! assignment): object-level access, ignored privileged input, no echo of submitted text, and no
//! secrets or numeric ids in any view.

use event_platform::{
    app::App,
    models::_entities::{speaker_applications, speaker_profiles},
};
use loco_rs::{app::AppContext, testing::prelude::*, TestServer};
use sea_orm::{ActiveModelTrait, ActiveValue::Set, ColumnTrait, EntityTrait, QueryFilter};
use serde_json::{json, Value};
use serial_test::serial;

use crate::support::{
    create_admin, create_speaker, create_user, execute, login, reload, valid_application,
    TEST_PASSWORD,
};

const ME_APPLICATIONS: &str = "/api/v1/me/speaker-applications";
const ME_PROFILE: &str = "/api/v1/me/speaker-profile";
const ADMIN_APPLICATIONS: &str = "/api/v1/admin/speaker-applications";
const ADMIN_USERS: &str = "/api/v1/admin/users";
const UNKNOWN: &str = "00000000-0000-4000-8000-000000000000";
const MARKER: &str = "SECRETTEXT";

async fn token_for(request: &TestServer, ctx: &AppContext, email: &str) -> (i64, String) {
    let user = create_user(ctx, email, TEST_PASSWORD, true).await;
    (user.id, login(request, email, TEST_PASSWORD).await)
}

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
    token: &str,
    body: Option<&Value>,
) -> Answer {
    let mut req = match method {
        "GET" => request.get(path),
        "POST" => request.post(path),
        "PATCH" => request.patch(path),
        other => panic!("method {other}"),
    }
    .authorization_bearer(token);
    if let Some(body) = body {
        req = req.json(body);
    }
    let response = req.await;
    Answer {
        status: response.status_code().as_u16(),
        text: response.text(),
    }
}

async fn insert_application(
    ctx: &AppContext,
    user_id: i64,
    status: &str,
) -> speaker_applications::Model {
    let reviewed = status != "pending";
    let reviewer = if reviewed {
        Some(
            create_admin(ctx, &format!("rev-{user_id}@example.test"))
                .await
                .id,
        )
    } else {
        None
    };
    speaker_applications::ActiveModel {
        user_id: Set(user_id),
        status: Set(status.to_string()),
        headline: Set("Seeded headline".to_string()),
        bio: Set("b".repeat(60)),
        expertise: Set(vec!["Rust".to_string()]),
        links: Set(json!([])),
        reviewed_by: Set(reviewer),
        reviewed_at: Set(reviewed.then(|| chrono::Utc::now().fixed_offset())),
        review_note: Set(reviewed.then(|| "Looks fine.".to_string())),
        ..Default::default()
    }
    .insert(&ctx.db)
    .await
    .expect("insert application")
}

// ---------------------------------------------------------------------------------------------
// BOLA on #20
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn another_users_application_is_indistinguishable_from_a_missing_one() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner_id, owner_token) = token_for(&request, &ctx, "owner@example.test").await;
        let (_, other_token) = token_for(&request, &ctx, "intruder@example.test").await;
        let application = insert_application(&ctx, owner_id, "pending").await;

        // The owner sees it.
        let own = send(
            &request,
            "GET",
            &format!("{ME_APPLICATIONS}/{}", application.pid),
            &owner_token,
            None,
        )
        .await;
        assert_eq!(own.status, 200, "{}", own.text);

        let foreign = send(
            &request,
            "GET",
            &format!("{ME_APPLICATIONS}/{}", application.pid),
            &other_token,
            None,
        )
        .await;
        let missing = send(
            &request,
            "GET",
            &format!("{ME_APPLICATIONS}/{UNKNOWN}"),
            &other_token,
            None,
        )
        .await;
        assert_eq!(foreign.status, 404, "404, not 403: {}", foreign.text);
        assert_eq!(missing.status, 404);
        assert_eq!(foreign.text, missing.text, "same body for both");
        assert_eq!(foreign.json()["error"], "not_found");

        // The intruder's list does not contain it either.
        let list = send(&request, "GET", ME_APPLICATIONS, &other_token, None).await;
        assert_eq!(list.status, 200);
        assert_eq!(list.json()["data"], json!([]));
        assert_eq!(list.json()["meta"]["total_items"], 0);
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// mass assignment
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn submit_ignores_privileged_fields() {
    request::<App, _, _>(|request, ctx| async move {
        let (caller_id, token) = token_for(&request, &ctx, "caller@example.test").await;
        let (victim_id, _) = token_for(&request, &ctx, "victim@example.test").await;
        let admin = create_admin(&ctx, "boss@example.test").await;

        let mut body = valid_application();
        body["status"] = json!("approved");
        body["user_id"] = json!(victim_id);
        body["reviewed_by"] = json!(admin.id);
        body["reviewed_at"] = json!("2020-01-01T00:00:00Z");
        body["id"] = json!(424_242);
        body["pid"] = json!(UNKNOWN);
        body["review_note"] = json!("Pre-approved");
        body["role"] = json!("admin");

        let answer = send(&request, "POST", ME_APPLICATIONS, &token, Some(&body)).await;
        assert_eq!(answer.status, 201, "{}", answer.text);
        let view = answer.json();
        assert_eq!(view["status"], "pending");
        assert_ne!(view["id"], UNKNOWN);
        assert!(view["reviewed_at"].is_null() && view["review_note"].is_null());

        let rows = speaker_applications::Entity::find()
            .all(&ctx.db)
            .await
            .unwrap();
        assert_eq!(rows.len(), 1, "one row, none for the victim");
        let row = &rows[0];
        assert_eq!(row.user_id, caller_id, "belongs to the caller");
        assert_eq!(row.status, "pending");
        assert!(row.reviewed_by.is_none() && row.reviewed_at.is_none());
        assert!(row.review_note.is_none());
        assert_ne!(row.id, 424_242);
        assert_ne!(row.pid.to_string(), UNKNOWN);
        assert_eq!(reload(&ctx, caller_id).await.role, "user", "role untouched");
        assert_eq!(reload(&ctx, victim_id).await.role, "user");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn profile_patch_cannot_move_the_profile_or_its_source() {
    request::<App, _, _>(|request, ctx| async move {
        let speaker = create_speaker(&ctx, "talker@example.test").await;
        let token = login(&request, "talker@example.test", TEST_PASSWORD).await;
        let other = create_speaker(&ctx, "other-talker@example.test").await;
        let foreign_application = insert_application(&ctx, other.id, "approved").await;
        let before = speaker_profiles::Entity::find()
            .filter(speaker_profiles::Column::UserId.eq(speaker.id))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        let other_before = speaker_profiles::Entity::find()
            .filter(speaker_profiles::Column::UserId.eq(other.id))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();

        let patch = json!({
            "headline": "A new headline",
            "user_id": other.id,
            "source_application_id": foreign_application.id,
            "id": 999,
            "created_at": "2001-01-01T00:00:00Z"
        });
        let answer = send(&request, "PATCH", ME_PROFILE, &token, Some(&patch)).await;
        assert_eq!(answer.status, 200, "{}", answer.text);
        assert_eq!(answer.json()["headline"], "A new headline");

        let after = speaker_profiles::Entity::find()
            .filter(speaker_profiles::Column::UserId.eq(speaker.id))
            .one(&ctx.db)
            .await
            .unwrap()
            .expect("still the caller's profile");
        assert_eq!(after.id, before.id);
        assert_eq!(after.user_id, speaker.id);
        assert_eq!(after.source_application_id, before.source_application_id);
        assert_eq!(after.created_at, before.created_at);
        assert_eq!(after.headline, "A new headline");
        // The other speaker's profile is untouched.
        let other_after = speaker_profiles::Entity::find()
            .filter(speaker_profiles::Column::UserId.eq(other.id))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(other_after, other_before);

        // Only forbidden fields: the whole row stays as it was (all columns).
        let snapshot = speaker_profiles::Entity::find_by_id(before.id)
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        let only = json!({"user_id": other.id, "source_application_id": foreign_application.id});
        let answer = send(&request, "PATCH", ME_PROFILE, &token, Some(&only)).await;
        assert_eq!(answer.status, 200, "{}", answer.text);
        let again = speaker_profiles::Entity::find_by_id(before.id)
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(again, snapshot, "no column changed, updated_at included");
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// no echo of submitted text
// ---------------------------------------------------------------------------------------------

fn with_field(field: &str, value: Value) -> Value {
    let mut body = valid_application();
    body[field] = value;
    body
}

#[tokio::test]
#[serial]
async fn oversize_bio_is_rejected_without_echoing_it() {
    request::<App, _, _>(|request, ctx| async move {
        let (user_id, token) = token_for(&request, &ctx, "wordy@example.test").await;
        let bio = format!("{MARKER} {}", "x".repeat(5000 - MARKER.len()));
        assert_eq!(bio.chars().count(), 5001);
        let answer = send(
            &request,
            "POST",
            ME_APPLICATIONS,
            &token,
            Some(&with_field("bio", json!(bio))),
        )
        .await;
        assert_eq!(answer.status, 400, "{}", answer.text);
        assert_eq!(answer.json()["error"], "validation_failed");
        assert_eq!(answer.json()["errors"]["bio"][0]["code"], "length");
        assert!(!answer.text.contains(MARKER), "{}", answer.text);
        assert!(
            answer.text.len() < 2000,
            "no giant echo: {}",
            answer.text.len()
        );
        let count = speaker_applications::Entity::find()
            .filter(speaker_applications::Column::UserId.eq(user_id))
            .all(&ctx.db)
            .await
            .unwrap()
            .len();
        assert_eq!(count, 0);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn error_bodies_never_contain_submitted_free_text() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = token_for(&request, &ctx, "typist@example.test").await;
        create_admin(&ctx, "boss@example.test").await;
        let admin_token = login(&request, "boss@example.test", TEST_PASSWORD).await;
        let target = create_user(&ctx, "target@example.test", TEST_PASSWORD, true).await;
        let application = insert_application(&ctx, target.id, "pending").await;
        let speaker = create_speaker(&ctx, "talker@example.test").await;
        let speaker_token = login(&request, "talker@example.test", TEST_PASSWORD).await;

        let long = |n: usize| MARKER.repeat(n);
        let bad_submissions = [
            with_field("headline", json!(long(16))),
            with_field("bio", json!(MARKER)),
            with_field("bio", json!(long(501))),
            with_field("expertise", json!([long(6)])),
            with_field("expertise", json!(MARKER)),
            with_field(
                "links",
                json!([{"label": MARKER, "url": format!("http://{MARKER}.example")}]),
            ),
            with_field("links", json!([{"label": "Blog", "url": MARKER}])),
            with_field("motivation", json!(long(201))),
            with_field("headline", json!([MARKER])),
        ];
        for body in &bad_submissions {
            let answer = send(&request, "POST", ME_APPLICATIONS, &token, Some(body)).await;
            assert_eq!(answer.status, 400, "{body}: {}", answer.text);
            assert!(!answer.text.contains(MARKER), "echo in {}", answer.text);
        }
        // Malformed JSON and a wrong content type.
        let raw = request
            .post(ME_APPLICATIONS)
            .authorization_bearer(&token)
            .content_type("application/json")
            .bytes(format!("{{\"headline\": \"{MARKER}").into())
            .await;
        assert_eq!(raw.status_code(), 400);
        assert!(!raw.text().contains(MARKER), "echo in {}", raw.text());

        // Profile PATCH.
        for body in [
            json!({"bio": MARKER}),
            json!({"headline": long(16)}),
            json!({"expertise": MARKER}),
            json!({"links": [{"label": MARKER, "url": MARKER}]}),
        ] {
            let answer = send(&request, "PATCH", ME_PROFILE, &speaker_token, Some(&body)).await;
            assert_eq!(answer.status, 400, "{body}: {}", answer.text);
            assert!(!answer.text.contains(MARKER), "echo in {}", answer.text);
        }

        // Admin bodies.
        let long_note = long(101);
        let admin_bodies = [
            (
                format!("{ADMIN_APPLICATIONS}/{}/reject", application.pid),
                json!({"note": long_note}),
            ),
            (
                format!("{ADMIN_APPLICATIONS}/{}/approve", application.pid),
                json!({"note": long_note}),
            ),
            (
                format!("{ADMIN_USERS}/{}/suspend", target.pid),
                json!({"reason": long_note}),
            ),
            (
                format!("{ADMIN_USERS}/{}/revoke-speaker", speaker.pid),
                json!({"reason": long_note}),
            ),
            (
                format!("{ADMIN_USERS}/{}/suspend", target.pid),
                json!({"reason": [MARKER]}),
            ),
        ];
        for (path, body) in &admin_bodies {
            let answer = send(&request, "POST", path, &admin_token, Some(body)).await;
            assert_eq!(answer.status, 400, "{path} {body}: {}", answer.text);
            assert!(!answer.text.contains(MARKER), "echo in {}", answer.text);
        }

        // Query strings and path ids.
        let long_q = long(11);
        for query in [
            format!("{ADMIN_USERS}?q={long_q}"),
            format!("{ADMIN_USERS}?role={MARKER}"),
            format!("{ADMIN_USERS}?status={MARKER}"),
            format!("{ADMIN_USERS}?sort={MARKER}"),
            format!("{ADMIN_USERS}?page={MARKER}"),
            format!("{ADMIN_USERS}?page_size={MARKER}"),
            format!("{ADMIN_APPLICATIONS}?status={MARKER}"),
            format!("{ADMIN_APPLICATIONS}?sort={MARKER}"),
            format!("{ADMIN_APPLICATIONS}?page={MARKER}"),
        ] {
            let answer = send(&request, "GET", &query, &admin_token, None).await;
            assert_eq!(answer.status, 400, "{query}: {}", answer.text);
            assert!(!answer.text.contains(MARKER), "echo in {}", answer.text);
        }
        for path in [
            format!("{ADMIN_USERS}/{MARKER}"),
            format!("{ADMIN_APPLICATIONS}/{MARKER}"),
            format!("{ME_APPLICATIONS}/{MARKER}"),
            format!("/api/v1/speakers/{MARKER}"),
        ] {
            let answer = send(&request, "GET", &path, &admin_token, None).await;
            assert_eq!(answer.status, 404, "{path}: {}", answer.text);
            assert!(!answer.text.contains(MARKER), "echo in {}", answer.text);
        }
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// views carry no secrets and no numeric ids
// ---------------------------------------------------------------------------------------------

const FORBIDDEN_KEYS: &[&str] = &[
    "password",
    "api_key",
    "reset_token",
    "reset_sent_at",
    "email_verification_token",
    "email_verification_sent_at",
    "token_version",
    "password_reset_generation",
    "email_verification_generation",
    "failed_login_attempts",
    "locked_until",
    "status_changed_by",
    "user_id",
    "source_application_id",
    "pid",
];

fn walk(value: &Value, path: &str, problems: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (key, inner) in map {
                let here = format!("{path}.{key}");
                if FORBIDDEN_KEYS.contains(&key.as_str()) {
                    problems.push(format!("forbidden key {here}"));
                }
                if (key == "id" || key.ends_with("_id") || key == "reviewed_by")
                    && inner.is_number()
                {
                    problems.push(format!("numeric id at {here}"));
                }
                if key == "id"
                    && inner
                        .as_str()
                        .is_some_and(|s| uuid::Uuid::parse_str(s).is_err())
                {
                    problems.push(format!("id is not a UUID at {here}"));
                }
                walk(inner, &here, problems);
            }
        }
        Value::Array(items) => {
            for (i, inner) in items.iter().enumerate() {
                walk(inner, &format!("{path}[{i}]"), problems);
            }
        }
        _ => {}
    }
}

fn assert_clean(label: &str, text: &str, secrets: &[String]) {
    let value: Value =
        serde_json::from_str(text).unwrap_or_else(|e| panic!("{label}: {e}: {text}"));
    let mut problems = Vec::new();
    walk(&value, "$", &mut problems);
    assert!(problems.is_empty(), "{label}: {problems:?}\n{text}");
    for secret in secrets {
        assert!(
            !text.contains(secret.as_str()),
            "{label}: secret value in {text}"
        );
    }
}

#[tokio::test]
#[serial]
async fn views_carry_no_secrets_and_no_numeric_ids() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "boss@example.test").await;
        let admin_token = login(&request, "boss@example.test", TEST_PASSWORD).await;
        let speaker = create_speaker(&ctx, "talker@example.test").await;
        let speaker_token = login(&request, "talker@example.test", TEST_PASSWORD).await;
        let revokee = create_speaker(&ctx, "revokee@example.test").await;
        let applicant = create_user(&ctx, "applicant@example.test", TEST_PASSWORD, true).await;
        let applicant_token = login(&request, "applicant@example.test", TEST_PASSWORD).await;
        let approvee = create_user(&ctx, "approvee@example.test", TEST_PASSWORD, true).await;
        let submitter = create_user(&ctx, "submitter@example.test", TEST_PASSWORD, true).await;
        let submitter_token = login(&request, "submitter@example.test", TEST_PASSWORD).await;
        let suspendee = create_user(&ctx, "suspendee@example.test", TEST_PASSWORD, true).await;

        // Every user row gets secret-looking values (after the logins, which a lockout would stop).
        let everyone = [
            &admin, &speaker, &revokee, &applicant, &approvee, &submitter, &suspendee,
        ];
        let mut secrets = vec![TEST_PASSWORD.to_string()];
        for user in everyone {
            execute(
                &ctx,
                "UPDATE users SET failed_login_attempts = 3, locked_until = now() + interval '1 hour', \
                 reset_token = $2, email_verification_token = $3, api_key = $4, \
                 reset_sent_at = now(), email_verification_sent_at = now() WHERE id = $1",
                vec![
                    user.id.into(),
                    format!("secret-reset-digest-{}", user.id).into(),
                    format!("secret-verify-digest-{}", user.id).into(),
                    format!("secret-api-key-{}", user.id).into(),
                ],
            )
            .await;
            let row = reload(&ctx, user.id).await;
            secrets.extend([
                row.password,
                row.api_key,
                row.reset_token.expect("reset token"),
                row.email_verification_token.expect("verification token"),
            ]);
        }

        let rejected = insert_application(&ctx, applicant.id, "rejected").await;
        let pending = insert_application(&ctx, applicant.id, "pending").await;
        let to_approve = insert_application(&ctx, approvee.id, "pending").await;

        let mut views: Vec<(String, Answer)> = Vec::new();
        // Results of every write action are views too.
        let (a, b) = (admin_token.as_str(), submitter_token.as_str());
        let writes = [
            (
                "submit result",
                "POST",
                ME_APPLICATIONS.to_string(),
                b,
                Some(valid_application()),
            ),
            (
                "patch profile result",
                "PATCH",
                ME_PROFILE.to_string(),
                speaker_token.as_str(),
                Some(json!({"headline": "A fresh headline"})),
            ),
            (
                "approve result",
                "POST",
                format!("{ADMIN_APPLICATIONS}/{}/approve", to_approve.pid),
                a,
                Some(json!({"note": "Welcome."})),
            ),
            (
                "reject result",
                "POST",
                format!("{ADMIN_APPLICATIONS}/{}/reject", pending.pid),
                a,
                Some(json!({"note": "Not now."})),
            ),
            (
                "suspend result",
                "POST",
                format!("{ADMIN_USERS}/{}/suspend", suspendee.pid),
                a,
                Some(json!({"reason": "Checking the response."})),
            ),
            (
                "reactivate result",
                "POST",
                format!("{ADMIN_USERS}/{}/reactivate", suspendee.pid),
                a,
                None,
            ),
            (
                "revoke result",
                "POST",
                format!("{ADMIN_USERS}/{}/revoke-speaker", revokee.pid),
                a,
                Some(json!({"reason": "Checking the response."})),
            ),
        ];
        for (label, method, path, token, body) in writes {
            let answer = send(&request, method, &path, token, body.as_ref()).await;
            views.push((label.to_string(), answer));
        }

        let reads = [
            (
                "public speaker",
                format!("/api/v1/speakers/{}", speaker.pid),
                "",
            ),
            ("my profile", ME_PROFILE.to_string(), speaker_token.as_str()),
            (
                "my applications",
                ME_APPLICATIONS.to_string(),
                applicant_token.as_str(),
            ),
            (
                "my application",
                format!("{ME_APPLICATIONS}/{}", pending.pid),
                applicant_token.as_str(),
            ),
            (
                "admin applications (pending)",
                format!("{ADMIN_APPLICATIONS}?status=pending"),
                a,
            ),
            (
                "admin applications (rejected)",
                format!("{ADMIN_APPLICATIONS}?status=rejected"),
                a,
            ),
            (
                "admin applications (approved)",
                format!("{ADMIN_APPLICATIONS}?status=approved"),
                a,
            ),
            (
                "admin application",
                format!("{ADMIN_APPLICATIONS}/{}", rejected.pid),
                a,
            ),
            (
                "admin application (approved)",
                format!("{ADMIN_APPLICATIONS}/{}", to_approve.pid),
                a,
            ),
            ("admin users", ADMIN_USERS.to_string(), a),
        ];
        for (label, path, token) in reads {
            views.push((
                label.to_string(),
                send(&request, "GET", &path, token, None).await,
            ));
        }
        for user in everyone {
            views.push((
                format!("admin user {}", user.email),
                send(&request, "GET", &format!("{ADMIN_USERS}/{}", user.pid), a, None).await,
            ));
        }

        for (label, answer) in &views {
            assert!(
                matches!(answer.status, 200 | 201),
                "{label}: {} {}",
                answer.status,
                answer.text
            );
            assert_clean(label, &answer.text, &secrets);
        }
        let view = |label: &str| {
            &views
                .iter()
                .find(|(l, _)| l == label)
                .unwrap_or_else(|| panic!("no view {label}"))
                .1
        };
        assert_eq!(view("submit result").status, 201);
        let approved = view("admin applications (approved)").json();
        assert_eq!(approved["meta"]["total_items"], 1, "approved list is not empty");
        assert_eq!(approved["data"].as_array().unwrap().len(), 1);

        // The public view also hides the email, and admin views expose it only where intended.
        let public = &view("public speaker").text;
        assert!(!public.contains("talker@example.test"));
        assert!(!public.contains("created_at") && !public.contains("role"));
        let body = view("admin application").json();
        assert_eq!(body["applicant"]["email"], "applicant@example.test");
        assert!(body["reviewed_by"]["id"].is_string());
        assert!(body["reviewed_by"].get("email").is_none());
    })
    .await;
}
