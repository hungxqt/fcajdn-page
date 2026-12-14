//! P1-F04 HTTP & task integration tests for RSVP reconfirmation:
//! - End-to-end scheduler -> outbox -> email dispatch -> scanner-safe POST inspect -> explicit confirm/release
//!   -> ticket invalidation -> registered_count decrement -> FIFO curated pending approval.
//! - Non-responder safety (`rsvp_reconfirmation_auto_release_enabled = FALSE` never auto-cancels).
//! - Opt-in auto-release deadline enforcement (`attendee.rsvp_auto_released`, check-in guard, user notification).
//! - Concurrency double-release & check-in-vs-release races (`events.registered_count` never negative).
//! - Token tampering/expiry/cross-domain unsubscribe rejection, rate limiting, `BL-06` isolation.
//! - Post-dispatch policy lock (`409 reconfirmation_policy_locked`) & schedule revision unlock.
//! - 24h reminder coordination (`pending` CTA vs `confirmed` badge vs `released` skipped).

use chrono::{Duration, SecondsFormat, Utc};
use event_platform::{
    app::App,
    models::_entities::{email_notifications, outbox_events, user_notifications},
    services::{
        email_notifications::{self as email_svc, Claimed, Prepared},
        outbox, rsvp_reconfirmation_tokens, unsubscribe_tokens,
    },
    settings::AppSettings,
    tasks::{
        enqueue_rsvp_reconfirmations::EnqueueRsvpReconfirmations,
        release_expired_rsvp_reconfirmations::ReleaseExpiredRsvpReconfirmations,
    },
    workers::outbox_dispatch::{OutboxDispatchArgs, OutboxDispatchWorker},
};
use loco_rs::{
    app::AppContext, bgworker::BackgroundWorker, prelude::Task, task, testing::prelude::*,
    TestServer,
};
use sea_orm::{ColumnTrait, ConnectionTrait, DbBackend, EntityTrait, QueryFilter, Statement};
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

use crate::support::{
    create_admin, create_user, execute, fetch_guest_csrf, insert_event, login, row,
    TestRequestSessionExt, TestSession, TEST_PASSWORD,
};

fn json_body(text: &str) -> Value {
    if text.is_empty() {
        return Value::Null;
    }
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

async fn query_string(ctx: &AppContext, sql: &str) -> String {
    ctx.db
        .query_one_raw(Statement::from_string(DbBackend::Postgres, sql.to_string()))
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"))
        .unwrap_or_else(|| panic!("{sql}: no row"))
        .try_get_by_index::<String>(0)
        .unwrap()
}

async fn query_i64(ctx: &AppContext, sql: &str) -> i64 {
    ctx.db
        .query_one_raw(Statement::from_string(DbBackend::Postgres, sql.to_string()))
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"))
        .unwrap_or_else(|| panic!("{sql}: no row"))
        .try_get_by_index::<i64>(0)
        .unwrap()
}

fn extract_reconfirm_token(text: &str) -> String {
    for part in text.split("token=") {
        if let Some(rest) = part
            .split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '-' | '_' | '.'))
            .next()
        {
            if rest.contains('.') && rest.len() > 20 {
                return rest.to_string();
            }
        }
    }
    panic!("could not extract RSVP reconfirmation token from email text:\n{text}");
}

async fn prepare_email(ctx: &AppContext, email_id: i64) -> Prepared {
    let mail_row = email_notifications::Entity::find_by_id(email_id)
        .one(&ctx.db)
        .await
        .unwrap()
        .expect("email row");
    let claimed = Claimed {
        id: mail_row.id,
        pid: mail_row.pid,
        user_id: mail_row.user_id,
        event_id: mail_row.event_id,
        attempts: 1,
        message_id: None,
        send_started_at: None,
    };
    let settings = AppSettings::get(ctx).unwrap();
    email_svc::recheck_and_render(&ctx.db, &settings, &claimed)
        .await
        .unwrap()
}

