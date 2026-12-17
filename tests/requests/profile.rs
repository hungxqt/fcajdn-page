//! Applicant profile (curated registration Task 2): `PATCH /api/v1/me` profile fields (API-09),
//! `409 profile_incomplete` on `API-17` and `API-21`, owner-and-Admin visibility, and nullable
//! columns keeping signup, fixtures and `create_admin` working.

use event_platform::app::App;
use loco_rs::{testing::prelude::*, TestServer};
use sea_orm::{ConnectionTrait, DbBackend, Statement};
use serde_json::{json, Value};
use serial_test::serial;

use crate::support::{
    by_email, create_admin, create_user_without_profile, fetch_guest_csrf, insert_event, login,
    reload, TestRequestSessionExt, TestSession, TEST_PASSWORD,
};

const LINKEDIN: &str = "https://www.linkedin.com/in/lan-nguyen";
const FACEBOOK: &str = "https://www.facebook.com/lan.nguyen";
const REASON: &str = "Attending to learn production Rust and observability.";

fn json_body(text: &str) -> Value {
    if text.is_empty() {
        return Value::Null;
    }
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

async fn patch_me(request: &TestServer, token: &TestSession, body: &Value) -> (u16, Value) {
    let response = request
        .patch("/api/v1/me")
        .with_session(token)
        .json(body)
        .await;
    (response.status_code().as_u16(), json_body(&response.text()))
}

async fn get_me(request: &TestServer, token: &TestSession) -> Value {
    let response = request.get("/api/v1/me").with_session(token).await;
    assert_eq!(response.status_code(), 200, "{}", response.text());
    json_body(&response.text())
}

fn full_profile() -> Value {
    json!({
        "occupation_status": "student",
        "school_name": "  Đại học Bách Khoa  ",
        "cloud_experience_band": "lt_1",
        "linkedin_url": " HTTPS://VN.LINKEDIN.COM:443/in/lan-nguyen/?trk=test#me ",
        "facebook_url": "https://m.facebook.com/lan.nguyen/?fbclid=test",
    })
}

async fn apply(request: &TestServer, token: &TestSession, event: &str) -> (u16, Value) {
    let response = request
        .post(&format!("/api/v1/events/{event}/registrations"))
        .with_session(token)
        .json(&json!({ "reason": REASON }))
        .await;
    (response.status_code().as_u16(), json_body(&response.text()))
}

async fn submit(request: &TestServer, token: &TestSession, event: &str) -> (u16, Value) {
    let response = request
        .post(&format!("/api/v1/events/{event}/speaker-submissions"))
        .with_session(token)
        .json(&json!({ "topic_title": "Ownership guards in Rust" }))
        .await;
    (response.status_code().as_u16(), json_body(&response.text()))
}

async fn count(ctx: &loco_rs::app::AppContext, table: &str) -> i64 {
    ctx.db
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            format!("SELECT count(*)::bigint AS n FROM {table}"),
        ))
        .await
        .unwrap()
        .unwrap()
        .try_get::<i64>("", "n")
        .unwrap()
}

