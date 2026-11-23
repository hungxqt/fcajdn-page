//! Integration tests for Custom Per-Event Registration Intake Questions & Workshop
//! Prerequisites (`Finding 29`, `API-132`, `API-133`, `API-15`, `API-17..25`, `API-33`,
//! `API-36`, `API-39..41`, `API-50..53`, `API-65..69`, `API-96`, `API-97`).

use chrono::{Duration, Utc};
use event_platform::{app::App, models::_entities::event_intake_questions, models::events::EventStatus};
use loco_rs::testing::prelude::*;
use sea_orm::{ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter};
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

use crate::support::{
    auth_header, create_admin, create_user, insert_event, login, TEST_PASSWORD,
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

        let (ak, av) = auth_header(&admin_tok);
        let (ck, cv) = auth_header(&co_tok);
        let (sk, sv) = auth_header(&staff_tok);
        let (atk, atv) = auth_header(&att_tok);
        let (ok, ov) = auth_header(&out_tok);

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
                .add_header(ak.clone(), av.clone())
                .json(&json!({ "user_id": co_org.pid, "staff_role": "co_organizer" }))
                .await
                .status_code(),
            201
        );
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/events/{pub_pid}/staff"))
                .add_header(ak.clone(), av.clone())
                .json(&json!({ "user_id": staff.pid, "staff_role": "check_in_staff" }))
                .await
                .status_code(),
            201
        );

        // 1. Authz rules on API-132 / API-133.
        assert_eq!(
            request
                .get(&format!("/api/v1/admin/events/{pub_pid}/intake-questions"))
                .add_header(sk.clone(), sv.clone())
                .await
                .status_code(),
            403
        );
        assert_eq!(
            request
                .get(&format!("/api/v1/admin/events/{pub_pid}/intake-questions"))
                .add_header(ok.clone(), ov.clone())
                .await
                .status_code(),
            403
        );
        assert_eq!(
            request
                .get(&format!("/api/v1/admin/events/{draft_pid}/intake-questions"))
                .add_header(ck.clone(), cv.clone())
                .await
                .status_code(),
            404
        );
        assert_eq!(
            request
                .put(&format!("/api/v1/admin/events/{pub_pid}/intake-questions"))
                .add_header(ck.clone(), cv.clone())
                .json(&json!({ "questions": [] }))
                .await
                .status_code(),
            403
        );
        assert_eq!(
            request
                .put(&format!("/api/v1/admin/events/{comp_pid}/intake-questions"))
                .add_header(ak.clone(), av.clone())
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
            .add_header(ak.clone(), av.clone())
            .json(&json!({ "questions": eleven }))
            .await;
        assert_eq!(over_limit.status_code(), 400);
        assert_eq!(
            over_limit.json::<Value>()["errors"]["questions"][0]["code"],
            "too_many_questions"
        );

        let dup_opt = request
            .put(&format!("/api/v1/admin/events/{pub_pid}/intake-questions"))
            .add_header(ak.clone(), av.clone())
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
            .add_header(ak.clone(), av.clone())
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
            .add_header(ck.clone(), cv.clone())
            .await;
        assert_eq!(co_read.status_code(), 200);
        assert_eq!(co_read.json::<Value>()["active"].as_array().unwrap().len(), 2);

        let pub_ev = request.get(&format!("/api/v1/events/{pub_pid}")).await;
        assert_eq!(pub_ev.status_code(), 200);
        assert_eq!(pub_ev.json::<Value>()["intake_questions"].as_array().unwrap().len(), 2);

        // 4. Attendee submits answer -> answer_count=1, can_change_type=false.
        let app_res = request
            .post(&format!("/api/v1/events/{pub_pid}/registrations"))
            .add_header(atk.clone(), atv.clone())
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
            .add_header(ak.clone(), av.clone())
            .await
            .json::<Value>();
        assert_eq!(after_answer["active"][0]["answer_count"], 1);
        assert_eq!(after_answer["active"][0]["can_change_type"], false);

        // Changing field_type on answered question archives old row & mints fresh pid!
        let type_change = request
            .put(&format!("/api/v1/admin/events/{pub_pid}/intake-questions"))
            .add_header(ak.clone(), av.clone())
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
            .add_header(ok.clone(), ov.clone())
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
            .add_header(ak.clone(), av.clone())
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
            .add_header(ak.clone(), av.clone())
            .await
            .json::<Value>();
        assert_eq!(cloned_builder["archived"].as_array().unwrap().len(), 0);
        assert_eq!(cloned_builder["active"][0]["answer_count"], 0);

        // 6. Draft delete (API-33) archives and detaches questions without SQL DELETE errors.
        assert_eq!(
            request
                .delete(&format!("/api/v1/admin/events/{cloned_pid}"))
                .add_header(ak, av)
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

        let _ = (ok, ov, sk, sv);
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

        let (ak, av) = auth_header(&admin_tok);
        let (fk, fv) = auth_header(&fill_tok);
        let (wk, wv) = auth_header(&wl_tok);
        let (sk, sv) = auth_header(&spk_tok);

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
            .add_header(ak.clone(), av.clone())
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
            .add_header(fk.clone(), fv.clone())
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
            .add_header(fk.clone(), fv.clone())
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
                .add_header(ak.clone(), av.clone())
                .json(&json!({}))
                .await
                .status_code(),
            200
        );

        // Waitlist join (API-65) validates & attaches answers on API-66 WaitlistItemView.
        let wl_res = request
            .post(&format!("/api/v1/events/{ev_pid}/waitlist"))
            .add_header(wk, wv)
            .json(&json!({
                "reason": "Joining waitlist after workshop filled to single seat.",
                "answers": [
                    { "question_id": q_multi_id, "value": ["Docker"] },
                    { "question_id": q_bool_id, "value": true }
                ]
            }))
            .await;
        assert_eq!(wl_res.status_code(), 201);
        assert_eq!(wl_res.json::<Value>()["application"]["answers"].as_array().unwrap().len(), 2);

        let wl_list = request
            .get(&format!("/api/v1/admin/waitlist?event_id={ev_pid}"))
            .add_header(ak.clone(), av.clone())
            .await;
        assert_eq!(wl_list.status_code(), 200);
        assert_eq!(wl_list.json::<Value>()["data"][0]["answers"].as_array().unwrap().len(), 2);

        // Speaker submits proposal with attendee fallback answers (`API-21`).
        let spk_sub = request
            .post(&format!("/api/v1/events/{ev_pid}/speaker-submissions"))
            .add_header(sk.clone(), sv.clone())
            .json(&json!({
                "topic_title": "Async Rust Pitfalls",
                "attendee_fallback_requested": true,
                "attendee_fallback_reason": "Would love to still join as an attendee if slot is full.",
                "attendee_fallback_answers": [
                    { "question_id": q_text_id, "value": "BKHCM" },
                    { "question_id": q_multi_id, "value": ["Rust", "Docker"] },
                    { "question_id": q_bool_id, "value": true }
                ]
            }))
            .await;
        assert_eq!(spk_sub.status_code(), 201, "{}", spk_sub.text());
        let sub_pid = spk_sub.json::<Value>()["id"].as_str().unwrap().to_string();
        assert_eq!(
            spk_sub.json::<Value>()["attendee_fallback"]["answers"].as_array().unwrap().len(),
            3
        );

        // Verify OWASP formula escaping on BOTH dynamic intake header (`=SUM(A1)`) and answer (`+cmd|...`)
        // before admin archives `q_text_id`.
        let early_csv = request
            .get(&format!("/api/v1/admin/events/{ev_pid}/roster.csv"))
            .add_header(ak.clone(), av.clone())
            .await;
        assert_eq!(early_csv.status_code(), 200);
        let early_csv_text = early_csv.text();
        assert!(early_csv_text.contains(",\"'=SUM(A1)\",Skills,Skills (#2)\r\n"));
        assert!(early_csv_text.contains(",\"'+cmd|' /C calc'\",Rust; SQL,true\r\n"));

        // Admin archives q_text_id & adds a NEW required question -> speaker edits topic_title omitting
        // `attendee_fallback_answers` (`API-24`) AND Admin rejects (`API-41`) cleanly with grandfathering!
        let put_v2 = request
            .put(&format!("/api/v1/admin/events/{ev_pid}/intake-questions"))
            .add_header(ak.clone(), av.clone())
            .json(&json!({
                "questions": [
                    { "id": q_multi_id, "label": "Skills", "field_type": "multi_select", "options": ["Rust", "Docker", "SQL"], "is_required": true },
                    { "id": q_bool_id, "label": "Skills", "field_type": "boolean", "options": [], "is_required": true },
                    { "label": "Added later required", "field_type": "short_text", "is_required": true }
                ]
            }))
            .await;
        assert_eq!(put_v2.status_code(), 200);

        // Speaker edits proposal title without re-sending fallback answers -> succeeds & keeps old answers!
        let spk_edit = request
            .patch(&format!("/api/v1/me/speaker-submissions/{sub_pid}"))
            .add_header(sk, sv)
            .json(&json!({
                "topic_title": "Async Rust Deep Dive Updated",
                "attendee_fallback_requested": true
            }))
            .await;
        assert_eq!(spk_edit.status_code(), 200, "{}", spk_edit.text());

        // Reject via API-41 -> fallback activates despite mid-event edits, materializes archived Q too!
        let reject_res = request
            .post(&format!("/api/v1/admin/speaker-submissions/{sub_pid}/reject"))
            .add_header(ak.clone(), av.clone())
            .json(&json!({ "review_note": "Full speaker lineup this time." }))
            .await;
        assert_eq!(reject_res.status_code(), 200, "{}", reject_res.text());
        let activated_reg_id = reject_res.json::<Value>()["attendee_fallback"]
            ["activated_registration_id"]
            .as_str()
            .unwrap()
            .to_string();

        let admin_reg_detail = request
            .get(&format!("/api/v1/admin/registrations/{activated_reg_id}"))
            .add_header(ak.clone(), av.clone())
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
            .add_header(ak, av)
            .await;
        assert_eq!(csv_res.status_code(), 200);
        let csv_text = csv_res.text();
        assert!(csv_text.contains(",Skills,Skills (#2),Added later required\r\n"));
        assert!(csv_text.contains(",Rust; SQL,true,\r\n"));
        assert_eq!(
            event_platform::models::_entities::attendee_application_answers::Entity::find()
                .count(&ctx.db)
                .await
                .unwrap()
                >= 6,
            true
        );
    })
    .await;
}
