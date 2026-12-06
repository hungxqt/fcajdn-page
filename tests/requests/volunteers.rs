//! Request, concurrency, authorization, multi-role independence, badge, reminder, cloning,
//! rate-limit, privacy, and hard-delete tests for Event Volunteer Management (`P4-F04`).

use std::sync::Arc;

use axum::http::header;
use chrono::{Duration, SecondsFormat, Utc};
use event_platform::{
    app::App,
    models::{
        _entities::{
            admin_audit_logs, event_volunteer_assignments, event_volunteer_roles, events,
            outbox_events,
        },
        events::EventStatus,
        outbox_events::{
            AGGREGATE_VOLUNTEER_ASSIGNMENT, VOLUNTEER_APPLICATION_RECEIVED,
            VOLUNTEER_ASSIGNMENT_COMPLETED, VOLUNTEER_ASSIGNMENT_REVIEWED, VOLUNTEER_REMINDER,
        },
    },
    settings::{AppSettings, BucketRule, HttpRateLimitSettings},
};
use loco_rs::{boot::run_task, task, testing::prelude::*, TestServer};
use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, PaginatorTrait, QueryFilter, Statement};
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

use crate::support::{
    create_admin, create_user, execute, insert_event, login, reload, row as event_row,
    TestRequestSessionExt, TEST_PASSWORD,
};