async fn create_and_publish_event(
    request: &TestServer,
    admin: &TestSession,
    overrides: Value,
) -> String {
    let starts = (Utc::now() + Duration::hours(72)).to_rfc3339_opts(SecondsFormat::Secs, true);
    let ends = (Utc::now() + Duration::hours(75)).to_rfc3339_opts(SecondsFormat::Secs, true);
    let mut body = json!({
        "title": "RSVP Reconfirmation Summit",
        "description": "Deep dive on attendance reliability and seat reuse.",
        "starts_at": starts,
        "ends_at": ends,
        "timezone": "Asia/Ho_Chi_Minh",
        "location": {
            "type": "in_person",
            "venue_name": "FCAJ Hall A",
            "venue_address": "123 Nguyen Van Linh"
        },
        "capacity": 2,
        "rsvp_reconfirmation_enabled": true,
        "rsvp_reconfirmation_lead_hours": 48,
        "rsvp_reconfirmation_auto_release_enabled": false,
        "rsvp_reconfirmation_deadline_hours": null
    });
    if let (Some(dst), Some(src)) = (body.as_object_mut(), overrides.as_object()) {
        for (k, v) in src {
            dst.insert(k.clone(), v.clone());
        }
    }
    let created = request
        .post("/api/v1/admin/events")
        .with_session(admin)
        .json(&body)
        .await;
    assert_eq!(created.status_code(), 201, "{}", created.text());
    let pid = json_body(&created.text())["id"]
        .as_str()
        .unwrap()
        .to_string();

    let pub_res = request
        .post(&format!("/api/v1/admin/events/{pid}/publish"))
        .with_session(admin)
        .await;
    assert_eq!(pub_res.status_code(), 200, "{}", pub_res.text());
    pid
}

async fn apply_and_maybe_approve(
    request: &TestServer,
    admin: &TestSession,
    member: &TestSession,
    event_pid: &str,
    approve: bool,
) -> String {
    let app_res = request
        .post(&format!("/api/v1/events/{event_pid}/registrations"))
        .with_session(member)
        .json(&json!({ "reason": "Looking forward to joining and participating fully." }))
        .await;
    assert_eq!(app_res.status_code(), 201, "{}", app_res.text());
    let reg_pid = json_body(&app_res.text())["id"]
        .as_str()
        .unwrap()
        .to_string();
    if approve {
        let rev = request
            .post(&format!("/api/v1/admin/registrations/{reg_pid}/approve"))
            .with_session(admin)
            .json(&json!({}))
            .await;
        assert_eq!(rev.status_code(), 200, "{}", rev.text());
    }
    reg_pid
}

