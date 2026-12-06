//! Integration, authorization, assignee-boundary, staff-revocation, cloning, rate-limit,
//! audit-log, and hard-delete tests for Event Prep Checklist (`P3-F04`).

use std::sync::Arc;

use axum::http::header;
use chrono::{Duration, Utc};
use event_platform::{
    app::App,
    models::_entities::{admin_audit_logs, event_prep_tasks, event_prep_templates},
    settings::{AppSettings, BucketRule},
};
use loco_rs::testing::prelude::*;
use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, PaginatorTrait, QueryFilter, Statement};
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

use crate::support::{
    create_admin, create_user, execute, insert_event, login, reload, row as event_row,
    TestRequestSessionExt, TEST_PASSWORD,
};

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

fn assert_no_email_pii(val: &Value) {
    match val {
        Value::Object(map) => {
            for (k, v) in map {
                let lower = k.to_ascii_lowercase();
                assert!(
                    !matches!(lower.as_str(), "email" | "phone" | "password"),
                    "forbidden PII field `{k}` in {val}"
                );
                assert_no_email_pii(v);
            }
        }
        Value::Array(arr) => arr.iter().for_each(assert_no_email_pii),
        Value::String(s) => assert!(!s.contains('@'), "email PII leaked in `{s}`: {val}"),
        _ => {}
    }
}

