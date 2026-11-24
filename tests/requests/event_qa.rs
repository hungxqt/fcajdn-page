//! Integration tests for Wave 5 Finding 32 (Live Event & Session Q&A) and `ops::collect_snapshot`
//! `qa_upvote_count_mismatches` drift detection.

use event_platform::{app::App, services::ops};
use loco_rs::testing::prelude::*;
use sea_orm::{ConnectionTrait, DbBackend, Statement};
use serde_json::{json, Value};
use serial_test::serial;

use crate::support::{
    create_admin, create_user, event_insert_sql, execute, login, TestRequestSessionExt,
    TEST_PASSWORD,
};

fn json_body(text: &str) -> Value {
    if text.is_empty() {
        return Value::Null;
    }
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

async fn insert_qa_event(
    ctx: &loco_rs::app::AppContext,
    created_by: i64,
    qa_enabled: bool,
    qa_require_check_in: bool,
) -> String {
    let sql = format!(
        "{} RETURNING pid::text AS pid",
        event_insert_sql(
            created_by,
            &[
                ("status", "'published'"),
                ("published_at", "now()"),
                ("starts_at", "now() + interval '30 minutes'"),
                ("ends_at", "now() + interval '150 minutes'"),
                ("capacity", "50"),
                ("speaker_applications_enabled", "true"),
                ("qa_enabled", if qa_enabled { "true" } else { "false" }),
                (
                    "qa_require_check_in",
                    if qa_require_check_in { "true" } else { "false" },
                ),
            ],
        )
    );
    let row = ctx
        .db
        .query_one_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await
        .expect("insert qa event")
        .expect("event pid row");
    row.try_get::<String>("", "pid").unwrap()
}

#[tokio::test]
#[serial]
async fn qa_lifecycle_anonymity_check_in_gate_upvotes_moderation_and_ops_drift() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "qa-admin@example.test").await;
        let admin_token = login(&request, "qa-admin@example.test", TEST_PASSWORD).await;

        let _u1 = create_user(&ctx, "qa-u1@example.test", TEST_PASSWORD, true).await;
        let u1_token = login(&request, "qa-u1@example.test", TEST_PASSWORD).await;

        let _u2 = create_user(&ctx, "qa-u2@example.test", TEST_PASSWORD, true).await;
        let u2_token = login(&request, "qa-u2@example.test", TEST_PASSWORD).await;

        let _u3 = create_user(&ctx, "qa-u3@example.test", TEST_PASSWORD, true).await;
        let u3_token = login(&request, "qa-u3@example.test", TEST_PASSWORD).await;

        let event_pid = insert_qa_event(&ctx, admin.id, true, true).await;

        // Register & approve u1, then check u1 in so u1 satisfies qa_require_check_in = true.
        let reg_resp = request
            .post(&format!("/api/v1/events/{event_pid}/registrations"))
            .with_session(&u1_token)
            .json(&json!({ "reason": "Attending Q&A session" }))
            .await;
        assert_eq!(reg_resp.status_code(), 201, "{}", reg_resp.text());
        let reg_pid = json_body(&reg_resp.text())["id"]
            .as_str()
            .unwrap()
            .to_string();

        let appr_resp = request
            .post(&format!("/api/v1/admin/registrations/{reg_pid}/approve"))
            .with_session(&admin_token)
            .await;
        assert_eq!(appr_resp.status_code(), 200, "{}", appr_resp.text());

        let tkt_resp = request
            .get(&format!("/api/v1/me/participations/{reg_pid}/ticket"))
            .with_session(&u1_token)
            .await;
        assert_eq!(tkt_resp.status_code(), 200, "{}", tkt_resp.text());
        let ticket_code = json_body(&tkt_resp.text())["ticket_id"]
            .as_str()
            .unwrap()
            .to_string();

        let checkin_resp = request
            .post(&format!("/api/v1/admin/events/{event_pid}/check-ins"))
            .with_session(&admin_token)
            .json(&json!({ "method": "manual", "ticket_id": ticket_code }))
            .await;
        assert_eq!(checkin_resp.status_code(), 201, "{}", checkin_resp.text());

        // u2 is neither checked in nor an approved speaker -> blocked by qa_require_check_in.
        let denied = request
            .post(&format!("/api/v1/events/{event_pid}/questions"))
            .with_session(&u2_token)
            .json(&json!({ "body": "Can I ask before checking in?", "is_anonymous": false }))
            .await;
        assert_eq!(denied.status_code(), 403, "{}", denied.text());
        assert_eq!(json_body(&denied.text())["error"], "qa_check_in_required");

        // u2 applies as speaker and gets approved -> allowed to ask a session-scoped question.
        let sub_resp = request
            .post(&format!("/api/v1/events/{event_pid}/speaker-submissions"))
            .with_session(&u2_token)
            .json(&json!({ "topic_title": "PG17 Partitioning Deep Dive" }))
            .await;
        assert_eq!(sub_resp.status_code(), 201, "{}", sub_resp.text());
        let sub_pid = json_body(&sub_resp.text())["id"]
            .as_str()
            .unwrap()
            .to_string();

        let sub_appr = request
            .post(&format!(
                "/api/v1/admin/speaker-submissions/{sub_pid}/approve"
            ))
            .with_session(&admin_token)
            .await;
        assert_eq!(sub_appr.status_code(), 200, "{}", sub_appr.text());

        let q2_resp = request
            .post(&format!("/api/v1/events/{event_pid}/questions"))
            .with_session(&u2_token)
            .json(&json!({
                "body": "Which workload benefits most from hash partitioning?",
                "is_anonymous": false,
                "submission_id": sub_pid,
            }))
            .await;
        assert_eq!(q2_resp.status_code(), 201, "{}", q2_resp.text());
        let q2_body = json_body(&q2_resp.text());
        let q2_pid = q2_body["id"].as_str().unwrap().to_string();
        assert_eq!(q2_body["session"]["id"], sub_pid);

        // u1 asks an anonymous question.
        let q1_resp = request
            .post(&format!("/api/v1/events/{event_pid}/questions"))
            .with_session(&u1_token)
            .json(&json!({
                "body": "How do connection pools preserve tenant GUCs cleanly?",
                "is_anonymous": true,
            }))
            .await;
        assert_eq!(q1_resp.status_code(), 201, "{}", q1_resp.text());
        let q1_body = json_body(&q1_resp.text());
        let q1_pid = q1_body["id"].as_str().unwrap().to_string();
        assert_eq!(q1_body["is_anonymous"], true);
        assert_eq!(q1_body["is_author"], true);
        assert!(q1_body["author"]["id"].is_string());

        // Anonymous author identity is masked for u3 and unauthenticated guests, revealed for admin.
        let list_u3 = request
            .get(&format!("/api/v1/events/{event_pid}/questions"))
            .with_session(&u3_token)
            .await;
        assert_eq!(list_u3.status_code(), 200, "{}", list_u3.text());
        let list_u3_body = json_body(&list_u3.text());
        assert_eq!(list_u3_body["qa_enabled"], true);
        assert_eq!(list_u3_body["qa_require_check_in"], true);
        let q1_for_u3 = list_u3_body["data"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["id"] == q1_pid)
            .unwrap();
        assert_eq!(q1_for_u3["is_author"], false);
        assert!(q1_for_u3["author"]["id"].is_null());
        assert_eq!(q1_for_u3["author"]["name"], "Anonymous");

        let list_admin = request
            .get(&format!("/api/v1/events/{event_pid}/questions"))
            .with_session(&admin_token)
            .await;
        let q1_for_admin = json_body(&list_admin.text())["data"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["id"] == q1_pid)
            .unwrap()
            .clone();
        assert!(q1_for_admin["author"]["id"].is_string());

        // u3 toggles upvote on q1: 0 -> 1 -> 0 -> 1.
        let up1 = request
            .post(&format!(
                "/api/v1/events/{event_pid}/questions/{q1_pid}/upvote"
            ))
            .with_session(&u3_token)
            .await;
        assert_eq!(up1.status_code(), 200, "{}", up1.text());
        assert_eq!(json_body(&up1.text())["upvote_count"], 1);
        assert_eq!(json_body(&up1.text())["viewer_has_upvoted"], true);

        let down = request
            .post(&format!(
                "/api/v1/events/{event_pid}/questions/{q1_pid}/upvote"
            ))
            .with_session(&u3_token)
            .await;
        assert_eq!(down.status_code(), 200, "{}", down.text());
        assert_eq!(json_body(&down.text())["upvote_count"], 0);
        assert_eq!(json_body(&down.text())["viewer_has_upvoted"], false);

        let up2 = request
            .post(&format!(
                "/api/v1/events/{event_pid}/questions/{q1_pid}/upvote"
            ))
            .with_session(&u3_token)
            .await;
        assert_eq!(up2.status_code(), 200);
        assert_eq!(json_body(&up2.text())["upvote_count"], 1);

        // Non-admin cannot moderate questions.
        let mod_forbidden = request
            .patch(&format!(
                "/api/v1/admin/events/{event_pid}/questions/{q1_pid}"
            ))
            .with_session(&u1_token)
            .json(&json!({ "is_pinned": true }))
            .await;
        assert_eq!(mod_forbidden.status_code(), 403);

        // Admin pins & marks q1 as answered, hides q2.
        let mod_q1 = request
            .patch(&format!(
                "/api/v1/admin/events/{event_pid}/questions/{q1_pid}"
            ))
            .with_session(&admin_token)
            .json(&json!({ "is_pinned": true, "status": "answered" }))
            .await;
        assert_eq!(mod_q1.status_code(), 200, "{}", mod_q1.text());
        let mod_q1_body = json_body(&mod_q1.text());
        assert_eq!(mod_q1_body["is_pinned"], true);
        assert_eq!(mod_q1_body["status"], "answered");
        assert!(mod_q1_body["answered_at"].is_string());

        let hide_q2 = request
            .patch(&format!(
                "/api/v1/admin/events/{event_pid}/questions/{q2_pid}"
            ))
            .with_session(&admin_token)
            .json(&json!({ "status": "hidden" }))
            .await;
        assert_eq!(hide_q2.status_code(), 200, "{}", hide_q2.text());
        assert_eq!(json_body(&hide_q2.text())["status"], "hidden");

        // Hidden questions disappear for u3, cannot be upvoted, and appear for admin with include_hidden=true.
        let list_after_hide = request
            .get(&format!("/api/v1/events/{event_pid}/questions"))
            .with_session(&u3_token)
            .await;
        let ids_public: Vec<String> = json_body(&list_after_hide.text())["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|q| q["id"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(ids_public, vec![q1_pid.clone()]);

        let upvote_hidden = request
            .post(&format!(
                "/api/v1/events/{event_pid}/questions/{q2_pid}/upvote"
            ))
            .with_session(&u3_token)
            .await;
        assert_eq!(upvote_hidden.status_code(), 404);

        let admin_hidden = request
            .get(&format!(
                "/api/v1/events/{event_pid}/questions?include_hidden=true"
            ))
            .with_session(&admin_token)
            .await;
        assert_eq!(
            json_body(&admin_hidden.text())["data"]
                .as_array()
                .unwrap()
                .len(),
            2
        );

        // Badges for u1 include first-check-in and qa-contributor.
        let badges_resp = request
            .get("/api/v1/me/badges")
            .with_session(&u1_token)
            .await;
        assert_eq!(badges_resp.status_code(), 200, "{}", badges_resp.text());
        let badges_body = json_body(&badges_resp.text());
        assert!(badges_body["earned_count"].as_i64().unwrap() >= 2);
        let earned_slugs: Vec<String> = badges_body["data"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|b| b["earned"] == true)
            .map(|b| b["slug"].as_str().unwrap().to_string())
            .collect();
        assert!(
            earned_slugs.contains(&"first-check-in".to_string()),
            "{earned_slugs:?}"
        );
        assert!(
            earned_slugs.contains(&"qa-contributor".to_string()),
            "{earned_slugs:?}"
        );

        // Ops snapshot detects zero Q&A upvote drift initially, and breaches when tampered.
        let healthy_snap = ops::collect_snapshot(&ctx).await.unwrap();
        assert_eq!(healthy_snap.qa_upvote_count_mismatches, 0);
        assert!(!healthy_snap
            .breaches()
            .contains(&"qa_upvote_count_mismatches_gt_0"));

        execute(
            &ctx,
            "UPDATE event_questions SET upvote_count = 99 WHERE pid = $1::uuid",
            vec![q1_pid.into()],
        )
        .await;
        let drift_snap = ops::collect_snapshot(&ctx).await.unwrap();
        assert_eq!(drift_snap.qa_upvote_count_mismatches, 1);
        assert!(drift_snap
            .breaches()
            .contains(&"qa_upvote_count_mismatches_gt_0"));
    })
    .await;
}

