//! Endpoints #33 to #36 (design 8.5.3, 9.3, TC-SPK-*).

use event_platform::{
    app::App,
    models::_entities::{speaker_applications, speaker_profiles, users},
};
use loco_rs::{app::AppContext, testing::prelude::*, TestServer};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbBackend, EntityTrait, PaginatorTrait, QueryFilter, Statement,
};
use serde_json::{json, Value};
use serial_test::serial;

use crate::support::{
    create_admin, create_speaker, create_user, execute, login, mock_server, reload,
    valid_application, TEST_PASSWORD,
};

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

const BASE: &str = "/api/v1/admin/speaker-applications";

/// A verified user with a pending application submitted through the API.
async fn applicant(
    request: &TestServer,
    ctx: &AppContext,
    email: &str,
) -> (users::Model, String, String) {
    let user = create_user(ctx, email, TEST_PASSWORD, true).await;
    let token = login(request, email, TEST_PASSWORD).await;
    let response = request
        .post("/api/v1/me/speaker-applications")
        .authorization_bearer(&token)
        .json(&valid_application())
        .await;
    assert_eq!(response.status_code(), 201, "{}", response.text());
    let id = json_body(&response.text())["id"]
        .as_str()
        .unwrap()
        .to_string();
    (user, token, id)
}

async fn admin(request: &TestServer, ctx: &AppContext, email: &str) -> (users::Model, String) {
    let admin = create_admin(ctx, email).await;
    let token = login(request, email, TEST_PASSWORD).await;
    (admin, token)
}

async fn post(request: &TestServer, token: &str, path: &str, body: &Value) -> (u16, Value) {
    let response = request
        .post(path)
        .authorization_bearer(token)
        .json(body)
        .await;
    (response.status_code().as_u16(), json_body(&response.text()))
}

async fn application(ctx: &AppContext, pid: &str) -> speaker_applications::Model {
    speaker_applications::Entity::find()
        .filter(speaker_applications::Column::Pid.eq(uuid::Uuid::parse_str(pid).unwrap()))
        .one(&ctx.db)
        .await
        .unwrap()
        .expect("application exists")
}

async fn profile_of(ctx: &AppContext, user_id: i64) -> Option<speaker_profiles::Model> {
    speaker_profiles::Entity::find()
        .filter(speaker_profiles::Column::UserId.eq(user_id))
        .one(&ctx.db)
        .await
        .unwrap()
}

/// Design 19.3, third query: a speaker without a profile.
async fn speakers_without_profile(ctx: &AppContext) -> usize {
    ctx.db
        .query_all_raw(Statement::from_string(
            DbBackend::Postgres,
            "SELECT u.id FROM users u WHERE u.role = 'speaker' \
             AND NOT EXISTS (SELECT 1 FROM speaker_profiles p WHERE p.user_id = u.id)",
        ))
        .await
        .unwrap()
        .len()
}

