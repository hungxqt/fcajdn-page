//! Integration tests for Finding 37: Community Topic Bank, demand upvote toggling,
//! admin moderation, and optional CFP speaker proposal linkage.

use event_platform::app::App;
use loco_rs::testing::prelude::*;
use sea_orm::{ConnectionTrait, DbBackend, Statement};
use serde_json::{json, Value};
use serial_test::serial;

use crate::support::{
    create_admin, create_user, insert_event, login, TestRequestSessionExt, TEST_PASSWORD,
};

fn json_body(text: &str) -> Value {
    if text.is_empty() {
        return Value::Null;
    }
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

#[tokio::test]
#[serial]
async fn community_topic_bank_create_vote_moderate_and_cfp_linkage() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "tb-admin@example.test").await;
        let admin_sess = login(&request, &admin.email, TEST_PASSWORD).await;
        let author = create_user(&ctx, "tb-author@example.test", TEST_PASSWORD, true).await;
        let author_sess = login(&request, &author.email, TEST_PASSWORD).await;
        let voter = create_user(&ctx, "tb-voter@example.test", TEST_PASSWORD, true).await;
        let voter_sess = login(&request, &voter.email, TEST_PASSWORD).await;

        let event_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("title", "'CFP Target Event'"),
                ("starts_at", "now() + interval '14 days'"),
                ("ends_at", "now() + interval '14 days 3 hours'"),
            ],
        )
        .await;

        // 1. Author creates topic request (`201`).
        let create = request
            .post("/api/v1/topic-bank")
            .with_session(&author_sess)
            .json(&json!({
                "title": "PostgreSQL 17 RLS Performance Patterns",
                "description": "Benchmarks on multi-tenant partitioning and role policies.",
                "tags": ["Postgres", "Security"]
            }))
            .await;
        assert_eq!(create.status_code(), 201, "{}", create.text());
        let topic_json = json_body(&create.text());
        let topic_id = topic_json["id"].as_str().unwrap().to_string();
        assert_eq!(topic_json["status"], "open");
        assert_eq!(topic_json["vote_count"], 1);
        assert_eq!(topic_json["viewer_has_voted"], true);
        assert_eq!(topic_json["tags"], json!(["postgres", "security"]));

        // Listing by tag works cleanly (`array_append('{}'::text[], $1::text)`).
        let tagged = request.get("/api/v1/topic-bank?tag=Postgres").await;
        assert_eq!(tagged.status_code(), 200);
        assert_eq!(
            json_body(&tagged.text())["data"].as_array().unwrap().len(),
            1
        );

        // 2. Non-author cannot patch topic request.
        let bad_patch = request
            .patch(&format!("/api/v1/topic-bank/{topic_id}"))
            .with_session(&voter_sess)
            .json(&json!({ "title": "Tampered Title Attempt" }))
            .await;
        assert!(
            bad_patch.status_code() == 403 || bad_patch.status_code() == 404,
            "{}",
            bad_patch.status_code()
        );

        // 3. Voter toggles upvote on -> off -> on.
        let v1 = request
            .post(&format!("/api/v1/topic-bank/{topic_id}/vote"))
            .with_session(&voter_sess)
            .await;
        assert_eq!(v1.status_code(), 200, "{}", v1.text());
        assert_eq!(json_body(&v1.text())["vote_count"], 2);
        assert_eq!(json_body(&v1.text())["viewer_has_voted"], true);

        let v2 = request
            .post(&format!("/api/v1/topic-bank/{topic_id}/vote"))
            .with_session(&voter_sess)
            .await;
        assert_eq!(json_body(&v2.text())["vote_count"], 1);
        assert_eq!(json_body(&v2.text())["viewer_has_voted"], false);

        let v3 = request
            .post(&format!("/api/v1/topic-bank/{topic_id}/vote"))
            .with_session(&voter_sess)
            .await;
        assert_eq!(json_body(&v3.text())["vote_count"], 2);

        // 4. Admin moderates topic request -> `accepted_for_cfp` targeting `event_pid`.
        let mod_resp = request
            .patch(&format!("/api/v1/admin/topic-bank/{topic_id}"))
            .with_session(&admin_sess)
            .json(&json!({
                "status": "accepted_for_cfp",
                "target_event_id": event_pid
            }))
            .await;
        assert_eq!(mod_resp.status_code(), 200, "{}", mod_resp.text());
        let mod_json = json_body(&mod_resp.text());
        assert_eq!(mod_json["status"], "accepted_for_cfp");
        assert_eq!(mod_json["target_event"]["id"], event_pid);

        // 5. Speaker links CFP proposal to `topic_request_id`.
        let prop_resp = request
            .post(&format!("/api/v1/events/{event_pid}/speaker-submissions"))
            .with_session(&voter_sess)
            .json(&json!({
                "topic_title": "PG 17 Row-Level Security Deep Dive",
                "topic_request_id": topic_id
            }))
            .await;
        assert_eq!(prop_resp.status_code(), 201, "{}", prop_resp.text());
        let sub_id = json_body(&prop_resp.text())["id"]
            .as_str()
            .unwrap()
            .to_string();

        let linked = ctx
            .db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT topic_request_id FROM speaker_submissions WHERE pid = $1::uuid",
                vec![uuid::Uuid::parse_str(&sub_id).unwrap().into()],
            ))
            .await
            .unwrap()
            .unwrap();
        assert!(linked
            .try_get::<Option<i64>>("", "topic_request_id")
            .unwrap()
            .is_some());
    })
    .await;
}
