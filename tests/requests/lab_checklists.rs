//! Integration tests for Pre-Event Lab / Setup Checklists (`P2-F03`):
//! - Reusable organizer templates (`GET`/`POST`/`PUT`/Admin-only `POST .../archive`, create from event)
//! - Declarative per-event items update preserving attendee progress & archiving omitted items
//! - Event clone parity (copies active items with fresh IDs, excludes archived items & progress)
//! - Confirmed participant (`attendee/registered`, `speaker/approved`, `co_speaker/approved`) toggle
//!   vs pending/outsider `403 lab_checklist_ineligible` & completed/cancelled `409 lab_checklist_locked`
//! - Aggregate-only organizer readiness metrics (`0` confirmed, `0` required -> optional-only readiness)
//! - `LabChecklistToggle` rate limit (`429 rate_limited`), `Cache-Control: no-store`,
//!   `personal data export`, and `public.f_hard_delete_event(bigint)` cleanup.

use std::sync::Arc;

use axum::http::header;
use chrono::{Duration, SecondsFormat, Utc};
use event_platform::{
    app::App,
    models::_entities::{
        admin_audit_logs, event_lab_checklist_items, event_lab_checklist_progress, events,
        lab_checklist_templates,
    },
    models::events::EventStatus,
    settings::{AppSettings, BucketRule},
};
use loco_rs::{
    app::{Hooks, SharedStore},
    testing::prelude::*,
    TestServer,
};
use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, PaginatorTrait, QueryFilter, Statement};
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

use crate::support::{
    create_admin, create_user, insert_event, login, row as event_row, TestRequestSessionExt,
    TEST_PASSWORD,
};

fn cache_control(resp: &axum_test::TestResponse) -> Option<String> {
    resp.maybe_header("cache-control")
        .and_then(|v| v.to_str().ok().map(str::to_owned))
}

fn assert_no_pii_keys(value: &Value) {
    match value {
        Value::Object(map) => {
            for (k, v) in map {
                let lower = k.to_ascii_lowercase();
                assert!(
                    !matches!(lower.as_str(), "email" | "user_id" | "password" | "ip"),
                    "forbidden PII key `{k}` found in readiness payload: {value}"
                );
                assert_no_pii_keys(v);
            }
        }
        Value::Array(items) => {
            for item in items {
                assert_no_pii_keys(item);
            }
        }
        Value::String(s) => {
            assert!(!s.contains('@'), "email-like string leaked in payload: {s}");
        }
        _ => {}
    }
}