#[tokio::test]
#[serial]
async fn approve_promotes_the_applicant_and_writes_the_profile() {
    request::<App, _, _>(|request, ctx| async move {
        let (user, user_token, id) = applicant(&request, &ctx, "hopeful@example.com").await;
        let (admin, admin_token) = admin(&request, &ctx, "boss@example.com").await;

        let (status, body) = post(
            &request,
            &admin_token,
            &format!("{BASE}/{id}/approve"),
            &json!({"note": "  Welcome aboard.  "}),
        )
        .await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(body["id"], id);
        assert_eq!(body["status"], "approved");
        assert_eq!(body["review_note"], "Welcome aboard.");
        assert!(body["reviewed_at"].as_str().unwrap().ends_with('Z'));

        // Application row.
        let app = application(&ctx, &id).await;
        assert_eq!(app.status, "approved");
        assert_eq!(app.reviewed_by, Some(admin.id));
        assert!(app.reviewed_at.is_some());
        assert_eq!(app.review_note.as_deref(), Some("Welcome aboard."));

        // User: role changed, token_version untouched (7.11).
        let after = reload(&ctx, user.id).await;
        assert_eq!(after.role, "speaker");
        assert_eq!(after.token_version, user.token_version);

        // Profile created from the application content.
        let profile = profile_of(&ctx, user.id).await.expect("profile");
        assert_eq!(profile.headline, app.headline);
        assert_eq!(profile.bio, app.bio);
        assert_eq!(profile.expertise, app.expertise);
        assert_eq!(profile.links, app.links);
        assert_eq!(profile.source_application_id, Some(app.id));

        // The old token keeps working and `/me` shows the new role immediately.
        let me = request
            .get("/api/v1/me")
            .authorization_bearer(&user_token)
            .await;
        assert_eq!(me.status_code(), 200);
        assert_eq!(json_body(&me.text())["role"], "speaker");
        let profile_response = request
            .get("/api/v1/me/speaker-profile")
            .authorization_bearer(&user_token)
            .await;
        assert_eq!(profile_response.status_code(), 200);

        assert_eq!(speakers_without_profile(&ctx).await, 0);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn approve_without_a_body_is_allowed_and_a_second_approve_changes_nothing() {
    request::<App, _, _>(|request, ctx| async move {
        let (user, _, id) = applicant(&request, &ctx, "twice@example.com").await;
        let (_, admin_token) = admin(&request, &ctx, "boss2@example.com").await;
        let path = format!("{BASE}/{id}/approve");

        // No body at all.
        let response = request.post(&path).authorization_bearer(&admin_token).await;
        assert_eq!(response.status_code(), 200, "{}", response.text());
        let first = application(&ctx, &id).await;
        let first_user = reload(&ctx, user.id).await;
        let first_profile = profile_of(&ctx, user.id).await.unwrap();
        assert!(first.review_note.is_none());

        // Again, now with a note and a different admin: 200 and nothing changes.
        let (_, other_token) = admin(&request, &ctx, "boss3@example.com").await;
        let (status, body) = post(&request, &other_token, &path, &json!({"note": "late"})).await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(body["status"], "approved");
        assert_eq!(application(&ctx, &id).await, first);
        assert_eq!(
            reload(&ctx, user.id).await.updated_at,
            first_user.updated_at
        );
        assert_eq!(profile_of(&ctx, user.id).await.unwrap(), first_profile);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn approve_validates_the_note() {
    request::<App, _, _>(|request, ctx| async move {
        let (user, _, id) = applicant(&request, &ctx, "noted@example.com").await;
        let (_, admin_token) = admin(&request, &ctx, "boss4@example.com").await;
        let path = format!("{BASE}/{id}/approve");
        let (status, body) = post(
            &request,
            &admin_token,
            &path,
            &json!({"note": "n".repeat(1001)}),
        )
        .await;
        assert_eq!(status, 400);
        assert_eq!(body["error"], "validation_failed");
        let response = request
            .post(&path)
            .authorization_bearer(&admin_token)
            .text("{not json")
            .content_type("application/json")
            .await;
        assert_eq!(response.status_code(), 400);
        let out = json_body(&response.text());
        assert_eq!(out["error"], "invalid_request");
        assert!(!response.text().contains("not json"));
        assert_eq!(application(&ctx, &id).await.status, "pending");
        assert_eq!(reload(&ctx, user.id).await.role, "user");
        // 1000 characters is fine.
        let (status, _) = post(
            &request,
            &admin_token,
            &path,
            &json!({"note": "n".repeat(1000)}),
        )
        .await;
        assert_eq!(status, 200);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn approve_of_a_rejected_application_is_a_conflict() {
    request::<App, _, _>(|request, ctx| async move {
        let (user, _, id) = applicant(&request, &ctx, "denied@example.com").await;
        let (_, admin_token) = admin(&request, &ctx, "boss5@example.com").await;
        let (status, _) = post(
            &request,
            &admin_token,
            &format!("{BASE}/{id}/reject"),
            &json!({"note": "No."}),
        )
        .await;
        assert_eq!(status, 200);
        let (status, body) = post(
            &request,
            &admin_token,
            &format!("{BASE}/{id}/approve"),
            &json!({}),
        )
        .await;
        assert_eq!(status, 409);
        assert_eq!(body["error"], "application_not_pending");
        assert_eq!(application(&ctx, &id).await.status, "rejected");
        assert_eq!(reload(&ctx, user.id).await.role, "user");
        assert!(profile_of(&ctx, user.id).await.is_none());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn approve_refuses_a_suspended_or_already_promoted_applicant() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, admin_token) = admin(&request, &ctx, "boss6@example.com").await;

        // Suspended applicant.
        let (frozen, _, id) = applicant(&request, &ctx, "frozen@example.com").await;
        execute(
            &ctx,
            "UPDATE users SET status = 'suspended', status_reason = 'abuse' WHERE id = $1",
            vec![frozen.id.into()],
        )
        .await;
        let (status, body) = post(
            &request,
            &admin_token,
            &format!("{BASE}/{id}/approve"),
            &json!({}),
        )
        .await;
        assert_eq!(status, 409, "{body}");
        assert_eq!(body["error"], "applicant_not_active");
        assert_eq!(application(&ctx, &id).await.status, "pending");
        assert_eq!(reload(&ctx, frozen.id).await.role, "user");
        assert!(profile_of(&ctx, frozen.id).await.is_none());

        // Applicant that became a speaker through another path.
        let (other, _, id) = applicant(&request, &ctx, "already@example.com").await;
        execute(
            &ctx,
            "UPDATE users SET role = 'speaker' WHERE id = $1",
            vec![other.id.into()],
        )
        .await;
        let (status, body) = post(
            &request,
            &admin_token,
            &format!("{BASE}/{id}/approve"),
            &json!({}),
        )
        .await;
        assert_eq!(status, 409, "{body}");
        assert_eq!(body["error"], "applicant_not_active");
        assert_eq!(application(&ctx, &id).await.status, "pending");
        assert!(profile_of(&ctx, other.id).await.is_none());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn re_approval_after_revocation_upserts_the_existing_profile() {
    request::<App, _, _>(|request, ctx| async move {
        let (user, user_token, first_id) = applicant(&request, &ctx, "back@example.com").await;
        let (_, admin_token) = admin(&request, &ctx, "boss7@example.com").await;
        let (status, _) = post(
            &request,
            &admin_token,
            &format!("{BASE}/{first_id}/approve"),
            &json!({}),
        )
        .await;
        assert_eq!(status, 200);
        let first_profile = profile_of(&ctx, user.id).await.unwrap();

        // Revoked by SQL (WS-C owns the endpoint), then a second application.
        execute(
            &ctx,
            "UPDATE users SET role = 'user', token_version = token_version + 1 WHERE id = $1",
            vec![user.id.into()],
        )
        .await;
        let user_token = {
            let _ = user_token;
            login(&request, "back@example.com", TEST_PASSWORD).await
        };
        let mut body = valid_application();
        body["headline"] = json!("A brand new headline");
        let response = request
            .post("/api/v1/me/speaker-applications")
            .authorization_bearer(&user_token)
            .json(&body)
            .await;
        assert_eq!(response.status_code(), 201, "{}", response.text());
        let second_id = json_body(&response.text())["id"]
            .as_str()
            .unwrap()
            .to_string();

        let (status, _) = post(
            &request,
            &admin_token,
            &format!("{BASE}/{second_id}/approve"),
            &json!({}),
        )
        .await;
        assert_eq!(status, 200);
        let rows = speaker_profiles::Entity::find()
            .filter(speaker_profiles::Column::UserId.eq(user.id))
            .count(&ctx.db)
            .await
            .unwrap();
        assert_eq!(rows, 1);
        let profile = profile_of(&ctx, user.id).await.unwrap();
        assert_eq!(profile.id, first_profile.id);
        assert_eq!(profile.headline, "A brand new headline");
        assert_eq!(
            profile.source_application_id,
            Some(application(&ctx, &second_id).await.id)
        );
        assert_eq!(profile.created_at, first_profile.created_at);
        assert!(profile.updated_at > first_profile.updated_at);
        assert_eq!(reload(&ctx, user.id).await.role, "speaker");
        assert_eq!(speakers_without_profile(&ctx).await, 0);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn reject_requires_a_note_and_leaves_users_alone() {
    request::<App, _, _>(|request, ctx| async move {
        let (user, user_token, id) = applicant(&request, &ctx, "nope@example.com").await;
        let (admin, admin_token) = admin(&request, &ctx, "boss8@example.com").await;
        let path = format!("{BASE}/{id}/reject");

        // A missing or null note fails to deserialize (`invalid_request`, app-wide rule);
        // rule violations are `validation_failed`.
        for (body, code) in [
            (json!({}), "invalid_request"),
            (json!({"note": null}), "invalid_request"),
            (json!({"note": ""}), "validation_failed"),
            (json!({"note": "   "}), "validation_failed"),
            (json!({"note": "n".repeat(1001)}), "validation_failed"),
        ] {
            let (status, out) = post(&request, &admin_token, &path, &body).await;
            assert_eq!(status, 400, "{body}: {out}");
            assert_eq!(out["error"], code, "{body}: {out}");
            if code == "validation_failed" {
                assert_eq!(out["errors"]["note"][0]["code"], "length", "{body}");
            }
        }
        assert_eq!(application(&ctx, &id).await.status, "pending");

        let (status, out) = post(
            &request,
            &admin_token,
            &path,
            &json!({"note": "  Needs more detail.  "}),
        )
        .await;
        assert_eq!(status, 200, "{out}");
        assert_eq!(out["status"], "rejected");
        assert_eq!(out["review_note"], "Needs more detail.");
        assert!(out["reviewed_at"].is_string());
        let app = application(&ctx, &id).await;
        assert_eq!(app.status, "rejected");
        assert_eq!(app.reviewed_by, Some(admin.id));
        assert_eq!(app.review_note.as_deref(), Some("Needs more detail."));

        // Users untouched.
        let after = reload(&ctx, user.id).await;
        assert_eq!(after.role, "user");
        assert_eq!(after.token_version, user.token_version);
        assert!(profile_of(&ctx, user.id).await.is_none());
        let me = request
            .get("/api/v1/me")
            .authorization_bearer(&user_token)
            .await;
        assert_eq!(me.status_code(), 200);

        // Rejecting again: 200, nothing changes (the first note stays).
        let (status, out) = post(
            &request,
            &admin_token,
            &path,
            &json!({"note": "Second thoughts"}),
        )
        .await;
        assert_eq!(status, 200, "{out}");
        assert_eq!(out["review_note"], "Needs more detail.");
        assert_eq!(application(&ctx, &id).await, app);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn reject_of_an_approved_application_is_a_conflict() {
    request::<App, _, _>(|request, ctx| async move {
        let (user, _, id) = applicant(&request, &ctx, "won@example.com").await;
        let (_, admin_token) = admin(&request, &ctx, "boss9@example.com").await;
        let (status, _) = post(
            &request,
            &admin_token,
            &format!("{BASE}/{id}/approve"),
            &json!({}),
        )
        .await;
        assert_eq!(status, 200);
        let (status, body) = post(
            &request,
            &admin_token,
            &format!("{BASE}/{id}/reject"),
            &json!({"note": "Oops"}),
        )
        .await;
        assert_eq!(status, 409);
        assert_eq!(body["error"], "application_not_pending");
        assert_eq!(application(&ctx, &id).await.status, "approved");
        assert_eq!(reload(&ctx, user.id).await.role, "speaker");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn unknown_and_malformed_ids_are_404_for_admin_actions() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, admin_token) = admin(&request, &ctx, "boss10@example.com").await;
        for id in ["00000000-0000-0000-0000-000000000000", "nope", "42"] {
            let response = request
                .get(&format!("{BASE}/{id}"))
                .authorization_bearer(&admin_token)
                .await;
            assert_eq!(response.status_code(), 404, "GET {id}");
            let (status, body) = post(
                &request,
                &admin_token,
                &format!("{BASE}/{id}/approve"),
                &json!({}),
            )
            .await;
            assert_eq!(status, 404, "approve {id}");
            assert_eq!(body["error"], "not_found");
            let (status, _) = post(
                &request,
                &admin_token,
                &format!("{BASE}/{id}/reject"),
                &json!({"note": "x"}),
            )
            .await;
            assert_eq!(status, 404, "reject {id}");
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn admin_list_filters_sorts_and_embeds_the_applicant() {
    request::<App, _, _>(|request, ctx| async move {
        let (admin_row, admin_token) = admin(&request, &ctx, "boss11@example.com").await;
        let (first, _, first_id) = applicant(&request, &ctx, "first@example.com").await;
        let (_, _, second_id) = applicant(&request, &ctx, "second@example.com").await;
        let (_, _, third_id) = applicant(&request, &ctx, "third@example.com").await;
        // Distinct creation times in a known order.
        for (id, hours) in [(&first_id, 3), (&second_id, 2), (&third_id, 1)] {
            execute(
                &ctx,
                "UPDATE speaker_applications SET created_at = now() - make_interval(hours => $1) \
                 WHERE pid = $2::uuid",
                vec![hours.into(), id.clone().into()],
            )
            .await;
        }
        let (status, _) = post(
            &request,
            &admin_token,
            &format!("{BASE}/{third_id}/reject"),
            &json!({"note": "no"}),
        )
        .await;
        assert_eq!(status, 200);

        let list = |qs: &str| {
            let url = format!("{BASE}{qs}");
            let request = &request;
            let token = admin_token.clone();
            async move {
                let response = request.get(&url).authorization_bearer(&token).await;
                (response.status_code().as_u16(), json_body(&response.text()))
            }
        };
        let ids = |body: &Value| -> Vec<String> {
            body["data"]
                .as_array()
                .unwrap()
                .iter()
                .map(|d| d["id"].as_str().unwrap().to_string())
                .collect()
        };

        // Default: status=pending, sort=created_at (oldest first).
        let (status, body) = list("").await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(ids(&body), vec![first_id.clone(), second_id.clone()]);
        assert_eq!(body["meta"]["total_items"], 2);
        let row = &body["data"][0];
        assert_eq!(row["applicant"]["id"], first.pid.to_string());
        assert_eq!(row["applicant"]["email"], "first@example.com");
        assert_eq!(row["applicant"]["name"], "Test User");
        assert!(row["reviewed_by"].is_null());
        assert_eq!(row["status"], "pending");

        let (_, body) = list("?sort=-created_at").await;
        assert_eq!(ids(&body), vec![second_id.clone(), first_id.clone()]);
        let (_, body) = list("?sort=created_at").await;
        assert_eq!(ids(&body), vec![first_id.clone(), second_id.clone()]);

        let (_, body) = list("?status=rejected").await;
        assert_eq!(ids(&body), vec![third_id.clone()]);
        assert_eq!(
            body["data"][0]["reviewed_by"]["id"],
            admin_row.pid.to_string()
        );
        assert_eq!(body["data"][0]["reviewed_by"]["name"], "Test User");
        assert!(body["data"][0]["reviewed_by"].get("email").is_none());
        let (_, body) = list("?status=approved").await;
        assert!(ids(&body).is_empty());
        assert_eq!(body["meta"]["total_items"], 0);

        let (_, body) = list("?page_size=1&page=2").await;
        assert_eq!(ids(&body), vec![second_id.clone()]);
        assert_eq!(body["meta"]["total_pages"], 2);

        for qs in [
            "?sort=email",
            "?sort=-id",
            "?status=bogus",
            "?page_size=101",
        ] {
            let (status, body) = list(qs).await;
            assert_eq!(status, 400, "{qs}");
            assert_eq!(body["error"], "validation_failed");
        }
        let (_, body) = list("?sort=email").await;
        assert_eq!(body["errors"]["sort"][0]["code"], "invalid_sort");

        let (status, _) = post(
            &request,
            &admin_token,
            &format!("{BASE}/{second_id}/approve"),
            &json!({}),
        )
        .await;
        assert_eq!(status, 200);
        let (_, body) = list("?status=approved").await;
        assert_eq!(ids(&body), vec![second_id.clone()]);
        assert_eq!(
            body["data"][0]["reviewed_by"]["id"],
            admin_row.pid.to_string()
        );
        // `second` left the pending queue.
        let (_, body) = list("").await;
        assert_eq!(ids(&body), vec![first_id.clone()]);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn admin_detail_shows_the_reviewer_after_a_decision() {
    request::<App, _, _>(|request, ctx| async move {
        let (user, _, id) = applicant(&request, &ctx, "detail@example.com").await;
        let (admin, admin_token) = admin(&request, &ctx, "boss12@example.com").await;

        let response = request
            .get(&format!("{BASE}/{id}"))
            .authorization_bearer(&admin_token)
            .await;
        assert_eq!(response.status_code(), 200);
        let body = json_body(&response.text());
        assert_eq!(body["applicant"]["id"], user.pid.to_string());
        assert_eq!(body["applicant"]["email"], "detail@example.com");
        assert!(body["reviewed_by"].is_null());
        assert_eq!(body["headline"], valid_application()["headline"]);

        post(
            &request,
            &admin_token,
            &format!("{BASE}/{id}/approve"),
            &json!({}),
        )
        .await;
        let response = request
            .get(&format!("{BASE}/{id}"))
            .authorization_bearer(&admin_token)
            .await;
        let body = json_body(&response.text());
        assert_eq!(body["status"], "approved");
        assert_eq!(body["reviewed_by"]["id"], admin.pid.to_string());
        assert_eq!(body["reviewed_by"]["name"], "Test User");
        assert!(body["reviewed_by"].get("email").is_none());
        assert!(body["reviewed_at"].is_string());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn only_admins_can_use_the_review_endpoints() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, _, id) = applicant(&request, &ctx, "pending@example.com").await;
        create_user(&ctx, "plain@example.com", TEST_PASSWORD, true).await;
        let user_token = login(&request, "plain@example.com", TEST_PASSWORD).await;
        create_speaker(&ctx, "voice@example.com").await;
        let speaker_token = login(&request, "voice@example.com", TEST_PASSWORD).await;

        let calls = [
            ("get", BASE.to_string()),
            ("get", format!("{BASE}/{id}")),
            ("post", format!("{BASE}/{id}/approve")),
            ("post", format!("{BASE}/{id}/reject")),
        ];
        for (method, path) in &calls {
            for token in [Some(&user_token), Some(&speaker_token), None] {
                let mut call = if *method == "get" {
                    request.get(path)
                } else {
                    request.post(path).json(&json!({"note": "x"}))
                };
                if let Some(token) = token {
                    call = call.authorization_bearer(token);
                }
                let response = call.await;
                let expected = if token.is_some() { 403 } else { 401 };
                assert_eq!(response.status_code(), expected, "{method} {path}");
            }
        }
        // Nothing changed.
        assert_eq!(application(&ctx, &id).await.status, "pending");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn approve_body_follows_the_json_conventions() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, _, id) = applicant(&request, &ctx, "conv@example.com").await;
        let (_, admin_token) = admin(&request, &ctx, "boss13@example.com").await;
        let path = format!("{BASE}/{id}/approve");

        // Non-JSON content types are rejected like everywhere else.
        for (label, call) in [
            (
                "text/plain",
                request
                    .post(&path)
                    .authorization_bearer(&admin_token)
                    .text(r#"{"note":"x"}"#),
            ),
            (
                "form",
                request
                    .post(&path)
                    .authorization_bearer(&admin_token)
                    .content_type("application/x-www-form-urlencoded")
                    .bytes("note=x".into()),
            ),
        ] {
            let response = call.await;
            assert_eq!(response.status_code(), 400, "{label}");
            assert_eq!(json_body(&response.text())["error"], "invalid_request");
        }
        assert_eq!(application(&ctx, &id).await.status, "pending");

        // Empty body with a JSON content type: no note, approved.
        let response = request
            .post(&path)
            .authorization_bearer(&admin_token)
            .content_type("application/json")
            .bytes("".into())
            .await;
        assert_eq!(response.status_code(), 200, "{}", response.text());
        assert_eq!(application(&ctx, &id).await.status, "approved");

        // `{}` and a note on the (idempotent) approved application are accepted too.
        for body in [json!({}), json!({"note": "again"})] {
            let (status, _) = post(&request, &admin_token, &path, &body).await;
            assert_eq!(status, 200);
        }
        assert!(application(&ctx, &id).await.review_note.is_none());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn approve_body_over_the_limit_is_413_invalid_request() {
    let boot = boot_test::<App>().await.unwrap();
    {
        let ctx = &boot.app_context;
        let request = mock_server(&boot);
        create_admin(ctx, "big-boss@example.com").await;
        let token = login(&request, "big-boss@example.com", TEST_PASSWORD).await;
        let big = format!(r#"{{"note":"{}"}}"#, "x".repeat(2_500_000));
        let response = request
            .post(&format!(
                "{BASE}/00000000-0000-0000-0000-000000000000/approve"
            ))
            .authorization_bearer(&token)
            .content_type("application/json")
            .bytes(big.into())
            .await;
        assert_eq!(response.status_code(), 413);
        assert_eq!(json_body(&response.text())["error"], "invalid_request");
    }
}