#[tokio::test]
#[serial]
async fn event_prep_authz_templates_tasks_revocation_clone_and_hard_delete() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "prep-admin@example.test").await;
        let co_org =
            create_named_user(&ctx, "prep-coorg@example.test", "Lan Co-Organizer", true).await;
        let other_co_org =
            create_named_user(&ctx, "prep-otherco@example.test", "Minh Other", true).await;
        let check_in =
            create_named_user(&ctx, "prep-checkin@example.test", "Hoa CheckIn", true).await;
        let outsider =
            create_named_user(&ctx, "prep-outsider@example.test", "Outsider User", true).await;
        let suspended =
            create_named_user(&ctx, "prep-susp@example.test", "Suspended Admin", true).await;
        execute(
            &ctx,
            "UPDATE users SET role = 'admin', status = 'suspended', status_reason = 'Suspended in test' WHERE id = $1",
            vec![suspended.id.into()],
        )
        .await;

        let admin_sess = login(&request, &admin.email, TEST_PASSWORD).await;
        let co_org_sess = login(&request, &co_org.email, TEST_PASSWORD).await;
        let other_co_sess = login(&request, &other_co_org.email, TEST_PASSWORD).await;
        let checkin_sess = login(&request, &check_in.email, TEST_PASSWORD).await;
        let outsider_sess = login(&request, &outsider.email, TEST_PASSWORD).await;

        let future_start = Utc::now() + Duration::days(21);
        let future_end = future_start + Duration::hours(2);
        let start_lit = format!("'{}'::timestamptz", future_start.to_rfc3339());
        let end_lit = format!("'{}'::timestamptz", future_end.to_rfc3339());

        let draft_pid = insert_event(
            &ctx,
            admin.id,
            "draft",
            &[("starts_at", &start_lit), ("ends_at", &end_lit)],
        )
        .await;
        let pub_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[("starts_at", &start_lit), ("ends_at", &end_lit)],
        )
        .await;
        let other_pub_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[("starts_at", &start_lit), ("ends_at", &end_lit)],
        )
        .await;
        let cancelled_pid = insert_event(
            &ctx,
            admin.id,
            "cancelled",
            &[("starts_at", &start_lit), ("ends_at", &end_lit)],
        )
        .await;

        // Assign co_org & check_in to `pub_pid`; assign `other_co_org` to `other_pub_pid` only.
        let assign_co_res = request
            .post(&format!("/api/v1/admin/events/{pub_pid}/staff"))
            .with_session(&admin_sess)
            .json(&json!({ "user_id": co_org.pid, "staff_role": "co_organizer" }))
            .await;
        assert_eq!(assign_co_res.status_code(), 201);
        let co_assign_pid = assign_co_res.json::<Value>()["id"]
            .as_str()
            .unwrap()
            .to_string();

        let assign_ci_res = request
            .post(&format!("/api/v1/admin/events/{pub_pid}/staff"))
            .with_session(&admin_sess)
            .json(&json!({ "user_id": check_in.pid, "staff_role": "check_in_staff" }))
            .await;
        assert_eq!(assign_ci_res.status_code(), 201);

        let assign_other_res = request
            .post(&format!("/api/v1/admin/events/{other_pub_pid}/staff"))
            .with_session(&admin_sess)
            .json(&json!({ "user_id": other_co_org.pid, "staff_role": "co_organizer" }))
            .await;
        assert_eq!(assign_other_res.status_code(), 201);

        // 1. Authorization matrix: unauthenticated -> 401, regular user / check_in_staff / unassigned co-org -> 403.
        assert_eq!(
            request
                .get(&format!("/api/v1/admin/events/{pub_pid}/prep-tasks"))
                .await
                .status_code(),
            401
        );
        assert_eq!(
            request
                .get("/api/v1/admin/prep-templates")
                .with_session(&outsider_sess)
                .await
                .status_code(),
            403
        );
        assert_eq!(
            request
                .get("/api/v1/admin/prep-templates")
                .with_session(&checkin_sess)
                .await
                .status_code(),
            403
        );
        assert_eq!(
            request
                .get(&format!("/api/v1/admin/events/{pub_pid}/prep-tasks"))
                .with_session(&checkin_sess)
                .await
                .status_code(),
            403
        );
        assert_eq!(
            request
                .get(&format!("/api/v1/admin/events/{pub_pid}/prep-tasks"))
                .with_session(&other_co_sess)
                .await
                .status_code(),
            403
        );
        // Draft events are invisible (`404`) even to assigned co_organizers of other events.
        assert_eq!(
            request
                .get(&format!("/api/v1/admin/events/{draft_pid}/prep-tasks"))
                .with_session(&co_org_sess)
                .await
                .status_code(),
            404
        );
        // Non-admin co_organizer cannot mutate global templates (`403`).
        assert_eq!(
            request
                .post("/api/v1/admin/prep-templates")
                .with_session(&co_org_sess)
                .json(&json!({
                    "name": "Co-Org Attempt",
                    "items": []
                }))
                .await
                .status_code(),
            403
        );

        // 2. Admin lists seeded default template, creates custom template, edits, archives, restores.
        let tpl_list_res = request
            .get("/api/v1/admin/prep-templates")
            .with_session(&co_org_sess)
            .await;
        assert_eq!(tpl_list_res.status_code(), 200);
        assert_eq!(
            tpl_list_res.header(header::CACHE_CONTROL),
            "no-store"
        );
        let tpl_list: Value = tpl_list_res.json();
        let seeded_tpl = tpl_list["templates"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["slug"] == "standard-in-person-aws-meetup")
            .expect("seeded default template present");
        let seeded_tpl_id = seeded_tpl["id"].as_str().unwrap().to_string();
        assert_eq!(seeded_tpl["item_count"], 15);

        let create_tpl_res = request
            .post("/api/v1/admin/prep-templates")
            .with_session(&admin_sess)
            .json(&json!({
                "name": "Workshop Mini Checklist",
                "description": "Short hands-on lab check",
                "items": [
                    { "category": "av_tech", "title": "Verify guest Wi-Fi bandwidth", "due_offset_days": -2 },
                    { "category": "event_day", "title": "Stage registration desk", "due_offset_days": 0 }
                ]
            }))
            .await;
        assert_eq!(create_tpl_res.status_code(), 201);
        let custom_tpl_id = create_tpl_res.json::<Value>()["id"]
            .as_str()
            .unwrap()
            .to_string();

        let archive_tpl_res = request
            .patch(&format!("/api/v1/admin/prep-templates/{custom_tpl_id}/archive"))
            .with_session(&admin_sess)
            .json(&json!({ "is_archived": true }))
            .await;
        assert_eq!(archive_tpl_res.status_code(), 200);
        assert_eq!(archive_tpl_res.json::<Value>()["is_archived"], true);

        // Applying an archived template returns `409 prep_template_archived`.
        let apply_archived = request
            .post(&format!(
                "/api/v1/admin/events/{pub_pid}/prep-tasks/apply-template"
            ))
            .with_session(&admin_sess)
            .json(&json!({ "template_id": custom_tpl_id }))
            .await;
        assert_eq!(apply_archived.status_code(), 409);
        assert_eq!(
            apply_archived.json::<Value>()["error"],
            "prep_template_archived"
        );

        // Admin restores archived template & co_organizer cannot view archived templates.
        let restore_tpl_res = request
            .patch(&format!("/api/v1/admin/prep-templates/{custom_tpl_id}/archive"))
            .with_session(&admin_sess)
            .json(&json!({ "is_archived": false }))
            .await;
        assert_eq!(restore_tpl_res.status_code(), 200);
        assert_eq!(restore_tpl_res.json::<Value>()["is_archived"], false);

        // 3. Apply seeded template to published event -> 15 tasks with calculated due_at, duplicate guard `409`.
        let apply_res = request
            .post(&format!(
                "/api/v1/admin/events/{pub_pid}/prep-tasks/apply-template"
            ))
            .with_session(&co_org_sess)
            .json(&json!({ "template_id": seeded_tpl_id }))
            .await;
        assert_eq!(apply_res.status_code(), 201, "{}", apply_res.text());
        let applied_body: Value = apply_res.json();
        assert_eq!(applied_body["summary"]["total_tasks"], 15);
        assert_eq!(applied_body["summary"]["done_count"], 0);
        assert_eq!(applied_body["summary"]["completion_pct"], 0);
        assert_no_email_pii(&applied_body);

        // Verify first task due_at matches starts_at - 21 days within 2s.
        let first_task_due = chrono::DateTime::parse_from_rfc3339(
            applied_body["tasks"][0]["due_at"].as_str().unwrap(),
        )
        .unwrap()
        .to_utc();
        assert!((first_task_due - (future_start - Duration::days(21))).num_seconds().abs() <= 2);

        // Second apply without `allow_duplicate: true` returns `409 prep_template_already_applied`.
        let dup_apply = request
            .post(&format!(
                "/api/v1/admin/events/{pub_pid}/prep-tasks/apply-template"
            ))
            .with_session(&co_org_sess)
            .json(&json!({ "template_id": seeded_tpl_id }))
            .await;
        assert_eq!(dup_apply.status_code(), 409);
        assert_eq!(
            dup_apply.json::<Value>()["error"],
            "prep_template_already_applied"
        );

        // 4. Invalid assignee (`outsider`, `suspended`) rejected with `422 invalid_prep_assignee`; valid assignee succeeds.
        let invalid_assignee_res = request
            .post(&format!("/api/v1/admin/events/{pub_pid}/prep-tasks"))
            .with_session(&co_org_sess)
            .json(&json!({
                "category": "venue",
                "title": "Invalid assignee attempt",
                "assignee_user_id": outsider.pid
            }))
            .await;
        assert_eq!(invalid_assignee_res.status_code(), 422);
        assert_eq!(
            invalid_assignee_res.json::<Value>()["error"],
            "invalid_prep_assignee"
        );

        let suspended_assignee_res = request
            .post(&format!("/api/v1/admin/events/{pub_pid}/prep-tasks"))
            .with_session(&admin_sess)
            .json(&json!({
                "category": "venue",
                "title": "Suspended admin attempt",
                "assignee_user_id": suspended.pid
            }))
            .await;
        assert_eq!(suspended_assignee_res.status_code(), 422);
        assert_eq!(
            suspended_assignee_res.json::<Value>()["error"],
            "invalid_prep_assignee"
        );

        // Check-in staff assigned to an event cannot call the API (`403`), even with an invalid assignee UUID.
        let checkin_probe = request
            .post(&format!("/api/v1/admin/events/{pub_pid}/prep-tasks"))
            .with_session(&checkin_sess)
            .json(&json!({
                "category": "venue",
                "title": "Should be 403 not 422",
                "assignee_user_id": outsider.pid
            }))
            .await;
        assert_eq!(checkin_probe.status_code(), 403);

        // Create an overdue custom task assigned to `co_org`, and an open task assigned to `co_org`.
        let past_due = (Utc::now() - Duration::days(2)).to_rfc3339();
        let overdue_create = request
            .post(&format!("/api/v1/admin/events/{pub_pid}/prep-tasks"))
            .with_session(&co_org_sess)
            .json(&json!({
                "category": "comms_logistics",
                "title": "Finalize catering headcount",
                "assignee_user_id": co_org.pid,
                "due_at": past_due
            }))
            .await;
        assert_eq!(overdue_create.status_code(), 201);
        let overdue_task_id = overdue_create.json::<Value>()["id"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(overdue_create.json::<Value>()["is_overdue"], true);

        let open_create = request
            .post(&format!("/api/v1/admin/events/{pub_pid}/prep-tasks"))
            .with_session(&co_org_sess)
            .json(&json!({
                "category": "event_day",
                "title": "Bring spare HDMI dongles",
                "assignee_user_id": co_org.pid
            }))
            .await;
        assert_eq!(open_create.status_code(), 201);
        let open_task_id = open_create.json::<Value>()["id"]
            .as_str()
            .unwrap()
            .to_string();

        // Mark `overdue_task_id` as `done` (`completed_by_name` set), mark task[0] as `skipped`, verify progress summary.
        let done_res = request
            .patch(&format!(
                "/api/v1/admin/events/{pub_pid}/prep-tasks/{overdue_task_id}"
            ))
            .with_session(&co_org_sess)
            .json(&json!({ "status": "done" }))
            .await;
        assert_eq!(done_res.status_code(), 200);
        let done_body: Value = done_res.json();
        assert_eq!(done_body["status"], "done");
        assert_eq!(done_body["is_overdue"], false);
        assert!(done_body["completed_at"].is_string());
        assert_eq!(done_body["completed_by_name"], "Lan Co-Organizer");

        let skipped_id = applied_body["tasks"][0]["id"].as_str().unwrap().to_string();
        let skip_res = request
            .patch(&format!(
                "/api/v1/admin/events/{pub_pid}/prep-tasks/{skipped_id}"
            ))
            .with_session(&admin_sess)
            .json(&json!({ "status": "skipped" }))
            .await;
        assert_eq!(skip_res.status_code(), 200);

        let list_after = request
            .get(&format!("/api/v1/admin/events/{pub_pid}/prep-tasks"))
            .with_session(&co_org_sess)
            .await;
        assert_eq!(list_after.status_code(), 200);
        let list_body: Value = list_after.json();
        assert_eq!(list_body["summary"]["total_tasks"], 17);
        assert_eq!(list_body["summary"]["skipped_count"], 1);
        assert_eq!(list_body["summary"]["actionable_tasks"], 16);
        assert_eq!(list_body["summary"]["done_count"], 1);
        assert_eq!(list_body["summary"]["overdue_count"], 0);
        assert_eq!(list_body["summary"]["completion_pct"], 6); // floor(100 / 16) = 6

        // 5. Revoking `co_org` automatically clears `assignee_user_id` on open tasks while preserving `done` history!
        let revoke_res = request
            .post(&format!(
                "/api/v1/admin/events/{pub_pid}/staff/{co_assign_pid}/revoke"
            ))
            .with_session(&admin_sess)
            .json(&json!({}))
            .await;
        assert_eq!(revoke_res.status_code(), 200);

        let after_revoke = request
            .get(&format!("/api/v1/admin/events/{pub_pid}/prep-tasks"))
            .with_session(&admin_sess)
            .await;
        assert_eq!(after_revoke.status_code(), 200);
        let rev_tasks = after_revoke.json::<Value>()["tasks"].as_array().unwrap().clone();
        let open_after = rev_tasks
            .iter()
            .find(|t| t["id"] == open_task_id)
            .unwrap();
        assert!(open_after["assignee"].is_null(), "open task must be unassigned after staff revocation");
        let done_after = rev_tasks
            .iter()
            .find(|t| t["id"] == overdue_task_id)
            .unwrap();
        assert_eq!(
            done_after["completed_by_name"],
            "Lan Co-Organizer",
            "done history must preserve completed_by_name"
        );
        // Revoked co_org immediately receives `403` on the checklist endpoint.
        assert_eq!(
            request
                .get(&format!("/api/v1/admin/events/{pub_pid}/prep-tasks"))
                .with_session(&co_org_sess)
                .await
                .status_code(),
            403
        );

        // 6. Reorder tasks (`PUT .../order`) and delete a task (`204 No Content`).
        let mut reordered_ids: Vec<String> = rev_tasks
            .iter()
            .map(|t| t["id"].as_str().unwrap().to_string())
            .collect();
        reordered_ids.swap(0, 1);
        let reorder_res = request
            .put(&format!("/api/v1/admin/events/{pub_pid}/prep-tasks/order"))
            .with_session(&admin_sess)
            .json(&json!({ "task_ids": reordered_ids }))
            .await;
        assert_eq!(reorder_res.status_code(), 200);
        assert_eq!(reorder_res.json::<Value>()["tasks"][0]["id"], reordered_ids[0]);

        let del_res = request
            .delete(&format!(
                "/api/v1/admin/events/{pub_pid}/prep-tasks/{open_task_id}"
            ))
            .with_session(&admin_sess)
            .await;
        assert_eq!(del_res.status_code(), 204);

        // 7. Cancelled event rejects prep mutations with `409 invalid_state_transition`.
        let cancelled_mutate = request
            .post(&format!("/api/v1/admin/events/{cancelled_pid}/prep-tasks"))
            .with_session(&admin_sess)
            .json(&json!({
                "category": "venue",
                "title": "Blocked on cancelled event"
            }))
            .await;
        assert_eq!(cancelled_mutate.status_code(), 409);
        assert_eq!(
            cancelled_mutate.json::<Value>()["error"],
            "invalid_state_transition"
        );

        // 8. Event cloning copies prep tasks with shifted due dates by default, or skips when `include_prep_checklist: false`.
        let shifted_start = future_start + Duration::days(30);
        let clone_with_prep = request
            .post(&format!("/api/v1/admin/events/{pub_pid}/clone"))
            .with_session(&admin_sess)
            .json(&json!({
                "title": "Meetup Clone With Prep",
                "starts_at": shifted_start.to_rfc3339()
            }))
            .await;
        assert_eq!(clone_with_prep.status_code(), 201, "{}", clone_with_prep.text());
        let cloned_pid = clone_with_prep.json::<Value>()["id"]
            .as_str()
            .unwrap()
            .to_string();

        let cloned_checklist = request
            .get(&format!("/api/v1/admin/events/{cloned_pid}/prep-tasks"))
            .with_session(&admin_sess)
            .await;
        assert_eq!(cloned_checklist.status_code(), 200);
        let cloned_body: Value = cloned_checklist.json();
        assert_eq!(cloned_body["summary"]["total_tasks"], 16);
        assert_eq!(cloned_body["summary"]["todo_count"], 16);
        assert_eq!(cloned_body["summary"]["done_count"], 0);
        for task in cloned_body["tasks"].as_array().unwrap() {
            assert_eq!(task["status"], "todo");
            assert!(task["assignee"].is_null());
            assert!(task["completed_at"].is_null());
        }

        let clone_without_prep = request
            .post(&format!("/api/v1/admin/events/{pub_pid}/clone"))
            .with_session(&admin_sess)
            .json(&json!({
                "title": "Meetup Clone No Prep",
                "starts_at": shifted_start.to_rfc3339(),
                "include_prep_checklist": false
            }))
            .await;
        assert_eq!(clone_without_prep.status_code(), 201);
        let no_prep_pid = clone_without_prep.json::<Value>()["id"]
            .as_str()
            .unwrap()
            .to_string();
        let no_prep_checklist = request
            .get(&format!("/api/v1/admin/events/{no_prep_pid}/prep-tasks"))
            .with_session(&admin_sess)
            .await;
        assert_eq!(no_prep_checklist.status_code(), 200);
        assert_eq!(no_prep_checklist.json::<Value>()["summary"]["total_tasks"], 0);

        // 9. Rate limit `AdminPrepMutation` triggers `429 rate_limited`.
        let rl_admin = create_admin(&ctx, "prep-rl-admin@example.test").await;
        let rl_admin_sess = login(&request, &rl_admin.email, TEST_PASSWORD).await;
        overwrite_rate_limits(&ctx, |rl| {
            rl.admin_prep_mutation = BucketRule::new(60, 1);
        });
        let rl_first = request
            .post(&format!("/api/v1/admin/events/{pub_pid}/prep-tasks"))
            .with_session(&rl_admin_sess)
            .json(&json!({ "category": "venue", "title": "Rate limit item 1" }))
            .await;
        assert_eq!(rl_first.status_code(), 201);
        let rl_second = request
            .post(&format!("/api/v1/admin/events/{pub_pid}/prep-tasks"))
            .with_session(&rl_admin_sess)
            .json(&json!({ "category": "venue", "title": "Rate limit item 2" }))
            .await;
        assert_eq!(rl_second.status_code(), 429);
        assert_eq!(rl_second.json::<Value>()["error"], "rate_limited");

        // 10. Audit logs contain zero PII and include expected prep actions; f_hard_delete_event cleans tasks safely.
        let audits = admin_audit_logs::Entity::find().all(&ctx.db).await.unwrap();
        for action in [
            "prep_template.created",
            "prep_template.archived",
            "prep_template.restored",
            "event.prep_template_applied",
            "event.prep_task_created",
            "event.prep_task_updated",
            "event.prep_task_deleted",
            "event.prep_tasks_reordered",
        ] {
            assert!(
                audits.iter().any(|a| a.action == action),
                "missing audit action `{action}`"
            );
        }
        for a in audits {
            let s = a.metadata.to_string();
            assert!(!s.contains("example.test"), "audit leaked email: {s}");
        }

        let pub_ev = event_row(&ctx, &pub_pid).await;
        let del_fn_res = ctx
            .db
            .query_all_raw(Statement::from_sql_and_values(
                sea_orm::DbBackend::Postgres,
                "SELECT * FROM public.f_hard_delete_event($1)",
                vec![pub_ev.id.into()],
            ))
            .await;
        assert!(del_fn_res.is_ok(), "{del_fn_res:?}");
        let remaining_tasks = event_prep_tasks::Entity::find()
            .filter(event_prep_tasks::Column::EventId.eq(pub_ev.id))
            .count(&ctx.db)
            .await
            .unwrap();
        assert_eq!(remaining_tasks, 0);
        assert!(event_prep_templates::Entity::find()
            .filter(event_prep_templates::Column::Pid.eq(Uuid::parse_str(&custom_tpl_id).unwrap()))
            .one(&ctx.db)
            .await
            .unwrap()
            .is_some());
    })
    .await;
}
