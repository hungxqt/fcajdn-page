//! Endpoints #18 to #20 (design 8.5.1, 8.5.2, TC-SPK-*).

use event_platform::{app::App, models::_entities::speaker_applications};
use loco_rs::{app::AppContext, testing::prelude::*, TestServer};
use sea_orm::{ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter};
use serde_json::{json, Value};
use serial_test::serial;

use crate::support::{
    create_admin, create_speaker, create_user, execute, login, valid_application, TEST_PASSWORD,
};

pub fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

async fn user_token(request: &TestServer, ctx: &AppContext, email: &str) -> String {
    create_user(ctx, email, TEST_PASSWORD, true).await;
    login(request, email, TEST_PASSWORD).await
}

async fn submit(request: &TestServer, token: &str, body: &Value) -> (u16, Value) {
    let response = request
        .post("/api/v1/me/speaker-applications")
        .authorization_bearer(token)
        .json(body)
        .await;
    (response.status_code().as_u16(), json_body(&response.text()))
}

fn has_code(body: &Value, field: &str, code: &str) -> bool {
    body["errors"][field]
        .as_array()
        .is_some_and(|l| l.iter().any(|e| e["code"] == code))
}

async fn count_for(ctx: &AppContext, user_id: i64) -> u64 {
    speaker_applications::Entity::find()
        .filter(speaker_applications::Column::UserId.eq(user_id))
        .count(&ctx.db)
        .await
        .unwrap()
}

