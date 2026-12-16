//! Integration tests for Custom Per-Event Registration Intake Questions & Workshop
//! Prerequisites (`Finding 29`, `API-132`, `API-133`, `API-15`, `API-17..25`, `API-33`,
//! `API-36`, `API-39..41`, `API-50..53`, `API-65..69`, `API-96`, `API-97`).

use chrono::{Duration, Utc};
use event_platform::{
    app::App, models::_entities::event_intake_questions, models::events::EventStatus,
};
use loco_rs::testing::prelude::*;
use sea_orm::{ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter};
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

use crate::support::{
    create_admin, create_user, execute, insert_event, login, TestRequestSessionExt, TEST_PASSWORD,
};

#[tokio::test]
#[serial]
async fn intake_builder_authz_live_type_archive_replace_clone_and_draft_delete() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "iq-admin@example.test").await;
        let co_org = create_user(&ctx, "iq-co@example.test", TEST_PASSWORD, true).await;
        let staff = create_user(&ctx, "iq-ci@example.test", TEST_PASSWORD, true).await;
        let applicant = create_user(&ctx, "iq-att@example.test", TEST_PASSWORD, true).await;
        let outsider = create_user(&ctx, "iq-out@example.test", TEST_PASSWORD, true).await;

        let admin_tok = login(&request, &admin.email, TEST_PASSWORD).await;
        let co_tok = login(&request, &co_org.email, TEST_PASSWORD).await;
        let staff_tok = login(&request, &staff.email, TEST_PASSWORD).await;
        let att_tok = login(&request, &applicant.email, TEST_PASSWORD).await;
        let out_tok = login(&request, &outsider.email, TEST_PASSWORD).await;

        let draft_pid = insert_event(&ctx, admin.id, EventStatus::Draft.as_str(), &[]).await;
        let pub_pid = insert_event(
            &ctx,
            admin.id,
            EventStatus::Published.as_str(),
            &[
                ("starts_at", "now() + interval '3 days'"),
                ("ends_at", "now() + interval '4 days'"),
                ("capacity", "20"),
            ],
        )
        .await;
        let comp_pid = insert_event(
            &ctx,
            admin.id,
            EventStatus::Completed.as_str(),
            &[
                ("starts_at", "now() - interval '3 days'"),
                ("ends_at", "now() - interval '2 days'"),
                ("completed_at", "now() - interval '1 day'"),
            ],
        )
        .await;

        // Assign co_organizer & check_in_staff on pub_pid and comp_pid.
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/events/{pub_pid}/staff"))
                .with_session(&admin_tok)
                .json(&json!({ "user_id": co_org.pid, "staff_role": "co_organizer" }))
                .await
                .status_code(),
            201
        );
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/events/{pub_pid}/staff"))
                .with_session(&admin_tok)
                .json(&json!({ "user_id": staff.pid, "staff_role": "check_in_staff" }))
                .await
                .status_code(),
            201
        );

        // 1. Authz rules on API-132 / API-133.
        assert_eq!(
            request
                .get(&format!("/api/v1/admin/events/{pub_pid}/intake-questions"))
                .with_session(&staff_tok)
                .await
                .status_code(),
            403
        );
        assert_eq!(
            request
                .get(&format!("/api/v1/admin/events/{pub_pid}/intake-questions"))
                .with_session(&out_tok)
                .await
                .status_code(),
            403
        );
        assert_eq!(
            request
                .get(&format!("/api/v1/admin/events/{draft_pid}/intake-questions"))
                .with_session(&co_tok)
                .await
                .status_code(),
            404
        );
        assert_eq!(
            request
                .put(&format!("/api/v1/admin/events/{pub_pid}/intake-questions"))
                .with_session(&co_tok)
                .json(&json!({ "questions": [] }))
                .await
                .status_code(),
            403
        );
        assert_eq!(
            request
                .put(&format!("/api/v1/admin/events/{comp_pid}/intake-questions"))
                .with_session(&admin_tok)
                .json(&json!({ "questions": [] }))
                .await
                .status_code(),
            409
        );

        // 2. Reject > 10 questions & duplicate options (case-insensitive).
        let eleven: Vec<Value> = (0..11)
            .map(|i| json!({ "label": format!("Q {i}"), "field_type": "short_text", "is_required": false }))
            .collect();
        let over_limit = request
            .put(&format!("/api/v1/admin/events/{pub_pid}/intake-questions"))
            .with_session(&admin_tok)
            .json(&json!({ "questions": eleven }))
            .await;
        assert_eq!(over_limit.status_code(), 400);
        assert_eq!(
            over_limit.json::<Value>()["errors"]["questions"][0]["code"],
            "too_many_questions"
        );

        let dup_opt = request
            .put(&format!("/api/v1/admin/events/{pub_pid}/intake-questions"))
            .with_session(&admin_tok)
            .json(&json!({
                "questions": [{
                    "label": "Experience level",
                    "field_type": "single_select",
                    "options": ["Junior", "junior"],
                    "is_required": true
                }]
            }))
            .await;
        assert_eq!(dup_opt.status_code(), 400);
        assert_eq!(
            dup_opt.json::<Value>()["errors"]["questions.0.options"][0]["code"],
            "duplicate_option"
        );

        // 3. Put active questions on published event + read as co_organizer & guest EventView.
        let put_ok = request
            .put(&format!("/api/v1/admin/events/{pub_pid}/intake-questions"))
            .with_session(&admin_tok)
            .json(&json!({
                "questions": [
                    {
                        "label": "Rust track preference",
                        "help_text": "Pick one primary track.",
                        "field_type": "single_select",
                        "options": ["Web", "Systems"],
                        "is_required": true
                    },
                    {
                        "label": "I will bring a laptop with Rust & Docker installed",
                        "field_type": "boolean",
                        "options": [],
                        "is_required": true
                    }
                ]
            }))
            .await;
        assert_eq!(put_ok.status_code(), 200, "{}", put_ok.text());
        let builder_body: Value = put_ok.json();
        let q_select_id = builder_body["active"][0]["id"].as_str().unwrap().to_string();
        let q_bool_id = builder_body["active"][1]["id"].as_str().unwrap().to_string();
        assert_eq!(builder_body["active"][0]["can_change_type"], true);
        assert_eq!(builder_body["max_active_questions"], 10);

        let co_read = request
            .get(&format!("/api/v1/admin/events/{pub_pid}/intake-questions"))
            .with_session(&co_tok)
            .await;
        assert_eq!(co_read.status_code(), 200);
        assert_eq!(co_read.json::<Value>()["active"].as_array().unwrap().len(), 2);

        let pub_ev = request.get(&format!("/api/v1/events/{pub_pid}")).await;
        assert_eq!(pub_ev.status_code(), 200);
        assert_eq!(pub_ev.json::<Value>()["intake_questions"].as_array().unwrap().len(), 2);

        // 4. Attendee submits answer -> answer_count=1, can_change_type=false.
        let app_res = request
            .post(&format!("/api/v1/events/{pub_pid}/registrations"))
            .with_session(&att_tok)
            .json(&json!({
                "reason": "Joining hands-on workshop with preconfigured laptop.",
                "answers": [
                    { "question_id": q_select_id, "value": "Systems" },
                    { "question_id": q_bool_id, "value": true }
                ]
            }))
            .await;
        assert_eq!(app_res.status_code(), 201, "{}", app_res.text());
        assert_eq!(app_res.json::<Value>()["application"]["answers"].as_array().unwrap().len(), 2);

        let after_answer = request
            .get(&format!("/api/v1/admin/events/{pub_pid}/intake-questions"))
            .with_session(&admin_tok)
            .await
            .json::<Value>();
        assert_eq!(after_answer["active"][0]["answer_count"], 1);
        assert_eq!(after_answer["active"][0]["can_change_type"], false);

        // Changing field_type on answered question archives old row & mints fresh pid!
        let type_change = request
            .put(&format!("/api/v1/admin/events/{pub_pid}/intake-questions"))
            .with_session(&admin_tok)
            .json(&json!({
                "questions": [
                    {
                        "id": q_select_id,
                        "label": "Rust topic interests",
                        "field_type": "multi_select",
                        "options": ["Web", "Systems", "Embedded"],
                        "is_required": true
                    },
                    {
                        "id": q_bool_id,
                        "label": "I will bring a laptop with Rust & Docker installed",
                        "field_type": "boolean",
                        "options": [],
                        "is_required": true
                    }
                ]
            }))
            .await;
        assert_eq!(type_change.status_code(), 200, "{}", type_change.text());
        let tc_body: Value = type_change.json();
        assert_ne!(tc_body["active"][0]["id"], q_select_id);
        assert_eq!(tc_body["archived"][0]["id"], q_select_id);
        assert_eq!(tc_body["archived"][0]["field_type"], "single_select");
        assert_eq!(tc_body["archived"][0]["answer_count"], 1);

        // Stale form submission with archived question_id fails with 422 `invalid_intake_questions`!
        let stale_apply = request
            .post(&format!("/api/v1/events/{pub_pid}/registrations"))
            .with_session(&out_tok)
            .json(&json!({
                "reason": "Submitting stale cached intake form from before update.",
                "answers": [
                    { "question_id": q_select_id, "value": "Systems" },
                    { "question_id": q_bool_id, "value": true }
                ]
            }))
            .await;
        assert_eq!(stale_apply.status_code(), 422, "{}", stale_apply.text());
        assert_eq!(stale_apply.json::<Value>()["error"], "invalid_intake_questions");
        assert_eq!(stale_apply.json::<Value>()["errors"]["question_ids"][0], q_select_id);

        // 5. Clone (API-96): copies only active questions with fresh PIDs; ignores archived & answers.
        let clone_res = request
            .post(&format!("/api/v1/admin/events/{pub_pid}/clone"))
            .with_session(&admin_tok)
            .json(&json!({ "starts_at": (Utc::now() + Duration::days(10)).to_rfc3339() }))
            .await;
        assert_eq!(clone_res.status_code(), 201, "{}", clone_res.text());
        let cloned_pid = clone_res.json::<Value>()["id"].as_str().unwrap().to_string();
        assert_eq!(clone_res.json::<Value>()["intake_questions"].as_array().unwrap().len(), 2);
        assert_ne!(
            clone_res.json::<Value>()["intake_questions"][1]["id"],
            q_bool_id
        );

        let cloned_builder = request
            .get(&format!("/api/v1/admin/events/{cloned_pid}/intake-questions"))
            .with_session(&admin_tok)
            .await
            .json::<Value>();
        assert_eq!(cloned_builder["archived"].as_array().unwrap().len(), 0);
        assert_eq!(cloned_builder["active"][0]["answer_count"], 0);

        // 6. Draft delete (API-33) archives and detaches questions without SQL DELETE errors.
        assert_eq!(
            request
                .delete(&format!("/api/v1/admin/events/{cloned_pid}"))
                .with_session(&admin_tok)
                .await
                .status_code(),
            204
        );
        let cloned_uuid = Uuid::parse_str(&cloned_pid).unwrap();
        let archived_count = event_intake_questions::Entity::find()
            .filter(event_intake_questions::Column::EventPid.eq(cloned_uuid))
            .filter(event_intake_questions::Column::Status.eq("archived"))
            .filter(event_intake_questions::Column::EventId.is_null())
            .count(&ctx.db)
            .await
            .unwrap();
        assert_eq!(archived_count, 2);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn intake_waitlist_fallback_grandfathering_views_and_owasp_csv() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "iq2-admin@example.test").await;
        let full_att = create_user(&ctx, "iq2-fill@example.test", TEST_PASSWORD, true).await;
        let wl_user = create_user(&ctx, "iq2-wl@example.test", TEST_PASSWORD, true).await;
        let spk_user = create_user(&ctx, "iq2-spk@example.test", TEST_PASSWORD, true).await;

        let admin_tok = login(&request, &admin.email, TEST_PASSWORD).await;
        let fill_tok = login(&request, &full_att.email, TEST_PASSWORD).await;
        let wl_tok = login(&request, &wl_user.email, TEST_PASSWORD).await;
        let spk_tok = login(&request, &spk_user.email, TEST_PASSWORD).await;

        let ev_pid = insert_event(
            &ctx,
            admin.id,
            EventStatus::Published.as_str(),
            &[
                ("starts_at", "now() + interval '5 days'"),
                ("ends_at", "now() + interval '6 days'"),
                ("capacity", "1"),
            ],
        )
        .await;

        // Configure formula-like label, duplicate labels, multi_select, and mandatory boolean.
        let put_res = request
            .put(&format!("/api/v1/admin/events/{ev_pid}/intake-questions"))
            .with_session(&admin_tok)
            .json(&json!({
                "questions": [
                    { "label": "=SUM(A1)", "field_type": "short_text", "is_required": false },
                    { "label": "Skills", "field_type": "multi_select", "options": ["Rust", "Docker", "SQL"], "is_required": true },
                    { "label": "Skills", "field_type": "boolean", "options": [], "is_required": true }
                ]
            }))
            .await;
        assert_eq!(put_res.status_code(), 200);
        let qs = put_res.json::<Value>()["active"].as_array().unwrap().clone();
        let q_text_id = qs[0]["id"].as_str().unwrap().to_string();
        let q_multi_id = qs[1]["id"].as_str().unwrap().to_string();
        let q_bool_id = qs[2]["id"].as_str().unwrap().to_string();

        // Mandatory boolean = false -> 400 `prerequisite_required`.
        let bad_bool = request
            .post(&format!("/api/v1/events/{ev_pid}/registrations"))
            .with_session(&fill_tok)
            .json(&json!({
                "reason": "Applying without accepting mandatory laptop prerequisite.",
                "answers": [
                    { "question_id": q_multi_id, "value": ["SQL", "Rust"] },
                    { "question_id": q_bool_id, "value": false }
                ]
            }))
            .await;
        assert_eq!(bad_bool.status_code(), 400);
        assert_eq!(
            bad_bool.json::<Value>()["errors"][format!("answers.{q_bool_id}")][0]["code"],
            "prerequisite_required"
        );

        // Fill capacity = 1 with formula payload (`+cmd|...`) & deduplicated/canonical multi_select (`Rust`, `SQL`).
        let fill_apply = request
            .post(&format!("/api/v1/events/{ev_pid}/registrations"))
            .with_session(&fill_tok)
            .json(&json!({
                "reason": "Direct attendee taking the only available seat in workshop.",
                "answers": [
                    { "question_id": q_text_id, "value": "+cmd|' /C calc'" },
                    { "question_id": q_multi_id, "value": ["SQL", "Rust", "SQL"] },
                    { "question_id": q_bool_id, "value": true }
                ]
            }))
            .await;
        assert_eq!(fill_apply.status_code(), 201);
        let fill_pid = fill_apply.json::<Value>()["id"].as_str().unwrap().to_string();
        assert_eq!(
            fill_apply.json::<Value>()["application"]["answers"][1]["value"],
            json!(["Rust", "SQL"])
        );
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/registrations/{fill_pid}/approve"))
                .with_session(&admin_tok)
                .json(&json!({}))
                .await
                .status_code(),
            200
        );

        // Second user can still apply when capacity = 1 under curated registration; answers are validated & attached.
        let wl_res = request
            .post(&format!("/api/v1/events/{ev_pid}/registrations"))
            .with_session(&wl_tok)
            .json(&json!({
                "reason": "Applying after workshop already has 1 confirmed seat.",
                "answers": [
                    { "question_id": q_text_id, "value": "BKHCM" },
                    { "question_id": q_multi_id, "value": ["Docker"] },
                    { "question_id": q_bool_id, "value": true }
                ]
            }))
            .await;
        assert_eq!(wl_res.status_code(), 201, "{}", wl_res.text());
        let wl_reg_pid = wl_res.json::<Value>()["id"].as_str().unwrap().to_string();
        assert_eq!(wl_res.json::<Value>()["application"]["answers"].as_array().unwrap().len(), 3);

        let reg_detail_before = request
            .get(&format!("/api/v1/admin/registrations/{wl_reg_pid}"))
            .with_session(&admin_tok)
            .await;
        assert_eq!(reg_detail_before.status_code(), 200);
        assert_eq!(
            reg_detail_before.json::<Value>()["application"]["answers"]
                .as_array()
                .unwrap()
                .len(),
            3
        );

        let submit_path = format!("/api/v1/events/{ev_pid}/speaker-submissions");
        let attendee_reason = "Would love to join as an attendee and learn from the talks.";
        let missing_reason = request
            .post(&submit_path)
            .with_session(&spk_tok)
            .json(&json!({
                "topic_title": "Async Rust Pitfalls",
                "apply_as_attendee": true
            }))
            .await;
        assert_eq!(missing_reason.status_code(), 422, "{}", missing_reason.text());
        let rejection = missing_reason.json::<Value>();
        assert_eq!(rejection["error"], "validation_failed");
        assert_eq!(rejection["errors"]["attendee_reason"][0]["code"], "required");
        let description = rejection["description"].as_str().unwrap();
        assert!(
            description.contains("Reload") && description.contains("attendance reason"),
            "{description}"
        );

        let proposals = request
            .get(&format!("/api/v1/me/speaker-submissions?event_id={ev_pid}"))
            .with_session(&spk_tok)
            .await;
        assert_eq!(proposals.status_code(), 200, "{}", proposals.text());
        assert_eq!(proposals.json::<Value>()["data"], json!([]));
        let viewer = request
            .get(&format!("/api/v1/events/{ev_pid}"))
            .with_session(&spk_tok)
            .await
            .json::<Value>();
        assert!(viewer["viewer"]["speaker_participation"].is_null());
        assert!(viewer["viewer"]["attendee_participation"].is_null());

        let missing_question = request
            .post(&submit_path)
            .with_session(&spk_tok)
            .json(&json!({
                "topic_title": "Async Rust Pitfalls",
                "apply_as_attendee": true,
                "attendee_reason": attendee_reason,
                "attendee_answers": [{ "question_id": q_bool_id, "value": true }]
            }))
            .await;
        assert_eq!(missing_question.status_code(), 422, "{}", missing_question.text());
        assert_eq!(
            missing_question.json::<Value>()["errors"][format!("attendee_answers.{q_multi_id}")][0]["code"],
            "required"
        );

        let spk_sub = request
            .post(&submit_path)
            .with_session(&spk_tok)
            .json(&json!({
                "topic_title": "Async Rust Pitfalls",
                "apply_as_attendee": true,
                "attendee_reason": attendee_reason,
                "attendee_answers": [
                    { "question_id": q_multi_id, "value": ["SQL", "Rust", "SQL"] },
                    { "question_id": q_bool_id, "value": true }
                ]
            }))
            .await;
        assert_eq!(spk_sub.status_code(), 201, "{}", spk_sub.text());
        let sub_pid = spk_sub.json::<Value>()["id"].as_str().unwrap().to_string();
        assert_eq!(
            spk_sub.json::<Value>()["attendee_application_result"],
            "created"
        );

        let event = request
            .get(&format!("/api/v1/events/{ev_pid}"))
            .with_session(&spk_tok)
            .await
            .json::<Value>();
        let reg_pid = event["viewer"]["attendee_participation"]["registration_id"]
            .as_str()
            .unwrap();
        let application = request
            .get(&format!("/api/v1/admin/registrations/{reg_pid}"))
            .with_session(&admin_tok)
            .await;
        assert_eq!(application.status_code(), 200, "{}", application.text());
        let body = application.json::<Value>();
        assert_eq!(body["application"]["reason"], attendee_reason);
        let stored = body["application"]["answers"].as_array().unwrap();
        assert_eq!(stored.len(), 2);
        assert_eq!(stored[0]["value"], json!(["Rust", "SQL"]));
        assert_eq!(stored[1]["value"], true);

        // Existing attendee applications are kept even if current answers are omitted.
        let existing = request
            .post(&submit_path)
            .with_session(&wl_tok)
            .json(&json!({
                "topic_title": "Existing attendee talk",
                "apply_as_attendee": true
            }))
            .await;
        assert_eq!(existing.status_code(), 201, "{}", existing.text());
        assert_eq!(existing.json::<Value>()["attendee_application_result"], "already_exists");
        let event = request
            .get(&format!("/api/v1/events/{ev_pid}"))
            .with_session(&wl_tok)
            .await
            .json::<Value>();
        assert_eq!(event["viewer"]["attendee_participation"]["registration_id"], wl_reg_pid);

        // Verify OWASP formula escaping on BOTH dynamic intake header (`=SUM(A1)`) and answer (`+cmd|...`)
        // before admin archives `q_text_id`.
        let early_csv = request
            .get(&format!("/api/v1/admin/events/{ev_pid}/roster.csv"))
            .with_session(&admin_tok)
            .await;
        assert_eq!(early_csv.status_code(), 200);
        let early_csv_text = early_csv.text();
        assert!(early_csv_text.contains(",\"'=SUM(A1)\",Skills,Skills (#2)\r\n"));
        assert!(early_csv_text.contains(",\"'+cmd|' /C calc'\",Rust; SQL,true\r\n"));

        let export = request
            .get(&format!("/api/v1/admin/events/{ev_pid}/registrations.csv?expected_count=1"))
            .with_session(&admin_tok)
            .await;
        assert_eq!(export.status_code(), 200, "{}", export.text());
        assert_eq!(export.as_bytes(), early_csv.as_bytes());

        // Admin archives q_text_id & adds a NEW required question -> speaker edits topic_title AND Admin
        // approves grandfathered `wl_reg_pid` over capacity without re-answering the new required question!
        let put_v2 = request
            .put(&format!("/api/v1/admin/events/{ev_pid}/intake-questions"))
            .with_session(&admin_tok)
            .json(&json!({
                "questions": [
                    { "id": q_multi_id, "label": "Skills", "field_type": "multi_select", "options": ["Rust", "Docker", "SQL"], "is_required": true },
                    { "id": q_bool_id, "label": "Skills", "field_type": "boolean", "options": [], "is_required": true },
                    { "label": "Added later required", "field_type": "short_text", "is_required": true }
                ]
            }))
            .await;
        assert_eq!(put_v2.status_code(), 200);

        // Speaker edits proposal title cleanly -> succeeds!
        let spk_edit = request
            .patch(&format!("/api/v1/me/speaker-submissions/{sub_pid}"))
            .with_session(&spk_tok)
            .json(&json!({
                "topic_title": "Async Rust Deep Dive Updated"
            }))
            .await;
        assert_eq!(spk_edit.status_code(), 200, "{}", spk_edit.text());

        // Approve grandfathered pending application over capacity (`confirm_over_limit: true`)!
        let approve_wl_res = request
            .post(&format!("/api/v1/admin/registrations/{wl_reg_pid}/approve"))
            .with_session(&admin_tok)
            .json(&json!({ "confirm_over_limit": true }))
            .await;
        assert_eq!(approve_wl_res.status_code(), 200, "{}", approve_wl_res.text());
        let activated_reg_id = wl_reg_pid;

        let admin_reg_detail = request
            .get(&format!("/api/v1/admin/registrations/{activated_reg_id}"))
            .with_session(&admin_tok)
            .await;
        assert_eq!(admin_reg_detail.status_code(), 200);
        let detail_answers = admin_reg_detail.json::<Value>()["application"]["answers"]
            .as_array()
            .unwrap()
            .clone();
        assert_eq!(detail_answers.len(), 3);
        assert!(detail_answers
            .iter()
            .any(|a| a["question_id"] == q_text_id && a["status"] == "archived"));

        // Restore q_text_id as active alongside duplicate labels for roster.csv test!
        // Reset first on a clean event? Let's just check current roster.csv has `"Skills"`, `"Skills (#2)"`, `"Added later required"`, and confirmed attendee's `"Rust; SQL"` & `true`!
        let csv_res = request
            .get(&format!("/api/v1/admin/events/{ev_pid}/roster.csv"))
            .with_session(&admin_tok)
            .await;
        assert_eq!(csv_res.status_code(), 200);
        let csv_text = csv_res.text();
        assert!(csv_text.contains(",Skills,Skills (#2),Added later required\r\n"));
        assert!(csv_text.contains(",Rust; SQL,true,\r\n"));
        // A legacy multi-line label is normalized and escaped on both duplicate headers.
        execute(
            &ctx,
            "UPDATE event_intake_questions SET label = $1 WHERE pid IN ($2, $3)",
            vec![
                "@Skills, \"today\"\r\nTrack A".into(),
                Uuid::parse_str(&q_multi_id).unwrap().into(),
                Uuid::parse_str(&q_bool_id).unwrap().into(),
            ],
        ).await;
        let export = request
            .get(&format!("/api/v1/admin/events/{ev_pid}/registrations.csv?expected_count=2"))
            .with_session(&admin_tok)
            .await;
        assert_eq!(export.status_code(), 200, "{}", export.text());
        let export_text = export.text();
        let lines: Vec<_> = export_text.split("\r\n").collect();
        assert_eq!(lines.len(), 4);
        assert!(lines[0].ends_with(
            ",\"'@Skills, \"\"today\"\" Track A\",\"'@Skills, \"\"today\"\" Track A (#2)\",Added later required"
        ));
        assert!(lines[1].ends_with(",Rust; SQL,true,"));
        assert_eq!(lines[3], "");

        assert!(
            event_platform::models::_entities::attendee_application_answers::Entity::find()
                .count(&ctx.db)
                .await
                .unwrap()
                >= 6
        );
    })
    .await;
}
