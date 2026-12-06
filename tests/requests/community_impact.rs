//! Integration tests for P4-F05 Public Community Impact Endpoint (`GET /api/v1/community/impact`):
//! - Strictly PII-free & admin-metric-free JSON payload
//! - K-anonymity thresholds (feedback < 5 -> null, resource access < 10 -> null, tags < 2 events excluded)
//! - Singleflight TTL cache + Prometheus hit/miss counters + strong ETag / 304 Not Modified
//! - Cache-Control: public, max-age=300 and invalid query param rejection

use std::sync::Arc;

use axum::http::header;
use event_platform::{app::App, services::analytics::CommunityImpactCache};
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

async fn insert_event_with_tags(
    ctx: &loco_rs::app::AppContext,
    created_by: i64,
    status: &str,
    tags_sql: &str,
    starts_sql: &str,
    ends_sql: &str,
) -> (i64, String) {
    let status_lit = format!("'{status}'");
    let mut cols = vec![
        ("status", status_lit.as_str()),
        ("topic_tags", tags_sql),
        ("starts_at", starts_sql),
        ("ends_at", ends_sql),
        ("capacity", "40"),
    ];
    if status == "published" || status == "completed" {
        cols.push(("published_at", "now()"));
    }
    if status == "completed" {
        cols.push(("completed_at", "now()"));
    }
    let sql = format!(
        "{} RETURNING id, pid::text AS pid",
        event_insert_sql(created_by, &cols)
    );
    let row = ctx
        .db
        .query_one_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await
        .expect("insert event")
        .expect("returning row");
    (
        row.try_get::<i64>("", "id").unwrap(),
        row.try_get::<String>("", "pid").unwrap(),
    )
}