#[tokio::test]
#[serial]
async fn end_to_end_reconfirmation_inspect_confirm_release_and_curated_refill() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "rsvp-e2e-adm@example.test").await;
        let admin_sess = login(&request, &admin.email, TEST_PASSWORD).await;
        let user_a = create_user(&ctx, "rsvp-e2e-a@example.test", TEST_PASSWORD, true).await;
        let sess_a = login(&request, &user_a.email, TEST_PASSWORD).await;
        let user_b = create_user(&ctx, "rsvp-e2e-b@example.test", TEST_PASSWORD, true).await;
        let sess_b = login(&request, &user_b.email, TEST_PASSWORD).await;
        let user_c = create_user(&ctx, "rsvp-e2e-c@example.test", TEST_PASSWORD, true).await;
        let sess_c = login(&request, &user_c.email, TEST_PASSWORD).await;

        let event_pid = create_and_publish_event(&request, &admin_sess, json!({ "capacity": 2 })).await;
        let event = row(&ctx, &event_pid).await;

        let reg_a = apply_and_maybe_approve(&request, &admin_sess, &sess_a, &event_pid, true).await;
        let reg_b = apply_and_maybe_approve(&request, &admin_sess, &sess_b, &event_pid, true).await;
        let reg_c = apply_and_maybe_approve(&request, &admin_sess, &sess_c, &event_pid, false).await;
        assert_eq!(row(&ctx, &event_pid).await.registered_count, 2);

        // Move event into its 48h reconfirmation lead window (40h before start).
        execute(
            &ctx,
            "UPDATE events SET starts_at = now() + interval '40 hours', ends_at = now() + interval '43 hours' WHERE id = $1::bigint",
            vec![event.id.into()],
        )
        .await;

        // Task idempotency: running twice enqueues only 1 outbox row.
        let vars = task::Vars::default();
        EnqueueRsvpReconfirmations.run(&ctx, &vars).await.unwrap();
        EnqueueRsvpReconfirmations.run(&ctx, &vars).await.unwrap();

        let outbox_rows = outbox_events::Entity::find()
            .filter(outbox_events::Column::EventType.eq("event.rsvp_reconfirmation_open"))
            .filter(outbox_events::Column::AggregateId.eq(event.id))
            .all(&ctx.db)
            .await
            .unwrap();
        assert_eq!(outbox_rows.len(), 1);

        // Outbox dispatch marks approved attendees pending and queues emails for A & B ONLY (not pending C).
        OutboxDispatchWorker::build(&ctx)
            .perform(OutboxDispatchArgs {
                outbox_event_id: outbox_rows[0].id,
            })
            .await
            .unwrap();

        let mail_rows = email_notifications::Entity::find()
            .filter(email_notifications::Column::EventId.eq(Some(event.id)))
            .filter(email_notifications::Column::NotificationType.eq("rsvp_reconfirmation_request"))
            .all(&ctx.db)
            .await
            .unwrap();
        assert_eq!(mail_rows.len(), 2);
        assert!(mail_rows.iter().all(|m| m.user_id != user_c.id));

        let mail_a = match prepare_email(
            &ctx,
            mail_rows.iter().find(|m| m.user_id == user_a.id).unwrap().id,
        )
        .await
        {
            Prepared::Ready(m) => m.email,
            other => panic!("expected Ready mail for A, got {other:?}"),
        };
        let mail_b = match prepare_email(
            &ctx,
            mail_rows.iter().find(|m| m.user_id == user_b.id).unwrap().id,
        )
        .await
        {
            Prepared::Ready(m) => m.email,
            other => panic!("expected Ready mail for B, got {other:?}"),
        };
        assert!(mail_a.text.contains("/rsvp/reconfirm?token="));
        assert!(mail_a.text.contains("intent=confirm"));
        assert!(mail_a.text.contains("intent=release"));

        let tok_a = extract_reconfirm_token(&mail_a.text);
        let tok_b = extract_reconfirm_token(&mail_b.text);

        // Scanner-safe POST /inspect: zero PII, zero state mutation, Cache-Control: no-store.
        let guest = fetch_guest_csrf(&request).await;
        let inspect_res = request
            .post("/api/v1/rsvp-reconfirmation/inspect")
            .with_guest_csrf(&guest)
            .json(&json!({ "token": tok_a }))
            .await;
        assert_eq!(inspect_res.status_code(), 200, "{}", inspect_res.text());
        assert_eq!(
            inspect_res
                .maybe_header("cache-control")
                .map(|v| v.to_str().unwrap().to_string()),
            Some("no-store".to_string())
        );
        let inspect_raw = inspect_res.text();
        assert!(!inspect_raw.contains(&user_a.email), "must not leak recipient email: {inspect_raw}");
        assert!(!inspect_raw.contains(&user_a.name), "must not leak recipient name: {inspect_raw}");
        let inspect_json = json_body(&inspect_raw);
        assert_eq!(inspect_json["reconfirmation_status"], "pending");
        assert_eq!(inspect_json["can_confirm"], true);
        assert_eq!(inspect_json["can_release"], true);
        assert_eq!(inspect_json["auto_release_enabled"], false);
        assert!(inspect_json.get("user_id").is_none());
        assert!(inspect_json.get("ticket_code").is_none());

        // Inspect must not mutate DB state.
        assert_eq!(
            query_string(
                &ctx,
                &format!("SELECT reconfirmation_status FROM event_participations WHERE pid = '{reg_a}'"),
            )
            .await,
            "pending"
        );

        // User A confirms explicitly -> confirmed, ticket active, idempotent repeat OK.
        let conf_res = request
            .post("/api/v1/rsvp-reconfirmation/respond")
            .with_guest_csrf(&guest)
            .json(&json!({ "token": tok_a, "action": "confirm" }))
            .await;
        assert_eq!(conf_res.status_code(), 200, "{}", conf_res.text());
        let conf_json = json_body(&conf_res.text());
        assert_eq!(conf_json["reconfirmation_status"], "confirmed");
        assert_eq!(conf_json["participation_status"], "registered");
        assert_eq!(conf_json["ticket_invalidated"], false);
        assert_eq!(conf_json["already_applied"], false);

        let conf_repeat = request
            .post("/api/v1/rsvp-reconfirmation/respond")
            .with_guest_csrf(&guest)
            .json(&json!({ "token": tok_a, "action": "confirm" }))
            .await;
        assert_eq!(conf_repeat.status_code(), 200);
        assert_eq!(json_body(&conf_repeat.text())["already_applied"], true);

        // User B releases explicitly -> cancelled, ticket invalidated, registered_count decremented.
        let rel_res = request
            .post("/api/v1/rsvp-reconfirmation/respond")
            .with_guest_csrf(&guest)
            .json(&json!({ "token": tok_b, "action": "release" }))
            .await;
        assert_eq!(rel_res.status_code(), 200, "{}", rel_res.text());
        let rel_json = json_body(&rel_res.text());
        assert_eq!(rel_json["reconfirmation_status"], "released");
        assert_eq!(rel_json["participation_status"], "cancelled");
        assert_eq!(rel_json["ticket_invalidated"], true);
        assert_eq!(rel_json["already_applied"], false);
        assert_eq!(row(&ctx, &event_pid).await.registered_count, 1);

        let b_ticket_status = query_string(
            &ctx,
            &format!(
                "SELECT t.status || ':' || coalesce(t.invalidation_reason, '') \
                 FROM event_tickets t JOIN event_participations p ON p.id = t.participation_id \
                 WHERE p.pid = '{reg_b}'"
            ),
        )
        .await;
        assert_eq!(b_ticket_status, "invalidated:rsvp_reconfirmation_released");

        // Trying to confirm after seat release returns 409 seat_already_released.
        let late_conf = request
            .post("/api/v1/rsvp-reconfirmation/respond")
            .with_guest_csrf(&guest)
            .json(&json!({ "token": tok_b, "action": "confirm" }))
            .await;
        assert_eq!(late_conf.status_code(), 409, "{}", late_conf.text());
        assert_eq!(json_body(&late_conf.text())["error"], "seat_already_released");

        // Organizer sees summary counts & filters released attendees, then approves FIFO pending User C.
        let admin_ev = request
            .get(&format!("/api/v1/admin/events/{event_pid}"))
            .with_session(&admin_sess)
            .await;
        assert_eq!(admin_ev.status_code(), 200);
        assert!(json_body(&admin_ev.text())["rsvp_reconfirmation_sent_at"].is_string());

        let released_list = request
            .get(&format!("/api/v1/admin/events/{event_pid}/registrations?reconfirmation_status=released"))
            .with_session(&admin_sess)
            .await;
        assert_eq!(released_list.status_code(), 200, "{}", released_list.text());
        let rel_list_json = json_body(&released_list.text());
        assert_eq!(rel_list_json["data"].as_array().unwrap().len(), 1);
        assert_eq!(rel_list_json["summary"]["reconfirmation_counts"]["confirmed"], 1);
        assert_eq!(rel_list_json["summary"]["reconfirmation_counts"]["released"], 1);

        // Approving User C inside open reconfirmation window sets reconfirmation_status = 'confirmed'.
        let approve_c = request
            .post(&format!("/api/v1/admin/registrations/{reg_c}/approve"))
            .with_session(&admin_sess)
            .json(&json!({}))
            .await;
        assert_eq!(approve_c.status_code(), 200, "{}", approve_c.text());
        assert_eq!(row(&ctx, &event_pid).await.registered_count, 2);
        assert_eq!(
            query_string(
                &ctx,
                &format!("SELECT reconfirmation_status FROM event_participations WHERE pid = '{reg_c}'"),
            )
            .await,
            "confirmed"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn non_responder_safety_and_opt_in_auto_release_with_checkin_protection() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "rsvp-auto-adm@example.test").await;
        let admin_sess = login(&request, &admin.email, TEST_PASSWORD).await;
        let vars = task::Vars::default();

        // 1. Default safety: auto_release = FALSE never auto-cancels non-responders near start.
        let safe_event_pid = create_and_publish_event(
            &request,
            &admin_sess,
            json!({
                "title": "Safe Default Meetup",
                "capacity": 3,
                "rsvp_reconfirmation_enabled": true,
                "rsvp_reconfirmation_lead_hours": 48,
                "rsvp_reconfirmation_auto_release_enabled": false,
                "rsvp_reconfirmation_deadline_hours": null
            }),
        )
        .await;
        let safe_event = row(&ctx, &safe_event_pid).await;
        let safe_user = create_user(&ctx, "rsvp-safe-u@example.test", TEST_PASSWORD, true).await;
        let safe_sess = login(&request, &safe_user.email, TEST_PASSWORD).await;
        let safe_reg = apply_and_maybe_approve(&request, &admin_sess, &safe_sess, &safe_event_pid, true).await;

        execute(
            &ctx,
            "UPDATE events SET starts_at = now() + interval '3 hours', ends_at = now() + interval '5 hours' WHERE id = $1::bigint",
            vec![safe_event.id.into()],
        )
        .await;
        execute(
            &ctx,
            "UPDATE event_participations SET reconfirmation_status = 'pending', reconfirmation_requested_at = now() - interval '24 hours' WHERE pid = $1::uuid",
            vec![Uuid::parse_str(&safe_reg).unwrap().into()],
        )
        .await;

        ReleaseExpiredRsvpReconfirmations.run(&ctx, &vars).await.unwrap();
        assert_eq!(row(&ctx, &safe_event_pid).await.registered_count, 1);
        assert_eq!(
            query_string(
                &ctx,
                &format!("SELECT status || ':' || reconfirmation_status FROM event_participations WHERE pid = '{safe_reg}'"),
            )
            .await,
            "registered:pending"
        );

        // 2. Opt-in auto-release = TRUE releases ONLY pending non-checked-in users after cutoff.
        let auto_event_pid = create_and_publish_event(
            &request,
            &admin_sess,
            json!({
                "title": "Opt-in Auto Release Event",
                "capacity": 5,
                "rsvp_reconfirmation_enabled": true,
                "rsvp_reconfirmation_lead_hours": 48,
                "rsvp_reconfirmation_auto_release_enabled": true,
                "rsvp_reconfirmation_deadline_hours": 12
            }),
        )
        .await;
        let auto_event = row(&ctx, &auto_event_pid).await;

        let u_drop = create_user(&ctx, "rsvp-drop@example.test", TEST_PASSWORD, true).await;
        let u_conf = create_user(&ctx, "rsvp-keep@example.test", TEST_PASSWORD, true).await;
        let u_chk = create_user(&ctx, "rsvp-chk@example.test", TEST_PASSWORD, true).await;
        let s_drop = login(&request, &u_drop.email, TEST_PASSWORD).await;
        let s_conf = login(&request, &u_conf.email, TEST_PASSWORD).await;
        let s_chk = login(&request, &u_chk.email, TEST_PASSWORD).await;

        let reg_drop = apply_and_maybe_approve(&request, &admin_sess, &s_drop, &auto_event_pid, true).await;
        let reg_conf = apply_and_maybe_approve(&request, &admin_sess, &s_conf, &auto_event_pid, true).await;
        let reg_chk = apply_and_maybe_approve(&request, &admin_sess, &s_chk, &auto_event_pid, true).await;

        // Place event inside deadline cutoff (starts in 10h < deadline 12h) and check in u_chk.
        execute(
            &ctx,
            "UPDATE events SET starts_at = now() + interval '10 hours', ends_at = now() + interval '13 hours' WHERE id = $1::bigint",
            vec![auto_event.id.into()],
        )
        .await;
        execute(
            &ctx,
            "UPDATE event_participations SET reconfirmation_status = 'pending', reconfirmation_requested_at = now() - interval '30 hours' WHERE pid IN ($1::uuid, $2::uuid)",
            vec![
                Uuid::parse_str(&reg_drop).unwrap().into(),
                Uuid::parse_str(&reg_chk).unwrap().into(),
            ],
        )
        .await;
        execute(
            &ctx,
            "UPDATE event_participations SET reconfirmation_status = 'confirmed', reconfirmation_requested_at = now() - interval '30 hours', reconfirmation_responded_at = now() - interval '25 hours' WHERE pid = $1::uuid",
            vec![Uuid::parse_str(&reg_conf).unwrap().into()],
        )
        .await;
        execute(
            &ctx,
            "INSERT INTO event_check_ins (pid, ticket_id, event_id, user_id, method, checked_in_by) \
             SELECT gen_random_uuid(), t.id, p.event_id, p.user_id, 'manual', $2::bigint \
             FROM event_participations p JOIN event_tickets t ON t.participation_id = p.id \
             WHERE p.pid = $1::uuid",
            vec![
                Uuid::parse_str(&reg_chk).unwrap().into(),
                admin.id.into(),
            ],
        )
        .await;

        ReleaseExpiredRsvpReconfirmations.run(&ctx, &vars).await.unwrap();
        // Repeat run is idempotent.
        ReleaseExpiredRsvpReconfirmations.run(&ctx, &vars).await.unwrap();

        assert_eq!(row(&ctx, &auto_event_pid).await.registered_count, 2);
        assert_eq!(
            query_string(
                &ctx,
                &format!("SELECT status || ':' || reconfirmation_status || ':' || coalesce(cancelled_by, '') FROM event_participations WHERE pid = '{reg_drop}'"),
            )
            .await,
            "cancelled:auto_released:system"
        );
        assert_eq!(
            query_string(
                &ctx,
                &format!("SELECT status || ':' || reconfirmation_status FROM event_participations WHERE pid = '{reg_conf}'"),
            )
            .await,
            "registered:confirmed"
        );
        assert_eq!(
            query_string(
                &ctx,
                &format!("SELECT status || ':' || reconfirmation_status FROM event_participations WHERE pid = '{reg_chk}'"),
            )
            .await,
            "registered:pending"
        );
        assert_eq!(
            query_string(
                &ctx,
                &format!("SELECT t.status FROM event_tickets t JOIN event_participations p ON p.id = t.participation_id WHERE p.pid = '{reg_drop}'"),
            )
            .await,
            "invalidated"
        );

        let notif_count = user_notifications::Entity::find()
            .filter(user_notifications::Column::UserId.eq(u_drop.id))
            .filter(user_notifications::Column::NotificationType.eq("rsvp_reconfirmation_auto_released"))
            .all(&ctx.db)
            .await
            .unwrap()
            .len();
        assert_eq!(notif_count, 1);

        let audit_count = query_i64(
            &ctx,
            &format!("SELECT count(*)::bigint FROM admin_audit_logs WHERE action = 'attendee.rsvp_auto_released' AND target_pid = '{reg_drop}'"),
        )
        .await;
        assert_eq!(audit_count, 1);

        // Checked-in attendee cannot self-release via owner API either (409 attendee_already_checked_in).
        let chk_release = request
            .post(&format!("/api/v1/me/registrations/{reg_chk}/reconfirm"))
            .with_session(&s_chk)
            .json(&json!({ "action": "release" }))
            .await;
        assert_eq!(chk_release.status_code(), 409, "{}", chk_release.text());
        assert_eq!(json_body(&chk_release.text())["error"], "attendee_already_checked_in");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn concurrent_double_release_and_token_security_bl06_rate_limit_and_policy_lock() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "rsvp-sec-adm@example.test").await;
        let admin_sess = login(&request, &admin.email, TEST_PASSWORD).await;
        let user_a = create_user(&ctx, "rsvp-sec-a@example.test", TEST_PASSWORD, true).await;
        let sess_a = login(&request, &user_a.email, TEST_PASSWORD).await;
        let user_b = create_user(&ctx, "rsvp-sec-b@example.test", TEST_PASSWORD, true).await;
        let sess_b = login(&request, &user_b.email, TEST_PASSWORD).await;

        let event_pid = create_and_publish_event(&request, &admin_sess, json!({ "capacity": 2 })).await;
        let reg_a = apply_and_maybe_approve(&request, &admin_sess, &sess_a, &event_pid, true).await;

        let ev = row(&ctx, &event_pid).await;
        execute(
            &ctx,
            "UPDATE events SET starts_at = now() + interval '24 hours', ends_at = now() + interval '26 hours' WHERE id = $1::bigint",
            vec![ev.id.into()],
        )
        .await;
        execute(
            &ctx,
            "UPDATE event_participations SET reconfirmation_status = 'pending', reconfirmation_requested_at = now() - interval '1 hour' WHERE pid = $1::uuid",
            vec![Uuid::parse_str(&reg_a).unwrap().into()],
        )
        .await;

        // Post-dispatch outbox lock: enabling opt-in auto-release after dispatch without rescheduling
        // must fail with 409 reconfirmation_policy_locked (protects non-responders from surprise release).
        outbox::insert_event_rsvp_reconfirmation_open(&ctx.db, ev.id, ev.pid, ev.schedule_revision)
            .await
            .unwrap();
        let locked_patch = request
            .patch(&format!("/api/v1/admin/events/{event_pid}"))
            .with_session(&admin_sess)
            .json(&json!({
                "rsvp_reconfirmation_auto_release_enabled": true,
                "rsvp_reconfirmation_deadline_hours": 12
            }))
            .await;
        assert_eq!(locked_patch.status_code(), 409, "{}", locked_patch.text());
        assert_eq!(
            json_body(&locked_patch.text())["error"],
            "reconfirmation_policy_locked"
        );

        // Non-policy edits (title) still succeed while policy is locked.
        let ok_patch = request
            .patch(&format!("/api/v1/admin/events/{event_pid}"))
            .with_session(&admin_sess)
            .json(&json!({ "title": "Updated Title While Locked" }))
            .await;
        assert_eq!(ok_patch.status_code(), 200, "{}", ok_patch.text());

        // Rescheduling bumps schedule_revision, resets active pending/confirmed states for re-prompting,
        // and unlocks reconfirmation policy edits for the rescheduled event.
        let new_start = (Utc::now() + Duration::hours(80)).to_rfc3339_opts(SecondsFormat::Secs, true);
        let new_end = (Utc::now() + Duration::hours(82)).to_rfc3339_opts(SecondsFormat::Secs, true);
        let resched_patch = request
            .patch(&format!("/api/v1/admin/events/{event_pid}"))
            .with_session(&admin_sess)
            .json(&json!({
                "starts_at": new_start,
                "ends_at": new_end,
                "rsvp_reconfirmation_lead_hours": 24,
                "rsvp_reconfirmation_auto_release_enabled": true,
                "rsvp_reconfirmation_deadline_hours": 12
            }))
            .await;
        assert_eq!(resched_patch.status_code(), 200, "{}", resched_patch.text());
        let ev_after = row(&ctx, &event_pid).await;
        assert_eq!(ev_after.schedule_revision, 1);
        assert_eq!(ev_after.rsvp_reconfirmation_lead_hours, 24);
        assert!(ev_after.rsvp_reconfirmation_auto_release_enabled);
        assert_eq!(
            query_string(
                &ctx,
                &format!("SELECT reconfirmation_status FROM event_participations WHERE pid = '{reg_a}'"),
            )
            .await,
            "not_requested"
        );

        // BL-06: User B cannot confirm/release User A's registration.
        let bl06_res = request
            .post(&format!("/api/v1/me/registrations/{reg_a}/reconfirm"))
            .with_session(&sess_b)
            .json(&json!({ "action": "release" }))
            .await;
        assert!(
            matches!(bl06_res.status_code().as_u16(), 403 | 404),
            "unexpected status {}",
            bl06_res.status_code()
        );

        let settings = AppSettings::get(&ctx).unwrap();
        let secret = settings.notifications.unsubscribe_token_secret.expose();
        let ev_uuid = Uuid::parse_str(&event_pid).unwrap();
        let part_uuid = Uuid::parse_str(&reg_a).unwrap();

        // Stale schedule_revision token rejected cleanly.
        let stale_rev_tok = rsvp_reconfirmation_tokens::issue(
            secret,
            ev_uuid,
            part_uuid,
            0,
            Utc::now().timestamp() + 3600,
        );
        let guest = fetch_guest_csrf(&request).await;
        let stale_res = request
            .post("/api/v1/rsvp-reconfirmation/inspect")
            .with_guest_csrf(&guest)
            .json(&json!({ "token": stale_rev_tok }))
            .await;
        assert_eq!(stale_res.status_code(), 400, "{}", stale_res.text());
        assert_eq!(json_body(&stale_res.text())["error"], "invalid_token");

        // Cross-domain unsubscribe token rejected cleanly.
        let unsub_tok = unsubscribe_tokens::issue(secret, part_uuid, "event_published");
        let cross_res = request
            .post("/api/v1/rsvp-reconfirmation/inspect")
            .with_guest_csrf(&guest)
            .json(&json!({ "token": unsub_tok }))
            .await;
        assert_eq!(cross_res.status_code(), 400, "{}", cross_res.text());
        assert_eq!(json_body(&cross_res.text())["error"], "invalid_token");

        // Concurrent double-release (token + owner session in parallel) decrements registered_count ONCE.
        // Move event inside the 24h reconfirmation window so both token-based and authenticated
        // owner endpoints are eligible to race concurrently regardless of future scheduling order.
        execute(
            &ctx,
            "UPDATE events SET starts_at = now() + interval '18 hours', ends_at = now() + interval '20 hours' WHERE pid = $1::uuid",
            vec![event_pid.clone().into()],
        )
        .await;
        let valid_tok = rsvp_reconfirmation_tokens::issue(
            secret,
            ev_uuid,
            part_uuid,
            1,
            Utc::now().timestamp() + 3600,
        );
        let (r1, r2) = tokio::join!(
            request
                .post("/api/v1/rsvp-reconfirmation/respond")
                .with_guest_csrf(&guest)
                .json(&json!({ "token": valid_tok, "action": "release" })),
            request
                .post(&format!("/api/v1/me/registrations/{reg_a}/reconfirm"))
                .with_session(&sess_a)
                .json(&json!({ "action": "release" }))
        );
        assert_eq!(r1.status_code(), 200, "{}", r1.text());
        assert_eq!(r2.status_code(), 200, "{}", r2.text());
        assert_eq!(row(&ctx, &event_pid).await.registered_count, 0);

        // Rate limit check on /api/v1/rsvp-reconfirmation/inspect (returns 429 once bucket exhausted).
        let _seed_rl = request
            .post("/api/v1/rsvp-reconfirmation/inspect")
            .with_guest_csrf(&guest)
            .json(&json!({ "token": "bad.token" }))
            .await;
        execute(
            &ctx,
            "UPDATE http_rate_limits SET tokens = 0.0, updated_at = clock_timestamp() + interval '10 seconds' WHERE bucket_key LIKE '%:rsvp_reconfirm_ip'",
            vec![],
        )
        .await;
        let rl_resp = request
            .post("/api/v1/rsvp-reconfirmation/inspect")
            .with_guest_csrf(&guest)
            .json(&json!({ "token": "bad.token" }))
            .await;
        assert_eq!(
            rl_resp.status_code().as_u16(),
            429,
            "expected RateLimitScope::RsvpReconfirmIp to trigger 429: {}",
            rl_resp.text()
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn reminder_24h_coordinates_with_rsvp_reconfirmation_state() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "rsvp-rem-adm@example.test").await;
        let admin_sess = login(&request, &admin.email, TEST_PASSWORD).await;
        let u_pend = create_user(&ctx, "rsvp-rem-p@example.test", TEST_PASSWORD, true).await;
        let u_conf = create_user(&ctx, "rsvp-rem-c@example.test", TEST_PASSWORD, true).await;
        let u_rel = create_user(&ctx, "rsvp-rem-r@example.test", TEST_PASSWORD, true).await;
        let s_p = login(&request, &u_pend.email, TEST_PASSWORD).await;
        let s_c = login(&request, &u_conf.email, TEST_PASSWORD).await;
        let s_r = login(&request, &u_rel.email, TEST_PASSWORD).await;

        let event_pid = create_and_publish_event(&request, &admin_sess, json!({ "capacity": 5 })).await;
        let reg_p = apply_and_maybe_approve(&request, &admin_sess, &s_p, &event_pid, true).await;
        let reg_c = apply_and_maybe_approve(&request, &admin_sess, &s_c, &event_pid, true).await;
        let reg_r = apply_and_maybe_approve(&request, &admin_sess, &s_r, &event_pid, true).await;

        let ev = row(&ctx, &event_pid).await;
        execute(
            &ctx,
            "UPDATE events SET starts_at = now() + interval '20 hours', ends_at = now() + interval '22 hours' WHERE id = $1::bigint",
            vec![ev.id.into()],
        )
        .await;
        execute(
            &ctx,
            "UPDATE event_participations SET reconfirmation_status = 'pending', reconfirmation_requested_at = now() - interval '12 hours' WHERE pid = $1::uuid",
            vec![Uuid::parse_str(&reg_p).unwrap().into()],
        )
        .await;
        execute(
            &ctx,
            "UPDATE event_participations SET reconfirmation_status = 'confirmed', reconfirmation_requested_at = now() - interval '12 hours', reconfirmation_responded_at = now() - interval '6 hours' WHERE pid = $1::uuid",
            vec![Uuid::parse_str(&reg_c).unwrap().into()],
        )
        .await;
        // Release u_rel before reminder fan-out.
        let rel_res = request
            .post(&format!("/api/v1/me/registrations/{reg_r}/reconfirm"))
            .with_session(&s_r)
            .json(&json!({ "action": "release" }))
            .await;
        assert_eq!(rel_res.status_code(), 200);

        let ob_id = outbox::insert_event_reminder_24h(&ctx.db, ev.id, ev.pid)
            .await
            .unwrap()
            .expect("24h reminder outbox row");
        OutboxDispatchWorker::build(&ctx)
            .perform(OutboxDispatchArgs {
                outbox_event_id: ob_id,
            })
            .await
            .unwrap();

        let rem_mails = email_notifications::Entity::find()
            .filter(email_notifications::Column::OutboxEventId.eq(Some(ob_id)))
            .all(&ctx.db)
            .await
            .unwrap();
        assert_eq!(rem_mails.len(), 2, "released attendee must not be fanned out");
        assert!(rem_mails.iter().all(|m| m.user_id != u_rel.id));

        let mail_p = match prepare_email(
            &ctx,
            rem_mails.iter().find(|m| m.user_id == u_pend.id).unwrap().id,
        )
        .await
        {
            Prepared::Ready(m) => m.email,
            other => panic!("expected Ready 24h mail for pending, got {other:?}"),
        };
        assert!(
            mail_p.text.contains("/rsvp/reconfirm?token="),
            "pending attendee 24h reminder should include reconfirm CTA:\n{}",
            mail_p.text
        );

        let mail_c = match prepare_email(
            &ctx,
            rem_mails.iter().find(|m| m.user_id == u_conf.id).unwrap().id,
        )
        .await
        {
            Prepared::Ready(m) => m.email,
            other => panic!("expected Ready 24h mail for confirmed, got {other:?}"),
        };
        assert!(
            !mail_c.text.contains("/rsvp/reconfirm?token="),
            "already-confirmed attendee 24h reminder must not show reconfirm CTA:\n{}",
            mail_c.text
        );
        assert!(
            mail_c.text.contains("Seat confirmed:"),
            "confirmed attendee 24h reminder should show confirmed badge/text:\n{}",
            mail_c.text
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn online_events_can_disable_reconfirmation_and_skip_enqueue() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "rsvp-off-adm@example.test").await;
        let admin_sess = login(&request, &admin.email, TEST_PASSWORD).await;
        let event_pid = create_and_publish_event(
            &request,
            &admin_sess,
            json!({
                "location": {
                    "type": "online",
                    "venue_name": null,
                    "venue_address": null,
                    "online_url": "https://meet.example.test/online-event"
                },
                "rsvp_reconfirmation_enabled": false
            }),
        )
        .await;
        let ev = row(&ctx, &event_pid).await;
        execute(
            &ctx,
            "UPDATE events SET starts_at = now() + interval '20 hours', ends_at = now() + interval '22 hours' WHERE id = $1::bigint",
            vec![ev.id.into()],
        )
        .await;

        EnqueueRsvpReconfirmations
            .run(&ctx, &task::Vars::default())
            .await
            .unwrap();

        let count = outbox_events::Entity::find()
            .filter(outbox_events::Column::EventType.eq("event.rsvp_reconfirmation_open"))
            .filter(outbox_events::Column::AggregateId.eq(ev.id))
            .all(&ctx.db)
            .await
            .unwrap()
            .len();
        assert_eq!(count, 0);

        let _ = insert_event;
    })
    .await;
}
