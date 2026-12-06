//! HTTP integration tests for Personalized Event Recommendations (`P4-F06`):
//! - `GET /api/v1/events/recommendations`: personalized ranking across S1–S8,
//!   exclusion of draft/past/already-registered/restricted/full events, CFP-only full events
//!   gated to speaker-eligible viewers, zero unapproved CFP tag leakage, `Cache-Control: private, no-store`
//!   + `Vary: Cookie` + `X-Content-Type-Options: nosniff`, and zero private `score` leakage.
//! - Cold-start (`popular_fallback`), guest IP rate limit (`429 rate_limited`), validation (`limit` `1..=12`),
//!   and opt-out via `PATCH /api/v1/me` (`personalization_enabled: false`) -> `mode = opted_out` + `data-export`.

use std::sync::Arc;

use axum::http::{header, HeaderName, HeaderValue};
use event_platform::{
    app::App,
    settings::{AppSettings, BucketRule},
};
use loco_rs::testing::prelude::*;
use sea_orm::{ConnectionTrait, DbBackend, Statement};
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

use crate::support::{
    create_admin, create_user, insert_event, login, row as event_row, TestRequestSessionExt,
    TEST_PASSWORD,
};

fn overwrite_rate_limits(
    ctx: &loco_rs::app::AppContext,
    mutate: impl FnOnce(&mut event_platform::settings::HttpRateLimitSettings),
) {
    let mut custom = (*AppSettings::get(ctx).expect("settings")).clone();
    mutate(&mut custom.http_rate_limit);
    ctx.shared_store.insert(Arc::new(custom));
}