#[tokio::test]
#[serial]
async fn patch_me_saves_trims_returns_and_clears_the_profile() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user_without_profile(&ctx, "prof@example.com", TEST_PASSWORD, true).await;
        let token = login(&request, "prof@example.com", TEST_PASSWORD).await;

        let before = get_me(&request, &token).await;
        assert_eq!(before["profile"]["complete"], false);
        assert!(before["profile"]["occupation_status"].is_null());

        let (status, body) = patch_me(&request, &token, &full_profile()).await;
        assert_eq!(status, 200, "{body}");
        let profile = &body["profile"];
        assert_eq!(profile["occupation_status"], "student");
        assert_eq!(profile["school_name"], "Đại học Bách Khoa");
        assert_eq!(profile["cloud_experience_band"], "lt_1");
        assert_eq!(profile["linkedin_url"], LINKEDIN);
        assert_eq!(profile["facebook_url"], FACEBOOK);
        assert!(profile["job_title"].is_null());
        assert!(profile["company_name"].is_null());
        assert_eq!(profile["complete"], true);
        assert_eq!(profile["missing_fields"], json!([]));
        assert_eq!(
            body["name"], "Test User",
            "name untouched by a profile patch"
        );

        let stored = reload(&ctx, user.id).await;
        assert_eq!(stored.school_name.as_deref(), Some("Đại học Bách Khoa"));
        assert_eq!(stored.linkedin_url.as_deref(), Some(LINKEDIN));
        assert_eq!(stored.facebook_url.as_deref(), Some(FACEBOOK));

        // Partial patch: unchanged fields stay; an empty string clears an optional field.
        let (status, body) = patch_me(
            &request,
            &token,
            &json!({"company_name": "  ACME  ", "job_title": "Intern"}),
        )
        .await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(body["profile"]["company_name"], "ACME");
        assert_eq!(body["profile"]["occupation_status"], "student");
        let (status, body) = patch_me(&request, &token, &json!({"company_name": "   "})).await;
        assert_eq!(status, 200, "{body}");
        assert!(body["profile"]["company_name"].is_null());

        // Clearing a required field is allowed on PATCH; the gate catches it at apply time.
        let (status, body) = patch_me(&request, &token, &json!({"linkedin_url": ""})).await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(body["profile"]["complete"], false);
        assert_eq!(body["profile"]["missing_fields"], json!(["linkedin_url"]));
    })
    .await;
}

