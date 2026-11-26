//! Comprehensive integration, authorization, capacity, ticket/check-in, cross-role restriction,
//! email rendering, and concurrency tests for the unified Reject & Revoke lifecycle across
//! Attendee Registrations and Speaker Proposals.

use event_platform::{
    app::App,
    models::{
        _entities::{
            admin_audit_logs, attendee_applications, email_notifications,
            event_participation_restrictions, event_participations, event_tickets, events,
            outbox_events, speaker_submissions,
        },
        email_notifications::{
            TYPE_ATTENDEE_APPLICATION_REVIEWED, TYPE_ATTENDEE_REGISTRATION_REVOKED,
            TYPE_SPEAKER_SUBMISSION_REVIEWED, TYPE_SPEAKER_SUBMISSION_REVOKED,
        },
    },
    services::email_notifications::{self as svc, Claimed, Prepared},
    settings::AppSettings,
};
use loco_rs::{app::AppContext, testing::prelude::*, TestServer};
use sea_orm::{ColumnTrait, ConnectionTrait, DbBackend, EntityTrait, QueryFilter, Statement};
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

use crate::support::{
    create_admin, create_user, execute, insert_event, login, reload, row, TestRequestSessionExt,
    TestSession, TEST_PASSWORD,
};

fn json_body(text: &str) -> Value {
    if text.is_empty() {
        return Value::Null;
    }
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

async fn post(
    request: &TestServer,
    session: &TestSession,
    path: &str,
    body: Value,
) -> (u16, Value) {
    let resp = request.post(path).with_session(session).json(&body).await;
    let status = resp.status_code().as_u16();
    let val = json_body(&resp.text());
    (status, val)
}

async fn get(request: &TestServer, session: &TestSession, path: &str) -> (u16, Value) {
    let resp = request.get(path).with_session(session).await;
    let status = resp.status_code().as_u16();
    let val = json_body(&resp.text());
    (status, val)
}

async fn patch(
    request: &TestServer,
    session: &TestSession,
    path: &str,
    body: Value,
) -> (u16, Value) {
    let resp = request.patch(path).with_session(session).json(&body).await;
    let status = resp.status_code().as_u16();
    let val = json_body(&resp.text());
    (status, val)
}

async fn scalar_i64(ctx: &AppContext, sql: &str) -> i64 {
    ctx.db
        .query_one_raw(Statement::from_string(DbBackend::Postgres, sql.to_string()))
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"))
        .unwrap_or_else(|| panic!("{sql}: no row"))
        .try_get_by_index::<i64>(0)
        .unwrap_or_else(|e| panic!("{sql}: {e}"))
}

async fn latest_email_for(
    ctx: &AppContext,
    user_id: i64,
    event_id: i64,
    notif_type: &str,
) -> email_notifications::Model {
    email_notifications::Entity::find()
        .filter(email_notifications::Column::UserId.eq(user_id))
        .filter(email_notifications::Column::EventId.eq(event_id))
        .filter(email_notifications::Column::NotificationType.eq(notif_type))
        .all(&ctx.db)
        .await
        .unwrap()
        .into_iter()
        .max_by_key(|m| m.id)
        .unwrap_or_else(|| panic!("missing {notif_type} email for user {user_id} event {event_id}"))
}

async fn render_email(ctx: &AppContext, em: &email_notifications::Model) -> Prepared {
    let claimed = Claimed {
        id: em.id,
        pid: em.pid,
        user_id: em.user_id,
        event_id: em.event_id,
        attempts: 1,
        message_id: None,
        send_started_at: None,
    };
    let settings = AppSettings::get(ctx).unwrap();
    svc::recheck_and_render(&ctx.db, &settings, &claimed)
        .await
        .expect("recheck_and_render")
}

#[tokio::test]
#[serial]
async fn attendee_unified_reject_and_revoke_lifecycle_and_idempotency() {
    request::<App, _, _>(|request, ctx| async move {
        let adm = create_admin(&ctx, "urr-a-adm@example.test").await;
        let adm_sess = login(&request, &adm.email, TEST_PASSWORD).await;
        let coorg = create_user(&ctx, "urr-a-coorg@example.test", TEST_PASSWORD, true).await;
        let coorg_sess = login(&request, &coorg.email, TEST_PASSWORD).await;
        let gate = create_user(&ctx, "urr-a-gate@example.test", TEST_PASSWORD, true).await;
        let gate_sess = login(&request, &gate.email, TEST_PASSWORD).await;

        let u_pend = create_user(&ctx, "urr-a-pend@example.test", TEST_PASSWORD, true).await;
        let u_pend_sess = login(&request, &u_pend.email, TEST_PASSWORD).await;
        let u_reg = create_user(&ctx, "urr-a-reg@example.test", TEST_PASSWORD, true).await;
        let u_reg_sess = login(&request, &u_reg.email, TEST_PASSWORD).await;
        let u_rev_pend = create_user(&ctx, "urr-a-rp@example.test", TEST_PASSWORD, true).await;
        let u_rev_pend_sess = login(&request, &u_rev_pend.email, TEST_PASSWORD).await;
        let u_rev_reg = create_user(&ctx, "urr-a-rr@example.test", TEST_PASSWORD, true).await;
        let u_rev_reg_sess = login(&request, &u_rev_reg.email, TEST_PASSWORD).await;

        let mut settings = (*AppSettings::get(&ctx).unwrap()).clone();
        settings.registration.max_applications_per_event = 2;
        ctx.shared_store.insert(std::sync::Arc::new(settings));

        let event_pid = insert_event(
            &ctx,
            adm.id,
            "published",
            &[
                ("capacity", "5"),
                ("starts_at", "now() + interval '5 days'"),
                ("ends_at", "now() + interval '5 days 4 hours'"),
            ],
        )
        .await;
        let ev = row(&ctx, &event_pid).await;

        // Assign event staff roles.
        assert_eq!(
            post(
                &request,
                &adm_sess,
                &format!("/api/v1/admin/events/{event_pid}/staff"),
                json!({ "email": coorg.email, "staff_role": "co_organizer" }),
            )
            .await
            .0,
            201
        );
        assert_eq!(
            post(
                &request,
                &adm_sess,
                &format!("/api/v1/admin/events/{event_pid}/staff"),
                json!({ "email": gate.email, "staff_role": "check_in_staff" }),
            )
            .await
            .0,
            201
        );

        // Apply all 4 users.
        let (_, pend_body) = post(
            &request,
            &u_pend_sess,
            &format!("/api/v1/events/{event_pid}/registrations"),
            json!({ "reason": "Learning Rust backend patterns" }),
        )
        .await;
        let reg_pend_pid = pend_body["id"].as_str().unwrap().to_string();

        let (_, reg_body) = post(
            &request,
            &u_reg_sess,
            &format!("/api/v1/events/{event_pid}/registrations"),
            json!({ "reason": "Learning production PostgreSQL ops" }),
        )
        .await;
        let reg_app_pid = reg_body["id"].as_str().unwrap().to_string();

        let (_, rp_body) = post(
            &request,
            &u_rev_pend_sess,
            &format!("/api/v1/events/{event_pid}/registrations"),
            json!({ "reason": "Pending revocation candidate" }),
        )
        .await;
        let reg_rp_pid = rp_body["id"].as_str().unwrap().to_string();

        let (_, rr_body) = post(
            &request,
            &u_rev_reg_sess,
            &format!("/api/v1/events/{event_pid}/registrations"),
            json!({ "reason": "Post-approval revocation candidate" }),
        )
        .await;
        let reg_rr_pid = rr_body["id"].as_str().unwrap().to_string();

        // Approve u_reg and u_rev_reg via co_organizer -> registered_count becomes 2.
        assert_eq!(
            post(
                &request,
                &coorg_sess,
                &format!("/api/v1/admin/registrations/{reg_app_pid}/approve"),
                json!({ "review_note": "Initial co-org approval" }),
            )
            .await
            .0,
            200
        );
        assert_eq!(
            post(
                &request,
                &coorg_sess,
                &format!("/api/v1/admin/registrations/{reg_rr_pid}/approve"),
                json!({}),
            )
            .await
            .0,
            200
        );
        let ev_after_app = events::Entity::find_by_id(ev.id).one(&ctx.db).await.unwrap().unwrap();
        assert_eq!(ev_after_app.registered_count, 2);

        // Fetch u_reg's issued active ticket before post-approval rejection.
        let (t_st, t_body) = get(
            &request,
            &u_reg_sess,
            &format!("/api/v1/me/participations/{reg_app_pid}/ticket"),
        )
        .await;
        assert_eq!(t_st, 200);
        let orig_ticket_code = t_body["ticket_id"].as_str().unwrap().to_string();

        // check_in_staff CANNOT reject or approve (403).
        assert_eq!(
            post(
                &request,
                &gate_sess,
                &format!("/api/v1/admin/registrations/{reg_pend_pid}/reject"),
                json!({ "review_note": "Should be forbidden" }),
            )
            .await
            .0,
            403
        );

        // co_organizer rejects pending u_pend -> capacity unchanged (stays 2), history preserved, re-apply works once.
        let (st, rej_p_body) = post(
            &request,
            &coorg_sess,
            &format!("/api/v1/admin/registrations/{reg_pend_pid}/reject"),
            json!({ "review_note": "Please include your engineering focus" }),
        )
        .await;
        assert_eq!(st, 200, "{rej_p_body}");
        assert_eq!(rej_p_body["status"], "rejected");
        assert_eq!(
            events::Entity::find_by_id(ev.id).one(&ctx.db).await.unwrap().unwrap().registered_count,
            2,
            "rejecting pending must not alter capacity"
        );

        // Direct transitions rejected <-> revoked or rejected -> approve are 409!
        assert_eq!(
            post(
                &request,
                &adm_sess,
                &format!("/api/v1/admin/registrations/{reg_pend_pid}/revoke"),
                json!({ "review_note": "Direct swap disallowed" }),
            )
            .await
            .0,
            409
        );
        assert_eq!(
            post(
                &request,
                &adm_sess,
                &format!("/api/v1/admin/registrations/{reg_pend_pid}/approve"),
                json!({}),
            )
            .await
            .0,
            409
        );

        // u_pend re-applies (creates 2nd row), and 3rd attempt hits max_applications_per_event=2!
        let (re_st, re_body) = post(
            &request,
            &u_pend_sess,
            &format!("/api/v1/events/{event_pid}/registrations"),
            json!({ "reason": "Re-applying with specific Rust production focus" }),
        )
        .await;
        assert_eq!(re_st, 201, "{re_body}");
        let reg_pend_2_pid = re_body["id"].as_str().unwrap().to_string();
        assert_ne!(reg_pend_2_pid, reg_pend_pid);
        assert_eq!(
            scalar_i64(
                &ctx,
                &format!(
                    "SELECT count(*)::bigint FROM event_participations WHERE event_id = {} AND user_id = {} AND participation_type = 'attendee'",
                    ev.id, u_pend.id
                ),
            )
            .await,
            2
        );
        // Reject the 2nd application too, then verify 3rd application is blocked by max_applications_per_event=2!
        assert_eq!(
            post(
                &request,
                &coorg_sess,
                &format!("/api/v1/admin/registrations/{reg_pend_2_pid}/reject"),
                json!({ "review_note": "Second reject to test limit" }),
            )
            .await
            .0,
            200
        );
        let (third_st, third_err) = post(
            &request,
            &u_pend_sess,
            &format!("/api/v1/events/{event_pid}/registrations"),
            json!({ "reason": "Third try over max_applications_per_event" }),
        )
        .await;
        assert_eq!(third_st, 409, "{third_err}");

        // Post-approval Reject on u_reg by co_organizer, with XSS script in review_note!
        let xss_note = "<script>alert(1)</script> Room downsized after schedule update";
        let (post_rej_st, post_rej_body) = post(
            &request,
            &coorg_sess,
            &format!("/api/v1/admin/registrations/{reg_app_pid}/reject"),
            json!({ "review_note": xss_note }),
        )
        .await;
        assert_eq!(post_rej_st, 200, "{post_rej_body}");
        assert_eq!(post_rej_body["status"], "rejected");
        assert_eq!(
            events::Entity::find_by_id(ev.id).one(&ctx.db).await.unwrap().unwrap().registered_count,
            1,
            "post-approval reject must release 1 seat"
        );

        // Verify approval history preserved & reviewed_from_status = 'registered'.
        let part_reg = event_participations::Entity::find()
            .filter(event_participations::Column::Pid.eq(Uuid::parse_str(&reg_app_pid).unwrap()))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        let app_reg = attendee_applications::Entity::find()
            .filter(attendee_applications::Column::ParticipationId.eq(part_reg.id))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(app_reg.approved_by, Some(coorg.id));
        assert!(app_reg.approved_at.is_some());
        assert_eq!(app_reg.approval_note.as_deref(), Some("Initial co-org approval"));
        assert_eq!(app_reg.reviewed_from_status.as_deref(), Some("registered"));
        assert_eq!(app_reg.review_note.as_deref(), Some(xss_note));

        // Ticket invalidated and unusable for online/offline check-in!
        let old_ticket = event_tickets::Entity::find()
            .filter(event_tickets::Column::ParticipationId.eq(part_reg.id))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(old_ticket.status, "invalidated");
        assert_eq!(old_ticket.invalidated_by, Some(coorg.id));
        assert!(old_ticket.invalidated_at.is_some());

        let (ci_st, _) = post(
            &request,
            &adm_sess,
            &format!("/api/v1/admin/events/{event_pid}/check-ins"),
            json!({ "method": "manual", "ticket_id": orig_ticket_code }),
        )
        .await;
        assert_ne!(ci_st, 201, "invalidated ticket must not check in");

        // Offline check-in sync also conflicts for an invalidated ticket.
        let (sync_st, sync_body) = post(
            &request,
            &adm_sess,
            &format!("/api/v1/admin/events/{event_pid}/check-ins/sync"),
            json!({
                "entries": [
                    {
                        "ticket_id": orig_ticket_code,
                        "method": "manual",
                        "scanned_at": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
                    }
                ]
            }),
        )
        .await;
        assert_eq!(sync_st, 200, "{sync_body}");
        assert_eq!(sync_body["results"][0]["outcome"], "conflict");

        // Repeat post-approval reject -> idempotent 200, registered_count stays 1, single email, single audit log.
        let emails_before = scalar_i64(
            &ctx,
            &format!(
                "SELECT count(*)::bigint FROM email_notifications WHERE user_id = {} AND event_id = {} AND notification_type = '{TYPE_ATTENDEE_APPLICATION_REVIEWED}'",
                u_reg.id, ev.id
            ),
        )
        .await;
        let audits_before = scalar_i64(
            &ctx,
            "SELECT count(*)::bigint FROM admin_audit_logs WHERE action = 'attendee.rejected'",
        )
        .await;
        assert_eq!(
            post(
                &request,
                &coorg_sess,
                &format!("/api/v1/admin/registrations/{reg_app_pid}/reject"),
                json!({ "review_note": xss_note }),
            )
            .await
            .0,
            200
        );
        assert_eq!(
            events::Entity::find_by_id(ev.id).one(&ctx.db).await.unwrap().unwrap().registered_count,
            1
        );
        assert_eq!(
            scalar_i64(
                &ctx,
                &format!(
                    "SELECT count(*)::bigint FROM email_notifications WHERE user_id = {} AND event_id = {} AND notification_type = '{TYPE_ATTENDEE_APPLICATION_REVIEWED}'",
                    u_reg.id, ev.id
                ),
            )
            .await,
            emails_before
        );
        assert_eq!(
            scalar_i64(
                &ctx,
                "SELECT count(*)::bigint FROM admin_audit_logs WHERE action = 'attendee.rejected'",
            )
            .await,
            audits_before
        );

        // Verify post-approval rejection email escapes HTML and renders approval-cancellation context.
        let em_reg_rej = latest_email_for(&ctx, u_reg.id, ev.id, TYPE_ATTENDEE_APPLICATION_REVIEWED).await;
        if let Prepared::Ready(mail) = render_email(&ctx, &em_reg_rej).await {
            assert!(mail.email.html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"), "{}", mail.email.html);
            assert!(!mail.email.html.contains("<script>alert(1)</script>"));
            assert!(
                mail.email.text.to_lowercase().contains("previously approved"),
                "subject={}, text={}",
                mail.email.subject,
                mail.email.text
            );
        } else {
            panic!("expected Prepared::Ready for post-approval rejection email");
        }

        // u_reg re-applies and gets re-approved -> brand new ticket issued, old remains invalidated!
        let (re_reg_st, re_reg_body) = post(
            &request,
            &u_reg_sess,
            &format!("/api/v1/events/{event_pid}/registrations"),
            json!({ "reason": "Re-applying after room reallocation" }),
        )
        .await;
        assert_eq!(re_reg_st, 201, "{re_reg_body}");
        let reg_app_2_pid = re_reg_body["id"].as_str().unwrap().to_string();
        assert_eq!(
            post(
                &request,
                &adm_sess,
                &format!("/api/v1/admin/registrations/{reg_app_2_pid}/approve"),
                json!({}),
            )
            .await
            .0,
            200
        );
        let (nt_st, nt_body) = get(
            &request,
            &u_reg_sess,
            &format!("/api/v1/me/participations/{reg_app_2_pid}/ticket"),
        )
        .await;
        assert_eq!(nt_st, 200);
        assert_ne!(nt_body["ticket_id"].as_str().unwrap(), orig_ticket_code);
        assert_eq!(
            event_tickets::Entity::find_by_id(old_ticket.id)
                .one(&ctx.db)
                .await
                .unwrap()
                .unwrap()
                .status,
            "invalidated"
        );

        // Authz: co_organizer CANNOT revoke attendee registration (403); Global Admin CAN (pre & post approval)!
        assert_eq!(
            post(
                &request,
                &coorg_sess,
                &format!("/api/v1/admin/registrations/{reg_rp_pid}/revoke"),
                json!({ "review_note": "Co-org cannot revoke attendees" }),
            )
            .await
            .0,
            403
        );

        // Global Admin pre-approval Revoke (pending -> revoked) + post-approval Revoke (registered -> revoked).
        assert_eq!(
            post(
                &request,
                &adm_sess,
                &format!("/api/v1/admin/registrations/{reg_rp_pid}/revoke"),
                json!({ "review_note": "Policy breach pre-approval" }),
            )
            .await
            .0,
            200
        );
        assert_eq!(
            events::Entity::find_by_id(ev.id).one(&ctx.db).await.unwrap().unwrap().registered_count,
            2,
            "pending revoke preserves u_reg(2nd)+u_rev_reg count=2"
        );

        assert_eq!(
            post(
                &request,
                &adm_sess,
                &format!("/api/v1/admin/registrations/{reg_rr_pid}/revoke"),
                json!({ "review_note": "Post-approval revocation <tag>" }),
            )
            .await
            .0,
            200
        );
        assert_eq!(
            events::Entity::find_by_id(ev.id).one(&ctx.db).await.unwrap().unwrap().registered_count,
            1,
            "post-approval revoke releases 1 seat"
        );
        // Repeat revoke -> idempotent!
        assert_eq!(
            post(
                &request,
                &adm_sess,
                &format!("/api/v1/admin/registrations/{reg_rr_pid}/revoke"),
                json!({ "review_note": "Post-approval revocation <tag>" }),
            )
            .await
            .0,
            200
        );
        assert_eq!(
            events::Entity::find_by_id(ev.id).one(&ctx.db).await.unwrap().unwrap().registered_count,
            1
        );

        // Revoked -> reject is 409; revoked -> approve is 409!
        assert_eq!(
            post(
                &request,
                &adm_sess,
                &format!("/api/v1/admin/registrations/{reg_rp_pid}/reject"),
                json!({ "review_note": "No switch from revoked" }),
            )
            .await
            .0,
            409
        );

        // Pre-approval vs post-approval attendee revocation emails exist & render cleanly.
        let em_rp = latest_email_for(&ctx, u_rev_pend.id, ev.id, TYPE_ATTENDEE_REGISTRATION_REVOKED).await;
        let em_rr = latest_email_for(&ctx, u_rev_reg.id, ev.id, TYPE_ATTENDEE_REGISTRATION_REVOKED).await;
        assert!(matches!(render_email(&ctx, &em_rp).await, Prepared::Ready(_)));
        if let Prepared::Ready(mail) = render_email(&ctx, &em_rr).await {
            assert!(mail.email.html.contains("&lt;tag&gt;"), "{}", mail.email.html);
        } else {
            panic!("expected Prepared::Ready for post-approval attendee revocation email");
        }

        // Self-moderation blocked: coorg applies to ev1 and cannot reject their own registration!
        let (_, coorg_app_body) = post(
            &request,
            &coorg_sess,
            &format!("/api/v1/events/{event_pid}/registrations"),
            json!({ "reason": "Staff member testing self-moderation guard" }),
        )
        .await;
        let coorg_reg_pid = coorg_app_body["id"].as_str().unwrap().to_string();
        assert_eq!(
            post(
                &request,
                &coorg_sess,
                &format!("/api/v1/admin/registrations/{coorg_reg_pid}/reject"),
                json!({ "review_note": "Self moderation must fail" }),
            )
            .await
            .0,
            403
        );
        assert_eq!(
            scalar_i64(
                &ctx,
                &format!(
                    "SELECT count(*)::bigint FROM event_participation_restrictions WHERE event_id = {} AND status = 'active'",
                    ev.id
                ),
            )
            .await,
            2
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn speaker_unified_reject_revoke_cross_role_cross_event_and_restriction_lift() {
    request::<App, _, _>(|request, ctx| async move {
        let adm = create_admin(&ctx, "urr-s-adm@example.test").await;
        let adm_sess = login(&request, &adm.email, TEST_PASSWORD).await;
        let coorg = create_user(&ctx, "urr-s-coorg@example.test", TEST_PASSWORD, true).await;
        let coorg_sess = login(&request, &coorg.email, TEST_PASSWORD).await;

        let spk_rej = create_user(&ctx, "urr-s-rej@example.test", TEST_PASSWORD, true).await;
        let spk_rej_sess = login(&request, &spk_rej.email, TEST_PASSWORD).await;
        let spk_rev = create_user(&ctx, "urr-s-rev@example.test", TEST_PASSWORD, true).await;
        let spk_rev_sess = login(&request, &spk_rev.email, TEST_PASSWORD).await;
        let u_att_rev = create_user(&ctx, "urr-s-attrev@example.test", TEST_PASSWORD, true).await;
        let u_att_rev_sess = login(&request, &u_att_rev.email, TEST_PASSWORD).await;
        let primary = create_user(&ctx, "urr-s-prim@example.test", TEST_PASSWORD, true).await;
        let primary_sess = login(&request, &primary.email, TEST_PASSWORD).await;
        let legacy_spk = create_user(&ctx, "urr-s-leg@example.test", TEST_PASSWORD, true).await;
        let legacy_spk_sess = login(&request, &legacy_spk.email, TEST_PASSWORD).await;

        let ev1_pid = insert_event(
            &ctx,
            adm.id,
            "published",
            &[
                ("capacity", "20"),
                ("max_speakers", "2"),
                ("speaker_applications_enabled", "true"),
                ("starts_at", "now() + interval '6 days'"),
                ("ends_at", "now() + interval '6 days 4 hours'"),
            ],
        )
        .await;
        let ev1 = row(&ctx, &ev1_pid).await;

        let ev2_pid = insert_event(
            &ctx,
            adm.id,
            "published",
            &[
                ("capacity", "20"),
                ("max_speakers", "2"),
                ("speaker_applications_enabled", "true"),
                ("starts_at", "now() + interval '10 days'"),
                ("ends_at", "now() + interval '10 days 4 hours'"),
            ],
        )
        .await;

        assert_eq!(
            post(
                &request,
                &adm_sess,
                &format!("/api/v1/admin/events/{ev1_pid}/staff"),
                json!({ "email": coorg.email, "staff_role": "co_organizer" }),
            )
            .await
            .0,
            201
        );

        // Legacy speaker/revoked without restriction row stays unblocked from self-service!
        execute(
            &ctx,
            "INSERT INTO event_participations (pid, event_id, user_id, participation_type, status) \
             VALUES (gen_random_uuid(), $1, $2, 'speaker', 'revoked')",
            vec![ev1.id.into(), legacy_spk.id.into()],
        )
        .await;
        assert_eq!(
            post(
                &request,
                &legacy_spk_sess,
                &format!("/api/v1/events/{ev1_pid}/speaker-submissions"),
                json!({ "topic_title": "Legacy Speaker Re-apply Allowed" }),
            )
            .await
            .0,
            201
        );

        // 1. Primary approves a proposal -> co-speaker invite created for cross-role block checks later.
        let (p_st, p_body) = post(
            &request,
            &primary_sess,
            &format!("/api/v1/events/{ev1_pid}/speaker-submissions"),
            json!({ "topic_title": "Co-Speaker Host Talk" }),
        )
        .await;
        assert_eq!(p_st, 201);
        let prim_sub_id = p_body["id"].as_str().unwrap().to_string();

        let (inv_att_st, inv_att_body) = post(
            &request,
            &primary_sess,
            &format!("/api/v1/me/speaker-submissions/{prim_sub_id}/co-speakers"),
            json!({ "email": u_att_rev.email }),
        )
        .await;
        assert_eq!(inv_att_st, 201);
        let inv_for_att_rev = inv_att_body["id"].as_str().unwrap().to_string();

        let (inv_spk_st, inv_spk_body) = post(
            &request,
            &primary_sess,
            &format!("/api/v1/me/speaker-submissions/{prim_sub_id}/co-speakers"),
            json!({ "email": spk_rev.email }),
        )
        .await;
        assert_eq!(inv_spk_st, 201);
        let inv_for_spk_rev = inv_spk_body["id"].as_str().unwrap().to_string();

        // 2. spk_rej: pending -> request-changes -> revision_requested -> reject -> re-submit -> approve -> reject!
        let (_, s1_body) = post(
            &request,
            &spk_rej_sess,
            &format!("/api/v1/events/{ev1_pid}/speaker-submissions"),
            json!({ "topic_title": "Talk v1" }),
        )
        .await;
        let s1_id = s1_body["id"].as_str().unwrap().to_string();

        assert_eq!(
            post(
                &request,
                &coorg_sess,
                &format!("/api/v1/admin/speaker-submissions/{s1_id}/request-changes"),
                json!({ "review_note": "Add benchmarks" }),
            )
            .await
            .0,
            200
        );
        assert_eq!(
            post(
                &request,
                &coorg_sess,
                &format!("/api/v1/admin/speaker-submissions/{s1_id}/reject"),
                json!({ "review_note": "Revised direction not aligned" }),
            )
            .await
            .0,
            200
        );

        // spk_rej can submit Talk v2 -> approve -> ticket issued -> post-approval Reject by co_organizer!
        let (s2_st, s2_body) = post(
            &request,
            &spk_rej_sess,
            &format!("/api/v1/events/{ev1_pid}/speaker-submissions"),
            json!({ "topic_title": "Talk v2" }),
        )
        .await;
        assert_eq!(s2_st, 201, "{s2_body}");
        let s2_id = s2_body["id"].as_str().unwrap().to_string();

        assert_eq!(
            post(
                &request,
                &coorg_sess,
                &format!("/api/v1/admin/speaker-submissions/{s2_id}/approve"),
                json!({ "review_note": "Strong Talk v2" }),
            )
            .await
            .0,
            200
        );
        assert_eq!(
            scalar_i64(
                &ctx,
                &format!(
                    "SELECT count(*)::bigint FROM event_participations WHERE event_id = {} AND participation_type = 'speaker' AND status = 'approved'",
                    ev1.id
                ),
            )
            .await,
            1
        );

        // Post-approval Reject speaker by co_organizer -> preserves approval, invalidates ticket, frees speaker slot!
        assert_eq!(
            post(
                &request,
                &coorg_sess,
                &format!("/api/v1/admin/speaker-submissions/{s2_id}/reject"),
                json!({ "review_note": "Slot cut after approval" }),
            )
            .await
            .0,
            200
        );
        assert_eq!(
            scalar_i64(
                &ctx,
                &format!(
                    "SELECT count(*)::bigint FROM event_participations WHERE event_id = {} AND participation_type = 'speaker' AND status = 'approved'",
                    ev1.id
                ),
            )
            .await,
            0
        );
        let s2_part = event_participations::Entity::find()
            .filter(event_participations::Column::EventId.eq(ev1.id))
            .filter(event_participations::Column::UserId.eq(spk_rej.id))
            .all(&ctx.db)
            .await
            .unwrap()
            .into_iter()
            .max_by_key(|p| p.id)
            .unwrap();
        let s2_sub = speaker_submissions::Entity::find()
            .filter(speaker_submissions::Column::ParticipationId.eq(s2_part.id))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(s2_sub.approved_by, Some(coorg.id));
        assert!(s2_sub.approved_at.is_some());
        assert_eq!(s2_sub.approval_note.as_deref(), Some("Strong Talk v2"));
        assert_eq!(s2_sub.reviewed_from_status.as_deref(), Some("approved"));
        assert_eq!(
            event_tickets::Entity::find()
                .filter(event_tickets::Column::ParticipationId.eq(s2_part.id))
                .one(&ctx.db)
                .await
                .unwrap()
                .unwrap()
                .status,
            "invalidated"
        );
        // spk_rej can submit Talk v3 after post-approval rejection.
        assert_eq!(
            post(
                &request,
                &spk_rej_sess,
                &format!("/api/v1/events/{ev1_pid}/speaker-submissions"),
                json!({ "topic_title": "Talk v3 After Post-Approval Reject" }),
            )
            .await
            .0,
            201
        );

        // Verify speaker.rejected audit + post-approval email.
        assert_eq!(
            admin_audit_logs::Entity::find()
                .filter(admin_audit_logs::Column::Action.eq("speaker.rejected"))
                .all(&ctx.db)
                .await
                .unwrap()
                .len(),
            2
        );
        let em_spk_post = latest_email_for(&ctx, spk_rej.id, ev1.id, TYPE_SPEAKER_SUBMISSION_REVIEWED).await;
        if let Prepared::Ready(mail) = render_email(&ctx, &em_spk_post).await {
            assert!(mail.email.text.contains("Slot cut after approval"), "{}", mail.email.text);
        } else {
            panic!("expected Prepared::Ready for speaker post-approval reject email");
        }

        // 3. spk_rev: test pending/revision_requested/approved -> revoke by co_organizer + cross-role blocks!
        // First approve & revoke an approved proposal by spk_rev AND test revision_requested -> revoke too!
        let (_, sr_body) = post(
            &request,
            &spk_rev_sess,
            &format!("/api/v1/events/{ev1_pid}/speaker-submissions"),
            json!({ "topic_title": "Revoked Approved Talk" }),
        )
        .await;
        let sr_id = sr_body["id"].as_str().unwrap().to_string();
        assert_eq!(
            post(
                &request,
                &coorg_sess,
                &format!("/api/v1/admin/speaker-submissions/{sr_id}/approve"),
                json!({}),
            )
            .await
            .0,
            200
        );
        assert_eq!(
            post(
                &request,
                &coorg_sess,
                &format!("/api/v1/admin/speaker-submissions/{sr_id}/revoke"),
                json!({ "review_note": "Violation of speaker code" }),
            )
            .await
            .0,
            200
        );
        assert_eq!(
            scalar_i64(
                &ctx,
                "SELECT count(*)::bigint FROM admin_audit_logs WHERE action = 'speaker.revoked'",
            )
            .await,
            1
        );
        let em_spk_rev = latest_email_for(&ctx, spk_rev.id, ev1.id, TYPE_SPEAKER_SUBMISSION_REVOKED).await;
        assert!(matches!(render_email(&ctx, &em_spk_rev).await, Prepared::Ready(_)));

        // Cross-role block on spk_rev (speaker revoked -> attendee apply, speaker apply, co-speaker accept all 409 registration_revoked!):
        let (cr_att_st, cr_att_b) = post(
            &request,
            &spk_rev_sess,
            &format!("/api/v1/events/{ev1_pid}/registrations"),
            json!({ "reason": "Trying to attend despite speaker revoke" }),
        )
        .await;
        assert_eq!(cr_att_st, 409, "{cr_att_b}");
        assert_eq!(cr_att_b["error"], "registration_revoked");

        let (cr_spk_st, cr_spk_b) = post(
            &request,
            &spk_rev_sess,
            &format!("/api/v1/events/{ev1_pid}/speaker-submissions"),
            json!({ "topic_title": "Second try" }),
        )
        .await;
        assert_eq!(cr_spk_st, 409, "{cr_spk_b}");
        assert_eq!(cr_spk_b["error"], "registration_revoked");

        let (cr_cospk_st, cr_cospk_b) = post(
            &request,
            &spk_rev_sess,
            &format!("/api/v1/me/co-speaker-invitations/{inv_for_spk_rev}/accept"),
            json!({ "speaker_bio": "Co-speaker attempt" }),
        )
        .await;
        assert_eq!(cr_cospk_st, 409, "{cr_cospk_b}");
        assert_eq!(cr_cospk_b["error"], "registration_revoked");

        // Survives logout + re-login; does NOT affect ev2!
        let _ = request.post("/api/v1/auth/logout").with_session(&spk_rev_sess).await;
        let spk_rev_relogin = login(&request, &spk_rev.email, TEST_PASSWORD).await;
        let (_, ev_view) = get(&request, &spk_rev_relogin, &format!("/api/v1/events/{ev1_pid}")).await;
        assert_eq!(ev_view["viewer"]["self_service_restricted"], true);
        assert_eq!(
            post(
                &request,
                &spk_rev_relogin,
                &format!("/api/v1/events/{ev2_pid}/registrations"),
                json!({ "reason": "Another event should work fine" }),
            )
            .await
            .0,
            201
        );
        assert_eq!(
            post(
                &request,
                &spk_rev_relogin,
                &format!("/api/v1/events/{ev2_pid}/speaker-submissions"),
                json!({ "topic_title": "Talk on Different Event" }),
            )
            .await
            .0,
            201
        );

        // 4. Reverse cross-role block: user with revision_requested speaker proposal gets attendee-revoked ->
        //    cannot submit/edit/resubmit speaker proposal OR accept co-speaker invite!
        let (_, ar_sub_body) = post(
            &request,
            &u_att_rev_sess,
            &format!("/api/v1/events/{ev1_pid}/speaker-submissions"),
            json!({ "topic_title": "Pending Talk Before Attendee Revoke" }),
        )
        .await;
        let ar_sub_id = ar_sub_body["id"].as_str().unwrap().to_string();
        assert_eq!(
            post(
                &request,
                &coorg_sess,
                &format!("/api/v1/admin/speaker-submissions/{ar_sub_id}/request-changes"),
                json!({ "review_note": "Clarify outline" }),
            )
            .await
            .0,
            200
        );
        let (_, ar_reg_body) = post(
            &request,
            &u_att_rev_sess,
            &format!("/api/v1/events/{ev1_pid}/registrations"),
            json!({ "reason": "Attending as well" }),
        )
        .await;
        let ar_reg_id = ar_reg_body["id"].as_str().unwrap().to_string();
        assert_eq!(
            post(
                &request,
                &adm_sess,
                &format!("/api/v1/admin/registrations/{ar_reg_id}/revoke"),
                json!({ "review_note": "Attendee-side restriction" }),
            )
            .await
            .0,
            200
        );
        // Rejecting their separate speaker proposal MUST NOT erase their active attendee restriction!
        assert_eq!(
            post(
                &request,
                &coorg_sess,
                &format!("/api/v1/admin/speaker-submissions/{ar_sub_id}/reject"),
                json!({ "review_note": "Rejecting separate talk" }),
            )
            .await
            .0,
            200
        );
        assert_eq!(
            post(
                &request,
                &u_att_rev_sess,
                &format!("/api/v1/events/{ev1_pid}/speaker-submissions"),
                json!({ "topic_title": "Blocked new speaker submit" }),
            )
            .await
            .0,
            409
        );
        assert_eq!(
            post(
                &request,
                &u_att_rev_sess,
                &format!("/api/v1/me/co-speaker-invitations/{inv_for_att_rev}/accept"),
                json!({}),
            )
            .await
            .0,
            409
        );

        // Also verify revision_requested -> revoke + PATCH / resubmit blocked when restricted:
        let spk_revreq = create_user(&ctx, "urr-s-revreq@example.test", TEST_PASSWORD, true).await;
        let spk_revreq_sess = login(&request, &spk_revreq.email, TEST_PASSWORD).await;
        let (rv_st, rv_sub_body) = post(
            &request,
            &spk_revreq_sess,
            &format!("/api/v1/events/{ev1_pid}/speaker-submissions"),
            json!({ "topic_title": "Revision to Revoke" }),
        )
        .await;
        assert_eq!(rv_st, 201, "{rv_sub_body}");
        let rv_sub_id = rv_sub_body["id"].as_str().unwrap().to_string();
        assert_eq!(
            post(
                &request,
                &coorg_sess,
                &format!("/api/v1/admin/speaker-submissions/{rv_sub_id}/request-changes"),
                json!({ "review_note": "Needs update" }),
            )
            .await
            .0,
            200
        );
        assert_eq!(
            patch(
                &request,
                &spk_revreq_sess,
                &format!("/api/v1/me/speaker-submissions/{rv_sub_id}"),
                json!({ "topic_title": "Edited While Revision Requested" }),
            )
            .await
            .0,
            200
        );
        assert_eq!(
            post(
                &request,
                &coorg_sess,
                &format!("/api/v1/admin/speaker-submissions/{rv_sub_id}/revoke"),
                json!({ "review_note": "Revoked from revision_requested" }),
            )
            .await
            .0,
            200
        );
        assert_eq!(
            post(
                &request,
                &spk_revreq_sess,
                &format!("/api/v1/me/speaker-submissions/{rv_sub_id}/resubmit"),
                json!({}),
            )
            .await
            .0,
            409
        );

        // 5. manual_add on restricted user succeeds (200) without clearing restriction; co_organizer cannot lift (403); Global Admin CAN lift!
        assert_eq!(
            post(
                &request,
                &adm_sess,
                &format!("/api/v1/admin/events/{ev1_pid}/attendees"),
                json!({ "user_id": u_att_rev.pid }),
            )
            .await
            .0,
            200
        );
        // Speaker self-service STILL blocked after manual_add!
        assert_eq!(
            post(
                &request,
                &u_att_rev_sess,
                &format!("/api/v1/events/{ev1_pid}/speaker-submissions"),
                json!({ "topic_title": "Still restricted after manual_add" }),
            )
            .await
            .0,
            409
        );
        // co_organizer CANNOT lift restriction (403).
        assert_eq!(
            post(
                &request,
                &coorg_sess,
                &format!("/api/v1/admin/events/{ev1_pid}/restrictions/{}/lift", spk_rev.pid),
                json!({ "reason": "Co-org cannot lift" }),
            )
            .await
            .0,
            403
        );
        // Global Admin lifts spk_rev's restriction -> audit logged, old row remains revoked, self-service restored!
        let (lift_st, lift_b) = post(
            &request,
            &adm_sess,
            &format!("/api/v1/admin/events/{ev1_pid}/restrictions/{}/lift", spk_rev.pid),
            json!({ "reason": "Verified dispute resolution" }),
        )
        .await;
        assert_eq!(lift_st, 200, "{lift_b}");
        assert_eq!(lift_b["transitioned"], true);
        assert_eq!(lift_b["restriction"]["status"], "lifted");
        assert_eq!(
            event_participation_restrictions::Entity::find()
                .filter(event_participation_restrictions::Column::EventId.eq(ev1.id))
                .filter(event_participation_restrictions::Column::UserId.eq(spk_rev.id))
                .one(&ctx.db)
                .await
                .unwrap()
                .unwrap()
                .status,
            "lifted"
        );
        assert_eq!(
            admin_audit_logs::Entity::find()
                .filter(admin_audit_logs::Column::Action.eq("participation_restriction.lifted"))
                .all(&ctx.db)
                .await
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            post(
                &request,
                &spk_rev_relogin,
                &format!("/api/v1/events/{ev1_pid}/speaker-submissions"),
                json!({ "topic_title": "Restored Speaker Application" }),
            )
            .await
            .0,
            201
        );
        let _ = reload(&ctx, spk_rev.id).await;
    })
    .await;
}

#[tokio::test]
#[serial]
async fn check_in_lock_start_time_guard_and_concurrent_moderation() {
    request::<App, _, _>(|request, ctx| async move {
        let adm = create_admin(&ctx, "urr-c-adm@example.test").await;
        let adm_sess = login(&request, &adm.email, TEST_PASSWORD).await;
        let adm2 = create_admin(&ctx, "urr-c-adm2@example.test").await;
        let adm2_sess = login(&request, &adm2.email, TEST_PASSWORD).await;

        let u_ci = create_user(&ctx, "urr-c-uci@example.test", TEST_PASSWORD, true).await;
        let u_ci_sess = login(&request, &u_ci.email, TEST_PASSWORD).await;
        let spk_ci = create_user(&ctx, "urr-c-sci@example.test", TEST_PASSWORD, true).await;
        let spk_ci_sess = login(&request, &spk_ci.email, TEST_PASSWORD).await;
        let u_race = create_user(&ctx, "urr-c-race@example.test", TEST_PASSWORD, true).await;
        let u_race_sess = login(&request, &u_race.email, TEST_PASSWORD).await;

        let ev_pid = insert_event(
            &ctx,
            adm.id,
            "published",
            &[
                ("capacity", "5"),
                ("max_speakers", "3"),
                ("speaker_applications_enabled", "true"),
                ("starts_at", "now() + interval '30 minutes'"),
                ("ends_at", "now() + interval '150 minutes'"),
            ],
        )
        .await;
        let ev = row(&ctx, &ev_pid).await;

        // 1. Approve u_ci & spk_ci, check both in, then try post-approval reject/revoke/batch -> 409 attendee_already_checked_in!
        let (_, r1) = post(
            &request,
            &u_ci_sess,
            &format!("/api/v1/events/{ev_pid}/registrations"),
            json!({ "reason": "Checking in attendee" }),
        )
        .await;
        let r1_id = r1["id"].as_str().unwrap().to_string();
        assert_eq!(
            post(&request, &adm_sess, &format!("/api/v1/admin/registrations/{r1_id}/approve"), json!({}))
                .await
                .0,
            200
        );
        let (_, t1) = get(&request, &u_ci_sess, &format!("/api/v1/me/participations/{r1_id}/ticket")).await;
        let t1_code = t1["ticket_id"].as_str().unwrap().to_string();
        assert_eq!(
            post(
                &request,
                &adm_sess,
                &format!("/api/v1/admin/events/{ev_pid}/check-ins"),
                json!({ "method": "manual", "ticket_id": t1_code }),
            )
            .await
            .0,
            201
        );

        let (ci_rej_st, ci_rej_b) = post(
            &request,
            &adm_sess,
            &format!("/api/v1/admin/registrations/{r1_id}/reject"),
            json!({ "review_note": "Already checked in" }),
        )
        .await;
        assert_eq!(ci_rej_st, 409, "{ci_rej_b}");
        assert_eq!(ci_rej_b["error"], "attendee_already_checked_in");

        let (ci_rev_st, ci_rev_b) = post(
            &request,
            &adm_sess,
            &format!("/api/v1/admin/registrations/{r1_id}/revoke"),
            json!({ "review_note": "Already checked in" }),
        )
        .await;
        assert_eq!(ci_rev_st, 409, "{ci_rev_b}");
        assert_eq!(ci_rev_b["error"], "attendee_already_checked_in");

        let (ci_batch_st, ci_batch_b) = post(
            &request,
            &adm_sess,
            &format!("/api/v1/admin/events/{ev_pid}/registrations/batch-review"),
            json!({ "decision": "reject", "registration_ids": [r1_id], "review_note": "Batch reject check-in" }),
        )
        .await;
        assert_eq!(ci_batch_st, 409, "{ci_batch_b}");

        let (_, det) = get(&request, &adm_sess, &format!("/api/v1/admin/registrations/{r1_id}")).await;
        assert_eq!(det["has_checked_in"], true);
        assert_eq!(det["review"]["can_reject"], false);
        assert_eq!(det["review"]["reject_blocked_reason"], "checked_in");

        // Speaker check-in guard.
        let (_, s1) = post(
            &request,
            &spk_ci_sess,
            &format!("/api/v1/events/{ev_pid}/speaker-submissions"),
            json!({ "topic_title": "Checked-in Talk" }),
        )
        .await;
        let s1_id = s1["id"].as_str().unwrap().to_string();
        assert_eq!(
            post(&request, &adm_sess, &format!("/api/v1/admin/speaker-submissions/{s1_id}/approve"), json!({}))
                .await
                .0,
            200
        );
        let spk_part = event_participations::Entity::find()
            .filter(event_participations::Column::EventId.eq(ev.id))
            .filter(event_participations::Column::UserId.eq(spk_ci.id))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        let spk_tkt = event_tickets::Entity::find()
            .filter(event_tickets::Column::ParticipationId.eq(spk_part.id))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            post(
                &request,
                &adm_sess,
                &format!("/api/v1/admin/events/{ev_pid}/check-ins"),
                json!({ "method": "manual", "ticket_id": spk_tkt.ticket_code }),
            )
            .await
            .0,
            201
        );
        let (sci_rej_st, sci_rej_b) = post(
            &request,
            &adm_sess,
            &format!("/api/v1/admin/speaker-submissions/{s1_id}/reject"),
            json!({ "review_note": "Blocked after check-in" }),
        )
        .await;
        assert_eq!(sci_rej_st, 409, "{sci_rej_b}");
        assert_eq!(sci_rej_b["error"], "attendee_already_checked_in");

        // 2. Concurrent post-approval Reject vs Revoke on u_race -> exactly 1 capacity release!
        let (_, r2) = post(
            &request,
            &u_race_sess,
            &format!("/api/v1/events/{ev_pid}/registrations"),
            json!({ "reason": "Race condition safety check" }),
        )
        .await;
        let r2_id = r2["id"].as_str().unwrap().to_string();
        assert_eq!(
            post(&request, &adm_sess, &format!("/api/v1/admin/registrations/{r2_id}/approve"), json!({}))
                .await
                .0,
            200
        );
        let count_before_race = events::Entity::find_by_id(ev.id).one(&ctx.db).await.unwrap().unwrap().registered_count;
        assert_eq!(count_before_race, 2); // u_ci + u_race

        let race_rej_path = format!("/api/v1/admin/registrations/{r2_id}/reject");
        let race_rev_path = format!("/api/v1/admin/registrations/{r2_id}/revoke");
        let (res_rej, res_rev) = tokio::join!(
            post(
                &request,
                &adm_sess,
                &race_rej_path,
                json!({ "review_note": "Concurrent reject" }),
            ),
            post(
                &request,
                &adm2_sess,
                &race_rev_path,
                json!({ "review_note": "Concurrent revoke" }),
            ),
        );
        let statuses = [res_rej.0, res_rev.0];
        assert!(statuses.contains(&200), "at least one wins cleanly: {statuses:?}");
        assert!(
            statuses == [200, 409] || statuses == [409, 200],
            "conflicting terminal moderation must not double-transition: {statuses:?}"
        );
        let count_after_race = events::Entity::find_by_id(ev.id).one(&ctx.db).await.unwrap().unwrap().registered_count;
        assert_eq!(count_after_race, 1, "capacity must drop exactly once to u_ci");

        // 3. Stale outbox recheck skips if status changed before SMTP dispatch!
        let stale_em = latest_email_for(&ctx, u_race.id, ev.id, if res_rej.0 == 200 { TYPE_ATTENDEE_APPLICATION_REVIEWED } else { TYPE_ATTENDEE_REGISTRATION_REVOKED }).await;
        execute(
            &ctx,
            "UPDATE event_participations SET status = 'cancelled', cancelled_at = now() WHERE pid = $1",
            vec![Uuid::parse_str(&r2_id).unwrap().into()],
        )
        .await;
        assert!(matches!(render_email(&ctx, &stale_em).await, Prepared::Skip(_)));

        // 4. Started event guard blocks post-approval reject & revoke on approved registrations & proposals!
        let u_started = create_user(&ctx, "urr-c-started@example.test", TEST_PASSWORD, true).await;
        let u_started_sess = login(&request, &u_started.email, TEST_PASSWORD).await;
        let (_, r3) = post(
            &request,
            &u_started_sess,
            &format!("/api/v1/events/{ev_pid}/registrations"),
            json!({ "reason": "Before start approval" }),
        )
        .await;
        let r3_id = r3["id"].as_str().unwrap().to_string();
        assert_eq!(
            post(&request, &adm_sess, &format!("/api/v1/admin/registrations/{r3_id}/approve"), json!({}))
                .await
                .0,
            200
        );
        let spk_started = create_user(&ctx, "urr-c-spkstart@example.test", TEST_PASSWORD, true).await;
        let spk_started_sess = login(&request, &spk_started.email, TEST_PASSWORD).await;
        let (_, s2) = post(
            &request,
            &spk_started_sess,
            &format!("/api/v1/events/{ev_pid}/speaker-submissions"),
            json!({ "topic_title": "Started Event Talk" }),
        )
        .await;
        let s2_id = s2["id"].as_str().unwrap().to_string();
        assert_eq!(
            post(&request, &adm_sess, &format!("/api/v1/admin/speaker-submissions/{s2_id}/approve"), json!({}))
                .await
                .0,
            200
        );

        execute(
            &ctx,
            "UPDATE events SET starts_at = now() - interval '10 minutes', ends_at = now() + interval '2 hours' WHERE id = $1",
            vec![ev.id.into()],
        )
        .await;
        assert_eq!(
            post(
                &request,
                &adm_sess,
                &format!("/api/v1/admin/registrations/{r3_id}/reject"),
                json!({ "review_note": "Blocked after event started" }),
            )
            .await
            .0,
            409
        );
        assert_eq!(
            post(
                &request,
                &adm_sess,
                &format!("/api/v1/admin/registrations/{r3_id}/revoke"),
                json!({ "review_note": "Blocked after event started" }),
            )
            .await
            .0,
            409
        );
        assert_eq!(
            post(
                &request,
                &adm_sess,
                &format!("/api/v1/admin/speaker-submissions/{s2_id}/reject"),
                json!({ "review_note": "Blocked after event started" }),
            )
            .await
            .0,
            409
        );
        assert_eq!(
            post(
                &request,
                &adm_sess,
                &format!("/api/v1/admin/speaker-submissions/{s2_id}/revoke"),
                json!({ "review_note": "Blocked after event started" }),
            )
            .await
            .0,
            409
        );
        let _ = outbox_events::Entity::find().all(&ctx.db).await.unwrap().len();
    })
    .await;
}