fn json_body(text: &str) -> Value {
    if text.is_empty() {
        return Value::Null;
    }
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

fn header_str(resp: &axum_test::TestResponse, name: &str) -> Option<String> {
    resp.maybe_header(name)
        .and_then(|v| v.to_str().ok().map(str::to_owned))
}

#[tokio::test]
#[serial]
#[allow(clippy::too_many_lines)]
async fn recommendations_personalized_exclusions_cfp_non_leakage_and_headers() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "rec-adm@example.test").await;
        let admin_sess = login(&request, &admin.email, TEST_PASSWORD).await;
        let member = create_user(&ctx, "rec-member@example.test", TEST_PASSWORD, true).await;
        let member_sess = login(&request, &member.email, TEST_PASSWORD).await;
        let speaker_member =
            create_user(&ctx, "rec-speaker@example.test", TEST_PASSWORD, true).await;
        let speaker_sess = login(&request, &speaker_member.email, TEST_PASSWORD).await;

        // Seed speaker profile for `speaker_member` with `rust-backend` expertise.
        ctx.db
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "INSERT INTO speaker_profiles (user_id, headline, bio, expertise)
                 VALUES ($1, 'Rust Systems Engineer', 'Builds cloud backends in Rust.', ARRAY['rust-backend']::text[])",
                vec![speaker_member.id.into()],
            ))
            .await
            .unwrap();

        // Admin creates a series and member subscribes to it (S1 = +55).
        let series_res = request
            .post("/api/v1/admin/series")
            .with_session(&admin_sess)
            .json(&json!({
                "slug": "cloud-vietnam",
                "title": "Cloud Vietnam"
            }))
            .await;
        assert_eq!(series_res.status_code(), 201, "{}", series_res.text());
        let series_pid = json_body(&series_res.text())["id"]
            .as_str()
            .unwrap()
            .to_string();
        let series_id: i64 = ctx
            .db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT id FROM event_series WHERE pid = $1::uuid",
                vec![Uuid::parse_str(&series_pid).unwrap().into()],
            ))
            .await
            .unwrap()
            .unwrap()
            .try_get_by_index(0)
            .unwrap();

        let sub_res = request
            .post("/api/v1/me/notification-preferences/subscriptions")
            .with_session(&member_sess)
            .json(&json!({ "series_id": series_pid, "email_enabled": true }))
            .await;
        assert_eq!(sub_res.status_code(), 200, "{}", sub_res.text());

        // Member saves profile interest `serverless` (S3 = +30).
        let me_patch = request
            .patch("/api/v1/me")
            .with_session(&member_sess)
            .json(&json!({ "technical_interests": ["serverless"] }))
            .await;
        assert_eq!(me_patch.status_code(), 200, "{}", me_patch.text());
        assert_eq!(json_body(&me_patch.text())["personalization_enabled"], true);

        // Member creates (auto-votes) a topic request tagged `containers` (S5 = +20).
        let tb_res = request
            .post("/api/v1/topic-bank")
            .with_session(&member_sess)
            .json(&json!({
                "title": "Zero-Downtime ECS Blue-Green Deploys",
                "tags": ["containers"]
            }))
            .await;
        assert_eq!(tb_res.status_code(), 201, "{}", tb_res.text());

        // Candidate 1 (Best): Series follow + serverless + within 5d + low seats left.
        let ev_best_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("title", "'Serverless Deep Dive'"),
                ("published_at", "now() - interval '1 day'"),
                ("starts_at", "now() + interval '5 days'"),
                ("ends_at", "now() + interval '5 days 3 hours'"),
                ("capacity", "10"),
                ("registered_count", "6"),
                ("series_id", &series_id.to_string()),
                ("topic_tags", "ARRAY['serverless']::text[]"),
            ],
        )
        .await;

        // Candidate 2: Topic Bank match (`containers`, starts +20d).
        let ev_voted_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("title", "'ECS Production Workshop'"),
                ("published_at", "now() - interval '1 day'"),
                ("starts_at", "now() + interval '20 days'"),
                ("ends_at", "now() + interval '20 days 3 hours'"),
                ("capacity", "50"),
                ("registered_count", "5"),
                ("topic_tags", "ARRAY['containers']::text[]"),
            ],
        )
        .await;

        // Exclusion 1: Draft event (even with matching tags) MUST be excluded.
        let ev_draft_pid = insert_event(
            &ctx,
            admin.id,
            "draft",
            &[
                ("title", "'Draft Serverless Event'"),
                ("starts_at", "now() + interval '3 days'"),
                ("ends_at", "now() + interval '3 days 2 hours'"),
                ("topic_tags", "ARRAY['serverless']::text[]"),
            ],
        )
        .await;

        // Exclusion 2: Past event MUST be excluded.
        let ev_past_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("title", "'Past Serverless Event'"),
                ("published_at", "now() - interval '10 days'"),
                ("starts_at", "now() - interval '3 days'"),
                ("ends_at", "now() - interval '2 days'"),
                ("topic_tags", "ARRAY['serverless']::text[]"),
            ],
        )
        .await;

        // Exclusion 3: Already registered event MUST be excluded.
        let ev_reg_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("title", "'Already Registered Event'"),
                ("published_at", "now() - interval '1 day'"),
                ("starts_at", "now() + interval '3 days'"),
                ("ends_at", "now() + interval '3 days 2 hours'"),
                ("topic_tags", "ARRAY['serverless']::text[]"),
            ],
        )
        .await;
        let ev_reg = event_row(&ctx, &ev_reg_pid).await;
        ctx.db
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "INSERT INTO event_participations (pid, event_id, user_id, participation_type, status)
                 VALUES (gen_random_uuid(), $1, $2, 'attendee', 'registered')",
                vec![ev_reg.id.into(), member.id.into()],
            ))
            .await
            .unwrap();

        // Exclusion 4: Active restriction on event MUST be excluded.
        let ev_restricted_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("title", "'Restricted Serverless Event'"),
                ("published_at", "now() - interval '1 day'"),
                ("starts_at", "now() + interval '3 days'"),
                ("ends_at", "now() + interval '3 days 2 hours'"),
                ("topic_tags", "ARRAY['serverless']::text[]"),
            ],
        )
        .await;
        let ev_restricted = event_row(&ctx, &ev_restricted_pid).await;
        ctx.db
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "WITH rejected_part AS (
                   INSERT INTO event_participations (pid, event_id, user_id, participation_type, status)
                   VALUES (gen_random_uuid(), $1, $2, 'attendee', 'rejected')
                   RETURNING id
                 )
                 INSERT INTO event_participation_restrictions
                   (pid, event_id, user_id, source_participation_id, source_participation_type, status, reason, created_by)
                 SELECT gen_random_uuid(), $1, $2, id, 'attendee', 'active', 'No-show policy test', $3
                 FROM rejected_part",
                vec![ev_restricted.id.into(), member.id.into(), admin.id.into()],
            ))
            .await
            .unwrap();

        // Exclusion 5: Full event (`capacity = registered_count`) excluded unless `exclude_full=false`.
        let ev_full_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("title", "'Full Capacity Serverless Event'"),
                ("published_at", "now() - interval '1 day'"),
                ("starts_at", "now() + interval '4 days'"),
                ("ends_at", "now() + interval '4 days 2 hours'"),
                ("capacity", "10"),
                ("registered_count", "10"),
                ("topic_tags", "ARRAY['serverless']::text[]"),
            ],
        )
        .await;

        // Non-leakage: Published event with NO matching public tags, ONLY an unapproved `pending`
        // speaker submission tagged `serverless` MUST NOT surface `profile_interest`.
        let ev_pending_cfp_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("title", "'Unrelated Pending CFP Event'"),
                ("published_at", "now() - interval '1 day'"),
                ("starts_at", "now() + interval '25 days'"),
                ("ends_at", "now() + interval '25 days 2 hours'"),
                ("capacity", "50"),
                ("registered_count", "2"),
            ],
        )
        .await;
        let ev_pending = event_row(&ctx, &ev_pending_cfp_pid).await;
        ctx.db
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "WITH spk_part AS (
                   INSERT INTO event_participations (pid, event_id, user_id, participation_type, status)
                   VALUES (gen_random_uuid(), $1, $2, 'speaker', 'pending')
                   RETURNING id
                 )
                 INSERT INTO speaker_submissions
                   (pid, participation_id, participation_type, topic_title, tags)
                 SELECT gen_random_uuid(), id, 'speaker', 'Hidden Pending Serverless Talk', ARRAY['serverless']::text[]
                 FROM spk_part",
                vec![ev_pending.id.into(), admin.id.into()],
            ))
            .await
            .unwrap();

        // CFP-only full event: full attendee capacity, open CFP, tagged `rust-backend`.
        let ev_cfp_full_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("title", "'Full Venue Open Rust CFP'"),
                ("published_at", "now() - interval '1 day'"),
                ("starts_at", "now() + interval '6 days'"),
                ("ends_at", "now() + interval '6 days 2 hours'"),
                ("capacity", "5"),
                ("registered_count", "5"),
                ("speaker_applications_enabled", "true"),
                ("topic_tags", "ARRAY['rust-backend']::text[]"),
            ],
        )
        .await;

        // Query recommendations as `member`.
        let res = request
            .get("/api/v1/events/recommendations?limit=6")
            .with_session(&member_sess)
            .await;
        assert_eq!(res.status_code(), 200, "{}", res.text());
        assert_eq!(
            header_str(&res, "cache-control").as_deref(),
            Some("private, no-store")
        );
        assert!(
            header_str(&res, "vary")
                .as_deref()
                .is_some_and(|s| s.split(',').any(|t| t.trim().eq_ignore_ascii_case("cookie"))),
            "expected Vary to include Cookie, got {:?}",
            header_str(&res, "vary")
        );
        assert_eq!(
            header_str(&res, "x-content-type-options").as_deref(),
            Some("nosniff")
        );

        let body = json_body(&res.text());
        assert_eq!(body["mode"], "personalized");
        assert_eq!(body["personalization_enabled"], true);
        assert_eq!(body["has_profile_interests"], true);

        let items = body["data"].as_array().unwrap();
        let ids: Vec<&str> = items
            .iter()
            .map(|item| item["id"].as_str().unwrap())
            .collect();

        assert_eq!(ids[0], ev_best_pid, "best ranked event must be #1: {ids:?}");
        assert_eq!(ids[1], ev_voted_pid, "topic-voted match must be #2: {ids:?}");
        assert!(!ids.contains(&ev_draft_pid.as_str()));
        assert!(!ids.contains(&ev_past_pid.as_str()));
        assert!(!ids.contains(&ev_reg_pid.as_str()));
        assert!(!ids.contains(&ev_restricted_pid.as_str()));
        assert!(!ids.contains(&ev_full_pid.as_str()));
        assert!(!ids.contains(&ev_cfp_full_pid.as_str()));

        // Verify top-3 distinct reasons & no internal `score` leaked.
        let best_reasons = items[0]["reasons"].as_array().unwrap();
        assert!(best_reasons.len() <= 3);
        assert!(items[0].get("score").is_none());

        // Pending CFP tag `serverless` must NOT leak onto `ev_pending_cfp_pid`.
        if let Some(pending_item) = items.iter().find(|i| i["id"] == ev_pending_cfp_pid) {
            let kinds: Vec<&str> = pending_item["reasons"]
                .as_array()
                .unwrap()
                .iter()
                .map(|r| r["kind"].as_str().unwrap())
                .collect();
            assert!(!kinds.contains(&"profile_interest"));
        }

        // With `exclude_full=false`, the full matching event is included.
        let with_full = request
            .get("/api/v1/events/recommendations?limit=6&exclude_full=false")
            .with_session(&member_sess)
            .await;
        assert_eq!(with_full.status_code(), 200);
        let full_body = json_body(&with_full.text());
        let full_ids: Vec<&str> = full_body["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["id"].as_str().unwrap())
            .collect();
        assert!(full_ids.contains(&ev_full_pid.as_str()));

        // Speaker-eligible member sees `ev_cfp_full_pid` even with `exclude_full=true`.
        let speaker_res = request
            .get("/api/v1/events/recommendations?limit=6")
            .with_session(&speaker_sess)
            .await;
        assert_eq!(speaker_res.status_code(), 200, "{}", speaker_res.text());
        let speaker_body = json_body(&speaker_res.text());
        assert_eq!(speaker_body["mode"], "personalized");
        let cfp_item = speaker_body["data"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["id"] == ev_cfp_full_pid)
            .expect("speaker-eligible viewer should see open CFP full event");
        let cfp_kinds: Vec<&str> = cfp_item["reasons"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["kind"].as_str().unwrap())
            .collect();
        assert!(cfp_kinds.contains(&"cfp_speaker_match"));
    })
    .await;
}