#[tokio::test]
#[serial]
async fn lab_checklists_templates_declarative_sync_clone_readiness_export_and_hard_delete() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "lab-admin@example.test").await;
        let co_org = create_user(&ctx, "lab-co@example.test", TEST_PASSWORD, true).await;
        let check_in = create_user(&ctx, "lab-ci@example.test", TEST_PASSWORD, true).await;
        let att1 = create_user(&ctx, "lab-att1@example.test", TEST_PASSWORD, true).await;
        let att2 = create_user(&ctx, "lab-att2@example.test", TEST_PASSWORD, true).await;
        let spk = create_user(&ctx, "lab-spk@example.test", TEST_PASSWORD, true).await;
        let pending_att = create_user(&ctx, "lab-pend@example.test", TEST_PASSWORD, true).await;
        let outsider = create_user(&ctx, "lab-out@example.test", TEST_PASSWORD, true).await;

        let admin_tok = login(&request, &admin.email, TEST_PASSWORD).await;
        let co_tok = login(&request, &co_org.email, TEST_PASSWORD).await;
        let ci_tok = login(&request, &check_in.email, TEST_PASSWORD).await;
        let att1_tok = login(&request, &att1.email, TEST_PASSWORD).await;
        let att2_tok = login(&request, &att2.email, TEST_PASSWORD).await;
        let spk_tok = login(&request, &spk.email, TEST_PASSWORD).await;
        let pending_tok = login(&request, &pending_att.email, TEST_PASSWORD).await;
        let out_tok = login(&request, &outsider.email, TEST_PASSWORD).await;

        let draft_pid = insert_event(&ctx, admin.id, EventStatus::Draft.as_str(), &[]).await;
        let pub_pid = insert_event(
            &ctx,
            admin.id,
            EventStatus::Published.as_str(),
            &[
                ("title", "'AWS Serverless Lab'"),
                ("starts_at", "now() + interval '4 days'"),
                ("ends_at", "now() + interval '5 days'"),
                ("capacity", "30"),
                ("speaker_applications_enabled", "true"),
                ("max_speakers", "5"),
            ],
        )
        .await;

        // Assign co_organizer & check_in_staff on pub_pid.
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
                .json(&json!({ "user_id": check_in.pid, "staff_role": "check_in_staff" }))
                .await
                .status_code(),
            201
        );

        // Admit att1 & att2; leave pending_att in pending state; admit spk as approved speaker.
        for tok in [&att1_tok, &att2_tok] {
            let reg = request
                .post(&format!("/api/v1/events/{pub_pid}/registrations"))
                .with_session(tok)
                .json(&json!({ "reason": "Joining AWS serverless hands-on lab." }))
                .await;
            assert_eq!(reg.status_code(), 201, "{}", reg.text());
            let reg_id = reg.json::<Value>()["id"].as_str().unwrap().to_string();
            assert_eq!(
                request
                    .post(&format!("/api/v1/admin/registrations/{reg_id}/approve"))
                    .with_session(&admin_tok)
                    .json(&json!({}))
                    .await
                    .status_code(),
                200
            );
        }
        assert_eq!(
            request
                .post(&format!("/api/v1/events/{pub_pid}/registrations"))
                .with_session(&pending_tok)
                .json(&json!({ "reason": "Waiting for approval." }))
                .await
                .status_code(),
            201
        );
        let sub = request
            .post(&format!("/api/v1/events/{pub_pid}/speaker-submissions"))
            .with_session(&spk_tok)
            .json(&json!({
                "topic_title": "Building Event-Driven Serverless APIs",
                "topic_description": "Practical workshop architecture.",
                "estimated_duration_minutes": 30
            }))
            .await;
        assert_eq!(sub.status_code(), 201, "{}", sub.text());
        let sub_id = sub.json::<Value>()["id"].as_str().unwrap().to_string();
        assert_eq!(
            request
                .post(&format!(
                    "/api/v1/admin/speaker-submissions/{sub_id}/approve"
                ))
                .with_session(&admin_tok)
                .json(&json!({}))
                .await
                .status_code(),
            200
        );

        // 1. Authorization gates: check_in_staff & outsider denied on admin routes & drafts hidden.
        for tok in [&ci_tok, &out_tok] {
            assert_eq!(
                request
                    .get(&format!("/api/v1/admin/events/{pub_pid}/lab-checklist"))
                    .with_session(tok)
                    .await
                    .status_code(),
                403
            );
            assert_eq!(
                request
                    .get("/api/v1/admin/lab-checklist-templates")
                    .with_session(tok)
                    .await
                    .status_code(),
                403
            );
        }
        assert_eq!(
            request
                .get(&format!("/api/v1/events/{draft_pid}/lab-checklist"))
                .with_session(&att1_tok)
                .await
                .status_code(),
            404
        );
        assert_eq!(
            request
                .get(&format!("/api/v1/events/{draft_pid}/lab-checklist"))
                .with_session(&admin_tok)
                .await
                .status_code(),
            200
        );

        // 2. Co-organizer validates unsafe inputs fail & creates a reusable template.
        let bad_url_res = request
            .post("/api/v1/admin/lab-checklist-templates")
            .with_session(&co_tok)
            .json(&json!({
                "name": "Unsafe Template",
                "items": [{
                    "title": "Install tools",
                    "category": "cli_tools",
                    "resource_url": "javascript:alert(1)",
                    "is_required": true
                }]
            }))
            .await;
        assert_eq!(bad_url_res.status_code(), 400);

        let create_tpl_res = request
            .post("/api/v1/admin/lab-checklist-templates")
            .with_session(&co_tok)
            .json(&json!({
                "name": "AWS Serverless Starter",
                "description": "Required setup before workshop start.",
                "items": [
                    {
                        "title": "Install AWS CLI v2",
                        "description": "Verify `aws --version`",
                        "category": "cli_tools",
                        "resource_url": "https://docs.aws.amazon.com/cli",
                        "resource_label": "Install guide",
                        "estimated_minutes": 15,
                        "is_required": true
                    },
                    {
                        "title": "Configure AWS SSO sandbox",
                        "category": "aws_account",
                        "estimated_minutes": 10,
                        "is_required": true
                    },
                    {
                        "title": "Fork workshop repo",
                        "category": "repository",
                        "resource_url": "https://github.com/fcaj/serverless-workshop",
                        "estimated_minutes": 5,
                        "is_required": false
                    }
                ]
            }))
            .await;
        assert_eq!(
            create_tpl_res.status_code(),
            201,
            "{}",
            create_tpl_res.text()
        );
        assert_eq!(cache_control(&create_tpl_res).as_deref(), Some("no-store"));
        let tpl_id = create_tpl_res.json::<Value>()["id"]
            .as_str()
            .unwrap()
            .to_string();

        // Update template cleanly.
        let upd_tpl = request
            .put(&format!("/api/v1/admin/lab-checklist-templates/{tpl_id}"))
            .with_session(&co_tok)
            .json(&json!({
                "name": "AWS Serverless Starter v2",
                "description": "Updated starter pack",
                "items": [
                    {
                        "title": "Install AWS CLI v2",
                        "description": "Verify `aws --version`",
                        "category": "cli_tools",
                        "resource_url": "https://docs.aws.amazon.com/cli",
                        "resource_label": "Install guide",
                        "estimated_minutes": 15,
                        "is_required": true
                    },
                    {
                        "title": "Configure AWS SSO sandbox",
                        "category": "aws_account",
                        "estimated_minutes": 10,
                        "is_required": true
                    },
                    {
                        "title": "Fork workshop repo",
                        "category": "repository",
                        "resource_url": "https://github.com/fcaj/serverless-workshop",
                        "estimated_minutes": 5,
                        "is_required": false
                    }
                ]
            }))
            .await;
        assert_eq!(upd_tpl.status_code(), 200, "{}", upd_tpl.text());

        // 3. Apply template to pub_pid.
        let applied = request
            .post(&format!(
                "/api/v1/admin/events/{pub_pid}/lab-checklist/apply-template"
            ))
            .with_session(&co_tok)
            .json(&json!({ "template_id": tpl_id, "mode": "replace" }))
            .await;
        assert_eq!(applied.status_code(), 200, "{}", applied.text());
        let applied_json = applied.json::<Value>();
        assert_eq!(applied_json["total_items"], 3);
        assert_eq!(applied_json["required_items"], 2);
        let item1_id = applied_json["readiness"]["items"][0]["id"]
            .as_str()
            .unwrap()
            .to_string();
        let item2_id = applied_json["readiness"]["items"][1]["id"]
            .as_str()
            .unwrap()
            .to_string();
        let item3_id = applied_json["readiness"]["items"][2]["id"]
            .as_str()
            .unwrap()
            .to_string();

        // Guest sees prerequisites WITHOUT progress hydration.
        let guest_get = request
            .get(&format!("/api/v1/events/{pub_pid}/lab-checklist"))
            .await;
        assert_eq!(guest_get.status_code(), 200);
        let guest_body = guest_get.json::<Value>();
        assert_eq!(guest_body["can_track_progress"], false);
        assert!(guest_body["my_completed_items"].is_null());
        assert!(guest_body["items"][0]["completed"].is_null());

        // Pending applicant cannot toggle (403 lab_checklist_ineligible).
        let pending_put = request
            .put(&format!(
                "/api/v1/events/{pub_pid}/lab-checklist/items/{item1_id}/progress"
            ))
            .with_session(&pending_tok)
            .json(&json!({ "completed": true }))
            .await;
        assert_eq!(pending_put.status_code(), 403);
        assert_eq!(
            pending_put.json::<Value>()["error"],
            "lab_checklist_ineligible"
        );

        // Confirmed attendee toggles item 1 twice (idempotent), then checks item 2 -> my_ready == true.
        for _ in 0..2 {
            let toggle1 = request
                .put(&format!(
                    "/api/v1/events/{pub_pid}/lab-checklist/items/{item1_id}/progress"
                ))
                .with_session(&att1_tok)
                .json(&json!({ "completed": true }))
                .await;
            assert_eq!(toggle1.status_code(), 200);
            assert_eq!(toggle1.json::<Value>()["my_completed_items"], 1);
        }
        let toggle2 = request
            .put(&format!(
                "/api/v1/events/{pub_pid}/lab-checklist/items/{item2_id}/progress"
            ))
            .with_session(&att1_tok)
            .json(&json!({ "completed": true }))
            .await;
        assert_eq!(toggle2.status_code(), 200);
        assert_eq!(toggle2.json::<Value>()["my_ready"], true);

        // Approved speaker can toggle personal progress; must not inflate attendee readiness denominator.
        let spk_toggle = request
            .put(&format!(
                "/api/v1/events/{pub_pid}/lab-checklist/items/{item1_id}/progress"
            ))
            .with_session(&spk_tok)
            .json(&json!({ "completed": true }))
            .await;
        assert_eq!(spk_toggle.status_code(), 200);
        assert_eq!(spk_toggle.json::<Value>()["my_completed_items"], 1);

        // 4. Declarative edit updates item 1 & 2 wording in place (preserving check-offs!),
        // omits item 3 (archived in DB), and adds a 4th new item.
        let replaced = request
            .put(&format!("/api/v1/admin/events/{pub_pid}/lab-checklist"))
            .with_session(&co_tok)
            .json(&json!({
                "items": [
                    {
                        "id": item1_id,
                        "title": "Install AWS CLI v2 (2.15+)",
                        "category": "cli_tools",
                        "resource_url": "https://docs.aws.amazon.com/cli",
                        "estimated_minutes": 20,
                        "is_required": true
                    },
                    {
                        "id": item2_id,
                        "title": "Configure AWS SSO sandbox",
                        "category": "aws_account",
                        "estimated_minutes": 10,
                        "is_required": true
                    },
                    {
                        "title": "Verify Docker Desktop running",
                        "category": "cli_tools",
                        "estimated_minutes": 5,
                        "is_required": false
                    }
                ]
            }))
            .await;
        assert_eq!(replaced.status_code(), 200, "{}", replaced.text());
        let readiness = replaced.json::<Value>();
        assert_no_pii_keys(&readiness);
        assert_eq!(readiness["readiness"]["confirmed_attendee_count"], 2);
        assert_eq!(readiness["readiness"]["fully_ready_count"], 1);
        assert!((readiness["readiness"]["fully_ready_pct"].as_f64().unwrap() - 50.0).abs() < 0.1);
        assert_eq!(readiness["readiness"]["started_count"], 1);
        assert_eq!(readiness["readiness"]["not_started_count"], 1);
        assert_eq!(
            readiness["readiness"]["items"][0]["title"],
            "Install AWS CLI v2 (2.15+)"
        );
        assert_eq!(readiness["readiness"]["items"][0]["completed_count"], 1);

        // Verify omitted item 3 is archived in DB (not deleted).
        let item3_uuid = Uuid::parse_str(&item3_id).unwrap();
        let archived_row = event_lab_checklist_items::Entity::find()
            .filter(event_lab_checklist_items::Column::Pid.eq(item3_uuid))
            .one(&ctx.db)
            .await
            .unwrap()
            .expect("archived item retained in DB");
        assert_eq!(archived_row.status, "archived");

        // Att1 unchecks item 2 -> drops out of ready state, then re-checks to confirm round-trip.
        let uncheck2 = request
            .put(&format!(
                "/api/v1/events/{pub_pid}/lab-checklist/items/{item2_id}/progress"
            ))
            .with_session(&att1_tok)
            .json(&json!({ "completed": false }))
            .await;
        assert_eq!(uncheck2.status_code(), 200);
        assert_eq!(uncheck2.json::<Value>()["my_ready"], false);
        assert_eq!(
            request
                .put(&format!(
                    "/api/v1/events/{pub_pid}/lab-checklist/items/{item2_id}/progress"
                ))
                .with_session(&att1_tok)
                .json(&json!({ "completed": true }))
                .await
                .json::<Value>()["my_ready"],
            true
        );

        // 5. Event clone copies ONLY active items with fresh IDs and zero progress.
        let clone_start = Utc::now() + Duration::days(14);
        let clone_res = request
            .post(&format!("/api/v1/admin/events/{pub_pid}/clone"))
            .with_session(&admin_tok)
            .json(&json!({ "starts_at": clone_start.to_rfc3339_opts(SecondsFormat::Secs, true) }))
            .await;
        assert_eq!(clone_res.status_code(), 201, "{}", clone_res.text());
        let cloned_pid = clone_res.json::<Value>()["id"]
            .as_str()
            .unwrap()
            .to_string();
        assert_ne!(cloned_pid, pub_pid);

        let cloned_checklist = request
            .get(&format!("/api/v1/admin/events/{cloned_pid}/lab-checklist"))
            .with_session(&admin_tok)
            .await;
        assert_eq!(cloned_checklist.status_code(), 200);
        let cloned_body = cloned_checklist.json::<Value>();
        assert_eq!(cloned_body["total_items"], 3);
        assert_eq!(cloned_body["readiness"]["confirmed_attendee_count"], 0);
        assert!(
            (cloned_body["readiness"]["fully_ready_pct"]
                .as_f64()
                .unwrap()
                - 0.0)
                .abs()
                < 0.1
        );
        let cloned_item1_id = cloned_body["readiness"]["items"][0]["id"].as_str().unwrap();
        assert_ne!(cloned_item1_id, item1_id);

        // 6. Save template from cloned event & Admin-only archive.
        let cloned_tpl = request
            .post("/api/v1/admin/lab-checklist-templates")
            .with_session(&admin_tok)
            .json(&json!({
                "name": "Cloned Template",
                "clone_from_event_id": cloned_pid
            }))
            .await;
        assert_eq!(cloned_tpl.status_code(), 201, "{}", cloned_tpl.text());
        let cloned_tpl_id = cloned_tpl.json::<Value>()["id"]
            .as_str()
            .unwrap()
            .to_string();

        // Co-organizer cannot archive templates (403); Admin archives cleanly.
        assert_eq!(
            request
                .post(&format!(
                    "/api/v1/admin/lab-checklist-templates/{cloned_tpl_id}/archive"
                ))
                .with_session(&co_tok)
                .json(&json!({}))
                .await
                .status_code(),
            403
        );
        let arch_res = request
            .post(&format!(
                "/api/v1/admin/lab-checklist-templates/{cloned_tpl_id}/archive"
            ))
            .with_session(&admin_tok)
            .json(&json!({}))
            .await;
        assert_eq!(arch_res.status_code(), 200);
        assert_eq!(arch_res.json::<Value>()["status"], "archived");

        // 7. Data export includes att1's lab checklist completions.
        let export_res = request
            .post("/api/v1/me/data-export")
            .with_session(&att1_tok)
            .json(&json!({ "current_password": TEST_PASSWORD }))
            .await;
        assert_eq!(export_res.status_code(), 200);
        let export_body = export_res.json::<Value>();
        let exported_progress = export_body["lab_checklist_progress"].as_array().unwrap();
        assert_eq!(exported_progress.len(), 2);

        // 8. Admin audit log contains lab checklist and template events.
        let audit_count = admin_audit_logs::Entity::find()
            .filter(admin_audit_logs::Column::Action.is_in([
                "lab_checklist.updated",
                "lab_checklist_template.created",
                "lab_checklist_template.updated",
                "lab_checklist_template.archived",
            ]))
            .count(&ctx.db)
            .await
            .unwrap();
        assert!(audit_count >= 5);

        // 9. Optional-only readiness (0 required items -> optional-only readiness).
        let optional_only = request
            .put(&format!("/api/v1/admin/events/{pub_pid}/lab-checklist"))
            .with_session(&admin_tok)
            .json(&json!({
                "items": [
                    {
                        "id": item1_id,
                        "title": "Install AWS CLI v2 (2.15+)",
                        "category": "cli_tools",
                        "is_required": false
                    },
                    {
                        "id": item2_id,
                        "title": "Configure AWS SSO sandbox",
                        "category": "aws_account",
                        "is_required": false
                    }
                ]
            }))
            .await;
        assert_eq!(optional_only.status_code(), 200);
        let opt_body = optional_only.json::<Value>();
        assert_eq!(opt_body["required_items"], 0);
        assert_eq!(opt_body["readiness"]["fully_ready_count"], 1);

        // 10. Deleting event via f_hard_delete_event cleans up progress & items with zero FK error.
        let pub_row = event_row(&ctx, &pub_pid).await;
        assert_eq!(
            request
                .delete(&format!("/api/v1/admin/events/{pub_pid}"))
                .with_session(&admin_tok)
                .await
                .status_code(),
            204
        );
        let remaining_items = event_lab_checklist_items::Entity::find()
            .filter(event_lab_checklist_items::Column::EventId.eq(pub_row.id))
            .count(&ctx.db)
            .await
            .unwrap();
        let remaining_prog = event_lab_checklist_progress::Entity::find()
            .filter(event_lab_checklist_progress::Column::EventId.eq(pub_row.id))
            .count(&ctx.db)
            .await
            .unwrap();
        assert_eq!(remaining_items, 0);
        assert_eq!(remaining_prog, 0);
        let _ = (events::Entity, lab_checklist_templates::Entity, att2_tok);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn lab_checklists_completed_event_locked_not_found_and_rate_limit() {
    let base = boot_test::<App>().await.unwrap();
    let mut ctx = base.app_context.clone();
    let mut settings = (*AppSettings::get(&ctx).unwrap()).clone();
    settings.http_rate_limit.lab_checklist_toggle = BucketRule::new(60, 2);
    let store = SharedStore::default();
    store.insert(Arc::new(settings));
    ctx.shared_store = Arc::new(store);

    let router = App::routes(&ctx)
        .to_router::<App>(ctx.clone(), axum::Router::new())
        .expect("router");
    let router = App::after_routes(router, &ctx).await.expect("after_routes");
    let server = TestServer::builder()
        .mock_transport()
        .build(router)
        .expect("server");

    let admin = create_admin(&ctx, "lab-rl-admin@example.test").await;
    let att = create_user(&ctx, "lab-rl-att@example.test", TEST_PASSWORD, true).await;
    let admin_tok = login(&server, &admin.email, TEST_PASSWORD).await;
    let att_tok = login(&server, &att.email, TEST_PASSWORD).await;

    let pub_pid = insert_event(
        &ctx,
        admin.id,
        EventStatus::Published.as_str(),
        &[
            ("starts_at", "now() + interval '3 days'"),
            ("ends_at", "now() + interval '4 days'"),
            ("capacity", "10"),
        ],
    )
    .await;

    let reg = server
        .post(&format!("/api/v1/events/{pub_pid}/registrations"))
        .with_session(&att_tok)
        .json(&json!({ "reason": "Testing toggle lock and rate limits." }))
        .await;
    assert_eq!(reg.status_code(), 201);
    let reg_id = reg.json::<Value>()["id"].as_str().unwrap().to_string();
    assert_eq!(
        server
            .post(&format!("/api/v1/admin/registrations/{reg_id}/approve"))
            .with_session(&admin_tok)
            .json(&json!({}))
            .await
            .status_code(),
        200
    );

    let created = server
        .put(&format!("/api/v1/admin/events/{pub_pid}/lab-checklist"))
        .with_session(&admin_tok)
        .json(&json!({
            "items": [{ "title": "Prepare sandbox account", "category": "aws_account", "is_required": true }]
        }))
        .await;
    assert_eq!(created.status_code(), 200);
    let item_id = created.json::<Value>()["readiness"]["items"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();

    // Missing item returns 404 lab_checklist_item_not_found.
    let missing = server
        .put(&format!(
            "/api/v1/events/{pub_pid}/lab-checklist/items/{}/progress",
            Uuid::new_v4()
        ))
        .with_session(&att_tok)
        .json(&json!({ "completed": true }))
        .await;
    assert_eq!(missing.status_code(), 404);
    assert_eq!(
        missing.json::<Value>()["error"],
        "lab_checklist_item_not_found"
    );

    // Reset bucket after the 404 probe so the burst = 2 test starts fresh.
    ctx.db
        .execute_raw(Statement::from_string(
            sea_orm::DbBackend::Postgres,
            "TRUNCATE TABLE http_rate_limits",
        ))
        .await
        .unwrap();

    // Burst limit = 2 -> 3rd rapid toggle gets 429 rate_limited + Retry-After.
    for completed in [true, false] {
        assert_eq!(
            server
                .put(&format!(
                    "/api/v1/events/{pub_pid}/lab-checklist/items/{item_id}/progress"
                ))
                .with_session(&att_tok)
                .json(&json!({ "completed": completed }))
                .await
                .status_code(),
            200
        );
    }
    let limited = server
        .put(&format!(
            "/api/v1/events/{pub_pid}/lab-checklist/items/{item_id}/progress"
        ))
        .with_session(&att_tok)
        .json(&json!({ "completed": true }))
        .await;
    assert_eq!(limited.status_code(), 429);
    assert!(limited.maybe_header(header::RETRY_AFTER).is_some());

    // Mark event completed -> participant GET sees can_track_progress = false and PUT returns 409 lab_checklist_locked.
    let pub_ev = event_row(&ctx, &pub_pid).await;
    ctx.db
        .execute_raw(Statement::from_sql_and_values(
            sea_orm::DbBackend::Postgres,
            "UPDATE events
                SET status = 'completed',
                    starts_at = now() - interval '2 days',
                    ends_at = now() - interval '1 day',
                    completed_at = now() - interval '1 day'
              WHERE id = $1",
            [pub_ev.id.into()],
        ))
        .await
        .unwrap();

    // Reset user bucket so toggle check hits lock logic cleanly.
    ctx.db
        .execute_raw(Statement::from_string(
            sea_orm::DbBackend::Postgres,
            "TRUNCATE TABLE http_rate_limits",
        ))
        .await
        .unwrap();

    let completed_get = server
        .get(&format!("/api/v1/events/{pub_pid}/lab-checklist"))
        .with_session(&att_tok)
        .await;
    assert_eq!(completed_get.status_code(), 200);
    assert_eq!(completed_get.json::<Value>()["can_track_progress"], false);

    let locked_put = server
        .put(&format!(
            "/api/v1/events/{pub_pid}/lab-checklist/items/{item_id}/progress"
        ))
        .with_session(&att_tok)
        .json(&json!({ "completed": true }))
        .await;
    assert_eq!(locked_put.status_code(), 409);
    assert_eq!(locked_put.json::<Value>()["error"], "lab_checklist_locked");
}