fn assert_no_email_pii(value: &Value) {
    match value {
        Value::Object(map) => {
            for (k, v) in map {
                let lower = k.to_ascii_lowercase();
                assert!(
                    !matches!(
                        lower.as_str(),
                        "email" | "phone" | "password" | "reviewer_user_id"
                    ),
                    "forbidden PII/internal key `{k}` found in payload: {value}"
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
    mutate: impl FnOnce(&mut HttpRateLimitSettings),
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
        "UPDATE users SET name = $1, company_name = 'Community Cloud', job_title = 'Volunteer' WHERE id = $2",
        vec![name.into(), user.id.into()],
    )
    .await;
    reload(ctx, user.id).await
}

async fn create_role_api(
    request: &TestServer,
    sess: &crate::support::TestSession,
    event_pid: &str,
    title: &str,
    capacity: i32,
    display_order: i32,
) -> String {
    let res = request
        .post(&format!("/api/v1/admin/events/{event_pid}/volunteer-roles"))
        .with_session(sess)
        .json(&json!({
            "title": title,
            "description": format!("{title} shift responsibilities"),
            "capacity": capacity,
            "display_order": display_order
        }))
        .await;
    assert_eq!(
        res.status_code(),
        201,
        "create role {title}: {}",
        res.text()
    );
    res.json::<Value>()["id"].as_str().unwrap().to_string()
}

#[tokio::test]
#[serial]
async fn volunteer_lifecycle_authz_concurrency_decoupling_badges_export_and_hard_delete() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_named_user(&ctx, "vol-adm@example.test", "Lead Organizer", true).await;
        execute(
            &ctx,
            "UPDATE users SET role = 'admin' WHERE id = $1",
            vec![admin.id.into()],
        )
        .await;
        let admin = reload(&ctx, admin.id).await;
        let co_org = create_named_user(&ctx, "vol-coorg@example.test", "Co Organizer", true).await;
        let other_co_org =
            create_named_user(&ctx, "vol-otherco@example.test", "Other CoOrg", true).await;
        let check_in =
            create_named_user(&ctx, "vol-checkin@example.test", "Checkin Staff", true).await;
        let att_vol =
            create_named_user(&ctx, "vol-att@example.test", "Attendee Volunteer", true).await;
        let spk_vol =
            create_named_user(&ctx, "vol-spk@example.test", "Speaker Volunteer", true).await;
        let pure_vol_a =
            create_named_user(&ctx, "vol-purea@example.test", "Pure Vol Alpha", true).await;
        let pure_vol_b =
            create_named_user(&ctx, "vol-pureb@example.test", "Pure Vol Beta", true).await;
        let noshow_vol =
            create_named_user(&ctx, "vol-noshow@example.test", "No Show Member", true).await;

        let admin_sess = login(&request, &admin.email, TEST_PASSWORD).await;
        let co_org_sess = login(&request, &co_org.email, TEST_PASSWORD).await;
        let other_co_org_sess = login(&request, &other_co_org.email, TEST_PASSWORD).await;
        let check_in_sess = login(&request, &check_in.email, TEST_PASSWORD).await;
        let att_sess = login(&request, &att_vol.email, TEST_PASSWORD).await;
        let spk_sess = login(&request, &spk_vol.email, TEST_PASSWORD).await;
        let pure_a_sess = login(&request, &pure_vol_a.email, TEST_PASSWORD).await;
        let pure_b_sess = login(&request, &pure_vol_b.email, TEST_PASSWORD).await;
        let noshow_sess = login(&request, &noshow_vol.email, TEST_PASSWORD).await;

        let start_lit = (Utc::now() + Duration::hours(12))
            .to_rfc3339_opts(SecondsFormat::Secs, true);
        let end_lit = (Utc::now() + Duration::hours(16))
            .to_rfc3339_opts(SecondsFormat::Secs, true);

        let pub_pid = insert_event(
            &ctx,
            admin.id,
            EventStatus::Published.as_str(),
            &[
                ("starts_at", &format!("'{start_lit}'::timestamptz")),
                ("ends_at", &format!("'{end_lit}'::timestamptz")),
                ("capacity", "20"),
            ],
        )
        .await;
        let ev2_pid = insert_event(
            &ctx,
            admin.id,
            EventStatus::Published.as_str(),
            &[
                ("starts_at", "now() + interval '5 days'"),
                ("ends_at", "now() + interval '5 days 3 hours'"),
                ("capacity", "20"),
            ],
        )
        .await;
        let ev3_pid = insert_event(
            &ctx,
            admin.id,
            EventStatus::Published.as_str(),
            &[
                ("starts_at", "now() + interval '6 days'"),
                ("ends_at", "now() + interval '6 days 3 hours'"),
                ("capacity", "20"),
            ],
        )
        .await;
        let draft_pid = insert_event(&ctx, admin.id, EventStatus::Draft.as_str(), &[]).await;

        // Staff roles: co_org -> pub_pid, ev2_pid, ev3_pid; check_in -> pub_pid; other_co_org -> ev2_pid only.
        for ev_pid in [&pub_pid, &ev2_pid, &ev3_pid] {
            assert_eq!(
                request
                    .post(&format!("/api/v1/admin/events/{ev_pid}/staff"))
                    .with_session(&admin_sess)
                    .json(&json!({ "user_id": co_org.pid, "staff_role": "co_organizer" }))
                    .await
                    .status_code(),
                201
            );
        }
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/events/{pub_pid}/staff"))
                .with_session(&admin_sess)
                .json(&json!({ "user_id": check_in.pid, "staff_role": "check_in_staff" }))
                .await
                .status_code(),
            201
        );
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/events/{ev2_pid}/staff"))
                .with_session(&admin_sess)
                .json(&json!({ "user_id": other_co_org.pid, "staff_role": "co_organizer" }))
                .await
                .status_code(),
            201
        );

        // 1. Authorization & Draft Visibility Matrix.
        assert_eq!(
            request
                .get(&format!("/api/v1/events/{draft_pid}/volunteer-roles"))
                .await
                .status_code(),
            404
        );
        assert_eq!(
            request
                .get(&format!("/api/v1/events/{draft_pid}/volunteer-roles"))
                .with_session(&att_sess)
                .await
                .status_code(),
            404
        );
        assert_eq!(
            request
                .get(&format!("/api/v1/admin/events/{pub_pid}/volunteer-roles"))
                .await
                .status_code(),
            401
        );
        for (label, sess) in [
            ("regular_user", &att_sess),
            ("check_in_staff", &check_in_sess),
            ("other_event_co_org", &other_co_org_sess),
        ] {
            let res = request
                .get(&format!("/api/v1/admin/events/{pub_pid}/volunteer-roles"))
                .with_session(sess)
                .await;
            assert_eq!(res.status_code(), 403, "{label}: {}", res.text());
        }

        // 2. Role CRUD, ordering, archive, and capacity invariant checks (performed by assigned co_organizer).
        let desk_role_id = create_role_api(&request, &co_org_sess, &pub_pid, "Registration Desk", 2, 1).await;
        let mic_role_id = create_role_api(&request, &co_org_sess, &pub_pid, "Stage Mic Runner", 1, 2).await;
        let archive_role_id =
            create_role_api(&request, &co_org_sess, &pub_pid, "Archived Setup Role", 3, 3).await;
        assert_eq!(
            request
                .delete(&format!(
                    "/api/v1/admin/events/{pub_pid}/volunteer-roles/{archive_role_id}"
                ))
                .with_session(&co_org_sess)
                .await
                .status_code(),
            204
        );

        let pub_roles = request
            .get(&format!("/api/v1/events/{pub_pid}/volunteer-roles"))
            .await;
        assert_eq!(pub_roles.status_code(), 200);
        let pub_roles_json = pub_roles.json::<Value>();
        assert!(pub_roles_json["my_assignment"].is_null());
        let visible_titles: Vec<&str> = pub_roles_json["roles"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["title"].as_str().unwrap())
            .collect();
        assert_eq!(visible_titles, vec!["Registration Desk", "Stage Mic Runner"]);

        // 3. Multi-role decoupling: att_vol registers & gets approved as attendee; spk_vol gets approved as speaker.
        let reg_res = request
            .post(&format!("/api/v1/events/{pub_pid}/registrations"))
            .with_session(&att_sess)
            .json(&json!({ "reason": "Excited to attend the meetup." }))
            .await;
        assert_eq!(reg_res.status_code(), 201, "{}", reg_res.text());
        let reg_id = reg_res.json::<Value>()["id"].as_str().unwrap().to_string();
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/registrations/{reg_id}/approve"))
                .with_session(&admin_sess)
                .json(&json!({}))
                .await
                .status_code(),
            200
        );

        let spk_res = request
            .post(&format!("/api/v1/events/{pub_pid}/speaker-submissions"))
            .with_session(&spk_sess)
            .json(&json!({ "topic_title": "Serverless Observability" }))
            .await;
        assert_eq!(spk_res.status_code(), 201, "{}", spk_res.text());
        let spk_id = spk_res.json::<Value>()["id"].as_str().unwrap().to_string();
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/speaker-submissions/{spk_id}/approve"))
                .with_session(&admin_sess)
                .json(&json!({}))
                .await
                .status_code(),
            200
        );

        // Both approved attendee and approved speaker can ALSO apply & be approved as volunteers!
        let att_apply = request
            .post(&format!("/api/v1/events/{pub_pid}/volunteer-applications"))
            .with_session(&att_sess)
            .json(&json!({ "role_id": desk_role_id, "motivation": "Happy to greet guests." }))
            .await;
        assert_eq!(att_apply.status_code(), 201, "{}", att_apply.text());
        let att_assign_id = att_apply.json::<Value>()["id"].as_str().unwrap().to_string();

        // Duplicate active application on same event rejected (`409 volunteer_already_applied`).
        let dup_apply = request
            .post(&format!("/api/v1/events/{pub_pid}/volunteer-applications"))
            .with_session(&att_sess)
            .json(&json!({ "role_id": mic_role_id }))
            .await;
        assert_eq!(dup_apply.status_code(), 409);
        assert_eq!(dup_apply.json::<Value>()["error"], "volunteer_already_applied");

        let spk_apply = request
            .post(&format!("/api/v1/events/{pub_pid}/volunteer-applications"))
            .with_session(&spk_sess)
            .json(&json!({ "role_id": desk_role_id, "motivation": "Helping between sessions." }))
            .await;
        assert_eq!(spk_apply.status_code(), 201, "{}", spk_apply.text());
        let spk_assign_id = spk_apply.json::<Value>()["id"].as_str().unwrap().to_string();

        // Approve both att_vol and spk_vol on Registration Desk (capacity 2).
        let app_att = request
            .post(&format!(
                "/api/v1/admin/events/{pub_pid}/volunteer-assignments/{att_assign_id}/review"
            ))
            .with_session(&co_org_sess)
            .json(&json!({ "decision": "approve", "briefing_note": "Meet at Lobby Desk at 08:30" }))
            .await;
        assert_eq!(app_att.status_code(), 200, "{}", app_att.text());
        assert_eq!(app_att.json::<Value>()["status"], "approved");

        let app_spk = request
            .post(&format!(
                "/api/v1/admin/events/{pub_pid}/volunteer-assignments/{spk_assign_id}/review"
            ))
            .with_session(&co_org_sess)
            .json(&json!({ "decision": "approve", "briefing_note": "Assist during registration rush" }))
            .await;
        assert_eq!(app_spk.status_code(), 200, "{}", app_spk.text());

        // Event attendee registered_count remained 1 (volunteers do NOT alter attendee capacity).
        let ev_after = event_row(&ctx, &pub_pid).await;
        assert_eq!(ev_after.registered_count, 1);

        // Decreasing capacity below approved_count fails (`409 capacity_below_approved_volunteers`).
        let shrink_err = request
            .patch(&format!(
                "/api/v1/admin/events/{pub_pid}/volunteer-roles/{desk_role_id}"
            ))
            .with_session(&co_org_sess)
            .json(&json!({ "capacity": 1 }))
            .await;
        assert_eq!(shrink_err.status_code(), 409);
        assert_eq!(
            shrink_err.json::<Value>()["error"],
            "capacity_below_approved_volunteers"
        );

        // Approved volunteer NEVER gains admin privilege.
        assert_eq!(
            request
                .get(&format!("/api/v1/admin/events/{pub_pid}/volunteer-roles"))
                .with_session(&att_sess)
                .await
                .status_code(),
            403
        );
        assert_eq!(
            request
                .get("/api/v1/admin/users")
                .with_session(&att_sess)
                .await
                .status_code(),
            403
        );

        // 4. Self-review & self-completion forbidden for co_organizer (`403 self_review_forbidden`).
        let co_apply = request
            .post(&format!("/api/v1/events/{pub_pid}/volunteer-applications"))
            .with_session(&co_org_sess)
            .json(&json!({ "role_id": mic_role_id, "motivation": "Trying self-review" }))
            .await;
        assert_eq!(co_apply.status_code(), 201);
        let co_assign_id = co_apply.json::<Value>()["id"].as_str().unwrap().to_string();

        let self_review = request
            .post(&format!(
                "/api/v1/admin/events/{pub_pid}/volunteer-assignments/{co_assign_id}/review"
            ))
            .with_session(&co_org_sess)
            .json(&json!({ "decision": "approve" }))
            .await;
        assert_eq!(self_review.status_code(), 403, "{}", self_review.text());
        assert_eq!(self_review.json::<Value>()["error"], "self_review_forbidden");

        // Decline co_org's pending volunteer request by lead admin so mic_role remains free.
        assert_eq!(
            request
                .post(&format!(
                    "/api/v1/admin/events/{pub_pid}/volunteer-assignments/{co_assign_id}/review"
                ))
                .with_session(&admin_sess)
                .json(&json!({ "decision": "decline", "briefing_note": "Already co-organizer" }))
                .await
                .status_code(),
            200
        );

        // 5. Concurrent approval race on Stage Mic Runner (capacity = 1) + re-application after withdraw/decline.
        let pa_apply = request
            .post(&format!("/api/v1/events/{pub_pid}/volunteer-applications"))
            .with_session(&pure_a_sess)
            .json(&json!({ "role_id": mic_role_id }))
            .await;
        assert_eq!(pa_apply.status_code(), 201);
        let pa_assign_id = pa_apply.json::<Value>()["id"].as_str().unwrap().to_string();

        let pb_apply = request
            .post(&format!("/api/v1/events/{pub_pid}/volunteer-applications"))
            .with_session(&pure_b_sess)
            .json(&json!({ "role_id": mic_role_id }))
            .await;
        assert_eq!(pb_apply.status_code(), 201);
        let pb_assign_id = pb_apply.json::<Value>()["id"].as_str().unwrap().to_string();

        let (r_a, r_b) = tokio::join!(
            request
                .post(&format!(
                    "/api/v1/admin/events/{pub_pid}/volunteer-assignments/{pa_assign_id}/review"
                ))
                .with_session(&co_org_sess)
                .json(&json!({ "decision": "approve", "briefing_note": "Zone West" })),
            request
                .post(&format!(
                    "/api/v1/admin/events/{pub_pid}/volunteer-assignments/{pb_assign_id}/review"
                ))
                .with_session(&co_org_sess)
                .json(&json!({ "decision": "approve", "briefing_note": "Zone West" }))
        );
        let statuses = [r_a.status_code().as_u16(), r_b.status_code().as_u16()];
        assert!(
            (statuses == [200, 409]) || (statuses == [409, 200]),
            "expected one 200 and one 409 volunteer_role_full race outcome, got {statuses:?}"
        );
        let (winner_sess, loser_id) = if r_a.status_code() == 200 {
            (&pure_a_sess, &pb_assign_id)
        } else {
            (&pure_b_sess, &pa_assign_id)
        };
        assert_eq!(
            request
                .post(&format!(
                    "/api/v1/admin/events/{pub_pid}/volunteer-assignments/{loser_id}/review"
                ))
                .with_session(&co_org_sess)
                .json(&json!({ "decision": "decline" }))
                .await
                .status_code(),
            200
        );

        // Loser re-applies cleanly once role re-opens/capacity increases, or withdraws pre-start!
        // Winner withdraws approved slot BEFORE starts_at -> frees approved_count back to 0!
        let withdraw_ok = request
            .delete(&format!("/api/v1/events/{pub_pid}/volunteer-assignments/me"))
            .with_session(winner_sess)
            .await;
        assert_eq!(withdraw_ok.status_code(), 200, "{}", withdraw_ok.text());
        assert_eq!(withdraw_ok.json::<Value>()["status"], "withdrawn");

        // Declined loser re-applies cleanly once role re-opens/capacity increases (`uq_event_volunteer_active_per_user` excludes `declined`/`withdrawn`).
        let reapply_after_decline = request
            .post(&format!("/api/v1/events/{pub_pid}/volunteer-applications"))
            .with_session(if r_a.status_code() == 200 { &pure_b_sess } else { &pure_a_sess })
            .json(&json!({ "role_id": desk_role_id, "motivation": "Re-applying after decline" }))
            .await;
        assert_eq!(reapply_after_decline.status_code(), 201, "{}", reapply_after_decline.text());

        // Increase Registration Desk to capacity 4 and approve noshow_vol.
        assert_eq!(
            request
                .patch(&format!(
                    "/api/v1/admin/events/{pub_pid}/volunteer-roles/{desk_role_id}"
                ))
                .with_session(&co_org_sess)
                .json(&json!({ "capacity": 4 }))
                .await
                .status_code(),
            200
        );
        let ns_apply = request
            .post(&format!("/api/v1/events/{pub_pid}/volunteer-applications"))
            .with_session(&noshow_sess)
            .json(&json!({ "role_id": desk_role_id }))
            .await;
        assert_eq!(ns_apply.status_code(), 201);
        let ns_assign_id = ns_apply.json::<Value>()["id"].as_str().unwrap().to_string();
        assert_eq!(
            request
                .post(&format!(
                    "/api/v1/admin/events/{pub_pid}/volunteer-assignments/{ns_assign_id}/review"
                ))
                .with_session(&co_org_sess)
                .json(&json!({ "decision": "approve" }))
                .await
                .status_code(),
            200
        );

        // 6. P3-F02 Printable Name Badges integration (`DbVolunteerBadgeProvider`):
        //    - att_vol (`approved` volunteer + `approved` attendee) -> role="volunteer", secondary_role="attendee"
        //    - spk_vol (`approved` volunteer + `approved` speaker)  -> role="speaker", secondary_role="volunteer"
        let badges_res = request
            .get(&format!("/api/v1/admin/events/{pub_pid}/badges?page_size=50"))
            .with_session(&admin_sess)
            .await;
        assert_eq!(badges_res.status_code(), 200, "{}", badges_res.text());
        let badge_items = badges_res.json::<Value>()["data"].as_array().unwrap().clone();
        let att_badge = badge_items
            .iter()
            .find(|b| b["user_id"] == att_vol.pid.to_string())
            .expect("attendee volunteer must appear on name badge roster");
        assert_eq!(att_badge["role"], "volunteer");
        assert_eq!(att_badge["role_label"], "Volunteer");
        assert_eq!(att_badge["secondary_role"], "attendee");

        let spk_badge = badge_items
            .iter()
            .find(|b| b["user_id"] == spk_vol.pid.to_string())
            .expect("speaker volunteer must appear on name badge roster");
        assert_eq!(spk_badge["role"], "speaker");
        assert_eq!(spk_badge["secondary_role"], "volunteer");
        assert_eq!(spk_badge["secondary_role_label"], "Volunteer");

        // 7. Scheduled reminder task (`enqueue_event_reminders`) enqueues `volunteer.reminder:<event_id>`
        //    for published event within 24h lead window that has approved volunteers.
        run_task::<App>(
            &ctx,
            Some(&"enqueue_event_reminders".to_string()),
            &task::Vars::default(),
        )
        .await
        .expect("enqueue_event_reminders succeeds");
        let pub_row = event_row(&ctx, &pub_pid).await;
        let rem_outbox = outbox_events::Entity::find()
            .filter(outbox_events::Column::EventType.eq(VOLUNTEER_REMINDER))
            .filter(outbox_events::Column::AggregateId.eq(pub_row.id))
            .count(&ctx.db)
            .await
            .unwrap();
        assert_eq!(rem_outbox, 1, "expected 1 volunteer.reminder outbox event");

        // 8. Completion & no-show, plus 3-event `first-volunteer` & `community-helper` badges!
        //    First verify post-start withdrawal is rejected (`409 invalid_state_transition`).
        execute(
            &ctx,
            "UPDATE events SET starts_at = now() - interval '30 minutes' WHERE id = $1",
            vec![pub_row.id.into()],
        )
        .await;
        let late_withdraw = request
            .delete(&format!("/api/v1/events/{pub_pid}/volunteer-assignments/me"))
            .with_session(&att_sess)
            .await;
        assert_eq!(late_withdraw.status_code(), 409, "{}", late_withdraw.text());
        assert_eq!(
            late_withdraw.json::<Value>()["error"],
            "invalid_state_transition"
        );

        // Complete att_vol + spk_vol via batch-complete, and mark noshow_vol as no_show via single complete.
        let batch_res = request
            .post(&format!(
                "/api/v1/admin/events/{pub_pid}/volunteer-assignments/batch-complete"
            ))
            .with_session(&co_org_sess)
            .json(&json!({
                "assignment_ids": [att_assign_id, spk_assign_id],
                "outcome": "completed"
            }))
            .await;
        assert_eq!(batch_res.status_code(), 200, "{}", batch_res.text());
        assert_eq!(
            batch_res.json::<Value>()["updated"].as_array().unwrap().len(),
            2
        );

        let ns_res = request
            .post(&format!(
                "/api/v1/admin/events/{pub_pid}/volunteer-assignments/{ns_assign_id}/complete"
            ))
            .with_session(&co_org_sess)
            .json(&json!({ "outcome": "no_show" }))
            .await;
        assert_eq!(ns_res.status_code(), 200, "{}", ns_res.text());
        assert_eq!(ns_res.json::<Value>()["status"], "no_show");

        // Complete att_vol on ev2 and ev3 to cross `community-helper` threshold (3 completed events).
        for ev_pid in [&ev2_pid, &ev3_pid] {
            let role_id = create_role_api(&request, &co_org_sess, ev_pid, "Event Usher", 5, 1).await;
            let app_r = request
                .post(&format!("/api/v1/events/{ev_pid}/volunteer-applications"))
                .with_session(&att_sess)
                .json(&json!({ "role_id": role_id }))
                .await;
            assert_eq!(app_r.status_code(), 201);
            let a_id = app_r.json::<Value>()["id"].as_str().unwrap().to_string();
            assert_eq!(
                request
                    .post(&format!(
                        "/api/v1/admin/events/{ev_pid}/volunteer-assignments/{a_id}/review"
                    ))
                    .with_session(&co_org_sess)
                    .json(&json!({ "decision": "approve" }))
                    .await
                    .status_code(),
                200
            );
            assert_eq!(
                request
                    .post(&format!(
                        "/api/v1/admin/events/{ev_pid}/volunteer-assignments/{a_id}/complete"
                    ))
                    .with_session(&co_org_sess)
                    .json(&json!({ "outcome": "completed" }))
                    .await
                    .status_code(),
                200
            );
        }

        // Verify att_vol earned BOTH `first-volunteer` and `community-helper`, whereas noshow_vol earned neither!
        let att_badges = request.get("/api/v1/me/badges").with_session(&att_sess).await;
        assert_eq!(att_badges.status_code(), 200);
        let att_earned: Vec<String> = att_badges.json::<Value>()["data"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|b| b["earned"] == true)
            .map(|b| b["slug"].as_str().unwrap().to_string())
            .collect();
        assert!(att_earned.contains(&"first-volunteer".to_string()), "{att_earned:?}");
        assert!(att_earned.contains(&"community-helper".to_string()), "{att_earned:?}");

        let ns_badges = request.get("/api/v1/me/badges").with_session(&noshow_sess).await;
        assert_eq!(ns_badges.status_code(), 200);
        let ns_earned: Vec<String> = ns_badges.json::<Value>()["data"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|b| b["earned"] == true)
            .map(|b| b["slug"].as_str().unwrap().to_string())
            .collect();
        assert!(!ns_earned.contains(&"first-volunteer".to_string()));

        // 9. Member /me/volunteer-assignments, Privacy (zero email PII in admin views), Outbox, Audit Logs, Data Export.
        let my_list = request
            .get("/api/v1/me/volunteer-assignments")
            .with_session(&att_sess)
            .await;
        assert_eq!(my_list.status_code(), 200);
        assert_eq!(my_list.json::<Value>()["data"].as_array().unwrap().len(), 3);

        let admin_list = request
            .get(&format!(
                "/api/v1/admin/events/{pub_pid}/volunteer-assignments?status=completed"
            ))
            .with_session(&co_org_sess)
            .await;
        assert_eq!(admin_list.status_code(), 200, "{}", admin_list.text());
        let admin_list_json = admin_list.json::<Value>();
        assert_eq!(admin_list_json["data"].as_array().unwrap().len(), 2);
        assert_no_email_pii(&admin_list_json);

        let export_res = request
            .post("/api/v1/me/data-export")
            .with_session(&att_sess)
            .json(&json!({ "current_password": TEST_PASSWORD }))
            .await;
        assert_eq!(export_res.status_code(), 200, "{}", export_res.text());
        let exported_vols = export_res.json::<Value>()["volunteer_assignments"]
            .as_array()
            .unwrap()
            .clone();
        assert_eq!(exported_vols.len(), 3);

        for ev_type in [
            VOLUNTEER_APPLICATION_RECEIVED,
            VOLUNTEER_ASSIGNMENT_REVIEWED,
            VOLUNTEER_ASSIGNMENT_COMPLETED,
        ] {
            let cnt = outbox_events::Entity::find()
                .filter(outbox_events::Column::EventType.eq(ev_type))
                .count(&ctx.db)
                .await
                .unwrap();
            assert!(cnt >= 1, "expected outbox events of type {ev_type}");
        }

        let audits = admin_audit_logs::Entity::find().all(&ctx.db).await.unwrap();
        for act in [
            "volunteer_role.created",
            "volunteer_role.updated",
            "volunteer_role.archived",
            "volunteer_assignment.reviewed",
            "volunteer_assignment.completed",
        ] {
            assert!(
                audits.iter().any(|a| a.action == act),
                "missing audit log action `{act}`"
            );
        }

        // 10. Event cloning: `include_volunteer_roles: true` vs `false`.
        let clone_start = (Utc::now() + Duration::days(30)).to_rfc3339_opts(SecondsFormat::Secs, true);
        let clone_yes = request
            .post(&format!("/api/v1/admin/events/{pub_pid}/clone"))
            .with_session(&admin_sess)
            .json(&json!({ "starts_at": clone_start, "include_volunteer_roles": true }))
            .await;
        assert_eq!(clone_yes.status_code(), 201, "{}", clone_yes.text());
        let cloned_yes_pid = clone_yes.json::<Value>()["id"].as_str().unwrap().to_string();
        let cloned_roles = request
            .get(&format!(
                "/api/v1/admin/events/{cloned_yes_pid}/volunteer-roles"
            ))
            .with_session(&admin_sess)
            .await
            .json::<Value>();
        assert_eq!(cloned_roles["data"].as_array().unwrap().len(), 2);
        assert_eq!(cloned_roles["data"][0]["approved_count"], 0);

        let clone_no = request
            .post(&format!("/api/v1/admin/events/{pub_pid}/clone"))
            .with_session(&admin_sess)
            .json(&json!({ "starts_at": clone_start, "include_volunteer_roles": false }))
            .await;
        assert_eq!(clone_no.status_code(), 201, "{}", clone_no.text());
        let cloned_no_pid = clone_no.json::<Value>()["id"].as_str().unwrap().to_string();
        let no_roles = request
            .get(&format!(
                "/api/v1/admin/events/{cloned_no_pid}/volunteer-roles"
            ))
            .with_session(&admin_sess)
            .await
            .json::<Value>();
        assert_eq!(no_roles["data"].as_array().unwrap().len(), 0);

        // 11. `public.f_hard_delete_event` cleans up volunteer roles, assignments, and outbox rows cleanly!
        let pub_assignment_ids: Vec<i64> = event_volunteer_assignments::Entity::find()
            .filter(event_volunteer_assignments::Column::EventId.eq(pub_row.id))
            .all(&ctx.db)
            .await
            .unwrap()
            .into_iter()
            .map(|a| a.id)
            .collect();
        assert!(!pub_assignment_ids.is_empty());

        let _ = ctx
            .db
            .query_all_raw(Statement::from_sql_and_values(
                sea_orm::DbBackend::Postgres,
                "SELECT * FROM public.f_hard_delete_event($1)",
                [pub_row.id.into()],
            ))
            .await
            .expect("f_hard_delete_event succeeds cleanly with volunteer data");

        assert!(
            events::Entity::find_by_id(pub_row.id)
                .one(&ctx.db)
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(
            event_volunteer_roles::Entity::find()
                .filter(event_volunteer_roles::Column::EventId.eq(pub_row.id))
                .count(&ctx.db)
                .await
                .unwrap(),
            0
        );
        assert_eq!(
            event_volunteer_assignments::Entity::find()
                .filter(event_volunteer_assignments::Column::EventId.eq(pub_row.id))
                .count(&ctx.db)
                .await
                .unwrap(),
            0
        );
        let pub_outbox_left = outbox_events::Entity::find()
            .filter(outbox_events::Column::AggregateType.eq(AGGREGATE_VOLUNTEER_ASSIGNMENT))
            .filter(outbox_events::Column::AggregateId.is_in(pub_assignment_ids))
            .count(&ctx.db)
            .await
            .unwrap();
        assert_eq!(pub_outbox_left, 0);
        let remaining_other_outbox = outbox_events::Entity::find()
            .filter(outbox_events::Column::AggregateType.eq(AGGREGATE_VOLUNTEER_ASSIGNMENT))
            .count(&ctx.db)
            .await
            .unwrap();
        assert!(remaining_other_outbox > 0);
        let _ = Uuid::nil();
    })
    .await;
}