#[tokio::test]
#[serial]
#[allow(clippy::too_many_lines)]
async fn recommendations_cold_start_guest_opt_out_validation_and_rate_limit() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "rec2-adm@example.test").await;
        let user = create_user(&ctx, "rec2-usr@example.test", TEST_PASSWORD, true).await;
        let user_sess = login(&request, &user.email, TEST_PASSWORD).await;

        let ev_soon_low_reg = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("title", "'Soon Low Reg Event'"),
                ("published_at", "now() - interval '1 day'"),
                ("starts_at", "now() + interval '3 days'"),
                ("ends_at", "now() + interval '3 days 2 hours'"),
                ("capacity", "100"),
                ("registered_count", "2"),
                ("topic_tags", "ARRAY['security']::text[]"),
            ],
        )
        .await;

        let ev_later_popular = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("title", "'Later Popular Event'"),
                ("published_at", "now() - interval '1 day'"),
                ("starts_at", "now() + interval '10 days'"),
                ("ends_at", "now() + interval '10 days 2 hours'"),
                ("capacity", "100"),
                ("registered_count", "65"),
                ("topic_tags", "ARRAY['serverless']::text[]"),
            ],
        )
        .await;

        // 1. Guest gets `popular_fallback` ordered by popularity (`ev_later_popular` #1).
        let guest_res = request.get("/api/v1/events/recommendations").await;
        assert_eq!(guest_res.status_code(), 200, "{}", guest_res.text());
        assert_eq!(
            header_str(&guest_res, "cache-control").as_deref(),
            Some("private, no-store")
        );
        assert!(
            header_str(&guest_res, "vary").as_deref().is_some_and(|s| s
                .split(',')
                .any(|t| t.trim().eq_ignore_ascii_case("cookie"))),
            "expected Vary to include Cookie, got {:?}",
            header_str(&guest_res, "vary")
        );
        let guest_body = json_body(&guest_res.text());
        assert_eq!(guest_body["mode"], "popular_fallback");
        assert_eq!(guest_body["personalization_enabled"], true);
        assert_eq!(guest_body["has_profile_interests"], false);
        assert_eq!(guest_body["data"][0]["id"], ev_later_popular);

        // 2. Cold-start member (0 interests/follows/history) also gets `popular_fallback`.
        let cold_res = request
            .get("/api/v1/events/recommendations")
            .with_session(&user_sess)
            .await;
        assert_eq!(cold_res.status_code(), 200);
        let cold_body = json_body(&cold_res.text());
        assert_eq!(cold_body["mode"], "popular_fallback");
        assert_eq!(cold_body["has_profile_interests"], false);

        // Give member an explicit interest `serverless` so personalized activates.
        let add_interest = request
            .patch("/api/v1/me")
            .with_session(&user_sess)
            .json(&json!({ "technical_interests": ["serverless"] }))
            .await;
        assert_eq!(add_interest.status_code(), 200);

        let limit_one = request
            .get("/api/v1/events/recommendations?limit=1")
            .with_session(&user_sess)
            .await;
        assert_eq!(limit_one.status_code(), 200);
        let limit_body = json_body(&limit_one.text());
        assert_eq!(limit_body["mode"], "personalized");
        assert_eq!(limit_body["data"].as_array().unwrap().len(), 1);

        // 3. Opt out via `PATCH /api/v1/me` -> chronological order, empty reasons, `opted_out`.
        let opt_out = request
            .patch("/api/v1/me")
            .with_session(&user_sess)
            .json(&json!({ "personalization_enabled": false }))
            .await;
        assert_eq!(opt_out.status_code(), 200, "{}", opt_out.text());
        assert_eq!(json_body(&opt_out.text())["personalization_enabled"], false);

        let me_res = request.get("/api/v1/me").with_session(&user_sess).await;
        assert_eq!(me_res.status_code(), 200);
        assert_eq!(json_body(&me_res.text())["personalization_enabled"], false);

        let export_res = request
            .post("/api/v1/me/data-export")
            .with_session(&user_sess)
            .json(&json!({ "current_password": TEST_PASSWORD }))
            .await;
        assert_eq!(export_res.status_code(), 200, "{}", export_res.text());
        assert_eq!(
            json_body(&export_res.text())["personalization_enabled"],
            false
        );

        let opted_out_res = request
            .get("/api/v1/events/recommendations")
            .with_session(&user_sess)
            .await;
        assert_eq!(opted_out_res.status_code(), 200);
        let opted_body = json_body(&opted_out_res.text());
        assert_eq!(opted_body["mode"], "opted_out");
        assert_eq!(opted_body["personalization_enabled"], false);
        assert_eq!(opted_body["has_profile_interests"], false);
        // Chronological order puts `ev_soon_low_reg` (+3d) ahead of `ev_later_popular` (+10d), empty reasons.
        assert_eq!(opted_body["data"][0]["id"], ev_soon_low_reg);
        assert_eq!(opted_body["data"][0]["reasons"], json!([]));
        assert_eq!(opted_body["data"][1]["id"], ev_later_popular);
        assert_eq!(opted_body["data"][1]["reasons"], json!([]));

        // Explicit `null` rejected cleanly as 400; re-enable restores `personalized`.
        let null_patch = request
            .patch("/api/v1/me")
            .with_session(&user_sess)
            .json(&json!({ "personalization_enabled": null }))
            .await;
        assert_eq!(null_patch.status_code(), 400);

        let re_enable = request
            .patch("/api/v1/me")
            .with_session(&user_sess)
            .json(&json!({ "personalization_enabled": true }))
            .await;
        assert_eq!(re_enable.status_code(), 200);
        let after_enable = request
            .get("/api/v1/events/recommendations")
            .with_session(&user_sess)
            .await;
        assert_eq!(json_body(&after_enable.text())["mode"], "personalized");

        // 4. Query param validation (`limit=0`, `limit=13` -> 400).
        for bad in ["limit=0", "limit=13", "limit=abc"] {
            let bad_res = request
                .get(&format!("/api/v1/events/recommendations?{bad}"))
                .await;
            assert_eq!(bad_res.status_code(), 400, "{bad}: {}", bad_res.text());
        }

        // 5. Guest IP rate limit (`429 rate_limited`) while authenticated stays 200.
        overwrite_rate_limits(&ctx, |rl| {
            rl.enabled = true;
            rl.enforce_unresolved_ip = false;
            rl.event_recommendations_ip = BucketRule::new(60, 2);
        });
        let xff = HeaderName::from_static("x-forwarded-for");
        let ip_val = HeaderValue::from_static("203.0.113.88");
        for _ in 0..2 {
            let ok = request
                .get("/api/v1/events/recommendations")
                .add_header(xff.clone(), ip_val.clone())
                .await;
            assert_eq!(ok.status_code(), 200);
        }
        let limited = request
            .get("/api/v1/events/recommendations")
            .add_header(xff.clone(), ip_val.clone())
            .await;
        assert_eq!(limited.status_code(), 429, "{}", limited.text());
        assert_eq!(json_body(&limited.text())["error"], "rate_limited");
        assert!(limited.maybe_header(header::RETRY_AFTER).is_some());

        let authed_same_ip = request
            .get("/api/v1/events/recommendations")
            .with_session(&user_sess)
            .add_header(xff, ip_val)
            .await;
        assert_eq!(authed_same_ip.status_code(), 200);
    })
    .await;
}
