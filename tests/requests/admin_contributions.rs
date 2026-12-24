//! Admin contribution endpoints (ADR-057, FEAT-002; design 2.4 AC 10-15, 11b, 32, 33, 52).

use axum_test::TestResponse;
use event_platform::{app::App, models::_entities::users, services::events as event_service};
use loco_rs::{app::AppContext, testing::prelude::*, TestServer};
use sea_orm::{ConnectionTrait, DbBackend, Statement, Value as DbValue};
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

use crate::{
    services::contributions_reconcile::{
        check_in, checked_in_attendee, completed_event, participation, question, rerun_events,
        scalar_i64, ticket, topic, volunteer,
    },
    support::{
        all_set_cookies, create_admin, create_user, execute, extract_cookie_value, insert_event,
        login, row, TestRequestSessionExt, TestSession, TEST_PASSWORD,
    },
};

pub(crate) const BASE: &str = "/api/v1/admin/contributions";

pub(crate) fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

pub(crate) async fn grant(ctx: &AppContext, user_id: i64, capability: &str) {
    execute(
        ctx,
        "INSERT INTO admin_capability_grants (user_id, capability, granted_via, grant_reason)
         VALUES ($1, $2, 'cli', 'Granted for a test')",
        vec![user_id.into(), capability.into()],
    )
    .await;
}

pub(crate) async fn admin_with(
    request: &TestServer,
    ctx: &AppContext,
    email: &str,
    capabilities: &[&str],
) -> (users::Model, TestSession) {
    let admin = create_admin(ctx, email).await;
    for capability in capabilities {
        grant(ctx, admin.id, capability).await;
    }
    let session = login(request, email, TEST_PASSWORD).await;
    (admin, session)
}

/// A fresh `admin_security_action` proof for the session (the step-up cookie's value).
pub(crate) async fn proof(request: &TestServer, session: &TestSession) -> String {
    let response = request
        .post("/api/v1/me/step-up/verify")
        .with_session(session)
        .json(&json!({ "action": "admin_security_action", "current_password": TEST_PASSWORD }))
        .await;
    assert_eq!(response.status_code(), 200, "{}", response.text());
    extract_cookie_value(&all_set_cookies(&response), "eh_step_up").expect("step-up cookie")
}

pub(crate) async fn write(
    request: &TestServer,
    session: &TestSession,
    path: &str,
    body: &Value,
    proof: Option<&str>,
) -> TestResponse {
    let mut req = request.post(&format!("{BASE}{path}")).with_session(session);
    if let Some(token) = proof {
        req = req.add_header("x-step-up-token", token.to_string());
    }
    req.json(body).await
}

async fn get(request: &TestServer, session: &TestSession, path: &str) -> (u16, Value) {
    let response = request
        .get(&format!("{BASE}{path}"))
        .with_session(session)
        .await;
    (response.status_code().as_u16(), json_body(&response.text()))
}

fn status_body(response: &TestResponse) -> (u16, Value) {
    (response.status_code().as_u16(), json_body(&response.text()))
}

pub(crate) fn key() -> String {
    Uuid::new_v4().to_string()
}

pub(crate) fn contributed_at() -> String {
    (chrono::Utc::now() - chrono::Duration::days(3))
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

pub(crate) fn special(points: i64, event: Option<Uuid>, idempotency_key: &str) -> Value {
    json!({
        "entry_type": "award",
        "kind": "special_contribution",
        "points": points,
        "contributed_at": contributed_at(),
        "event_id": event,
        "public_description": "Ran the registration desk",
        "internal_reason": "Thanked by the organizers",
        "idempotency_key": idempotency_key,
    })
}

fn organizer(event: Uuid, idempotency_key: &str) -> Value {
    json!({
        "entry_type": "award",
        "kind": "organizer_duty",
        "contributed_at": contributed_at(),
        "event_id": event,
        "internal_reason": "Organized the event",
        "idempotency_key": idempotency_key,
    })
}

pub(crate) fn adjustment(points: i64, idempotency_key: &str) -> Value {
    json!({
        "entry_type": "adjustment",
        "points": points,
        "contributed_at": contributed_at(),
        "public_description": "Correction",
        "internal_reason": "Points correction after review",
        "idempotency_key": idempotency_key,
    })
}

fn reason_body(idempotency_key: &str) -> Value {
    json!({ "internal_reason": "Reviewed by the team", "idempotency_key": idempotency_key })
}

async fn count(ctx: &AppContext, sql: &str) -> i64 {
    scalar_i64(ctx, sql, Vec::new()).await
}

async fn pid_of(ctx: &AppContext, table: &str, id: i64) -> Uuid {
    ctx.db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            format!("SELECT pid FROM {table} WHERE id = $1"),
            [id.into()],
        ))
        .await
        .unwrap()
        .unwrap()
        .try_get("", "pid")
        .unwrap()
}

/// The newest active award of `member` with `kind`: its pid.
async fn active_award(ctx: &AppContext, member_id: i64, kind: &str) -> Uuid {
    ctx.db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT e.pid FROM contribution_entries e
              WHERE e.member_user_id = $1 AND e.kind = $2 AND e.entry_type = 'award'
                AND NOT EXISTS (SELECT 1 FROM contribution_entries r WHERE r.reverses_entry_id = e.id)
              ORDER BY e.id DESC LIMIT 1",
            [member_id.into(), kind.into()],
        ))
        .await
        .unwrap()
        .expect("active award")
        .try_get("", "pid")
        .unwrap()
}

async fn total(ctx: &AppContext, member_id: i64) -> i64 {
    scalar_i64(
        ctx,
        "SELECT COALESCE(SUM(points), 0)::bigint FROM contribution_entries WHERE member_user_id = $1",
        vec![member_id.into()],
    )
    .await
}

