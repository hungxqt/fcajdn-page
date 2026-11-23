//! Integration tests for Finding 11:
//! - `API-101`: `GET /api/v1/admin/ops/health`
//! - `API-102`: `GET /api/v1/admin/audit-logs`

use axum::http::header;
use chrono::{Duration, SecondsFormat, Utc};
use event_platform::app::App;
use loco_rs::testing::prelude::*;
use sea_orm::ConnectionTrait;
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

use crate::support::{
    create_admin, create_user, execute, insert_event, login, outbox_insert_sql, row, TEST_PASSWORD,
};

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

fn pct_encode(s: &str) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(s.len());
    for b in s.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(*b as char);
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

#[tokio::test]
#[serial]
async fn api96_ops_health_requires_admin_and_reports_clean_then_threshold_breaches() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "ops-admin@example.test").await;
        let admin_token = login(&request, &admin.email, TEST_PASSWORD).await;
        let member = create_user(&ctx, "ops-member@example.test", TEST_PASSWORD, true).await;
        let member_token = login(&request, &member.email, TEST_PASSWORD).await;

        let anon = request.get("/api/v1/admin/ops/health").await;
        assert_eq!(anon.status_code(), 401);

        let forbidden = request
            .get("/api/v1/admin/ops/health")
            .authorization_bearer(&member_token)
            .await;
        assert_eq!(forbidden.status_code(), 403);

        // Baseline healthy snapshot returns 200 OK + Cache-Control: no-store.
        let clean = request
            .get("/api/v1/admin/ops/health")
            .authorization_bearer(&admin_token)
            .await;
        assert_eq!(clean.status_code(), 200, "{}", clean.text());
        assert_eq!(
            clean.header(header::CACHE_CONTROL).to_str().unwrap(),
            "no-store"
        );
        let body = json_body(&clean.text());
        assert_eq!(body["healthy"], true, "{body}");
        assert_eq!(body["breaches"], json!([]));
        assert!(body["generated_at"].as_str().is_some());
        assert!(body["outbox"].is_object());
        assert!(body["email_notifications"].is_object());
        assert!(body["queue"].is_object());
        assert!(body["invariants"].is_object());
        assert!(body["storage_cleanup"].is_object());
        assert!(body["backup"].is_object());
        assert_eq!(body["backup"]["healthy"], true);

        // Inject a stale outbox row and a stale pending event banner -> STILL 200 OK, healthy=false.
        ctx.db
            .execute_unprepared(&outbox_insert_sql(
                1,
                &[("created_at", "now() - interval '15 minutes'")],
            ))
            .await
            .unwrap();

        let ev_pid = insert_event(&ctx, admin.id, "draft", &[]).await;
        let ev = row(&ctx, &ev_pid).await;
        execute(
            &ctx,
            "INSERT INTO event_banners (pid, event_id, event_pid, uploaded_by, attempt_id, object_key, status, base_version, content_type, size_bytes, width, height, sha256, upload_expires_at)
             VALUES ($1, $2, $3, $4, $5, $6, 'pending', 0, 'image/webp', 128, 640, 360, $7, now() - interval '30 minutes')",
            vec![
                Uuid::new_v4().into(),
                ev.id.into(),
                ev.pid.into(),
                admin.id.into(),
                Uuid::new_v4().into(),
                format!("event-banners/{}/stale.webp", ev.pid).into(),
                "a".repeat(64).into(),
            ],
        )
        .await;

        let degraded = request
            .get("/api/v1/admin/ops/health")
            .authorization_bearer(&admin_token)
            .await;
        assert_eq!(degraded.status_code(), 200, "{}", degraded.text());
        assert_eq!(
            degraded.header(header::CACHE_CONTROL).to_str().unwrap(),
            "no-store"
        );
        let dbody = json_body(&degraded.text());
        assert_eq!(dbody["healthy"], false, "{dbody}");
        let breaches: Vec<&str> = dbody["breaches"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|v| v.as_str())
            .collect();
        assert!(
            breaches.contains(&"outbox_oldest_unfinished_gt_600s"),
            "{breaches:?}"
        );
        assert!(
            breaches.contains(&"event_banners_stale_pending_gt_0"),
            "{breaches:?}"
        );
        assert_eq!(dbody["storage_cleanup"]["event_banners_stale_pending"], 1);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn api97_audit_logs_enforce_admin_record_actions_filter_and_resolve_deleted_targets() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "audit-admin@example.test").await;
        let admin_token = login(&request, &admin.email, TEST_PASSWORD).await;
        let member = create_user(&ctx, "audit-member@example.test", TEST_PASSWORD, true).await;
        let member_token = login(&request, &member.email, TEST_PASSWORD).await;
        let unverified =
            create_user(&ctx, "audit-unverified@example.test", TEST_PASSWORD, false).await;

        // Access control: 401 anonymous, 403 member.
        assert_eq!(
            request.get("/api/v1/admin/audit-logs").await.status_code(),
            401
        );
        assert_eq!(
            request
                .get("/api/v1/admin/audit-logs")
                .authorization_bearer(&member_token)
                .await
                .status_code(),
            403
        );

        // Validation errors on invalid query filters.
        let bad_action = request
            .get("/api/v1/admin/audit-logs?action=unknown.action")
            .authorization_bearer(&admin_token)
            .await;
        assert_eq!(bad_action.status_code(), 400, "{}", bad_action.text());

        let bad_target_type = request
            .get("/api/v1/admin/audit-logs?target_type=bogus")
            .authorization_bearer(&admin_token)
            .await;
        assert_eq!(bad_target_type.status_code(), 400, "{}", bad_target_type.text());

        let future_from = (Utc::now() + Duration::hours(2)).to_rfc3339_opts(SecondsFormat::Secs, true);
        let past_to = (Utc::now() - Duration::hours(2)).to_rfc3339_opts(SecondsFormat::Secs, true);
        let bad_range = request
            .get(&format!(
                "/api/v1/admin/audit-logs?from={}&to={}",
                pct_encode(&future_from),
                pct_encode(&past_to)
            ))
            .authorization_bearer(&admin_token)
            .await;
        assert_eq!(bad_range.status_code(), 400, "{}", bad_range.text());

        // Trigger real audited admin mutations across users and events.
        let pub_ev = insert_event(
            &ctx,
            admin.id,
            "draft",
            &[("title", "'Audit Published Event'")],
        )
        .await;
        let del_ev = insert_event(
            &ctx,
            admin.id,
            "draft",
            &[("title", "'Audit Deleted Draft'")],
        )
        .await;

        let r_pub = request
            .post(&format!("/api/v1/admin/events/{pub_ev}/publish"))
            .authorization_bearer(&admin_token)
            .await;
        assert_eq!(r_pub.status_code(), 200, "{}", r_pub.text());

        let r_can = request
            .post(&format!("/api/v1/admin/events/{pub_ev}/cancel"))
            .authorization_bearer(&admin_token)
            .json(&json!({ "reason": "Venue maintenance" }))
            .await;
        assert_eq!(r_can.status_code(), 200, "{}", r_can.text());

        let r_del = request
            .delete(&format!("/api/v1/admin/events/{del_ev}"))
            .authorization_bearer(&admin_token)
            .await;
        assert_eq!(r_del.status_code(), 204, "{}", r_del.text());

        let r_susp = request
            .post(&format!("/api/v1/admin/users/{}/suspend", member.pid))
            .authorization_bearer(&admin_token)
            .json(&json!({ "reason": "Policy review" }))
            .await;
        assert_eq!(r_susp.status_code(), 200, "{}", r_susp.text());

        let r_react = request
            .post(&format!("/api/v1/admin/users/{}/reactivate", member.pid))
            .authorization_bearer(&admin_token)
            .json(&json!({ "reason": "Cleared review" }))
            .await;
        assert_eq!(r_react.status_code(), 200, "{}", r_react.text());

        let r_role = request
            .patch(&format!("/api/v1/admin/users/{}/role", member.pid))
            .authorization_bearer(&admin_token)
            .json(&json!({ "role": "admin" }))
            .await;
        assert_eq!(r_role.status_code(), 200, "{}", r_role.text());

        let r_verify = request
            .post(&format!(
                "/api/v1/admin/users/{}/verify-account",
                unverified.pid
            ))
            .authorization_bearer(&admin_token)
            .json(&json!({ "confirm": true, "reason": "Verified in person" }))
            .await;
        assert_eq!(r_verify.status_code(), 200, "{}", r_verify.text());

        // Unfiltered listing has Cache-Control: no-store and all 7 entries.
        let list = request
            .get("/api/v1/admin/audit-logs?page_size=50")
            .authorization_bearer(&admin_token)
            .await;
        assert_eq!(list.status_code(), 200, "{}", list.text());
        assert_eq!(
            list.header(header::CACHE_CONTROL).to_str().unwrap(),
            "no-store"
        );
        let lbody = json_body(&list.text());
        let rows = lbody["data"].as_array().unwrap();
        assert!(rows.len() >= 7, "{lbody}");

        let actions: Vec<&str> = rows
            .iter()
            .filter_map(|r| r["action"].as_str())
            .collect();
        for expected in [
            "event.published",
            "event.cancelled",
            "event.draft_deleted",
            "user.suspended",
            "user.reactivated",
            "user.role_changed",
            "user.verified_by_admin",
        ] {
            assert!(actions.contains(&expected), "missing {expected} in {actions:?}");
        }

        // Deleted draft target resolves `target.exists = false` and falls back to snapshot title.
        let deleted_q = request
            .get(&format!(
                "/api/v1/admin/audit-logs?action=event.draft_deleted&target_id={del_ev}"
            ))
            .authorization_bearer(&admin_token)
            .await;
        assert_eq!(deleted_q.status_code(), 200, "{}", deleted_q.text());
        let drows = json_body(&deleted_q.text())["data"].as_array().unwrap().clone();
        assert_eq!(drows.len(), 1, "{drows:?}");
        assert_eq!(drows[0]["target"]["type"], "event");
        assert_eq!(drows[0]["target"]["id"], del_ev);
        assert_eq!(drows[0]["target"]["exists"], false);
        assert_eq!(drows[0]["target"]["display_name"], "Audit Deleted Draft");
        assert_eq!(drows[0]["actor"]["id"], admin.pid.to_string());

        // Compound filter for user.suspended by actor + target_type + target_id + time window.
        let win_from = (Utc::now() - Duration::minutes(10)).to_rfc3339_opts(SecondsFormat::Secs, true);
        let win_to = (Utc::now() + Duration::minutes(10)).to_rfc3339_opts(SecondsFormat::Secs, true);
        let user_q = request
            .get(&format!(
                "/api/v1/admin/audit-logs?action=user.suspended&target_type=user&target_id={}&actor_id={}&from={}&to={}",
                member.pid,
                admin.pid,
                pct_encode(&win_from),
                pct_encode(&win_to),
            ))
            .authorization_bearer(&admin_token)
            .await;
        assert_eq!(user_q.status_code(), 200, "{}", user_q.text());
        let urows = json_body(&user_q.text())["data"].as_array().unwrap().clone();
        assert_eq!(urows.len(), 1, "{urows:?}");
        assert_eq!(urows[0]["target"]["exists"], true);
        assert_eq!(urows[0]["metadata"]["reason"], "Policy review");

        // Future window returns empty list.
        let empty_q = request
            .get(&format!(
                "/api/v1/admin/audit-logs?from={}",
                pct_encode(&future_from)
            ))
            .authorization_bearer(&admin_token)
            .await;
        assert_eq!(empty_q.status_code(), 200);
        assert_eq!(json_body(&empty_q.text())["data"], json!([]));

        // Keyset cursor pagination on API-102 visits every entry without duplicates and skips COUNT(*).
        let first_cursor_page = json_body(
            &request
                .get("/api/v1/admin/audit-logs?page_size=3")
                .authorization_bearer(&admin_token)
                .await
                .text(),
        );
        let cur1 = first_cursor_page["next_cursor"]
            .as_str()
            .expect("page_size=3 with >=7 rows returns next_cursor");
        let second_cursor_page = json_body(
            &request
                .get(&format!("/api/v1/admin/audit-logs?page_size=3&cursor={cur1}"))
                .authorization_bearer(&admin_token)
                .await
                .text(),
        );
        assert_eq!(second_cursor_page["data"].as_array().unwrap().len(), 3);
        assert_eq!(second_cursor_page["meta"]["has_more"], true);
        assert!(second_cursor_page["meta"].get("total_items").is_none());

        // Cross-endpoint cursor rejection on API-102.
        let bad_cur = request
            .get("/api/v1/admin/audit-logs?cursor=bad")
            .authorization_bearer(&admin_token)
            .await;
        assert_eq!(bad_cur.status_code(), 400);
        assert_eq!(
            json_body(&bad_cur.text())["errors"]["cursor"][0]["code"],
            "invalid_cursor"
        );
    })
    .await;
}