#[tokio::test]
#[serial]
async fn submit_creates_a_pending_application() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "apply@example.com", TEST_PASSWORD, true).await;
        let token = login(&request, "apply@example.com", TEST_PASSWORD).await;
        let response = request
            .post("/api/v1/me/speaker-applications")
            .authorization_bearer(&token)
            .json(&json!({
                "headline": "  Backend engineer, 8 years of Rust  ",
                "bio": valid_application()["bio"],
                "expertise": ["  Rust ", "PostgreSQL"],
                "links": [{"label": " Blog ", "url": "https://lan.dev"}],
                "status": "approved",
                "user_id": 1,
                "reviewed_by": 1
            }))
            .await;
        assert_eq!(response.status_code(), 201, "{}", response.text());
        let body = json_body(&response.text());
        let id = body["id"].as_str().unwrap().to_string();
        assert_eq!(
            response.header("location").to_str().unwrap(),
            format!("/api/v1/me/speaker-applications/{id}")
        );
        assert_eq!(body["status"], "pending");
        assert_eq!(body["headline"], "Backend engineer, 8 years of Rust");
        assert_eq!(body["expertise"], json!(["Rust", "PostgreSQL"]));
        assert_eq!(
            body["links"],
            json!([{"label": "Blog", "url": "https://lan.dev"}])
        );
        // Absent values are present as null.
        for key in ["motivation", "review_note", "reviewed_at"] {
            assert!(body.get(key).is_some_and(Value::is_null), "{key}: {body}");
        }
        assert!(body["created_at"].as_str().unwrap().ends_with('Z'));
        for hidden in ["user_id", "reviewed_by", "pid"] {
            assert!(body.get(hidden).is_none(), "{hidden} leaked");
        }

        // DB state: mass-assigned fields were ignored.
        let row = speaker_applications::Entity::find()
            .filter(speaker_applications::Column::UserId.eq(user.id))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(row.pid.to_string(), id);
        assert_eq!(row.status, "pending");
        assert!(row.reviewed_by.is_none() && row.reviewed_at.is_none());
        assert_eq!(row.expertise, vec!["Rust", "PostgreSQL"]);
        assert!(row.motivation.is_none());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn submit_trims_motivation_and_defaults_links() {
    request::<App, _, _>(|request, ctx| async move {
        let token = user_token(&request, &ctx, "motiv@example.com").await;
        let mut body = valid_application();
        body.as_object_mut().unwrap().remove("links");
        body["motivation"] = json!("  Because.  ");
        let (status, out) = submit(&request, &token, &body).await;
        assert_eq!(status, 201, "{out}");
        assert_eq!(out["motivation"], "Because.");
        assert_eq!(out["links"], json!([]));
        // Whitespace-only motivation is stored as NULL.
        let token2 = user_token(&request, &ctx, "motiv2@example.com").await;
        let mut body = valid_application();
        body["motivation"] = json!("   ");
        let (status, out) = submit(&request, &token2, &body).await;
        assert_eq!(status, 201, "{out}");
        assert!(out["motivation"].is_null());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn submit_validates_every_field() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "invalid@example.com", TEST_PASSWORD, true).await;
        let token = login(&request, "invalid@example.com", TEST_PASSWORD).await;
        let links = |n: usize| -> Value {
            (0..n)
                .map(|i| json!({"label": format!("l{i}"), "url": "https://a.dev"}))
                .collect()
        };
        let long_url = format!("https://a.dev/{}", "x".repeat(2048));
        let cases: Vec<(&str, Value, &str)> = vec![
            ("headline", json!("abcd"), "length"),
            ("headline", json!("h".repeat(151)), "length"),
            ("headline", json!("     "), "length"),
            ("bio", json!("b".repeat(49)), "length"),
            ("bio", json!("b".repeat(5001)), "length"),
            ("expertise", json!([]), "length"),
            ("expertise", json!(vec!["Rust"; 11]), "length"),
            ("expertise", json!(["Rust", "x"]), "item_length"),
            ("expertise", json!(["y".repeat(51)]), "item_length"),
            ("expertise", json!([" x "]), "item_length"),
            ("links", links(6), "length"),
            (
                "links",
                json!([{"label": "", "url": "https://a.dev"}]),
                "length",
            ),
            (
                "links",
                json!([{"label": "l".repeat(51), "url": "https://a.dev"}]),
                "length",
            ),
            (
                "links",
                json!([{"label": "l", "url": "http://a.dev"}]),
                "https_required",
            ),
            (
                "links",
                json!([{"label": "l", "url": "javascript:alert(1)"}]),
                "https_required",
            ),
            ("links", json!([{"label": "l", "url": "not a url"}]), "url"),
            ("links", json!([{"label": "l", "url": long_url}]), "length"),
            ("motivation", json!("m".repeat(2001)), "length"),
        ];
        for (field, value, code) in cases {
            let mut body = valid_application();
            body[field] = value.clone();
            let (status, out) = submit(&request, &token, &body).await;
            assert_eq!(status, 400, "{field}: {out}");
            assert_eq!(out["error"], "validation_failed");
            assert!(has_code(&out, field, code), "{field} {code}: {out}");
        }
        // Nothing was stored by the rejected requests.
        assert_eq!(count_for(&ctx, user.id).await, 0);

        let (status, _) = submit(&request, &token, &json!({})).await;
        assert_eq!(status, 400);

        // The boundaries themselves are accepted.
        let mut body = valid_application();
        body["headline"] = json!("h".repeat(5));
        body["bio"] = json!("b".repeat(50));
        body["expertise"] = json!(vec!["ab"; 10]);
        body["links"] = links(5);
        body["motivation"] = json!("m".repeat(2000));
        let (status, out) = submit(&request, &token, &body).await;
        assert_eq!(status, 201, "{out}");
        assert_eq!(count_for(&ctx, user.id).await, 1);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn validation_errors_do_not_echo_submitted_text() {
    request::<App, _, _>(|request, ctx| async move {
        let token = user_token(&request, &ctx, "echo@example.com").await;
        let mut body = valid_application();
        body["bio"] = json!("secret-bio-marker");
        let response = request
            .post("/api/v1/me/speaker-applications")
            .authorization_bearer(&token)
            .json(&body)
            .await;
        assert_eq!(response.status_code(), 400);
        assert!(!response.text().contains("secret-bio-marker"));
    })
    .await;
}

#[tokio::test]
#[serial]
async fn speakers_and_admins_cannot_apply() {
    request::<App, _, _>(|request, ctx| async move {
        let speaker = create_speaker(&ctx, "spk@example.com").await;
        let admin = create_admin(&ctx, "adm@example.com").await;
        for (email, user) in [("spk@example.com", &speaker), ("adm@example.com", &admin)] {
            let token = login(&request, email, TEST_PASSWORD).await;
            let (status, body) = submit(&request, &token, &valid_application()).await;
            assert_eq!(status, 409, "{email}: {body}");
            assert_eq!(body["error"], "already_speaker");
            assert_eq!(count_for(&ctx, user.id).await, 0);
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn second_pending_is_a_conflict_and_a_rejection_reopens_the_door() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "again@example.com", TEST_PASSWORD, true).await;
        let token = login(&request, "again@example.com", TEST_PASSWORD).await;
        let (status, first) = submit(&request, &token, &valid_application()).await;
        assert_eq!(status, 201);
        let (status, body) = submit(&request, &token, &valid_application()).await;
        assert_eq!(status, 409);
        assert_eq!(body["error"], "application_already_pending");
        assert_eq!(count_for(&ctx, user.id).await, 1);

        // An admin rejects the first one; a new application is accepted.
        create_admin(&ctx, "judge@example.com").await;
        let admin_token = login(&request, "judge@example.com", TEST_PASSWORD).await;
        let response = request
            .post(&format!(
                "/api/v1/admin/speaker-applications/{}/reject",
                first["id"].as_str().unwrap()
            ))
            .authorization_bearer(&admin_token)
            .json(&json!({"note": "Not yet."}))
            .await;
        assert_eq!(response.status_code(), 200, "{}", response.text());
        let (status, second) = submit(&request, &token, &valid_application()).await;
        assert_eq!(status, 201, "{second}");
        assert_ne!(first["id"], second["id"]);
        assert_eq!(count_for(&ctx, user.id).await, 2);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn endpoints_require_authentication() {
    request::<App, _, _>(|request, _ctx| async move {
        let response = request
            .post("/api/v1/me/speaker-applications")
            .json(&valid_application())
            .await;
        assert_eq!(response.status_code(), 401);
        let response = request.get("/api/v1/me/speaker-applications").await;
        assert_eq!(response.status_code(), 401);
        let response = request
            .get("/api/v1/me/speaker-applications/00000000-0000-0000-0000-000000000000")
            .await;
        assert_eq!(response.status_code(), 401);
    })
    .await;
}

const INSERT_PENDING: &str = "INSERT INTO speaker_applications \
    (pid, user_id, headline, bio, expertise, links, status, created_at) \
    VALUES (gen_random_uuid(), $1, 'Headline here', $2, ARRAY['Rust'], '[]'::jsonb, 'pending', \
    now() - make_interval(hours => $3))";

const INSERT_REJECTED: &str = "INSERT INTO speaker_applications \
    (pid, user_id, headline, bio, expertise, links, status, reviewed_by, reviewed_at, \
     review_note, created_at) \
    VALUES (gen_random_uuid(), $1, 'Headline here', $2, ARRAY['Rust'], '[]'::jsonb, 'rejected', \
    $1, now(), 'no', now() - make_interval(hours => $3))";

#[tokio::test]
#[serial]
async fn my_list_is_paginated_newest_first_and_only_mine() {
    request::<App, _, _>(|request, ctx| async move {
        let me = create_user(&ctx, "lister@example.com", TEST_PASSWORD, true).await;
        let other = create_user(&ctx, "other@example.com", TEST_PASSWORD, true).await;
        let token = login(&request, "lister@example.com", TEST_PASSWORD).await;
        // History of two rejections and one pending for me; one pending for someone else.
        for (user, sql, age) in [
            (me.id, INSERT_REJECTED, 3_i32),
            (me.id, INSERT_REJECTED, 2),
            (me.id, INSERT_PENDING, 1),
            (other.id, INSERT_PENDING, 1),
        ] {
            execute(
                &ctx,
                sql,
                vec![user.into(), "b".repeat(60).into(), age.into()],
            )
            .await;
        }
        let response = request
            .get("/api/v1/me/speaker-applications?page_size=2")
            .authorization_bearer(&token)
            .await;
        assert_eq!(response.status_code(), 200, "{}", response.text());
        let body = json_body(&response.text());
        assert_eq!(body["meta"]["total_items"], 3);
        assert_eq!(body["meta"]["total_pages"], 2);
        assert_eq!(body["meta"]["page"], 1);
        assert_eq!(body["meta"]["page_size"], 2);
        let data = body["data"].as_array().unwrap();
        assert_eq!(data.len(), 2);
        assert_eq!(data[0]["status"], "pending");
        assert_eq!(data[1]["status"], "rejected");
        assert_eq!(data[1]["review_note"], "no");
        let created: Vec<&str> = data
            .iter()
            .map(|d| d["created_at"].as_str().unwrap())
            .collect();
        assert!(created[0] > created[1], "newest first: {created:?}");

        let response = request
            .get("/api/v1/me/speaker-applications?page_size=2&page=2")
            .authorization_bearer(&token)
            .await;
        assert_eq!(
            json_body(&response.text())["data"]
                .as_array()
                .unwrap()
                .len(),
            1
        );

        for qs in ["page_size=0", "page_size=101", "page=0"] {
            let response = request
                .get(&format!("/api/v1/me/speaker-applications?{qs}"))
                .authorization_bearer(&token)
                .await;
            assert_eq!(response.status_code(), 400, "{qs}");
            assert_eq!(json_body(&response.text())["error"], "validation_failed");
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn my_detail_is_404_for_other_users_and_malformed_ids() {
    request::<App, _, _>(|request, ctx| async move {
        let token = user_token(&request, &ctx, "mine@example.com").await;
        let other_token = user_token(&request, &ctx, "theirs@example.com").await;
        let (_, mine) = submit(&request, &token, &valid_application()).await;
        let id = mine["id"].as_str().unwrap();
        let path = |id: &str| format!("/api/v1/me/speaker-applications/{id}");

        let response = request.get(&path(id)).authorization_bearer(&token).await;
        assert_eq!(response.status_code(), 200);
        assert_eq!(json_body(&response.text()), mine);

        // Someone else's application: 404, not 403.
        let response = request
            .get(&path(id))
            .authorization_bearer(&other_token)
            .await;
        assert_eq!(response.status_code(), 404);
        assert_eq!(json_body(&response.text())["error"], "not_found");

        for bad in ["00000000-0000-0000-0000-000000000000", "not-a-uuid", "1"] {
            let response = request.get(&path(bad)).authorization_bearer(&token).await;
            assert_eq!(response.status_code(), 404, "{bad}");
            assert_eq!(json_body(&response.text())["error"], "not_found");
        }
    })
    .await;
}
