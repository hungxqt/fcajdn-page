//! Integration, concurrency, authorization, conditional ETag, privacy, audit, hard-delete,
//! rate-limit, and data export tests for Live Polls & Mini-Quizzes (`P2-F01`).

use std::sync::Arc;

use axum::http::header;
use event_platform::{
    app::App,
    models::_entities::{
        admin_audit_logs, event_participations, event_poll_vote_selections,
        event_poll_vote_submissions, event_polls, event_tickets, events,
    },
    settings::{AppSettings, BucketRule},
};
use loco_rs::testing::prelude::*;
use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, PaginatorTrait, QueryFilter, Statement};
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

use crate::support::{
    create_admin, create_session_for_user, create_user, execute, insert_event, login, reload,
    row as event_row, TestRequestSessionExt, TestSession, TEST_PASSWORD,
};

fn assert_no_email_pii(value: &Value) {
    match value {
        Value::Object(map) => {
            for (k, v) in map {
                let lower = k.to_ascii_lowercase();
                assert!(
                    !matches!(lower.as_str(), "email" | "phone" | "password"),
                    "forbidden PII key `{k}` found in payload: {value}"
                );
                assert_no_email_pii(v);
            }
        }
        Value::Array(items) => items.iter().for_each(assert_no_email_pii),
        Value::String(s) => assert!(
            !s.contains('@'),
            "string value must never expose email PII `{s}`: {value}"
        ),
        _ => {}
    }
}

fn overwrite_rate_limits(
    ctx: &loco_rs::app::AppContext,
    mutate: impl FnOnce(&mut event_platform::settings::HttpRateLimitSettings),
) {
    let mut custom = (*AppSettings::get(ctx).expect("settings")).clone();
    mutate(&mut custom.http_rate_limit);
    ctx.shared_store.insert(Arc::new(custom));
}

async fn create_named_user(
    ctx: &loco_rs::app::AppContext,
    email: &str,
    name: &str,
    verified: bool,
) -> event_platform::models::_entities::users::Model {
    let user = create_user(ctx, email, TEST_PASSWORD, verified).await;
    execute(
        ctx,
        "UPDATE users SET name = $1 WHERE id = $2",
        vec![name.into(), user.id.into()],
    )
    .await;
    reload(ctx, user.id).await
}

#[allow(clippy::too_many_arguments)]
async fn admit_attendee(
    request: &axum_test::TestServer,
    ctx: &loco_rs::app::AppContext,
    admin_session: &TestSession,
    user_session: &TestSession,
    user_id: i64,
    event_pid: &str,
    event_id: i64,
    check_in: bool,
) {
    let reg_res = request
        .post(&format!("/api/v1/events/{event_pid}/registrations"))
        .with_session(user_session)
        .json(&json!({ "reason": "Attending meetup talks and live polls." }))
        .await;
    assert_eq!(reg_res.status_code(), 201, "{}", reg_res.text());
    let reg_pid = reg_res.json::<Value>()["id"].as_str().unwrap().to_string();

    let approve_res = request
        .post(&format!("/api/v1/admin/registrations/{reg_pid}/approve"))
        .with_session(admin_session)
        .json(&json!({}))
        .await;
    assert_eq!(approve_res.status_code(), 200, "{}", approve_res.text());

    if !check_in {
        return;
    }

    let part = event_participations::Entity::find()
        .filter(event_participations::Column::EventId.eq(event_id))
        .filter(event_participations::Column::UserId.eq(user_id))
        .filter(event_participations::Column::ParticipationType.eq("attendee"))
        .one(&ctx.db)
        .await
        .unwrap()
        .unwrap();
    let ticket = event_tickets::Entity::find()
        .filter(event_tickets::Column::ParticipationId.eq(part.id))
        .one(&ctx.db)
        .await
        .unwrap()
        .unwrap();
    let checkin_res = request
        .post(&format!("/api/v1/admin/events/{event_pid}/check-ins"))
        .with_session(admin_session)
        .json(&json!({ "method": "manual", "ticket_id": ticket.ticket_code }))
        .await;
    assert_eq!(checkin_res.status_code(), 201, "{}", checkin_res.text());
}