#[tokio::test]
#[serial]
async fn qa_disabled_blocks_posting_and_validates_short_bodies() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "qa-dis-admin@example.test").await;
        let _u1 = create_user(&ctx, "qa-dis-u1@example.test", TEST_PASSWORD, true).await;
        let u1_token = login(&request, "qa-dis-u1@example.test", TEST_PASSWORD).await;

        let disabled_event = insert_qa_event(&ctx, admin.id, false, false).await;
        let list = request
            .get(&format!("/api/v1/events/{disabled_event}/questions"))
            .await;
        assert_eq!(list.status_code(), 200, "{}", list.text());
        assert_eq!(json_body(&list.text())["qa_enabled"], false);

        let blocked = request
            .post(&format!("/api/v1/events/{disabled_event}/questions"))
            .with_session(&u1_token)
            .json(&json!({ "body": "Question when Q&A is turned off" }))
            .await;
        assert_eq!(blocked.status_code(), 403, "{}", blocked.text());
        assert_eq!(json_body(&blocked.text())["error"], "qa_disabled");

        let open_event = insert_qa_event(&ctx, admin.id, true, false).await;
        let short_body = request
            .post(&format!("/api/v1/events/{open_event}/questions"))
            .with_session(&u1_token)
            .json(&json!({ "body": "hi" }))
            .await;
        assert_eq!(short_body.status_code(), 400, "{}", short_body.text());
    })
    .await;
}
