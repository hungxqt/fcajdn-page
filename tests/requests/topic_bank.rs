//! Integration tests for Finding 37: Community Topic Bank, demand upvote toggling,
//! admin moderation, and optional CFP speaker proposal linkage.

use std::sync::Arc;

use event_platform::{
    app::App,
    models::{
        _entities::{
            admin_audit_logs, email_notifications as email_entity, events, outbox_events,
            user_notifications,
        },
        community_topic_requests::Model as TopicModel,
    },
    services::{
        email_notifications::{self, Prepared},
        outbox::{self, BatchStep},
    },
    settings::{AppSettings, BucketRule},
};
use loco_rs::testing::prelude::*;
use sea_orm::{ColumnTrait, ConnectionTrait, DbBackend, EntityTrait, QueryFilter, Statement};
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

use crate::support::{
    create_admin, create_user, insert_event, login, TestRequestSessionExt, TEST_PASSWORD,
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

#[tokio::test]
#[serial]
async fn admin_topic_bank_list_requires_admin_and_filters_before_paginating() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "tb-list-admin@example.test").await;
        let admin_sess = login(&request, &admin.email, TEST_PASSWORD).await;
        let author = create_user(&ctx, "tb-list-author@example.test", TEST_PASSWORD, true).await;
        let author_sess = login(&request, &author.email, TEST_PASSWORD).await;
        let path = "/api/v1/admin/topic-bank";

        assert_eq!(request.get(path).await.status_code(), 401);
        assert_eq!(
            request
                .get(path)
                .with_session(&author_sess)
                .await
                .status_code(),
            403
        );

        let mut ids = Vec::new();
        for title in ["Đà Nẵng Platform", "Đà Nẵng Containers", "Cloud Governance"] {
            let response = request
                .post("/api/v1/topic-bank")
                .with_session(&author_sess)
                .json(&json!({"title": title}))
                .await;
            assert_eq!(response.status_code(), 201, "{}", response.text());
            ids.push(
                json_body(&response.text())["id"]
                    .as_str()
                    .unwrap()
                    .to_owned(),
            );
        }
        let draft_pid = insert_event(
            &ctx,
            admin.id,
            "draft",
            &[("title", "'Unpublished Cloud Day'")],
        )
        .await;
        let archived = request
            .patch(&format!("{path}/{}", ids[0]))
            .with_session(&admin_sess)
            .json(&json!({"status": "archived", "target_event_id": draft_pid}))
            .await;
        assert_eq!(archived.status_code(), 200, "{}", archived.text());
        assert_eq!(json_body(&archived.text())["target_event"]["id"], draft_pid);
        assert_eq!(
            json_body(&archived.text())["target_event"]["title"],
            "Unpublished Cloud Day"
        );

        let popular = request
            .post(&format!("/api/v1/topic-bank/{}/vote", ids[1]))
            .with_session(&admin_sess)
            .await;
        assert_eq!(popular.status_code(), 200, "{}", popular.text());

        let all = request.get(path).with_session(&admin_sess).await;
        assert_eq!(all.status_code(), 200, "{}", all.text());
        assert_eq!(all.headers()["cache-control"], "no-store");
        let all = json_body(&all.text());
        assert_eq!(all["meta"]["total_items"], 3);
        assert_eq!(all["data"][0]["id"], ids[1]);
        assert_eq!(all["data"][0]["vote_count"], 2);

        let first = request
            .get(&format!(
                "{path}?q=da%20nang&sort=recent&page=1&page_size=1"
            ))
            .with_session(&admin_sess)
            .await;
        assert_eq!(first.status_code(), 200, "{}", first.text());
        let first = json_body(&first.text());
        assert_eq!(first["meta"]["total_items"], 2);
        assert_eq!(first["meta"]["total_pages"], 2);
        assert_eq!(first["data"][0]["id"], ids[1]);

        let second = request
            .get(&format!(
                "{path}?q=da%20nang&sort=recent&page=2&page_size=1"
            ))
            .with_session(&admin_sess)
            .await;
        assert_eq!(second.status_code(), 200, "{}", second.text());
        let second = json_body(&second.text());
        assert_eq!(second["meta"]["page"], 2);
        assert_eq!(second["data"].as_array().unwrap().len(), 1);
        assert_eq!(second["data"][0]["id"], ids[0]);
        assert_eq!(second["data"][0]["status"], "archived");
        assert_eq!(second["data"][0]["author"]["name"], author.name);
        assert_eq!(
            second["data"][0]["target_event"]["title"],
            "Unpublished Cloud Day"
        );

        let newest = request
            .get(&format!("{path}?sort=recent&page_size=1"))
            .with_session(&admin_sess)
            .await;
        assert_eq!(newest.status_code(), 200, "{}", newest.text());
        assert_eq!(json_body(&newest.text())["data"][0]["id"], ids[2]);

        let filtered = request
            .get(&format!("{path}?status=archived&q=platform"))
            .with_session(&admin_sess)
            .await;
        assert_eq!(filtered.status_code(), 200, "{}", filtered.text());
        let filtered = json_body(&filtered.text());
        assert_eq!(filtered["meta"]["total_items"], 1);
        assert_eq!(filtered["data"][0]["id"], ids[0]);

        let public = request.get("/api/v1/topic-bank").await;
        assert_eq!(public.status_code(), 200, "{}", public.text());
        assert_eq!(json_body(&public.text())["meta"]["total_items"], 2);
        let context = request
            .get(&format!("/api/v1/topic-bank?topic_id={}", ids[0]))
            .await;
        assert_eq!(context.status_code(), 200, "{}", context.text());
        let context = json_body(&context.text());
        assert_eq!(context["meta"]["total_items"], 1);
        assert_eq!(context["data"][0]["id"], ids[0]);
        assert!(context["data"][0]["target_event"].is_null());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn p4_topic_bank_get_similar_tags_withdraw_speaker_interest_badges_and_export() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "p4tb-adm@example.test").await;
        let admin_sess = login(&request, &admin.email, TEST_PASSWORD).await;
        let author = create_user(&ctx, "p4tb-auth@example.test", TEST_PASSWORD, true).await;
        let author_sess = login(&request, &author.email, TEST_PASSWORD).await;
        let speaker = create_user(&ctx, "p4tb-spk@example.test", TEST_PASSWORD, true).await;
        let speaker_sess = login(&request, &speaker.email, TEST_PASSWORD).await;

        let ev_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("title", "'Cloud Community Day Da Nang'"),
                ("starts_at", "now() + interval '10 days'"),
                ("ends_at", "now() + interval '10 days 3 hours'"),
            ],
        )
        .await;

        // 1. Canonical tag normalization + max 5 tags + eager topic-creator badge.
        let bad_tags = request
            .post("/api/v1/topic-bank")
            .with_session(&author_sess)
            .json(&json!({
                "title": "Too Many Tags Topic Title",
                "tags": ["a1", "b2", "c3", "d4", "e5", "f6"]
            }))
            .await;
        assert_eq!(bad_tags.status_code(), 400);

        let create = request
            .post("/api/v1/topic-bank")
            .with_session(&author_sess)
            .json(&json!({
                "title": "Đà Nẵng Serverless Architecture Workshop",
                "description": "Hands-on Lambda and API Gateway patterns.",
                "tags": ["Cloud Native", "AWS Serverless", "cloud-native"]
            }))
            .await;
        assert_eq!(create.status_code(), 201, "{}", create.text());
        let created = json_body(&create.text());
        let topic_pid = created["id"].as_str().unwrap().to_string();
        assert_eq!(created["tags"], json!(["cloud-native", "aws-serverless"]));
        assert_eq!(created["can_withdraw"], true);
        assert_eq!(created["speaker_interest_count"], 0);

        let badges = request
            .get("/api/v1/me/badges")
            .with_session(&author_sess)
            .await;
        assert_eq!(badges.status_code(), 200);
        let badge_list = json_body(&badges.text())["data"]
            .as_array()
            .unwrap()
            .clone();
        assert!(badge_list
            .iter()
            .any(|b| b["slug"] == "topic-creator" && b["earned"] == true));

        // 2. GET /api/v1/topic-bank/{id} and GET /similar (Vietnamese diacritic folding).
        let show_ok = request
            .get(&format!("/api/v1/topic-bank/{topic_pid}"))
            .with_session(&author_sess)
            .await;
        assert_eq!(show_ok.status_code(), 200, "{}", show_ok.text());
        assert_eq!(json_body(&show_ok.text())["id"], topic_pid);

        let show_missing = request
            .get(&format!("/api/v1/topic-bank/{}", Uuid::new_v4()))
            .await;
        assert_eq!(show_missing.status_code(), 404);

        let sim_short = request.get("/api/v1/topic-bank/similar?q=da").await;
        assert_eq!(sim_short.status_code(), 200);
        assert_eq!(json_body(&sim_short.text())["items"], json!([]));

        let sim = request
            .get("/api/v1/topic-bank/similar?q=da%20nang%20serverless")
            .await;
        assert_eq!(sim.status_code(), 200, "{}", sim.text());
        let sim_items = json_body(&sim.text())["items"].as_array().unwrap().clone();
        assert_eq!(sim_items.len(), 1);
        assert_eq!(sim_items[0]["id"], topic_pid);

        // 3. Moderation note validation, persistence, omission preservation, and null clearing.
        let note_too_long = "x".repeat(501);
        let bad_note = request
            .patch(&format!("/api/v1/admin/topic-bank/{topic_pid}"))
            .with_session(&admin_sess)
            .json(&json!({ "moderation_note": note_too_long }))
            .await;
        assert_eq!(bad_note.status_code(), 400);

        let mod_note = request
            .patch(&format!("/api/v1/admin/topic-bank/{topic_pid}"))
            .with_session(&admin_sess)
            .json(&json!({
                "moderation_note": "Strong demand from local teams.",
                "target_event_id": ev_pid
            }))
            .await;
        assert_eq!(mod_note.status_code(), 200, "{}", mod_note.text());
        assert_eq!(
            json_body(&mod_note.text())["moderation_note"],
            "Strong demand from local teams."
        );

        let mod_omitted = request
            .patch(&format!("/api/v1/admin/topic-bank/{topic_pid}"))
            .with_session(&admin_sess)
            .json(&json!({ "status": "open" }))
            .await;
        assert_eq!(mod_omitted.status_code(), 200);
        assert_eq!(
            json_body(&mod_omitted.text())["moderation_note"],
            "Strong demand from local teams."
        );

        // 4. Speaker interest signaling & zero-PII admin list.
        let spk_add = request
            .post(&format!("/api/v1/topic-bank/{topic_pid}/speaker-interest"))
            .with_session(&speaker_sess)
            .json(&json!({ "note": "Can cover cold starts and Step Functions." }))
            .await;
        assert_eq!(spk_add.status_code(), 200, "{}", spk_add.text());
        assert_eq!(json_body(&spk_add.text())["speaker_interest_count"], 1);
        assert_eq!(
            json_body(&spk_add.text())["viewer_has_speaker_interest"],
            true
        );

        let spk_upd = request
            .post(&format!("/api/v1/topic-bank/{topic_pid}/speaker-interest"))
            .with_session(&speaker_sess)
            .json(&json!({ "note": "Updated pitch: 30m deep dive." }))
            .await;
        assert_eq!(spk_upd.status_code(), 200);
        assert_eq!(json_body(&spk_upd.text())["speaker_interest_count"], 1);

        let adm_spk_forbidden = request
            .get(&format!(
                "/api/v1/admin/topic-bank/{topic_pid}/speaker-interests"
            ))
            .with_session(&speaker_sess)
            .await;
        assert_eq!(adm_spk_forbidden.status_code(), 403);

        let adm_spk = request
            .get(&format!(
                "/api/v1/admin/topic-bank/{topic_pid}/speaker-interests"
            ))
            .with_session(&admin_sess)
            .await;
        assert_eq!(adm_spk.status_code(), 200, "{}", adm_spk.text());
        let adm_spk_json = json_body(&adm_spk.text());
        assert_eq!(adm_spk_json["items"].as_array().unwrap().len(), 1);
        assert_eq!(adm_spk_json["items"][0]["name"], speaker.name);
        assert_eq!(
            adm_spk_json["items"][0]["note"],
            "Updated pitch: 30m deep dive."
        );
        assert!(adm_spk_json["items"][0].get("email").is_none());

        // Data export includes `topic_speaker_interests`.
        let export = request
            .post("/api/v1/me/data-export")
            .with_session(&speaker_sess)
            .json(&json!({ "current_password": TEST_PASSWORD }))
            .await;
        assert_eq!(export.status_code(), 200, "{}", export.text());
        let export_json = json_body(&export.text());
        let exported_interests = export_json["topic_speaker_interests"].as_array().unwrap();
        assert_eq!(exported_interests.len(), 1);
        assert_eq!(exported_interests[0]["topic_request_id"], topic_pid);

        let spk_del = request
            .delete(&format!("/api/v1/topic-bank/{topic_pid}/speaker-interest"))
            .with_session(&speaker_sess)
            .await;
        assert_eq!(spk_del.status_code(), 200);
        assert_eq!(json_body(&spk_del.text())["speaker_interest_count"], 0);

        // 5. Withdrawal blocked when linked submission exists; succeeds cleanly otherwise.
        let sub_resp = request
            .post(&format!("/api/v1/events/{ev_pid}/speaker-submissions"))
            .with_session(&speaker_sess)
            .json(&json!({
                "topic_title": "Serverless Workshop Proposal",
                "topic_request_id": topic_pid
            }))
            .await;
        assert_eq!(sub_resp.status_code(), 201, "{}", sub_resp.text());

        let withdraw_blocked = request
            .post(&format!("/api/v1/topic-bank/{topic_pid}/withdraw"))
            .with_session(&author_sess)
            .await;
        assert_eq!(withdraw_blocked.status_code(), 409);
        assert_eq!(
            json_body(&withdraw_blocked.text())["error"],
            "topic_has_linked_submissions"
        );

        let topic2 = request
            .post("/api/v1/topic-bank")
            .with_session(&author_sess)
            .json(&json!({ "title": "Unlinked Withdrawable Topic" }))
            .await;
        assert_eq!(topic2.status_code(), 201);
        let topic2_pid = json_body(&topic2.text())["id"]
            .as_str()
            .unwrap()
            .to_string();

        // Set a target_event_id before withdraw to verify archive_for_completed_events preserves 'withdrawn'.
        let _ = request
            .patch(&format!("/api/v1/admin/topic-bank/{topic2_pid}"))
            .with_session(&admin_sess)
            .json(&json!({ "target_event_id": ev_pid }))
            .await;

        let wd_non_author = request
            .post(&format!("/api/v1/topic-bank/{topic2_pid}/withdraw"))
            .with_session(&speaker_sess)
            .await;
        assert_eq!(wd_non_author.status_code(), 404);

        let wd_ok = request
            .post(&format!("/api/v1/topic-bank/{topic2_pid}/withdraw"))
            .with_session(&author_sess)
            .await;
        assert_eq!(wd_ok.status_code(), 200, "{}", wd_ok.text());
        assert_eq!(json_body(&wd_ok.text())["status"], "withdrawn");
        assert!(json_body(&wd_ok.text())["withdrawn_at"].is_string());

        // Hidden from anonymous and non-author GET /{id}; visible to author & admin.
        assert_eq!(
            request
                .get(&format!("/api/v1/topic-bank/{topic2_pid}"))
                .await
                .status_code(),
            404
        );
        assert_eq!(
            request
                .get(&format!("/api/v1/topic-bank/{topic2_pid}"))
                .with_session(&speaker_sess)
                .await
                .status_code(),
            404
        );
        assert_eq!(
            request
                .get(&format!("/api/v1/topic-bank/{topic2_pid}"))
                .with_session(&author_sess)
                .await
                .status_code(),
            200
        );
        assert_eq!(
            request
                .get(&format!("/api/v1/topic-bank/{topic2_pid}"))
                .with_session(&admin_sess)
                .await
                .status_code(),
            200
        );

        // archive_for_completed_events must NOT overwrite 'withdrawn' with 'archived'.
        let ev_row = events::Entity::find()
            .filter(events::Column::Pid.eq(Uuid::parse_str(&ev_pid).unwrap()))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        let archived_count = TopicModel::archive_for_completed_events(&ctx.db, &[ev_row.id])
            .await
            .unwrap();
        assert_eq!(archived_count, 1); // topic_pid only, not topic2_pid!
        let wd_row = TopicModel::find_by_pid(&ctx.db, Uuid::parse_str(&topic2_pid).unwrap())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(wd_row.status, "withdrawn");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn p4_topic_bank_duplicate_merge_dedup_and_single_hop_invariants() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "merge-adm@example.test").await;
        let admin_sess = login(&request, &admin.email, TEST_PASSWORD).await;
        let u1 = create_user(&ctx, "merge-u1@example.test", TEST_PASSWORD, true).await;
        let u1_sess = login(&request, &u1.email, TEST_PASSWORD).await;
        let u2 = create_user(&ctx, "merge-u2@example.test", TEST_PASSWORD, true).await;
        let u2_sess = login(&request, &u2.email, TEST_PASSWORD).await;
        let u3 = create_user(&ctx, "merge-u3@example.test", TEST_PASSWORD, true).await;
        let u3_sess = login(&request, &u3.email, TEST_PASSWORD).await;
        let u4 = create_user(&ctx, "merge-u4@example.test", TEST_PASSWORD, true).await;
        let u4_sess = login(&request, &u4.email, TEST_PASSWORD).await;

        let ev_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("starts_at", "now() + interval '12 days'"),
                ("ends_at", "now() + interval '12 days 3 hours'"),
            ],
        )
        .await;

        let src_pid = json_body(
            &request
                .post("/api/v1/topic-bank")
                .with_session(&u1_sess)
                .json(&json!({ "title": "Source Duplicate Topic" }))
                .await
                .text(),
        )["id"]
            .as_str()
            .unwrap()
            .to_string();
        let tgt_pid = json_body(
            &request
                .post("/api/v1/topic-bank")
                .with_session(&u2_sess)
                .json(&json!({ "title": "Target Canonical Topic" }))
                .await
                .text(),
        )["id"]
            .as_str()
            .unwrap()
            .to_string();

        // Overlapping voter u1 (votes both), plus unique voter u4 on source.
        assert_eq!(
            request
                .post(&format!("/api/v1/topic-bank/{tgt_pid}/vote"))
                .with_session(&u1_sess)
                .await
                .status_code(),
            200
        );
        assert_eq!(
            request
                .post(&format!("/api/v1/topic-bank/{src_pid}/vote"))
                .with_session(&u4_sess)
                .await
                .status_code(),
            200
        );

        // Overlapping speaker interest u1 (on both), plus unique speaker interest u3 on source.
        assert_eq!(
            request
                .post(&format!("/api/v1/topic-bank/{tgt_pid}/speaker-interest"))
                .with_session(&u1_sess)
                .json(&json!({ "note": "Keep target note" }))
                .await
                .status_code(),
            200
        );
        assert_eq!(
            request
                .post(&format!("/api/v1/topic-bank/{src_pid}/speaker-interest"))
                .with_session(&u1_sess)
                .json(&json!({ "note": "Source overlap" }))
                .await
                .status_code(),
            200
        );
        assert_eq!(
            request
                .post(&format!("/api/v1/topic-bank/{src_pid}/speaker-interest"))
                .with_session(&u3_sess)
                .json(&json!({ "note": "Unique source speaker" }))
                .await
                .status_code(),
            200
        );

        // Linked submission on source gets repointed to target.
        let sub_pid = json_body(
            &request
                .post(&format!("/api/v1/events/{ev_pid}/speaker-submissions"))
                .with_session(&u3_sess)
                .json(&json!({
                    "topic_title": "Proposal on Duplicate Topic",
                    "topic_request_id": src_pid
                }))
                .await
                .text(),
        )["id"]
            .as_str()
            .unwrap()
            .to_string();

        let merge = request
            .post(&format!("/api/v1/admin/topic-bank/{src_pid}/merge"))
            .with_session(&admin_sess)
            .json(&json!({
                "target_topic_id": tgt_pid,
                "moderation_note": "Consolidated into canonical topic"
            }))
            .await;
        assert_eq!(merge.status_code(), 200, "{}", merge.text());
        let merge_json = json_body(&merge.text());
        assert_eq!(merge_json["merged_votes"], 1); // u4 only (u1 already voted target)
        assert_eq!(merge_json["merged_speaker_interests"], 1); // u3 only
        assert_eq!(merge_json["repointed_submissions"], 1);
        assert_eq!(merge_json["source"]["status"], "archived");
        assert_eq!(merge_json["source"]["vote_count"], 0);
        assert_eq!(merge_json["source"]["merged_into_topic"]["id"], tgt_pid);
        assert_eq!(merge_json["target"]["vote_count"], 3); // u1, u2, u4
        assert_eq!(merge_json["target"]["speaker_interest_count"], 2); // u1, u3

        // Submission is now linked to target.id.
        let tgt_row = TopicModel::find_by_pid(&ctx.db, Uuid::parse_str(&tgt_pid).unwrap())
            .await
            .unwrap()
            .unwrap();
        let repointed_row = ctx
            .db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT topic_request_id FROM speaker_submissions WHERE pid = $1::uuid",
                vec![Uuid::parse_str(&sub_pid).unwrap().into()],
            ))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            repointed_row
                .try_get::<Option<i64>>("", "topic_request_id")
                .unwrap(),
            Some(tgt_row.id)
        );

        // Single-hop / terminal invariants: cannot re-merge, cannot merge into merged, cannot re-moderate merged, cannot merge target that absorbed merges.
        let re_merge = request
            .post(&format!("/api/v1/admin/topic-bank/{src_pid}/merge"))
            .with_session(&admin_sess)
            .json(&json!({ "target_topic_id": tgt_pid }))
            .await;
        assert_eq!(re_merge.status_code(), 409);
        assert_eq!(json_body(&re_merge.text())["error"], "topic_merge_conflict");

        let re_mod = request
            .patch(&format!("/api/v1/admin/topic-bank/{src_pid}"))
            .with_session(&admin_sess)
            .json(&json!({ "status": "open" }))
            .await;
        assert_eq!(re_mod.status_code(), 409);

        let third_pid = json_body(
            &request
                .post("/api/v1/topic-bank")
                .with_session(&u4_sess)
                .json(&json!({ "title": "Third Topic For Chain Guard" }))
                .await
                .text(),
        )["id"]
            .as_str()
            .unwrap()
            .to_string();
        let chain_err = request
            .post(&format!("/api/v1/admin/topic-bank/{tgt_pid}/merge"))
            .with_session(&admin_sess)
            .json(&json!({ "target_topic_id": third_pid }))
            .await;
        assert_eq!(chain_err.status_code(), 409);

        let audit = admin_audit_logs::Entity::find()
            .filter(admin_audit_logs::Column::Action.eq("topic_request.merged"))
            .one(&ctx.db)
            .await
            .unwrap();
        assert!(audit.is_some());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn p4_topic_bank_cfp_approval_auto_schedules_and_fans_out_notifications() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "cfp-adm@example.test").await;
        let admin_sess = login(&request, &admin.email, TEST_PASSWORD).await;
        let author = create_user(&ctx, "cfp-auth@example.test", TEST_PASSWORD, true).await;
        let author_sess = login(&request, &author.email, TEST_PASSWORD).await;
        let speaker = create_user(&ctx, "cfp-spk@example.test", TEST_PASSWORD, true).await;
        let speaker_sess = login(&request, &speaker.email, TEST_PASSWORD).await;
        let opted_out = create_user(&ctx, "cfp-opt@example.test", TEST_PASSWORD, true).await;
        let opted_out_sess = login(&request, &opted_out.email, TEST_PASSWORD).await;

        let ev_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("starts_at", "now() + interval '15 days'"),
                ("ends_at", "now() + interval '15 days 3 hours'"),
            ],
        )
        .await;

        let topic_pid = json_body(
            &request
                .post("/api/v1/topic-bank")
                .with_session(&author_sess)
                .json(&json!({ "title": "Multi-Region EKS Failover Walkthrough" }))
                .await
                .text(),
        )["id"]
            .as_str()
            .unwrap()
            .to_string();

        // `speaker` both upvotes AND expresses speaker interest (must only receive 1 email).
        assert_eq!(
            request
                .post(&format!("/api/v1/topic-bank/{topic_pid}/vote"))
                .with_session(&speaker_sess)
                .await
                .status_code(),
            200
        );
        assert_eq!(
            request
                .post(&format!("/api/v1/topic-bank/{topic_pid}/speaker-interest"))
                .with_session(&speaker_sess)
                .json(&json!({ "note": "I can present this" }))
                .await
                .status_code(),
            200
        );

        // `opted_out` upvotes then disables topic status-change emails.
        assert_eq!(
            request
                .post(&format!("/api/v1/topic-bank/{topic_pid}/vote"))
                .with_session(&opted_out_sess)
                .await
                .status_code(),
            200
        );
        assert_eq!(
            request
                .put("/api/v1/me/notification-preferences")
                .with_session(&opted_out_sess)
                .json(&json!({
                    "preferences": [{ "type": "topic_request_status_changed", "email_enabled": false }]
                }))
                .await
                .status_code(),
            200
        );

        // `speaker` submits proposal linking topic and admin approves -> auto-schedules topic.
        let sub_pid = json_body(
            &request
                .post(&format!("/api/v1/events/{ev_pid}/speaker-submissions"))
                .with_session(&speaker_sess)
                .json(&json!({
                    "topic_title": "Multi-Region EKS Failover",
                    "topic_request_id": topic_pid
                }))
                .await
                .text(),
        )["id"]
            .as_str()
            .unwrap()
            .to_string();

        let approve = request
            .post(&format!("/api/v1/admin/speaker-submissions/{sub_pid}/approve"))
            .with_session(&admin_sess)
            .json(&json!({}))
            .await;
        assert_eq!(approve.status_code(), 200, "{}", approve.text());

        let scheduled = request
            .get(&format!("/api/v1/topic-bank/{topic_pid}"))
            .await;
        assert_eq!(scheduled.status_code(), 200);
        let sched_json = json_body(&scheduled.text());
        assert_eq!(sched_json["status"], "scheduled");
        assert_eq!(sched_json["target_event"]["id"], ev_pid);

        // Outbox fan-out produces 3 in-app notifications and 2 emails (author + speaker, not opted_out).
        let topic_row = TopicModel::find_by_pid(&ctx.db, Uuid::parse_str(&topic_pid).unwrap())
            .await
            .unwrap()
            .unwrap();
        let outbox_row = outbox_events::Entity::find()
            .filter(outbox_events::Column::EventType.eq("topic_request.status_changed"))
            .filter(outbox_events::Column::AggregateId.eq(topic_row.id))
            .one(&ctx.db)
            .await
            .unwrap()
            .expect("topic_request.status_changed outbox row");

        let settings = AppSettings::get(&ctx).unwrap();
        if outbox_row.status == "pending" {
            let token = Uuid::new_v4();
            outbox::claim(&ctx.db, &settings.notifications, outbox_row.id, token)
                .await
                .unwrap()
                .expect("claim topic outbox");
            let step = outbox::fan_out_topic_request_status_changed_batch(
                &ctx.db,
                &settings.notifications,
                outbox_row.id,
                token,
            )
            .await
            .unwrap();
            let inserted_ids = match step {
                BatchStep::Progress(p) => p.inserted_ids,
                other => panic!("expected Progress, got {other:?}"),
            };
            assert_eq!(inserted_ids.len(), 2);
        } else {
            assert_eq!(outbox_row.status, "processed");
        }

        let in_app = user_notifications::Entity::find()
            .filter(user_notifications::Column::OutboxEventId.eq(outbox_row.id))
            .all(&ctx.db)
            .await
            .unwrap();
        assert_eq!(in_app.len(), 3);

        let emails = email_entity::Entity::find()
            .filter(email_entity::Column::OutboxEventId.eq(outbox_row.id))
            .all(&ctx.db)
            .await
            .unwrap();
        assert_eq!(emails.len(), 2);
        assert!(emails.iter().all(|e| e.user_id != opted_out.id));

        if emails[0].status != "pending" {
            ctx.db
                .execute_raw(Statement::from_sql_and_values(
                    DbBackend::Postgres,
                    "UPDATE email_notifications SET status = 'pending', sent_at = NULL, lease_token = NULL, lease_expires_at = NULL, attempts = 0 WHERE id = $1::bigint",
                    vec![emails[0].id.into()],
                ))
                .await
                .unwrap();
        }

        // Recheck + template render succeeds with RFC 8058 unsubscribe headers.
        let claimed_email = email_notifications::claim(
            &ctx.db,
            &settings.notifications,
            emails[0].id,
            Uuid::new_v4(),
        )
        .await
        .unwrap()
        .unwrap();
        let prepared =
            email_notifications::recheck_and_render(&ctx.db, &settings, &claimed_email)
                .await
                .unwrap();
        match prepared {
            Prepared::Ready(outbound) => {
                assert!(outbound.extra_headers.list_unsubscribe.is_some());
                assert_eq!(
                    outbound.extra_headers.list_unsubscribe_post.as_deref(),
                    Some("List-Unsubscribe=One-Click")
                );
                assert!(outbound.email.subject.contains("Multi-Region EKS Failover"));
            }
            other => panic!("expected Prepared::Ready, got {other:?}"),
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn p4_topic_bank_rate_limits_return_429_with_retry_after() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "p4tb-rl@example.test", TEST_PASSWORD, true).await;
        let sess = login(&request, &user.email, TEST_PASSWORD).await;

        overwrite_rate_limits(&ctx, |rl| {
            rl.topic_bank_create = BucketRule::new(60, 1);
            rl.topic_bank_vote = BucketRule::new(60, 1);
        });

        let c1 = request
            .post("/api/v1/topic-bank")
            .with_session(&sess)
            .json(&json!({ "title": "First Rate Limit Topic Request" }))
            .await;
        assert_eq!(c1.status_code(), 201);
        let topic_pid = json_body(&c1.text())["id"].as_str().unwrap().to_string();

        let c2 = request
            .post("/api/v1/topic-bank")
            .with_session(&sess)
            .json(&json!({ "title": "Second Rate Limit Topic Request" }))
            .await;
        assert_eq!(c2.status_code(), 429);
        assert_eq!(json_body(&c2.text())["error"], "rate_limited");
        assert!(c2.headers().contains_key("retry-after"));

        let v1 = request
            .post(&format!("/api/v1/topic-bank/{topic_pid}/vote"))
            .with_session(&sess)
            .await;
        assert_eq!(v1.status_code(), 200);

        let v2 = request
            .post(&format!("/api/v1/topic-bank/{topic_pid}/vote"))
            .with_session(&sess)
            .await;
        assert_eq!(v2.status_code(), 429);
        assert_eq!(json_body(&v2.text())["error"], "rate_limited");
    })
    .await;
}