#[tokio::test]
#[serial]
async fn public_community_impact_caches_etag_enforces_k_anonymity_and_zero_pii() {
    request::<App, _, _>(|request, ctx| async move {
        if let Some(cache) = ctx.shared_store.get::<Arc<CommunityImpactCache>>() {
            cache.invalidate().await;
        }

        let admin = create_admin(&ctx, "impact-admin@example.test").await;
        let admin_token = login(&request, "impact-admin@example.test", TEST_PASSWORD).await;
        let _unverified = create_user(&ctx, "impact-unverified@example.test", TEST_PASSWORD, false).await;

        let mut member_ids = Vec::new();
        let mut member_sessions = Vec::new();
        for idx in 0..5 {
            let email = format!("impact-member-{idx}@example.test");
            let u = create_user(&ctx, &email, TEST_PASSWORD, true).await;
            let sess = login(&request, &email, TEST_PASSWORD).await;
            member_ids.push(u.id);
            member_sessions.push(sess);
        }

        // Two eligible events sharing #rust, one sharing #rare-track only once, plus one draft.
        let (ev1_id, ev1_pid) = insert_event_with_tags(
            &ctx,
            admin.id,
            "published",
            "ARRAY['rust','rare-track']::text[]",
            "now() + interval '30 minutes'",
            "now() + interval '150 minutes'",
        )
        .await;
        let (_ev2_id, _ev2_pid) = insert_event_with_tags(
            &ctx,
            admin.id,
            "completed",
            "ARRAY['rust']::text[]",
            "now() - interval '20 days'",
            "now() - interval '20 days' + interval '2 hours'",
        )
        .await;
        let (_draft_id, _draft_pid) = insert_event_with_tags(
            &ctx,
            admin.id,
            "draft",
            "ARRAY['secret-draft-tag']::text[]",
            "now() - interval '10 days'",
            "now() - interval '10 days' + interval '2 hours'",
        )
        .await;

        let mut part_ids = Vec::new();
        for sess in &member_sessions {
            let reg = request
                .post(&format!("/api/v1/events/{ev1_pid}/registrations"))
                .with_session(sess)
                .json(&json!({ "reason": "Impact testing attendee" }))
                .await;
            assert_eq!(reg.status_code(), 201, "{}", reg.text());
            let reg_pid = json_body(&reg.text())["id"].as_str().unwrap().to_string();

            request
                .post(&format!("/api/v1/admin/registrations/{reg_pid}/approve"))
                .with_session(&admin_token)
                .await
                .assert_status_ok();

            let row = ctx
                .db
                .query_one_raw(Statement::from_sql_and_values(
                    DbBackend::Postgres,
                    "SELECT id FROM event_participations WHERE pid = $1::uuid",
                    vec![uuid::Uuid::parse_str(&reg_pid).unwrap().into()],
                ))
                .await
                .unwrap()
                .unwrap();
            part_ids.push(row.try_get::<i64>("", "id").unwrap());
        }

        // Complete ev1 and insert ONLY 1 feedback response (< 5 threshold).
        execute(
            &ctx,
            "UPDATE events SET status = 'completed', completed_at = now(), \
             starts_at = now() - interval '3 days', ends_at = now() - interval '3 days' + interval '2 hours' \
             WHERE id = $1",
            vec![ev1_id.into()],
        )
        .await;
        execute(
            &ctx,
            "INSERT INTO event_feedbacks (pid, event_id, participation_id, user_id, overall_rating, created_at, updated_at) \
             VALUES (gen_random_uuid(), $1, $2, $3, 5, now(), now())",
            vec![ev1_id.into(), part_ids[0].into(), member_ids[0].into()],
        )
        .await;

        // First request: cache miss, 200 OK with Cache-Control: public, max-age=300 and strong ETag.
        let r1 = request
            .get("/api/v1/community/impact?window=12m&granularity=monthly")
            .await;
        assert_eq!(r1.status_code(), 200, "{}", r1.text());
        assert_eq!(
            r1.header(header::CACHE_CONTROL).to_str().unwrap(),
            "public, max-age=300"
        );
        assert_eq!(
            r1.header(header::X_CONTENT_TYPE_OPTIONS).to_str().unwrap(),
            "nosniff"
        );
        let etag1 = r1.header(header::ETAG).to_str().unwrap().to_string();
        assert!(
            etag1.starts_with('"') && etag1.ends_with('"'),
            "expected quoted ETag, got {etag1}"
        );

        let body1 = r1.text();
        let json1 = json_body(&body1);
        assert_eq!(json1["timezone"], "Asia/Ho_Chi_Minh");
        assert_eq!(json1["window"], "12m");
        assert_eq!(json1["granularity"], "monthly");
        assert_eq!(json1["headline"]["completed_events"], 2);
        assert!(
            json1["headline"]["avg_feedback_rating"].is_null(),
            "rating must stay suppressed below min_public_feedback_responses=5"
        );
        assert_eq!(json1["headline"]["feedback_response_count"], 1);
        assert!(
            json1["resources"]["total_resource_accesses"].is_null(),
            "resource access counter below 10 must stay suppressed"
        );

        let tags: Vec<&str> = json1["top_tags"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["tag"].as_str().unwrap())
            .collect();
        assert!(tags.contains(&"rust"), "2-event tag must appear: {tags:?}");
        assert!(
            !tags.contains(&"rare-track"),
            "1-event tag must be omitted for k-anonymity: {tags:?}"
        );
        assert!(!tags.contains(&"secret-draft-tag"));

        // Strict zero-PII and zero-admin-metric assertions on raw JSON output.
        for forbidden in [
            "example.test",
            "no_show",
            "tracked_conversion",
            "attribution",
            "pending_applications",
            "draft_events",
            "cancelled_events",
            "median_approval_latency",
        ] {
            assert!(
                !body1.contains(forbidden),
                "public impact JSON leaked forbidden token `{forbidden}`: {body1}"
            );
        }

        // Second request with If-None-Match hits cache and returns 304 Not Modified.
        let r_304 = request
            .get("/api/v1/community/impact?window=12m&granularity=monthly")
            .add_header(header::IF_NONE_MATCH, etag1.as_str())
            .await;
        assert_eq!(r_304.status_code(), 304);
        assert_eq!(r_304.header(header::ETAG).to_str().unwrap(), etag1);

        // Prometheus exports cache hit/miss counters cleanly.
        let metrics_text = request.get("/_metrics").await.text();
        assert!(
            metrics_text.contains("event_platform_community_impact_cache_requests_total{result=\"miss\"}"),
            "missing cache miss metric: {metrics_text}"
        );
        assert!(
            metrics_text.contains("event_platform_community_impact_cache_requests_total{result=\"hit\"}"),
            "missing cache hit metric: {metrics_text}"
        );

        // Add 4 more verified feedbacks (total = 5) and invalidate cache -> rating becomes public and ETag changes.
        for idx in 1..5 {
            execute(
                &ctx,
                "INSERT INTO event_feedbacks (pid, event_id, participation_id, user_id, overall_rating, created_at, updated_at) \
                 VALUES (gen_random_uuid(), $1, $2, $3, 4, now(), now())",
                vec![ev1_id.into(), part_ids[idx].into(), member_ids[idx].into()],
            )
            .await;
        }
        if let Some(cache) = ctx.shared_store.get::<Arc<CommunityImpactCache>>() {
            cache.invalidate().await;
        }

        let r2 = request
            .get("/api/v1/community/impact?window=12m&granularity=monthly")
            .await;
        assert_eq!(r2.status_code(), 200);
        let etag2 = r2.header(header::ETAG).to_str().unwrap().to_string();
        assert_ne!(etag1, etag2, "ETag must change when underlying impact changes");
        let json2 = json_body(&r2.text());
        assert_eq!(json2["headline"]["feedback_response_count"], 5);
        assert_eq!(json2["headline"]["avg_feedback_rating"], 4.2);

        // Invalid query params rejected with 422.
        assert_eq!(
            request
                .get("/api/v1/community/impact?window=3m")
                .await
                .status_code(),
            422
        );
        assert_eq!(
            request
                .get("/api/v1/community/impact?granularity=daily")
                .await
                .status_code(),
            422
        );
    })
    .await;
}