#[tokio::test]
#[serial]
async fn volunteer_apply_enforces_rate_limit_429() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "vol-rl-admin@example.test").await;
        let user = create_user(&ctx, "vol-rl-user@example.test", TEST_PASSWORD, true).await;
        let admin_sess = login(&request, &admin.email, TEST_PASSWORD).await;
        let user_sess = login(&request, &user.email, TEST_PASSWORD).await;

        let ev_pid = insert_event(
            &ctx,
            admin.id,
            EventStatus::Published.as_str(),
            &[
                ("starts_at", "now() + interval '4 days'"),
                ("ends_at", "now() + interval '4 days 2 hours'"),
            ],
        )
        .await;
        let role_id = create_role_api(&request, &admin_sess, &ev_pid, "Setup Crew", 5, 1).await;

        overwrite_rate_limits(&ctx, |rl| {
            rl.volunteer_apply = BucketRule::new(60, 1);
        });

        let first = request
            .post(&format!("/api/v1/events/{ev_pid}/volunteer-applications"))
            .with_session(&user_sess)
            .json(&json!({ "role_id": role_id, "motivation": "First apply" }))
            .await;
        assert_eq!(first.status_code(), 201, "{}", first.text());

        let limited = request
            .post(&format!("/api/v1/events/{ev_pid}/volunteer-applications"))
            .with_session(&user_sess)
            .json(&json!({ "role_id": role_id, "motivation": "Burst second apply" }))
            .await;
        assert_eq!(limited.status_code(), 429, "{}", limited.text());
        assert_eq!(limited.json::<Value>()["error"], "rate_limited");
        assert!(limited.maybe_header(header::RETRY_AFTER).is_some());
    })
    .await;
}