async fn audit_rows(ctx: &AppContext, action: &str) -> Vec<Value> {
    ctx.db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT metadata, target_pid FROM admin_audit_logs WHERE action = $1 ORDER BY id",
            [action.into()],
        ))
        .await
        .unwrap()
        .into_iter()
        .map(|r| {
            let mut metadata: Value = r.try_get("", "metadata").unwrap();
            let target: Uuid = r.try_get("", "target_pid").unwrap();
            metadata["__target"] = json!(target);
            metadata
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// AC 14: access matrix; revocation takes effect on the next request.
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn ac14_guests_users_and_admins_without_a_capability_are_refused() {
    request::<App, _, _>(|request, ctx| async move {
        let member = create_user(&ctx, "lb-a-member@example.test", TEST_PASSWORD, true).await;
        for path in ["/access", "/members", "/rules", "/operations", "/queue"] {
            let response = request.get(&format!("{BASE}{path}")).await;
            assert_eq!(response.status_code(), 401, "{path}");
        }
        let user_session = login(&request, "lb-a-member@example.test", TEST_PASSWORD).await;
        let (status, body) = get(&request, &user_session, "/members").await;
        assert_eq!((status, body["error"].as_str()), (403, Some("forbidden")));

        let (admin, session) = admin_with(&request, &ctx, "lb-a-admin@example.test", &[]).await;
        let (status, body) = get(&request, &session, "/access").await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(
            body,
            json!({ "capabilities": [], "can_view": false, "can_manage": false, "can_configure": false })
        );
        for path in [
            "/members".to_string(),
            format!("/members/{}", member.pid),
            format!("/members/{}/entries", member.pid),
            "/holders".to_string(),
            "/negative-balances".to_string(),
            "/operations".to_string(),
            "/runs".to_string(),
            "/queue".to_string(),
            "/rules".to_string(),
        ] {
            let (status, body) = get(&request, &session, &path).await;
            assert_eq!(status, 403, "{path}: {body}");
            assert_eq!(body["error"], "contribution_capability_required", "{path}");
            assert_eq!(body["errors"]["capability"], "contributions.view");
        }
        let token = proof(&request, &session).await;
        let response = write(
            &request,
            &session,
            &format!("/members/{}/entries", member.pid),
            &special(10, None, &key()),
            Some(&token),
        )
        .await;
        let (status, body) = status_body(&response);
        assert_eq!(status, 403, "{body}");
        assert_eq!(body["errors"]["capability"], "contributions.manage");

        // A view grant opens the reads, not the writes.
        grant(&ctx, admin.id, "contributions.view").await;
        let (status, _) = get(&request, &session, "/members").await;
        assert_eq!(status, 200);
        let response = write(
            &request,
            &session,
            &format!("/members/{}/entries", member.pid),
            &special(10, None, &key()),
            Some(&token),
        )
        .await;
        assert_eq!(response.status_code(), 403);

        // Revocation takes effect on the next request.
        execute(
            &ctx,
            "UPDATE admin_capability_grants SET revoked_at = now(), revoked_via = 'cli',
                    revoke_reason = 'Left the team' WHERE user_id = $1",
            vec![admin.id.into()],
        )
        .await;
        let (status, _) = get(&request, &session, "/members").await;
        assert_eq!(status, 403);
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// AC 11, 11b, 12: record and adjust need step-up, a reason and a key; replays; no negatives.
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
#[allow(clippy::too_many_lines)]
async fn ac11_ac12_record_and_adjust_with_step_up_idempotency_and_the_no_negative_rule() {
    request::<App, _, _>(|request, ctx| async move {
        let (admin, session) = admin_with(
            &request,
            &ctx,
            "lb-b-admin@example.test",
            &["contributions.manage"],
        )
        .await;
        let member = create_user(&ctx, "lb-b-member@example.test", TEST_PASSWORD, true).await;
        let (_, event_pid) = completed_event(&ctx, admin.id).await;
        let path = format!("/members/{}/entries", member.pid);

        let k1 = key();
        let body = special(30, Some(event_pid), &k1);
        let (status, err) = status_body(&write(&request, &session, &path, &body, None).await);
        assert_eq!(status, 403, "{err}");
        assert_eq!(err["error"], "step_up_required");
        assert_eq!(err["errors"]["action"], "admin_security_action");

        let token = proof(&request, &session).await;
        let response = write(&request, &session, &path, &body, Some(&token)).await;
        let (status, result) = status_body(&response);
        assert_eq!(status, 200, "{result}");
        assert!(response.maybe_header("idempotency-replayed").is_none());
        assert_eq!(response.header("cache-control"), "no-store");
        assert_eq!(result["operation_type"], "manual_award");
        assert_eq!(result["member_id"], json!(member.pid));
        assert_eq!(result["total_after"], 30);
        assert_eq!(result["entries"][0]["kind"], "special_contribution");
        assert_eq!(result["entries"][0]["points"], 30);
        assert_eq!(result["tier_changes"], json!([]));
        let audits = audit_rows(&ctx, "contribution.recorded").await;
        assert_eq!(audits.len(), 1);
        assert_eq!(audits[0]["__target"], json!(member.pid));
        assert_eq!(audits[0]["points"], 30);
        assert_eq!(audits[0]["internal_reason"], "Thanked by the organizers");

        // AC 11b: a replay returns the stored result without a proof and writes nothing.
        let replay = write(&request, &session, &path, &body, None).await;
        let (status, replayed) = status_body(&replay);
        assert_eq!(status, 200, "{replayed}");
        assert_eq!(replay.header("idempotency-replayed"), "true");
        assert_eq!(replayed, result);
        assert_eq!(
            count(&ctx, "SELECT COUNT(*)::bigint FROM contribution_entries").await,
            1
        );
        assert_eq!(
            count(&ctx, "SELECT COUNT(*)::bigint FROM contribution_operations").await,
            1
        );
        assert_eq!(audit_rows(&ctx, "contribution.recorded").await.len(), 1);
        let (status, err) = status_body(
            &write(
                &request,
                &session,
                &path,
                &special(31, Some(event_pid), &k1),
                None,
            )
            .await,
        );
        assert_eq!(
            (status, err["error"].as_str()),
            (409, Some("idempotency_key_reused"))
        );

        // AC 12: a deduction below zero is refused on the net result.
        let token = proof(&request, &session).await;
        let (status, err) = status_body(
            &write(
                &request,
                &session,
                &path,
                &adjustment(-31, &key()),
                Some(&token),
            )
            .await,
        );
        assert_eq!(status, 409, "{err}");
        assert_eq!(err["error"], "contribution_total_negative");
        assert_eq!(err["errors"]["total_after"], -1);
        let (status, result) = status_body(
            &write(
                &request,
                &session,
                &path,
                &adjustment(-30, &key()),
                Some(&token),
            )
            .await,
        );
        assert_eq!(status, 200, "{result}");
        assert_eq!(result["operation_type"], "adjustment");
        assert_eq!(result["total_after"], 0);
        assert_eq!(audit_rows(&ctx, "contribution.adjusted").await.len(), 1);

        // Organizer duty uses its rule, once per member and event.
        let token = proof(&request, &session).await;
        let (status, result) = status_body(
            &write(
                &request,
                &session,
                &path,
                &organizer(event_pid, &key()),
                Some(&token),
            )
            .await,
        );
        assert_eq!(status, 200, "{result}");
        assert_eq!(result["entries"][0]["points"], 40);
        let token = proof(&request, &session).await;
        let (status, err) = status_body(
            &write(
                &request,
                &session,
                &path,
                &organizer(event_pid, &key()),
                Some(&token),
            )
            .await,
        );
        assert_eq!(
            (status, err["error"].as_str()),
            (409, Some("contribution_already_awarded"))
        );
        let mut with_points = organizer(event_pid, &key());
        with_points["points"] = json!(40);
        let (status, err) =
            status_body(&write(&request, &session, &path, &with_points, Some(&token)).await);
        assert_eq!(status, 400, "{err}");
        assert_eq!(err["errors"]["points"][0]["code"], "not_allowed");

        // An event that is not completed, an unknown event or member, an automatic kind.
        let published = insert_event(&ctx, admin.id, "published", &[]).await;
        let (status, err) = status_body(
            &write(
                &request,
                &session,
                &path,
                &special(5, Some(Uuid::parse_str(&published).unwrap()), &key()),
                Some(&token),
            )
            .await,
        );
        assert_eq!(
            (status, err["error"].as_str()),
            (409, Some("contribution_event_not_completed"))
        );
        let (status, _) = status_body(
            &write(
                &request,
                &session,
                &path,
                &special(5, Some(Uuid::new_v4()), &key()),
                Some(&token),
            )
            .await,
        );
        assert_eq!(status, 404);
        let (status, _) = status_body(
            &write(
                &request,
                &session,
                &format!("/members/{}/entries", Uuid::new_v4()),
                &special(5, None, &key()),
                Some(&token),
            )
            .await,
        );
        assert_eq!(status, 404);
        let mut automatic = special(5, None, &key());
        automatic["kind"] = json!("event_attendance");
        let (status, err) =
            status_body(&write(&request, &session, &path, &automatic, Some(&token)).await);
        assert_eq!(
            (status, err["error"].as_str()),
            (400, Some("contribution_kind_not_allowed"))
        );
        let mut no_reason = special(5, None, &key());
        no_reason["internal_reason"] = json!("  ok ");
        let (status, err) =
            status_body(&write(&request, &session, &path, &no_reason, Some(&token)).await);
        assert_eq!(status, 400, "{err}");
        assert_eq!(err["errors"]["internal_reason"][0]["code"], "length");
        let mut no_key = special(5, None, &key());
        no_key["idempotency_key"] = Value::Null;
        let (status, err) =
            status_body(&write(&request, &session, &path, &no_key, Some(&token)).await);
        assert_eq!(status, 400);
        assert_eq!(err["errors"]["idempotency_key"][0]["code"], "required");
        assert_eq!(total(&ctx, member.id).await, 40);
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// AC 13: no self-adjustment; the bulk preview lists the actor as excluded.
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn ac13_admins_cannot_adjust_their_own_contributions() {
    request::<App, _, _>(|request, ctx| async move {
        let (admin, session) = admin_with(
            &request,
            &ctx,
            "lb-c-admin@example.test",
            &["contributions.manage"],
        )
        .await;
        let member = create_user(&ctx, "lb-c-member@example.test", TEST_PASSWORD, true).await;
        let (_, event_pid) = completed_event(&ctx, admin.id).await;
        let token = proof(&request, &session).await;
        let (status, err) = status_body(
            &write(
                &request,
                &session,
                &format!("/members/{}/entries", admin.pid),
                &special(10, None, &key()),
                Some(&token),
            )
            .await,
        );
        assert_eq!(status, 403, "{err}");
        assert_eq!(err["error"], "contribution_self_adjustment_forbidden");

        let unknown = Uuid::new_v4();
        let response = write(
            &request,
            &session,
            &format!("/events/{event_pid}/bulk-preview"),
            &json!({
                "kind": "organizer_duty",
                "member_ids": [admin.pid, member.pid, unknown],
            }),
            None,
        )
        .await;
        let (status, preview) = status_body(&response);
        assert_eq!(status, 200, "{preview}");
        let statuses: std::collections::HashMap<String, String> = preview["members"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| {
                (
                    m["id"].as_str().unwrap().to_string(),
                    m["status"].as_str().unwrap().to_string(),
                )
            })
            .collect();
        assert_eq!(statuses[&admin.pid.to_string()], "excluded_self");
        assert_eq!(statuses[&member.pid.to_string()], "will_award");
        assert_eq!(statuses[&unknown.to_string()], "not_found");
        assert_eq!(
            count(&ctx, "SELECT COUNT(*)::bigint FROM contribution_entries").await,
            0
        );
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// AC 15: an admin reversal is sticky; credit source re-awards once.
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn ac15_admin_reversals_are_sticky_and_credit_source_re_awards_once() {
    request::<App, _, _>(|request, ctx| async move {
        let (admin, session) = admin_with(
            &request,
            &ctx,
            "lb-d-admin@example.test",
            &["contributions.manage"],
        )
        .await;
        let member = create_user(&ctx, "lb-d-member@example.test", TEST_PASSWORD, true).await;
        let (event_id, event_pid) = completed_event(&ctx, admin.id).await;
        let check_in_id = checked_in_attendee(&ctx, event_id, member.id, admin.id).await;
        assert_eq!(rerun_events(&ctx, &[event_id]).await, 1);
        let award = active_award(&ctx, member.id, "event_attendance").await;

        let token = proof(&request, &session).await;
        let (status, result) = status_body(
            &write(
                &request,
                &session,
                &format!("/entries/{award}/reverse"),
                &reason_body(&key()),
                Some(&token),
            )
            .await,
        );
        assert_eq!(status, 200, "{result}");
        assert_eq!(result["operation_type"], "reversal");
        assert_eq!(result["entries"][0]["entry_type"], "reversal");
        assert_eq!(result["entries"][0]["points"], -10);
        assert_eq!(result["total_after"], 0);
        assert_eq!(rerun_events(&ctx, &[event_id]).await, 0, "the reversal is sticky");

        // `manage` includes `view`.
        let (status, sources) = get(
            &request,
            &session,
            &format!("/members/{}/sources?event_id={event_pid}", member.pid),
        )
        .await;
        assert_eq!(status, 200, "{sources}");
        assert_eq!(sources["data"][0]["sticky"], true);
        assert_eq!(sources["data"][0]["condition"], "admin_sticky");

        let check_in_pid = pid_of(&ctx, "event_check_ins", check_in_id).await;
        let credit = json!({
            "source_type": "event_check_in",
            "source_id": check_in_pid,
            "internal_reason": "Attendance confirmed by the host",
            "idempotency_key": key(),
        });
        let token = proof(&request, &session).await;
        let path = format!("/members/{}/credit-source", member.pid);
        let (status, result) =
            status_body(&write(&request, &session, &path, &credit, Some(&token)).await);
        assert_eq!(status, 200, "{result}");
        assert_eq!(result["entries"][0]["kind"], "event_attendance");
        assert_eq!(result["total_after"], 10);
        let mut again = credit.clone();
        again["idempotency_key"] = json!(key());
        let token = proof(&request, &session).await;
        let (status, err) = status_body(&write(&request, &session, &path, &again, Some(&token)).await);
        assert_eq!((status, err["error"].as_str()), (409, Some("contribution_already_awarded")));
        assert_eq!(rerun_events(&ctx, &[event_id]).await, 0);

        // Reversing a reversal, or a row twice, is refused.
        let reversal: Uuid = ctx
            .db
            .query_one_raw(Statement::from_string(
                DbBackend::Postgres,
                "SELECT pid FROM contribution_entries WHERE entry_type = 'reversal' ORDER BY id LIMIT 1",
            ))
            .await
            .unwrap()
            .unwrap()
            .try_get("", "pid")
            .unwrap();
        for (entry, reason) in [(reversal, "is_reversal"), (award, "already_reversed")] {
            let (status, err) = status_body(
                &write(
                    &request,
                    &session,
                    &format!("/entries/{entry}/reverse"),
                    &reason_body(&key()),
                    Some(&token),
                )
                .await,
            );
            assert_eq!(status, 409, "{err}");
            assert_eq!(err["error"], "contribution_entry_not_reversible");
            assert_eq!(err["errors"]["reason"], reason);
        }
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// AC 32: credit source eligibility, no-show, and presence-tier changes in the same operation.
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
#[allow(clippy::too_many_lines)]
async fn ac32_credit_source_eligibility_and_tier_changes() {
    request::<App, _, _>(|request, ctx| async move {
        let (admin, session) = admin_with(
            &request,
            &ctx,
            "lb-e-admin@example.test",
            &["contributions.manage"],
        )
        .await;
        let m1 = create_user(&ctx, "lb-e-m1@example.test", TEST_PASSWORD, true).await;
        let author_admin = create_admin(&ctx, "lb-e-author@example.test").await;
        let (event_id, _) = completed_event(&ctx, admin.id).await;

        let credit = |member: Uuid, source_type: &str, source: Uuid| {
            (
                format!("/members/{member}/credit-source"),
                json!({
                    "source_type": source_type,
                    "source_id": source,
                    "internal_reason": "Checked with the organizers",
                    "idempotency_key": key(),
                }),
            )
        };
        let token = proof(&request, &session).await;

        let rejected = participation(&ctx, event_id, m1.id, "speaker", "rejected").await;
        let (_, anonymous) = question(&ctx, event_id, m1.id, true, Some(admin.id)).await;
        let (_, open_topic) = topic(&ctx, m1.id, "open").await;
        let (self_topic_id, self_topic) = topic(&ctx, author_admin.id, "accepted_for_cfp").await;
        execute(
            &ctx,
            "INSERT INTO admin_audit_logs (pid, actor_user_id, action, target_type, target_pid, metadata)
             SELECT gen_random_uuid(), $1, 'topic_request.moderated', 'topic_request', pid,
                    '{\"from_status\": \"open\", \"to_status\": \"accepted_for_cfp\"}'::jsonb
               FROM community_topic_requests WHERE id = $2",
            vec![author_admin.id.into(), self_topic_id.into()],
        )
        .await;
        let published_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[("starts_at", "now() - interval '1 hour'")],
        )
        .await;
        let published = row(&ctx, &published_pid).await;
        let open_check_in = checked_in_attendee(&ctx, published.id, m1.id, admin.id).await;

        let cases = [
            (
                m1.pid,
                "event_participation",
                pid_of(&ctx, "event_participations", rejected).await,
                "participation_not_approved",
            ),
            (m1.pid, "event_question", anonymous, "anonymous_question"),
            (m1.pid, "topic_request", open_topic, "topic_not_approved"),
            (
                author_admin.pid,
                "topic_request",
                self_topic,
                "self_verified",
            ),
            (
                m1.pid,
                "event_check_in",
                pid_of(&ctx, "event_check_ins", open_check_in).await,
                "event_not_completed",
            ),
        ];
        for (member, source_type, source, condition) in cases {
            let (path, body) = credit(member, source_type, source);
            let (status, err) =
                status_body(&write(&request, &session, &path, &body, Some(&token)).await);
            assert_eq!(status, 409, "{condition}: {err}");
            assert_eq!(err["error"], "contribution_source_not_entitled");
            assert_eq!(err["errors"]["condition"], condition);
        }
        // A source of another member is not found.
        let (path, body) = credit(author_admin.pid, "event_question", anonymous);
        let (status, err) =
            status_body(&write(&request, &session, &path, &body, Some(&token)).await);
        assert_eq!(
            (status, err["error"].as_str()),
            (404, Some("contribution_source_not_found"))
        );

        // A speaker no-show is accepted.
        let speaker = create_user(&ctx, "lb-e-speaker@example.test", TEST_PASSWORD, true).await;
        let (e2, _) = completed_event(&ctx, admin.id).await;
        checked_in_attendee(&ctx, e2, m1.id, admin.id).await;
        let talk = participation(&ctx, e2, speaker.id, "speaker", "approved").await;
        ticket(&ctx, talk).await;
        rerun_events(&ctx, &[e2]).await;
        assert_eq!(
            total(&ctx, speaker.id).await,
            0,
            "a no-show earns nothing automatically"
        );
        let (path, body) = credit(
            speaker.pid,
            "event_participation",
            pid_of(&ctx, "event_participations", talk).await,
        );
        let (status, result) =
            status_body(&write(&request, &session, &path, &body, Some(&token)).await);
        assert_eq!(status, 200, "{result}");
        assert_eq!(result["entries"][0]["kind"], "speaker_talk");
        assert_eq!(result["entries"][0]["points"], 50);

        // An admin reversal of a speaker award awards attendance in the same operation, and
        // crediting the talk again reverses that attendance.
        let host = create_user(&ctx, "lb-e-host@example.test", TEST_PASSWORD, true).await;
        let (e3, _) = completed_event(&ctx, admin.id).await;
        let host_talk = participation(&ctx, e3, host.id, "speaker", "approved").await;
        let (host_ticket, _) = ticket(&ctx, host_talk).await;
        check_in(&ctx, e3, host.id, host_ticket, admin.id).await;
        rerun_events(&ctx, &[e3]).await;
        let speaker_award = active_award(&ctx, host.id, "speaker_talk").await;
        let token = proof(&request, &session).await;
        let (status, result) = status_body(
            &write(
                &request,
                &session,
                &format!("/entries/{speaker_award}/reverse"),
                &reason_body(&key()),
                Some(&token),
            )
            .await,
        );
        assert_eq!(status, 200, "{result}");
        assert_eq!(
            result["tier_changes"].as_array().unwrap().len(),
            1,
            "{result}"
        );
        assert_eq!(result["tier_changes"][0]["kind"], "event_attendance");
        assert_eq!(result["tier_changes"][0]["points"], 10);
        assert_eq!(result["total_after"], 10);
        let audits = audit_rows(&ctx, "contribution.reversed").await;
        assert_eq!(
            audits.last().unwrap()["tier_changes"][0]["kind"],
            "event_attendance"
        );
        let reason: String = ctx
            .db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT system_reason FROM contribution_entries
                  WHERE member_user_id = $1 AND kind = 'event_attendance'",
                [host.id.into()],
            ))
            .await
            .unwrap()
            .unwrap()
            .try_get("", "system_reason")
            .unwrap();
        assert_eq!(reason, "admin_tier_change");

        let (path, body) = credit(
            host.pid,
            "event_participation",
            pid_of(&ctx, "event_participations", host_talk).await,
        );
        let token = proof(&request, &session).await;
        let (status, result) =
            status_body(&write(&request, &session, &path, &body, Some(&token)).await);
        assert_eq!(status, 200, "{result}");
        assert_eq!(result["entries"][0]["points"], 50);
        assert_eq!(result["tier_changes"][0]["entry_type"], "reversal");
        assert_eq!(result["tier_changes"][0]["points"], -10);
        assert_eq!(result["total_after"], 50);
        assert_eq!(rerun_events(&ctx, &[e3]).await, 0);
        let audits = audit_rows(&ctx, "contribution.source_credited").await;
        assert_eq!(audits.last().unwrap()["tier_changes"][0]["points"], -10);
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// R3-11: replace, including a replaced row whose event was deleted.
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn replace_reverses_and_records_atomically_even_after_the_event_was_deleted() {
    request::<App, _, _>(|request, ctx| async move {
        let (admin, session) = admin_with(
            &request,
            &ctx,
            "lb-f-admin@example.test",
            &["contributions.manage"],
        )
        .await;
        let member = create_user(&ctx, "lb-f-member@example.test", TEST_PASSWORD, true).await;
        let (_, event_pid) = completed_event(&ctx, admin.id).await;
        let path = format!("/members/{}/entries", member.pid);
        let token = proof(&request, &session).await;
        let (status, recorded) = status_body(
            &write(
                &request,
                &session,
                &path,
                &organizer(event_pid, &key()),
                Some(&token),
            )
            .await,
        );
        assert_eq!(status, 200, "{recorded}");
        let organizer_entry = recorded["entries"][0]["id"].as_str().unwrap().to_string();

        let replace_path = format!("/entries/{organizer_entry}/replace");
        let token = proof(&request, &session).await;
        let (status, err) = status_body(
            &write(
                &request,
                &session,
                &replace_path,
                &special(25, Some(Uuid::new_v4()), &key()),
                Some(&token),
            )
            .await,
        );
        assert_eq!(status, 404, "{err}");
        let published = insert_event(&ctx, admin.id, "published", &[]).await;
        let (status, err) = status_body(
            &write(
                &request,
                &session,
                &replace_path,
                &special(25, Some(Uuid::parse_str(&published).unwrap()), &key()),
                Some(&token),
            )
            .await,
        );
        assert_eq!(
            (status, err["error"].as_str()),
            (409, Some("contribution_event_not_completed"))
        );

        let (status, result) = status_body(
            &write(
                &request,
                &session,
                &replace_path,
                &special(25, None, &key()),
                Some(&token),
            )
            .await,
        );
        assert_eq!(status, 200, "{result}");
        assert_eq!(result["operation_type"], "replacement");
        assert_eq!(result["entries"][0]["entry_type"], "reversal");
        assert_eq!(result["entries"][0]["points"], -40);
        assert_eq!(result["entries"][1]["kind"], "special_contribution");
        assert_eq!(result["total_after"], 25);
        let replaces = scalar_i64(
            &ctx,
            "SELECT COUNT(*)::bigint FROM contribution_entries n
               JOIN contribution_entries o ON o.id = n.replaces_entry_id
              WHERE o.pid = $1",
            vec![Uuid::parse_str(&organizer_entry).unwrap().into()],
        )
        .await;
        assert_eq!(replaces, 1);
        assert_eq!(audit_rows(&ctx, "contribution.replaced").await.len(), 1);

        // The replaced row's event is deleted: the reversal half proceeds with event_id NULL.
        let (_, e2_pid) = completed_event(&ctx, admin.id).await;
        let token = proof(&request, &session).await;
        let (_, recorded) = status_body(
            &write(
                &request,
                &session,
                &path,
                &organizer(e2_pid, &key()),
                Some(&token),
            )
            .await,
        );
        let entry = recorded["entries"][0]["id"].as_str().unwrap().to_string();
        event_service::delete(&ctx, &admin.to_actor().unwrap(), &e2_pid.to_string())
            .await
            .expect("delete the event");
        let token = proof(&request, &session).await;
        let (status, result) = status_body(
            &write(
                &request,
                &session,
                &format!("/entries/{entry}/replace"),
                &adjustment(5, &key()),
                Some(&token),
            )
            .await,
        );
        assert_eq!(status, 200, "{result}");
        let reversal_event: Option<i64> = ctx
            .db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT event_id FROM contribution_entries WHERE pid = $1",
                [
                    Uuid::parse_str(result["entries"][0]["id"].as_str().unwrap())
                        .unwrap()
                        .into(),
                ],
            ))
            .await
            .unwrap()
            .unwrap()
            .try_get("", "event_id")
            .unwrap();
        assert_eq!(reversal_event, None);
        assert_eq!(total(&ctx, member.id).await, 30);
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// AC 33: bulk candidates, preview and award.
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
#[allow(clippy::too_many_lines)]
async fn ac33_bulk_preview_and_award() {
    request::<App, _, _>(|request, ctx| async move {
        let (admin, session) = admin_with(
            &request,
            &ctx,
            "lb-g-admin@example.test",
            &["contributions.manage"],
        )
        .await;
        let a = create_user(&ctx, "lb-g-a@example.test", TEST_PASSWORD, true).await;
        let b = create_user(&ctx, "lb-g-b@example.test", TEST_PASSWORD, true).await;
        let c = create_user(&ctx, "lb-g-c@example.test", TEST_PASSWORD, true).await;
        execute(
            &ctx,
            "UPDATE users SET status = 'suspended', status_reason = 'test', status_changed_at = now() WHERE id = $1",
            vec![b.id.into()],
        )
        .await;
        let (event_id, event_pid) = completed_event(&ctx, admin.id).await;
        checked_in_attendee(&ctx, event_id, a.id, admin.id).await;
        volunteer(&ctx, event_id, c.id, admin.id, "completed", Some(admin.id)).await;
        rerun_events(&ctx, &[event_id]).await;

        let (status, candidates) = get(
            &request,
            &session,
            &format!("/events/{event_pid}/bulk-candidates?role=attendee"),
        )
        .await;
        assert_eq!(status, 200, "{candidates}");
        assert_eq!(candidates["meta"]["total_items"], 1);
        assert_eq!(candidates["data"][0]["id"], json!(a.pid));
        assert_eq!(candidates["data"][0]["roles"], json!(["attendee"]));
        let (status, candidates) =
            get(&request, &session, &format!("/events/{event_pid}/bulk-candidates")).await;
        assert_eq!(status, 200);
        assert_eq!(candidates["meta"]["total_items"], 2);

        let preview_path = format!("/events/{event_pid}/bulk-preview");
        let (status, err) = status_body(
            &write(
                &request,
                &session,
                &preview_path,
                &json!({ "kind": "organizer_duty", "points": 40, "member_ids": [a.pid] }),
                None,
            )
            .await,
        );
        assert_eq!((status, err["errors"]["points"][0]["code"].as_str()), (400, Some("not_allowed")));
        let (status, err) = status_body(
            &write(
                &request,
                &session,
                &preview_path,
                &json!({ "kind": "special_contribution", "member_ids": [a.pid] }),
                None,
            )
            .await,
        );
        assert_eq!((status, err["errors"]["points"][0]["code"].as_str()), (400, Some("required")));

        let members = json!([admin.pid, a.pid, b.pid, c.pid, Uuid::new_v4()]);
        let preview_body = json!({ "kind": "organizer_duty", "member_ids": members });
        let (status, preview) =
            status_body(&write(&request, &session, &preview_path, &preview_body, None).await);
        assert_eq!(status, 200, "{preview}");
        assert_eq!(preview["points_each"], 40);
        assert_eq!(preview["totals"], json!({ "will_award": 3, "points": 120 }));
        let by_id = |id: Uuid| {
            preview["members"]
                .as_array()
                .unwrap()
                .iter()
                .find(|m| m["id"] == json!(id))
                .cloned()
                .unwrap()
        };
        assert_eq!(by_id(admin.pid)["status"], "excluded_self");
        assert_eq!(by_id(b.pid)["account_inactive"], true);
        assert_eq!(by_id(b.pid)["status"], "will_award");
        assert_eq!(by_id(c.pid)["has_volunteer_award"], true);
        let hash = preview["preview_hash"].as_str().unwrap().to_string();
        assert_eq!(hash.len(), 64);

        let award_path = format!("/events/{event_pid}/bulk-award");
        let mut award = preview_body.clone();
        award["preview_hash"] = json!("0".repeat(64));
        award["internal_reason"] = json!("Organizing team of the meetup");
        award["idempotency_key"] = json!(key());
        let token = proof(&request, &session).await;
        let (status, err) = status_body(&write(&request, &session, &award_path, &award, Some(&token)).await);
        assert_eq!(status, 409, "{err}");
        assert_eq!(err["error"], "bulk_preview_stale");
        assert_eq!(err["errors"]["preview"]["preview_hash"], json!(hash));

        award["preview_hash"] = json!(hash);
        award["idempotency_key"] = json!(key());
        let (status, result) =
            status_body(&write(&request, &session, &award_path, &award, Some(&token)).await);
        assert_eq!(status, 200, "{result}");
        assert_eq!(result["awarded"], 3);
        assert_eq!(result["points"], 120);
        assert_eq!(result["entries"].as_array().unwrap().len(), 3);
        assert_eq!(total(&ctx, b.id).await, 40, "inactive accounts are awarded");
        let audits = audit_rows(&ctx, "contribution.bulk_awarded").await;
        assert_eq!(audits.len(), 1);
        assert_eq!(audits[0]["__target"], json!(event_pid));
        assert_eq!(audits[0]["awarded_count"], 3);

        let (_, again) =
            status_body(&write(&request, &session, &preview_path, &preview_body, None).await);
        let statuses: Vec<&str> = again["members"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["status"].as_str().unwrap())
            .collect();
        assert_eq!(
            statuses.iter().filter(|s| **s == "already_awarded").count(),
            3,
            "{again}"
        );
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// AC 9, 10: rule versions and history re-score.
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn ac9_rule_versions_need_configure_and_are_unique_per_kind_and_time() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, manager) = admin_with(
            &request,
            &ctx,
            "lb-h-manager@example.test",
            &["contributions.manage"],
        )
        .await;
        let (_, session) = admin_with(
            &request,
            &ctx,
            "lb-h-config@example.test",
            &["contributions.configure"],
        )
        .await;
        let at = (chrono::Utc::now() + chrono::Duration::hours(1))
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        let body = |k: String| {
            json!({
                "kind": "event_attendance",
                "points": 12,
                "enabled": true,
                "effective_from": at,
                "internal_reason": "Attendance is worth more from now on",
                "idempotency_key": k,
            })
        };
        let token = proof(&request, &manager).await;
        let (status, err) =
            status_body(&write(&request, &manager, "/rules", &body(key()), Some(&token)).await);
        assert_eq!(
            (status, err["errors"]["capability"].as_str()),
            (403, Some("contributions.configure"))
        );

        let token = proof(&request, &session).await;
        let (status, result) =
            status_body(&write(&request, &session, "/rules", &body(key()), Some(&token)).await);
        assert_eq!(status, 200, "{result}");
        assert_eq!(result["operation_type"], "rule_version");
        assert!(result["rule_id"].is_string());
        let (status, rules) = get(&request, &session, "/rules").await;
        assert_eq!(status, 200);
        let attendance: Vec<&Value> = rules["data"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["kind"] == "event_attendance")
            .collect();
        assert_eq!(attendance.len(), 2);
        assert_eq!(attendance[0]["points"], 12);
        assert_eq!(attendance[0]["in_force"], false, "it starts in an hour");
        assert_eq!(attendance[1]["in_force"], true);
        assert_eq!(
            audit_rows(&ctx, "contribution_rule.versioned").await.len(),
            1
        );

        let token = proof(&request, &session).await;
        let (status, err) =
            status_body(&write(&request, &session, "/rules", &body(key()), Some(&token)).await);
        assert_eq!(
            (status, err["error"].as_str()),
            (409, Some("contribution_rule_version_exists"))
        );
        let mut past = body(key());
        past["effective_from"] = json!("2020-01-01T00:00:00Z");
        let (status, err) =
            status_body(&write(&request, &session, "/rules", &past, Some(&token)).await);
        assert_eq!(
            (status, err["errors"]["effective_from"][0]["code"].as_str()),
            (400, Some("out_of_range"))
        );
    })
    .await;
}

#[tokio::test]
#[serial]
#[allow(clippy::too_many_lines)]
async fn ac10_rescore_preview_apply_replay_actor_and_tier_fallbacks() {
    request::<App, _, _>(|request, ctx| async move {
        let (first, first_session) = admin_with(
            &request,
            &ctx,
            "lb-i-first@example.test",
            &["contributions.configure"],
        )
        .await;
        let (_, session) = admin_with(
            &request,
            &ctx,
            "lb-i-second@example.test",
            &["contributions.configure"],
        )
        .await;
        let member = create_user(&ctx, "lb-i-member@example.test", TEST_PASSWORD, true).await;
        let host = create_user(&ctx, "lb-i-host@example.test", TEST_PASSWORD, true).await;
        let (event_id, _) = completed_event(&ctx, first.id).await;
        checked_in_attendee(&ctx, event_id, member.id, first.id).await;
        checked_in_attendee(&ctx, event_id, first.id, member.id).await;
        let talk = participation(&ctx, event_id, host.id, "speaker", "approved").await;
        let (host_ticket, _) = ticket(&ctx, talk).await;
        check_in(&ctx, event_id, host.id, host_ticket, first.id).await;
        rerun_events(&ctx, &[event_id]).await;
        let before = count(&ctx, "SELECT COUNT(*)::bigint FROM contribution_entries").await;
        assert_eq!(before, 3);

        let from = (chrono::Utc::now() - chrono::Duration::days(1))
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        let rescore = json!({ "kind": "event_attendance", "effective_from": from, "points": 15 });
        let (status, preview) =
            status_body(&write(&request, &first_session, "/rescore/preview", &rescore, None).await);
        assert_eq!(status, 200, "{preview}");
        assert_eq!(preview["actor_affected"], true);
        assert_eq!(preview["affected"].as_array().unwrap().len(), 2);
        assert_eq!(preview["points_delta"], 10);
        assert_eq!(preview["affected"][0]["new_points"], 15);
        assert_eq!(
            count(&ctx, "SELECT COUNT(*)::bigint FROM contribution_entries").await,
            before,
            "a preview writes nothing"
        );
        let hash = preview["preview_hash"].as_str().unwrap().to_string();
        let mut apply = rescore.clone();
        apply["preview_hash"] = json!(hash);
        apply["internal_reason"] = json!("Attendance was underrated");
        apply["idempotency_key"] = json!(key());
        let token = proof(&request, &first_session).await;
        let (status, err) =
            status_body(&write(&request, &first_session, "/rescore", &apply, Some(&token)).await);
        assert_eq!(
            (status, err["error"].as_str()),
            (403, Some("contribution_self_adjustment_forbidden"))
        );

        // Another configure holder applies it.
        let (status, preview2) =
            status_body(&write(&request, &session, "/rescore/preview", &rescore, None).await);
        assert_eq!(status, 200);
        assert_eq!(preview2["actor_affected"], false);
        assert_eq!(preview2["preview_hash"], json!(hash));
        let token = proof(&request, &session).await;
        let response = write(&request, &session, "/rescore", &apply, Some(&token)).await;
        let (status, result) = status_body(&response);
        assert_eq!(status, 200, "{result}");
        assert_eq!(result["replaced_count"], 2);
        assert_eq!(result["award_count"], 2);
        assert_eq!(result["points_delta"], 10);
        assert_eq!(total(&ctx, member.id).await, 15);
        let rows = ctx
            .db
            .query_all_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT entry_type, origin, system_reason, points FROM contribution_entries
                  WHERE member_user_id = $1 ORDER BY id",
                [member.id.into()],
            ))
            .await
            .unwrap();
        let shape: Vec<(String, String, Option<String>, i32)> = rows
            .iter()
            .map(|r| {
                (
                    r.try_get("", "entry_type").unwrap(),
                    r.try_get("", "origin").unwrap(),
                    r.try_get("", "system_reason").unwrap(),
                    r.try_get("", "points").unwrap(),
                )
            })
            .collect();
        assert_eq!(
            shape[1..],
            [
                (
                    "reversal".to_string(),
                    "system".to_string(),
                    Some("rescore".to_string()),
                    -10
                ),
                (
                    "award".to_string(),
                    "system".to_string(),
                    Some("rescore".to_string()),
                    15
                ),
            ]
        );
        assert_eq!(audit_rows(&ctx, "contribution.rescored").await.len(), 1);
        let after = count(&ctx, "SELECT COUNT(*)::bigint FROM contribution_entries").await;
        let replay = write(&request, &session, "/rescore", &apply, None).await;
        assert_eq!(replay.status_code(), 200);
        assert_eq!(replay.header("idempotency-replayed"), "true");
        assert_eq!(
            count(&ctx, "SELECT COUNT(*)::bigint FROM contribution_entries").await,
            after
        );

        // Disabling the main speaker talk falls back to attendance for the host.
        // Talks are contributed at the event start (three days ago).
        let talks_from = (chrono::Utc::now() - chrono::Duration::days(5))
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        let disable =
            json!({ "kind": "speaker_talk", "effective_from": talks_from, "enabled": false });
        let (status, preview) =
            status_body(&write(&request, &session, "/rescore/preview", &disable, None).await);
        assert_eq!(status, 200, "{preview}");
        assert_eq!(
            preview["affected"].as_array().unwrap().len(),
            1,
            "{preview}"
        );
        assert_eq!(preview["affected"][0]["new_points"], Value::Null);
        assert_eq!(preview["fallback_rows"][0]["kind"], "event_attendance");
        assert_eq!(preview["fallback_rows"][0]["points"], 15);
        let mut apply = disable.clone();
        apply["preview_hash"] = preview["preview_hash"].clone();
        apply["internal_reason"] = json!("Talks were double counted");
        apply["idempotency_key"] = json!(key());
        let token = proof(&request, &session).await;
        let (status, result) =
            status_body(&write(&request, &session, "/rescore", &apply, Some(&token)).await);
        assert_eq!(status, 200, "{result}");
        assert_eq!(total(&ctx, host.id).await, 15);
        let audits = audit_rows(&ctx, "contribution.rescored").await;
        assert_eq!(audits[1]["tier_changes"][0]["kind"], "event_attendance");
        assert_eq!(rerun_events(&ctx, &[event_id]).await, 0);
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// R3-5: evidence attach.
// ---------------------------------------------------------------------------------------------

/// A pending evidence row of `uploaded_by` with its object in storage (R3-5 stats the object
/// before an attach).
pub(crate) async fn pending_evidence(
    ctx: &AppContext,
    uploaded_by: i64,
    expires_minutes: i64,
) -> Uuid {
    let row = ctx
        .db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "INSERT INTO contribution_evidence (uploaded_by, evidence_type, object_key,
                 original_filename, content_type, size_bytes, sha256, status, expires_at)
             VALUES ($1, 'file', 'contribution-evidence/' || gen_random_uuid(), 'proof.pdf',
                     'application/pdf', 1234, repeat('a', 64), 'pending',
                     now() + make_interval(mins => $2::int))
             RETURNING pid, object_key",
            [
                uploaded_by.into(),
                DbValue::from(i32::try_from(expires_minutes).unwrap()),
            ],
        ))
        .await
        .unwrap()
        .unwrap();
    let key: String = row.try_get("", "object_key").unwrap();
    ctx.storage
        .upload(
            std::path::Path::new(&key),
            &axum::body::Bytes::from_static(b"%PDF-1.4 test evidence"),
        )
        .await
        .expect("upload the evidence object");
    row.try_get("", "pid").unwrap()
}

#[tokio::test]
#[serial]
async fn evidence_attach_needs_the_actors_own_pending_unexpired_upload() {
    request::<App, _, _>(|request, ctx| async move {
        let (admin, session) = admin_with(
            &request,
            &ctx,
            "lb-j-admin@example.test",
            &["contributions.manage", "contributions.view"],
        )
        .await;
        let other = create_admin(&ctx, "lb-j-other@example.test").await;
        let member = create_user(&ctx, "lb-j-member@example.test", TEST_PASSWORD, true).await;
        let path = format!("/members/{}/entries", member.pid);
        let token = proof(&request, &session).await;

        let foreign = pending_evidence(&ctx, other.id, 30).await;
        let expired = pending_evidence(&ctx, admin.id, -1).await;
        for evidence in [foreign, expired, Uuid::new_v4()] {
            let mut body = special(10, None, &key());
            body["evidence"] = json!([{ "evidence_id": evidence }]);
            let (status, err) =
                status_body(&write(&request, &session, &path, &body, Some(&token)).await);
            assert_eq!(
                (status, err["error"].as_str()),
                (404, Some("evidence_not_found")),
                "{err}"
            );
        }

        let own = pending_evidence(&ctx, admin.id, 30).await;
        let mut body = special(10, None, &key());
        body["evidence"] =
            json!([{ "evidence_id": own }, { "url": "https://example.com/photo/1" }]);
        let (status, result) =
            status_body(&write(&request, &session, &path, &body, Some(&token)).await);
        assert_eq!(status, 200, "{result}");
        assert_eq!(result["evidence_count"], 2);
        let attached = scalar_i64(
            &ctx,
            "SELECT COUNT(*)::bigint FROM contribution_evidence
              WHERE status = 'attached' AND operation_id IS NOT NULL AND uploaded_by = $1",
            vec![admin.id.into()],
        )
        .await;
        assert_eq!(attached, 2);

        // An attached upload cannot be attached again.
        let token = proof(&request, &session).await;
        let mut body = special(10, None, &key());
        body["evidence"] = json!([{ "evidence_id": own }]);
        let (status, _) = status_body(&write(&request, &session, &path, &body, Some(&token)).await);
        assert_eq!(status, 404);

        let (status, entries) = get(
            &request,
            &session,
            &format!("/members/{}/entries", member.pid),
        )
        .await;
        assert_eq!(status, 200, "{entries}");
        assert_eq!(entries["data"][0]["evidence"].as_array().unwrap().len(), 2);
        assert_eq!(
            entries["data"][0]["internal_reason"],
            "Thanked by the organizers"
        );
        assert_eq!(entries["data"][0]["created_by"]["id"], json!(admin.pid));
        assert_eq!(
            entries["data"][0]["operation"]["operation_type"],
            "manual_award"
        );
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// AC 52: a proof in the step-up cookie, with no header, is consumed by a resubmission.
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn ac52_a_step_up_cookie_is_consumed_by_a_resubmission_with_a_new_key() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, session) = admin_with(
            &request,
            &ctx,
            "lb-k-admin@example.test",
            &["contributions.manage"],
        )
        .await;
        let member = create_user(&ctx, "lb-k-member@example.test", TEST_PASSWORD, true).await;
        let path = format!("{BASE}/members/{}/entries", member.pid);
        let first = request
            .post(&path)
            .with_session(&session)
            .json(&special(10, None, &key()))
            .await;
        assert_eq!(first.status_code(), 403);
        let token = proof(&request, &session).await;
        let with_cookie = |body: Value| {
            request
                .post(&path)
                .with_csrf_origin()
                .add_header("x-csrf-token", session.csrf_token.clone())
                .add_header(
                    "cookie",
                    format!("{}; eh_step_up={token}", session.cookie_value()),
                )
                .json(&body)
        };
        let second = with_cookie(special(10, None, &key())).await;
        assert_eq!(second.status_code(), 200, "{}", second.text());
        assert!(
            all_set_cookies(&second)
                .iter()
                .any(|c| c.starts_with("eh_step_up=")),
            "the consumed cookie is cleared: {:?}",
            all_set_cookies(&second)
        );
        let third = with_cookie(special(10, None, &key())).await;
        let (status, err) = status_body(&third);
        assert_eq!(
            (status, err["error"].as_str()),
            (401, Some("step_up_invalid"))
        );
        assert_eq!(total(&ctx, member.id).await, 10);
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// Read endpoints and AC 12's negative-balance list.
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn read_endpoints_return_their_shapes_and_list_negative_balances() {
    request::<App, _, _>(|request, ctx| async move {
        let (admin, session) = admin_with(
            &request,
            &ctx,
            "lb-l-admin@example.test",
            &["contributions.view", "contributions.manage"],
        )
        .await;
        let member = create_user(&ctx, "lb-l-member@example.test", TEST_PASSWORD, true).await;
        let (event_id, _) = completed_event(&ctx, admin.id).await;
        let check_in_id = checked_in_attendee(&ctx, event_id, member.id, admin.id).await;
        rerun_events(&ctx, &[event_id]).await;
        let token = proof(&request, &session).await;
        let (status, _) = status_body(
            &write(
                &request,
                &session,
                &format!("/members/{}/entries", member.pid),
                &adjustment(-10, &key()),
                Some(&token),
            )
            .await,
        );
        assert_eq!(status, 200);
        // The source stops qualifying: the system reversal is recorded in full (AC 12).
        execute(
            &ctx,
            "DELETE FROM event_check_ins WHERE id = $1",
            vec![check_in_id.into()],
        )
        .await;
        assert_eq!(rerun_events(&ctx, &[event_id]).await, 1);
        assert_eq!(total(&ctx, member.id).await, -10);

        let (status, negatives) = get(&request, &session, "/negative-balances").await;
        assert_eq!(status, 200, "{negatives}");
        assert_eq!(negatives["data"][0]["member"]["id"], json!(member.pid));
        assert_eq!(negatives["data"][0]["total"], -10);
        assert_eq!(negatives["meta"]["total_items"], 1);

        let (status, members) = get(&request, &session, "/members?q=lb-l-member").await;
        assert_eq!(status, 200, "{members}");
        assert_eq!(members["data"][0]["total"], -10);
        assert_eq!(members["data"][0]["entry_count"], 3);
        let (status, summary) = get(&request, &session, &format!("/members/{}", member.pid)).await;
        assert_eq!(status, 200, "{summary}");
        assert_eq!(summary["negative"], true);
        assert_eq!(summary["member"]["publicly_eligible"], false);
        let (status, _) = get(&request, &session, &format!("/members/{}", Uuid::new_v4())).await;
        assert_eq!(status, 404);
        let (status, ops) = get(&request, &session, "/operations?type=adjustment").await;
        assert_eq!(status, 200, "{ops}");
        assert_eq!(ops["meta"]["total_items"], 1);
        assert_eq!(ops["data"][0]["actor"]["id"], json!(admin.pid));
        let (status, _) = get(&request, &session, "/operations?type=bogus").await;
        assert_eq!(status, 400);
        let (status, runs) = get(&request, &session, "/runs").await;
        assert_eq!(
            (status, runs["meta"]["total_items"].as_i64()),
            (200, Some(0))
        );
        let (status, queue) = get(&request, &session, "/queue").await;
        assert_eq!((status, queue["backlog"].as_i64()), (200, Some(0)));
        let (status, rules) = get(&request, &session, "/rules").await;
        assert_eq!(status, 200);
        assert_eq!(rules["data"].as_array().unwrap().len(), 8);
        assert!(rules["data"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["in_force"] == true));
        let (status, holders) = get(&request, &session, "/holders").await;
        assert_eq!(status, 200);
        assert_eq!(holders["data"].as_array().unwrap().len(), 2);
        let (status, access) = get(&request, &session, "/access").await;
        assert_eq!(status, 200);
        assert_eq!(access["can_configure"], false);
        assert_eq!(access["can_manage"], true);
    })
    .await;
}