async fn insert_approved_talk(
    ctx: &loco_rs::app::AppContext,
    event_id: i64,
    speaker_id: i64,
    topic_title: &str,
) -> String {
    let part_row = ctx
        .db
        .query_one_raw(Statement::from_sql_and_values(
            sea_orm::DbBackend::Postgres,
            "INSERT INTO event_participations (pid, event_id, user_id, participation_type, status) \
             VALUES (gen_random_uuid(), $1, $2, 'speaker', 'approved') \
             RETURNING id",
            [event_id.into(), speaker_id.into()],
        ))
        .await
        .unwrap()
        .unwrap();
    let part_id: i64 = part_row.try_get("", "id").unwrap();

    let sub_row = ctx
        .db
        .query_one_raw(Statement::from_sql_and_values(
            sea_orm::DbBackend::Postgres,
            "INSERT INTO speaker_submissions \
             (pid, participation_id, topic_title, topic_description, estimated_duration_minutes, speaker_share_slides) \
             VALUES (gen_random_uuid(), $1, $2, 'Deep dive session.', 30, FALSE) \
             RETURNING pid",
            [part_id.into(), topic_title.into()],
        ))
        .await
        .unwrap()
        .unwrap();
    sub_row.try_get::<Uuid>("", "pid").unwrap().to_string()
}

async fn assign_staff(
    request: &axum_test::TestServer,
    admin_session: &TestSession,
    event_pid: &str,
    user_pid: Uuid,
    role: &str,
) {
    let res = request
        .post(&format!("/api/v1/admin/events/{event_pid}/staff"))
        .with_session(admin_session)
        .json(&json!({ "user_id": user_pid, "staff_role": role }))
        .await;
    assert!(
        matches!(res.status_code().as_u16(), 200 | 201),
        "{} {}",
        res.status_code(),
        res.text()
    );
}