#[tokio::test]
#[serial]
async fn patch_me_rejects_invalid_profile_values_without_partial_writes() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user_without_profile(&ctx, "bad@example.com", TEST_PASSWORD, true).await;
        let token = login(&request, "bad@example.com", TEST_PASSWORD).await;

        let long_link = format!("https://example.com/{}", "a".repeat(520));
        let cases: Vec<(&str, Value, &str)> = vec![
            ("occupation_status", json!("retired"), "invalid"),
            ("cloud_experience_band", json!("10_plus"), "invalid"),
            (
                "linkedin_url",
                json!("http://linkedin.com/in/x"),
                "invalid_url",
            ),
            ("facebook_url", json!("javascript:alert(1)"), "invalid_url"),
            ("facebook_url", json!("https://"), "invalid_url"),
            ("facebook_url", json!("https://n/a"), "invalid_url"),
            (
                "linkedin_url",
                json!("https://linkedin.com/in/la\tn"),
                "invalid_url",
            ),
            (
                "linkedin_url",
                json!("https://linkedin.com/in/lan\n"),
                "invalid_url",
            ),
            ("linkedin_url", json!("https://a b.com"), "invalid_url"),
            ("linkedin_url", json!(long_link), "too_long"),
            ("school_name", json!("s".repeat(201)), "too_long"),
            ("job_title", json!("j".repeat(201)), "too_long"),
            ("company_name", json!("c".repeat(201)), "too_long"),
        ];
        for (field, value, code) in cases {
            let (status, body) = patch_me(
                &request,
                &token,
                &json!({"name": "Should Not Save", field: value}),
            )
            .await;
            assert_eq!(status, 400, "{field}: {body}");
            assert_eq!(body["error"], "validation_failed", "{field}");
            assert_eq!(body["errors"][field][0]["code"], code, "{field}: {body}");
            assert!(body["errors"][field][0]["message"].is_string());
        }

        let stored = reload(&ctx, user.id).await;
        assert_eq!(stored.name, "Test User", "a rejected patch writes nothing");
        assert!(stored.occupation_status.is_none());

        let guest = fetch_guest_csrf(&request).await;
        let response = request
            .patch("/api/v1/me")
            .with_guest_csrf(&guest)
            .json(&json!({"occupation_status": "student"}))
            .await;
        assert_eq!(response.status_code(), 401);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn apply_without_a_complete_profile_is_409_profile_incomplete_and_creates_nothing() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "prof-admin@example.com").await;
        let user =
            create_user_without_profile(&ctx, "empty@example.com", TEST_PASSWORD, true).await;
        let token = login(&request, "empty@example.com", TEST_PASSWORD).await;
        let event = insert_event(&ctx, admin.id, "published", &[]).await;

        let (status, body) = apply(&request, &token, &event).await;
        assert_eq!(status, 409, "{body}");
        assert_eq!(body["error"], "profile_incomplete");
        assert_eq!(
            body["errors"]["missing_fields"],
            json!([
                "occupation_status",
                "cloud_experience_band",
                "linkedin_url",
                "facebook_url"
            ])
        );
        assert_eq!(count(&ctx, "event_participations").await, 0);
        assert_eq!(count(&ctx, "attendee_applications").await, 0);

        // Student without a school: the conditional field is reported.
        let (status, _) = patch_me(
            &request,
            &token,
            &json!({
                "occupation_status": "student",
                "cloud_experience_band": "gt_5",
                "linkedin_url": LINKEDIN,
            }),
        )
        .await;
        assert_eq!(status, 200);
        ctx.db
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "UPDATE users SET linkedin_url = 'https://n/a' WHERE id = $1",
                [user.id.into()],
            ))
            .await
            .unwrap();
        let (status, body) = apply(&request, &token, &event).await;
        assert_eq!(status, 409);
        let fields = json!(["school_name", "linkedin_url", "facebook_url"]);
        assert_eq!(body["errors"]["missing_fields"], fields);
        let me = get_me(&request, &token).await;
        assert_eq!(me["profile"]["missing_fields"], fields);
        assert_eq!(me["profile"]["linkedin_url"], "https://n/a");
        assert_eq!(count(&ctx, "event_participations").await, 0);
        assert_eq!(count(&ctx, "attendee_applications").await, 0);

        // Working without a job title.
        let (status, _) = patch_me(
            &request,
            &token,
            &json!({"occupation_status": "working", "facebook_url": FACEBOOK}),
        )
        .await;
        assert_eq!(status, 200);
        let (_, body) = apply(&request, &token, &event).await;
        assert_eq!(
            body["errors"]["missing_fields"],
            json!(["job_title", "linkedin_url"])
        );

        // Complete it: the same call now succeeds.
        let (status, _) = patch_me(
            &request,
            &token,
            &json!({"job_title": "SRE", "linkedin_url": LINKEDIN}),
        )
        .await;
        assert_eq!(status, 200);
        let (status, body) = apply(&request, &token, &event).await;
        assert_eq!(status, 201, "{body}");
        assert_eq!(count(&ctx, "event_participations").await, 1);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn speaker_submit_without_a_complete_profile_is_409_profile_incomplete() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "prof-admin2@example.com").await;
        let user =
            create_user_without_profile(&ctx, "speaker@example.com", TEST_PASSWORD, true).await;
        let token = login(&request, "speaker@example.com", TEST_PASSWORD).await;
        let event = insert_event(&ctx, admin.id, "published", &[]).await;

        let (status, body) = submit(&request, &token, &event).await;
        assert_eq!(status, 409, "{body}");
        assert_eq!(body["error"], "profile_incomplete");
        assert_eq!(
            body["errors"]["missing_fields"],
            json!([
                "occupation_status",
                "cloud_experience_band",
                "linkedin_url",
                "facebook_url"
            ])
        );
        assert_eq!(count(&ctx, "event_participations").await, 0);
        assert_eq!(count(&ctx, "speaker_submissions").await, 0);

        let (status, _) = patch_me(&request, &token, &full_profile()).await;
        assert_eq!(status, 200);
        ctx.db
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "UPDATE users SET facebook_url = 'https://n/a' WHERE id = $1",
                [user.id.into()],
            ))
            .await
            .unwrap();
        let (status, body) = submit(&request, &token, &event).await;
        assert_eq!(status, 409, "{body}");
        assert_eq!(body["errors"]["missing_fields"], json!(["facebook_url"]));
        assert_eq!(count(&ctx, "speaker_submissions").await, 0);

        let (status, _) = patch_me(&request, &token, &json!({"facebook_url": FACEBOOK})).await;
        assert_eq!(status, 200);
        let (status, body) = submit(&request, &token, &event).await;
        assert_eq!(status, 201, "{body}");
        assert_eq!(count(&ctx, "speaker_submissions").await, 1);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn profile_links_are_visible_only_to_the_owner_and_admins() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "vis-admin@example.com").await;
        let admin_token = login(&request, "vis-admin@example.com", TEST_PASSWORD).await;
        let owner =
            create_user_without_profile(&ctx, "owner@example.com", TEST_PASSWORD, true).await;
        let owner_token = login(&request, "owner@example.com", TEST_PASSWORD).await;
        create_user_without_profile(&ctx, "other@example.com", TEST_PASSWORD, true).await;
        let other_token = login(&request, "other@example.com", TEST_PASSWORD).await;
        let event = insert_event(&ctx, admin.id, "published", &[]).await;

        let (status, _) = patch_me(&request, &owner_token, &full_profile()).await;
        assert_eq!(status, 200);
        let (status, _) = apply(&request, &owner_token, &event).await;
        assert_eq!(status, 201);

        // Another user's own view carries only their own (empty) profile.
        let other_me = get_me(&request, &other_token).await;
        assert!(other_me["profile"]["linkedin_url"].is_null());
        assert!(!other_me.to_string().contains("lan-nguyen"));

        // Public and participant-facing event payloads never carry profile data.
        for token in [None, Some(&other_token), Some(&owner_token)] {
            for path in [
                "/api/v1/events".to_string(),
                format!("/api/v1/events/{event}"),
            ] {
                let mut req = request.get(&path);
                if let Some(t) = token {
                    req = req.with_session(t);
                }
                let text = req.await.text();
                for needle in ["lan-nguyen", "lan.nguyen", "Bách Khoa", "linkedin_url"] {
                    assert!(!text.contains(needle), "{path} leaked {needle}: {text}");
                }
            }
        }

        // A plain user cannot read another user's account; an Admin sees the profile.
        let path = format!("/api/v1/admin/users/{}", owner.pid);
        let forbidden = request.get(&path).with_session(&other_token).await;
        assert_eq!(forbidden.status_code(), 403);
        assert!(!forbidden.text().contains("lan-nguyen"));
        let as_admin = request.get(&path).with_session(&admin_token).await;
        assert_eq!(as_admin.status_code(), 200, "{}", as_admin.text());
        assert_eq!(
            json_body(&as_admin.text())["profile"]["linkedin_url"],
            LINKEDIN
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn nullable_profile_columns_keep_signup_fixtures_and_admin_grant_working() {
    request::<App, _, _>(|request, ctx| async move {
        let guest = fetch_guest_csrf(&request).await;
        let response = request
            .post("/api/v1/auth/register")
            .with_guest_csrf(&guest)
            .json(&json!({
                "email": "signup@example.com",
                "password": TEST_PASSWORD,
                "name": "Sign Up"
            }))
            .await;
        assert_eq!(response.status_code(), 202, "{}", response.text());
        let signed_up = by_email(&ctx, "signup@example.com").await;
        assert!(signed_up.occupation_status.is_none());
        assert!(signed_up.linkedin_url.is_none());

        // A fixture and an Admin created without any profile can sign in and read /me.
        create_user_without_profile(&ctx, "plain@example.com", TEST_PASSWORD, true).await;
        let admin = create_admin(&ctx, "plain-admin@example.com").await;
        let token = login(&request, "plain-admin@example.com", TEST_PASSWORD).await;
        let me = get_me(&request, &token).await;
        assert_eq!(me["role"], "admin");
        assert_eq!(me["id"], admin.pid.to_string());
        let token = login(&request, "plain@example.com", TEST_PASSWORD).await;
        let me = get_me(&request, &token).await;
        assert_eq!(me["profile"]["complete"], false);
        assert_eq!(me["profile"]["company_name"], Value::Null);
    })
    .await;
}