#[tokio::test]
#[serial]
async fn live_polls_full_lifecycle_quizzes_anonymity_etag_and_export() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "polls-admin@example.test").await;
        let co_org = create_named_user(&ctx, "polls-coorg@example.test", "Co Org", true).await;
        let scanner =
            create_named_user(&ctx, "polls-scanner@example.test", "CheckIn Staff", true).await;
        let speaker =
            create_named_user(&ctx, "polls-speaker@example.test", "Lead Speaker", true).await;
        let checked_in =
            create_named_user(&ctx, "polls-checked@example.test", "Minh Anh", true).await;
        let registered_only =
            create_named_user(&ctx, "polls-regonly@example.test", "Reg Only", true).await;
        let outsider =
            create_named_user(&ctx, "polls-outsider@example.test", "Verified Guest", true).await;
        let unverified =
            create_named_user(&ctx, "polls-unver@example.test", "Unverified", false).await;

        let event_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("starts_at", "now() + interval '15 minutes'"),
                ("ends_at", "now() + interval '3 hours'"),
            ],
        )
        .await;
        let ev = event_row(&ctx, &event_pid).await;
        let talk_pid =
            insert_approved_talk(&ctx, ev.id, speaker.id, "Stateless Live Polling").await;

        let admin_session = login(&request, &admin.email, TEST_PASSWORD).await;
        let co_org_session = login(&request, &co_org.email, TEST_PASSWORD).await;
        let scanner_session = login(&request, &scanner.email, TEST_PASSWORD).await;
        let checked_session = login(&request, &checked_in.email, TEST_PASSWORD).await;
        let regonly_session = login(&request, &registered_only.email, TEST_PASSWORD).await;
        let outsider_session = login(&request, &outsider.email, TEST_PASSWORD).await;
        let unverified_session = create_session_for_user(&ctx, &unverified).await;

        assign_staff(
            &request,
            &admin_session,
            &event_pid,
            co_org.pid,
            "co_organizer",
        )
        .await;
        assign_staff(
            &request,
            &admin_session,
            &event_pid,
            scanner.pid,
            "check_in_staff",
        )
        .await;

        admit_attendee(
            &request,
            &ctx,
            &admin_session,
            &checked_session,
            checked_in.id,
            &event_pid,
            ev.id,
            true,
        )
        .await;
        admit_attendee(
            &request,
            &ctx,
            &admin_session,
            &regonly_session,
            registered_only.id,
            &event_pid,
            ev.id,
            false,
        )
        .await;

        // 1. Authorization: check_in_staff and regular members cannot manage polls.
        for s in [&scanner_session, &outsider_session] {
            let denied = request
                .get(&format!("/api/v1/admin/events/{event_pid}/polls"))
                .with_session(s)
                .await;
            assert_eq!(denied.status_code(), 403, "{}", denied.text());
        }

        // 2. Co-organizer creates Poll 1 (anonymous single-choice attached to talk),
        //    Poll 2 (identified multi-choice checked_in_only with vote change),
        //    Quiz 3 (identified after_close mini-quiz).
        let p1_res = request
            .post(&format!("/api/v1/admin/events/{event_pid}/polls"))
            .with_session(&co_org_session)
            .json(&json!({
                "question": "Which session topic was most practical?",
                "submission_id": talk_pid,
                "poll_kind": "single_choice",
                "eligibility_mode": "confirmed_participants",
                "is_anonymous": true,
                "results_visibility": "after_vote",
                "allow_vote_change": false,
                "options": [
                    { "label": "Postgres Locks", "is_correct": false },
                    { "label": "ETag Caching", "is_correct": false }
                ]
            }))
            .await;
        assert_eq!(p1_res.status_code(), 201, "{}", p1_res.text());
        let p1 = p1_res.json::<Value>();
        let p1_pid = p1["id"].as_str().unwrap().to_string();
        assert_eq!(p1["session_title"], "Stateless Live Polling");

        // Edit draft Poll 1 (add 3rd option, edit question).
        let p1_edit = request
            .patch(&format!("/api/v1/admin/events/{event_pid}/polls/{p1_pid}"))
            .with_session(&co_org_session)
            .json(&json!({
                "question": "Which architecture topic was most practical?",
                "options": [
                    { "label": "Postgres Row Locks", "is_correct": false },
                    { "label": "HTTP ETag 304", "is_correct": false },
                    { "label": "Native Progress Bars", "is_correct": false }
                ]
            }))
            .await;
        assert_eq!(p1_edit.status_code(), 200, "{}", p1_edit.text());
        let p1_edited = p1_edit.json::<Value>();
        let p1_opt0 = p1_edited["options"][0]["id"].as_str().unwrap().to_string();
        let p1_opt1 = p1_edited["options"][1]["id"].as_str().unwrap().to_string();

        let p2_res = request
            .post(&format!("/api/v1/admin/events/{event_pid}/polls"))
            .with_session(&co_org_session)
            .json(&json!({
                "question": "Pick up to 2 workshops for next quarter",
                "poll_kind": "multi_choice",
                "max_selections": 2,
                "eligibility_mode": "checked_in_only",
                "is_anonymous": false,
                "results_visibility": "live",
                "allow_vote_change": true,
                "display_order": 1,
                "options": [
                    { "label": "Rust Async Internals", "is_correct": false },
                    { "label": "PostgreSQL Tuning", "is_correct": false },
                    { "label": "Kubernetes Networking", "is_correct": false }
                ]
            }))
            .await;
        assert_eq!(p2_res.status_code(), 201, "{}", p2_res.text());
        let p2 = p2_res.json::<Value>();
        let p2_pid = p2["id"].as_str().unwrap().to_string();
        let p2_opt0 = p2["options"][0]["id"].as_str().unwrap().to_string();
        let p2_opt1 = p2["options"][1]["id"].as_str().unwrap().to_string();
        let p2_opt2 = p2["options"][2]["id"].as_str().unwrap().to_string();

        let q3_res = request
            .post(&format!("/api/v1/admin/events/{event_pid}/polls"))
            .with_session(&co_org_session)
            .json(&json!({
                "question": "Which header invalidates conditional GET polls?",
                "poll_kind": "quiz",
                "eligibility_mode": "authenticated",
                "is_anonymous": false,
                "results_visibility": "after_close",
                "explanation": "If-None-Match compares against the server ETag.",
                "display_order": 2,
                "options": [
                    { "label": "If-None-Match", "is_correct": true },
                    { "label": "X-Powered-By", "is_correct": false }
                ]
            }))
            .await;
        assert_eq!(q3_res.status_code(), 201, "{}", q3_res.text());
        let q3 = q3_res.json::<Value>();
        let q3_pid = q3["id"].as_str().unwrap().to_string();
        let q3_correct = q3["options"][0]["id"].as_str().unwrap().to_string();
        let q3_wrong = q3["options"][1]["id"].as_str().unwrap().to_string();

        // Draft poll rejects vote (409 poll_not_open).
        let vote_draft = request
            .post(&format!("/api/v1/events/{event_pid}/polls/{p1_pid}/vote"))
            .with_session(&checked_session)
            .json(&json!({ "option_ids": [p1_opt0] }))
            .await;
        assert_eq!(vote_draft.status_code(), 409, "{}", vote_draft.text());
        assert_eq!(vote_draft.json::<Value>()["error"], "poll_not_open");

        // Open all 3 polls.
        for pid in [&p1_pid, &p2_pid, &q3_pid] {
            let open_res = request
                .post(&format!(
                    "/api/v1/admin/events/{event_pid}/polls/{pid}/open"
                ))
                .with_session(&co_org_session)
                .json(&json!({}))
                .await;
            assert_eq!(open_res.status_code(), 200, "{}", open_res.text());
        }

        // Opened poll rejects option/kind/anonymity mutation (409 poll_already_opened_immutable),
        // while allowing display_order update.
        let immutable_err = request
            .patch(&format!("/api/v1/admin/events/{event_pid}/polls/{p1_pid}"))
            .with_session(&co_org_session)
            .json(&json!({ "is_anonymous": false }))
            .await;
        assert_eq!(immutable_err.status_code(), 409);
        assert_eq!(
            immutable_err.json::<Value>()["error"],
            "poll_already_opened_immutable"
        );

        let order_ok = request
            .patch(&format!("/api/v1/admin/events/{event_pid}/polls/{p1_pid}"))
            .with_session(&co_org_session)
            .json(&json!({ "display_order": 5 }))
            .await;
        assert_eq!(order_ok.status_code(), 200);

        // 3. Quiz secrecy pre-reveal + guest ETag/304 + Cache-Control + Vary check.
        let guest_list = request
            .get(&format!("/api/v1/events/{event_pid}/polls"))
            .await;
        assert_eq!(guest_list.status_code(), 200, "{}", guest_list.text());
        assert_eq!(
            guest_list
                .maybe_header("cache-control")
                .and_then(|v| v.to_str().ok().map(str::to_owned))
                .as_deref(),
            Some("private, no-cache")
        );
        let guest_vary = guest_list
            .maybe_header("vary")
            .and_then(|v| v.to_str().ok().map(str::to_owned))
            .unwrap_or_default();
        assert!(
            guest_vary
                .split(',')
                .any(|v| v.trim().eq_ignore_ascii_case("cookie")),
            "expected Vary to include Cookie, got {guest_vary}"
        );
        let guest_etag = guest_list
            .maybe_header("etag")
            .unwrap()
            .to_str()
            .unwrap()
            .to_string();
        assert!(guest_etag.starts_with("W/\""));

        let guest_json = guest_list.json::<Value>();
        assert_eq!(guest_json["recommended_poll_interval_ms"], 4000);
        let quiz_public = guest_json["polls"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == q3_pid)
            .unwrap();
        assert!(quiz_public["explanation"].is_null());
        for opt in quiz_public["options"].as_array().unwrap() {
            assert!(opt["is_correct"].is_null());
        }

        let guest_304 = request
            .get(&format!("/api/v1/events/{event_pid}/polls"))
            .add_header(
                header::IF_NONE_MATCH,
                header::HeaderValue::from_str(&guest_etag).unwrap(),
            )
            .await;
        assert_eq!(guest_304.status_code(), 304);

        // 4. Eligibility gating & cross-poll option validation.
        let unver_vote = request
            .post(&format!("/api/v1/events/{event_pid}/polls/{q3_pid}/vote"))
            .with_session(&unverified_session)
            .json(&json!({ "option_ids": [q3_correct] }))
            .await;
        assert_eq!(unver_vote.status_code(), 403, "{}", unver_vote.text());
        assert_eq!(
            unver_vote.json::<Value>()["errors"]["reason"],
            "email_not_verified"
        );

        let outsider_vote = request
            .post(&format!("/api/v1/events/{event_pid}/polls/{p1_pid}/vote"))
            .with_session(&outsider_session)
            .json(&json!({ "option_ids": [p1_opt0] }))
            .await;
        assert_eq!(outsider_vote.status_code(), 403);
        assert_eq!(
            outsider_vote.json::<Value>()["errors"]["reason"],
            "registration_required"
        );

        let regonly_p2_denied = request
            .post(&format!("/api/v1/events/{event_pid}/polls/{p2_pid}/vote"))
            .with_session(&regonly_session)
            .json(&json!({ "option_ids": [p2_opt0] }))
            .await;
        assert_eq!(regonly_p2_denied.status_code(), 403);
        assert_eq!(
            regonly_p2_denied.json::<Value>()["errors"]["reason"],
            "check_in_required"
        );

        let cross_poll_err = request
            .post(&format!("/api/v1/events/{event_pid}/polls/{p1_pid}/vote"))
            .with_session(&checked_session)
            .json(&json!({ "option_ids": [p2_opt0] }))
            .await;
        assert_eq!(cross_poll_err.status_code(), 400);

        // 5. Voting, idempotency, vote changes, and results visibility gates.
        // Poll 1: after_vote hides counts before registered_only votes, reveals after voting.
        let regonly_p1_vote = request
            .post(&format!("/api/v1/events/{event_pid}/polls/{p1_pid}/vote"))
            .with_session(&regonly_session)
            .json(&json!({ "option_ids": [p1_opt0] }))
            .await;
        assert_eq!(
            regonly_p1_vote.status_code(),
            201,
            "{}",
            regonly_p1_vote.text()
        );
        assert_eq!(
            regonly_p1_vote.json::<Value>()["poll"]["results_visible"],
            true
        );

        // Idempotent retry on Poll 1 -> 200 OK; conflicting option -> 409 poll_already_voted.
        let p1_retry = request
            .post(&format!("/api/v1/events/{event_pid}/polls/{p1_pid}/vote"))
            .with_session(&regonly_session)
            .json(&json!({ "option_ids": [p1_opt0] }))
            .await;
        assert_eq!(p1_retry.status_code(), 200);
        assert_eq!(p1_retry.json::<Value>()["idempotent_replay"], true);

        let p1_conflict = request
            .post(&format!("/api/v1/events/{event_pid}/polls/{p1_pid}/vote"))
            .with_session(&regonly_session)
            .json(&json!({ "option_ids": [p1_opt1] }))
            .await;
        assert_eq!(p1_conflict.status_code(), 409);
        assert_eq!(p1_conflict.json::<Value>()["error"], "poll_already_voted");

        // Poll 2: checked_in selects 2 options, then changes vote (allow_vote_change = true).
        let p2_first = request
            .post(&format!("/api/v1/events/{event_pid}/polls/{p2_pid}/vote"))
            .with_session(&checked_session)
            .json(&json!({ "option_ids": [p2_opt0, p2_opt1] }))
            .await;
        assert_eq!(p2_first.status_code(), 201);

        let p2_change = request
            .post(&format!("/api/v1/events/{event_pid}/polls/{p2_pid}/vote"))
            .with_session(&checked_session)
            .json(&json!({ "option_ids": [p2_opt1, p2_opt2] }))
            .await;
        assert_eq!(p2_change.status_code(), 200);
        assert_eq!(p2_change.json::<Value>()["vote_updated"], true);

        // Quiz 3: checked_in picks correct, outsider picks wrong. Counts hidden (`after_close`).
        let q3_v1 = request
            .post(&format!("/api/v1/events/{event_pid}/polls/{q3_pid}/vote"))
            .with_session(&checked_session)
            .json(&json!({ "option_ids": [q3_correct] }))
            .await;
        assert_eq!(q3_v1.status_code(), 201);
        assert_eq!(q3_v1.json::<Value>()["poll"]["results_visible"], false);
        assert!(q3_v1.json::<Value>()["poll"]["total_voters"].is_null());

        let q3_v2 = request
            .post(&format!("/api/v1/events/{event_pid}/polls/{q3_pid}/vote"))
            .with_session(&outsider_session)
            .json(&json!({ "option_ids": [q3_wrong] }))
            .await;
        assert_eq!(q3_v2.status_code(), 201);

        // 6. Quiz reveal auto-closes Quiz 3, reveals answer key + explanation + accuracy, invalidates ETag.
        let reveal_non_quiz = request
            .post(&format!(
                "/api/v1/admin/events/{event_pid}/polls/{p1_pid}/reveal"
            ))
            .with_session(&co_org_session)
            .json(&json!({}))
            .await;
        assert_eq!(reveal_non_quiz.status_code(), 409);
        assert_eq!(reveal_non_quiz.json::<Value>()["error"], "poll_not_quiz");

        let reveal_ok = request
            .post(&format!(
                "/api/v1/admin/events/{event_pid}/polls/{q3_pid}/reveal"
            ))
            .with_session(&co_org_session)
            .json(&json!({}))
            .await;
        assert_eq!(reveal_ok.status_code(), 200, "{}", reveal_ok.text());
        let revealed = reveal_ok.json::<Value>();
        assert_eq!(revealed["status"], "closed");
        assert_eq!(revealed["total_voters"], 2);
        assert_eq!(revealed["quiz_correct_voters"], 1);
        assert_eq!(revealed["quiz_accuracy_pct"], 50.0);

        // Previous guest ETag no longer returns 304.
        let guest_after_reveal = request
            .get(&format!("/api/v1/events/{event_pid}/polls"))
            .add_header(
                header::IF_NONE_MATCH,
                header::HeaderValue::from_str(&guest_etag).unwrap(),
            )
            .await;
        assert_eq!(guest_after_reveal.status_code(), 200);
        let q3_pub_after = guest_after_reveal.json::<Value>()["polls"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == q3_pid)
            .unwrap()
            .clone();
        assert_eq!(
            q3_pub_after["explanation"],
            "If-None-Match compares against the server ETag."
        );
        assert_eq!(q3_pub_after["options"][0]["is_correct"], true);

        // Cannot reopen revealed quiz; cannot vote on closed/revealed quiz.
        let reopen_revealed = request
            .post(&format!(
                "/api/v1/admin/events/{event_pid}/polls/{q3_pid}/open"
            ))
            .with_session(&co_org_session)
            .json(&json!({}))
            .await;
        assert_eq!(reopen_revealed.status_code(), 409);

        // 7. Anonymity guarantees + PII omission + Former member masking.
        for s in [&co_org_session, &admin_session] {
            let anon_denied = request
                .get(&format!(
                    "/api/v1/admin/events/{event_pid}/polls/{p1_pid}/voters"
                ))
                .with_session(s)
                .await;
            assert_eq!(anon_denied.status_code(), 403);
            assert_eq!(anon_denied.json::<Value>()["error"], "poll_anonymous");
        }

        let voters_res = request
            .get(&format!(
                "/api/v1/admin/events/{event_pid}/polls/{p2_pid}/voters"
            ))
            .with_session(&co_org_session)
            .await;
        assert_eq!(voters_res.status_code(), 200);
        let voters_json = voters_res.json::<Value>();
        assert_no_email_pii(&voters_json);
        assert_eq!(voters_json["voters"][0]["name"], "Minh Anh");

        // Suspend outsider -> masked as "Former member" in Quiz 3 voters endpoint.
        execute(
            &ctx,
            "UPDATE users SET status = 'suspended', status_reason = 'Suspended in test' WHERE id = $1",
            vec![outsider.id.into()],
        )
        .await;
        let q3_voters = request
            .get(&format!(
                "/api/v1/admin/events/{event_pid}/polls/{q3_pid}/voters"
            ))
            .with_session(&admin_session)
            .await
            .json::<Value>();
        let names: Vec<&str> = q3_voters["voters"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v["name"].as_str().unwrap())
            .collect();
        assert!(names.contains(&"Former member"), "got names: {names:?}");

        // 8. Admin live analytics telemetry + ETag 304 on admin overview.
        let admin_list = request
            .get(&format!("/api/v1/admin/events/{event_pid}/polls"))
            .with_session(&co_org_session)
            .await;
        assert_eq!(admin_list.status_code(), 200);
        let admin_etag = admin_list
            .maybe_header("etag")
            .unwrap()
            .to_str()
            .unwrap()
            .to_string();
        let admin_304 = request
            .get(&format!("/api/v1/admin/events/{event_pid}/polls"))
            .with_session(&co_org_session)
            .add_header(
                header::IF_NONE_MATCH,
                header::HeaderValue::from_str(&admin_etag).unwrap(),
            )
            .await;
        assert_eq!(admin_304.status_code(), 304);

        let live_telemetry = request
            .get(&format!("/api/v1/admin/events/{event_pid}/live-analytics"))
            .with_session(&admin_session)
            .await;
        assert_eq!(live_telemetry.status_code(), 200);
        let lt_json = live_telemetry.json::<Value>();
        assert_eq!(lt_json["open_polls_count"], 2);
        assert_eq!(lt_json["total_polls_count"], 3);
        assert_eq!(lt_json["unique_poll_voters_count"], 3);

        // Close & archive Poll 1.
        assert_eq!(
            request
                .post(&format!(
                    "/api/v1/admin/events/{event_pid}/polls/{p1_pid}/close"
                ))
                .with_session(&co_org_session)
                .json(&json!({}))
                .await
                .status_code(),
            200
        );
        assert_eq!(
            request
                .post(&format!(
                    "/api/v1/admin/events/{event_pid}/polls/{p1_pid}/archive"
                ))
                .with_session(&co_org_session)
                .json(&json!({}))
                .await
                .status_code(),
            200
        );

        // 9. Audit logs check (target_type = 'event_poll').
        let audits = admin_audit_logs::Entity::find()
            .filter(admin_audit_logs::Column::TargetType.eq("event_poll"))
            .all(&ctx.db)
            .await
            .unwrap();
        let audit_actions: std::collections::HashSet<&str> =
            audits.iter().map(|a| a.action.as_str()).collect();
        for expected in [
            "poll.created",
            "poll.updated",
            "poll.opened",
            "poll.closed",
            "poll.answer_revealed",
            "poll.archived",
        ] {
            assert!(
                audit_actions.contains(expected),
                "missing audit action {expected}: {audit_actions:?}"
            );
        }

        // 10. Personal data export includes ONLY non-anonymous poll votes for user!
        let export_res = request
            .post("/api/v1/me/data-export")
            .with_session(&checked_session)
            .json(&json!({ "current_password": TEST_PASSWORD }))
            .await;
        assert_eq!(export_res.status_code(), 200, "{}", export_res.text());
        let exported_votes = export_res.json::<Value>()["poll_votes"]
            .as_array()
            .unwrap()
            .clone();
        assert_eq!(exported_votes.len(), 2);
        assert!(exported_votes.iter().all(|v| v["poll_id"] != json!(p1_pid)));

        // 11. f_hard_delete_event cleans everything with zero FK failures.
        let delete_res = ctx
            .db
            .query_all_raw(Statement::from_sql_and_values(
                sea_orm::DbBackend::Postgres,
                "SELECT * FROM public.f_hard_delete_event($1)",
                [ev.id.into()],
            ))
            .await;
        assert!(delete_res.is_ok(), "{delete_res:?}");
        assert_eq!(
            events::Entity::find_by_id(ev.id)
                .one(&ctx.db)
                .await
                .unwrap(),
            None
        );
        assert_eq!(
            event_polls::Entity::find()
                .filter(event_polls::Column::EventId.eq(ev.id))
                .count(&ctx.db)
                .await
                .unwrap(),
            0
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn live_polls_concurrent_duplicate_votes_produce_single_submission_and_zero_errors() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "polls-conc-adm@example.test").await;
        let voter_a =
            create_named_user(&ctx, "polls-conc-a@example.test", "Conc Voter A", true).await;
        let voter_b =
            create_named_user(&ctx, "polls-conc-b@example.test", "Conc Voter B", true).await;

        let event_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("starts_at", "now() + interval '15 minutes'"),
                ("ends_at", "now() + interval '3 hours'"),
            ],
        )
        .await;
        let ev = event_row(&ctx, &event_pid).await;
        let admin_session = login(&request, &admin.email, TEST_PASSWORD).await;
        let voter_a_session = login(&request, &voter_a.email, TEST_PASSWORD).await;
        let voter_b_session = login(&request, &voter_b.email, TEST_PASSWORD).await;

        let created = request
            .post(&format!("/api/v1/admin/events/{event_pid}/polls"))
            .with_session(&admin_session)
            .json(&json!({
                "question": "Concurrency stress poll",
                "poll_kind": "single_choice",
                "eligibility_mode": "authenticated",
                "options": [
                    { "label": "Alpha", "is_correct": false },
                    { "label": "Beta", "is_correct": false }
                ]
            }))
            .await
            .json::<Value>();
        let poll_pid = created["id"].as_str().unwrap().to_string();
        let opt_a = created["options"][0]["id"].as_str().unwrap().to_string();
        let opt_b = created["options"][1]["id"].as_str().unwrap().to_string();

        assert_eq!(
            request
                .post(&format!(
                    "/api/v1/admin/events/{event_pid}/polls/{poll_pid}/open"
                ))
                .with_session(&admin_session)
                .json(&json!({}))
                .await
                .status_code(),
            200
        );

        let vote_url = format!("/api/v1/events/{event_pid}/polls/{poll_pid}/vote");

        // 10 identical concurrent votes for voter_a -> 1 Created (201) + 9 idempotent OK (200).
        let (r0, r1, r2, r3, r4, r5, r6, r7, r8, r9) = tokio::join!(
            request
                .post(&vote_url)
                .with_session(&voter_a_session)
                .json(&json!({ "option_ids": [&opt_a] })),
            request
                .post(&vote_url)
                .with_session(&voter_a_session)
                .json(&json!({ "option_ids": [&opt_a] })),
            request
                .post(&vote_url)
                .with_session(&voter_a_session)
                .json(&json!({ "option_ids": [&opt_a] })),
            request
                .post(&vote_url)
                .with_session(&voter_a_session)
                .json(&json!({ "option_ids": [&opt_a] })),
            request
                .post(&vote_url)
                .with_session(&voter_a_session)
                .json(&json!({ "option_ids": [&opt_a] })),
            request
                .post(&vote_url)
                .with_session(&voter_a_session)
                .json(&json!({ "option_ids": [&opt_a] })),
            request
                .post(&vote_url)
                .with_session(&voter_a_session)
                .json(&json!({ "option_ids": [&opt_a] })),
            request
                .post(&vote_url)
                .with_session(&voter_a_session)
                .json(&json!({ "option_ids": [&opt_a] })),
            request
                .post(&vote_url)
                .with_session(&voter_a_session)
                .json(&json!({ "option_ids": [&opt_a] })),
            request
                .post(&vote_url)
                .with_session(&voter_a_session)
                .json(&json!({ "option_ids": [&opt_a] })),
        );
        let responses = [r0, r1, r2, r3, r4, r5, r6, r7, r8, r9];
        let created_count = responses.iter().filter(|r| r.status_code() == 201).count();
        let ok_count = responses.iter().filter(|r| r.status_code() == 200).count();
        assert_eq!(created_count, 1, "expected exactly 1 201 Created");
        assert_eq!(ok_count, 9, "expected 9 idempotent 200 OK");

        // 4 conflicting concurrent votes for voter_b -> 1 Created + 3 Conflicts (409 poll_already_voted).
        let (b0, b1, b2, b3) = tokio::join!(
            request
                .post(&vote_url)
                .with_session(&voter_b_session)
                .json(&json!({ "option_ids": [&opt_a] })),
            request
                .post(&vote_url)
                .with_session(&voter_b_session)
                .json(&json!({ "option_ids": [&opt_b] })),
            request
                .post(&vote_url)
                .with_session(&voter_b_session)
                .json(&json!({ "option_ids": [&opt_a] })),
            request
                .post(&vote_url)
                .with_session(&voter_b_session)
                .json(&json!({ "option_ids": [&opt_b] })),
        );
        let b_res = [b0, b1, b2, b3];
        assert!(b_res
            .iter()
            .all(|r| matches!(r.status_code().as_u16(), 201 | 200 | 409)));
        assert_eq!(b_res.iter().filter(|r| r.status_code() == 201).count(), 1);

        let poll_model = event_polls::Entity::find()
            .filter(event_polls::Column::EventId.eq(ev.id))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        let sub_count = event_poll_vote_submissions::Entity::find()
            .filter(event_poll_vote_submissions::Column::PollId.eq(poll_model.id))
            .count(&ctx.db)
            .await
            .unwrap();
        let sel_count = event_poll_vote_selections::Entity::find()
            .filter(event_poll_vote_selections::Column::PollId.eq(poll_model.id))
            .count(&ctx.db)
            .await
            .unwrap();
        assert_eq!(sub_count, 2);
        assert_eq!(sel_count, 2);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn live_polls_rate_limit_and_event_poll_cap_enforced() {
    request::<App, _, _>(|request, ctx| async move {
        overwrite_rate_limits(&ctx, |rl| {
            rl.enabled = true;
            rl.live_poll_vote = BucketRule::new(20, 2);
        });

        let admin = create_admin(&ctx, "polls-rl-adm@example.test").await;
        let voter = create_named_user(&ctx, "polls-rl-v@example.test", "Rate Voter", true).await;
        let event_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("starts_at", "now() + interval '15 minutes'"),
                ("ends_at", "now() + interval '3 hours'"),
            ],
        )
        .await;
        let admin_session = login(&request, &admin.email, TEST_PASSWORD).await;
        let voter_session = login(&request, &voter.email, TEST_PASSWORD).await;

        let created = request
            .post(&format!("/api/v1/admin/events/{event_pid}/polls"))
            .with_session(&admin_session)
            .json(&json!({
                "question": "Vote change rate limit check",
                "poll_kind": "single_choice",
                "eligibility_mode": "authenticated",
                "allow_vote_change": true,
                "options": [
                    { "label": "Yes", "is_correct": false },
                    { "label": "No", "is_correct": false }
                ]
            }))
            .await
            .json::<Value>();
        let poll_pid = created["id"].as_str().unwrap().to_string();
        let yes = created["options"][0]["id"].as_str().unwrap().to_string();
        let no = created["options"][1]["id"].as_str().unwrap().to_string();
        let open_res = request
            .post(&format!(
                "/api/v1/admin/events/{event_pid}/polls/{poll_pid}/open"
            ))
            .with_session(&admin_session)
            .json(&json!({}))
            .await;
        assert_eq!(open_res.status_code(), 200, "{}", open_res.text());

        let vote_url = format!("/api/v1/events/{event_pid}/polls/{poll_pid}/vote");
        assert_eq!(
            request
                .post(&vote_url)
                .with_session(&voter_session)
                .json(&json!({ "option_ids": [yes] }))
                .await
                .status_code(),
            201
        );
        assert_eq!(
            request
                .post(&vote_url)
                .with_session(&voter_session)
                .json(&json!({ "option_ids": [no] }))
                .await
                .status_code(),
            200
        );
        let limited = request
            .post(&vote_url)
            .with_session(&voter_session)
            .json(&json!({ "option_ids": [yes] }))
            .await;
        assert_eq!(limited.status_code(), 429, "{}", limited.text());
        assert_eq!(limited.json::<Value>()["error"], "rate_limited");
        assert!(limited.maybe_header("retry-after").is_some());

        // Create 49 more polls (total 50) then verify 51st hits 409 poll_limit_reached.
        for idx in 1..50 {
            let r = request
                .post(&format!("/api/v1/admin/events/{event_pid}/polls"))
                .with_session(&admin_session)
                .json(&json!({
                    "question": format!("Poll cap check #{idx}"),
                    "poll_kind": "single_choice",
                    "options": [
                        { "label": "A", "is_correct": false },
                        { "label": "B", "is_correct": false }
                    ]
                }))
                .await;
            assert_eq!(r.status_code(), 201, "poll #{idx}: {}", r.text());
        }
        let capped = request
            .post(&format!("/api/v1/admin/events/{event_pid}/polls"))
            .with_session(&admin_session)
            .json(&json!({
                "question": "Poll 51 rejected",
                "poll_kind": "single_choice",
                "options": [
                    { "label": "A", "is_correct": false },
                    { "label": "B", "is_correct": false }
                ]
            }))
            .await;
        assert_eq!(capped.status_code(), 409, "{}", capped.text());
        assert_eq!(capped.json::<Value>()["error"], "poll_limit_reached");
        assert_eq!(capped.json::<Value>()["errors"]["limit"], 50);
    })
    .await;
}
