//! Pending offline check-ins, server side (Multi-account Switch level B, ADR-multi-account
//! 3.10.5): the owner's audited discard (`POST /api/v1/me/offline-check-ins/discards`) and the
//! checks a retained record meets when it syncs through `POST .../check-ins/sync`. Each test is
//! named after the THREAT-MODEL cases whose request part it proves; the device parts are SPA
//! tests.

use chrono::{DateTime, Duration, FixedOffset, SecondsFormat, Utc};
use event_platform::{
    app::App,
    models::{
        _entities::{admin_audit_logs, event_check_ins, events, users},
        event_tickets::Model as TicketModel,
    },
    services::participation,
};
use loco_rs::{app::AppContext, testing::prelude::*, TestServer};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder};
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

use crate::{
    requests::multi_account::{
        account_id, assert_error, assert_ok, csrf_for, enable_multi_account, entry, session_of,
        Browser, SESSION,
    },
    support::{
        create_admin, create_session_for_user, create_user, execute, insert_event,
        TestRequestSessionExt, TestSession, TEST_PASSWORD,
    },
};

const DISCARDS: &str = "/api/v1/me/offline-check-ins/discards";
const DISCARDED: &str = "check_in.offline_discarded";
const NEW_PASSWORD: &str = "a brand new passphrase 2026";

// ---------------------------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------------------------

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

/// A published event inside its check-in window (it starts in 30 minutes), with one approved
/// registration and ticket per attendee.
struct CheckInEvent {
    pid: Uuid,
    id: i64,
    codes: Vec<String>,
}

async fn check_in_event(
    ctx: &AppContext,
    admin: &users::Model,
    tag: &str,
    attendees: usize,
) -> CheckInEvent {
    let pid = insert_event(
        ctx,
        admin.id,
        "published",
        &[
            ("starts_at", "now() + interval '30 minutes'"),
            ("ends_at", "now() + interval '3 hours'"),
        ],
    )
    .await;
    let reviewer = admin.to_actor().unwrap();
    let mut codes = Vec::with_capacity(attendees);
    for i in 0..attendees {
        let attendee = create_user(
            ctx,
            &format!("{tag}-attendee-{i}@example.test"),
            TEST_PASSWORD,
            true,
        )
        .await;
        let (part, _, _) = participation::apply(
            ctx,
            &attendee.to_actor().unwrap(),
            &pid,
            "Attendee of an offline check-in sync test.",
        )
        .await
        .expect("apply");
        participation::approve(ctx, &reviewer, &part.pid.to_string(), None)
            .await
            .expect("approve");
        codes.push(
            TicketModel::find_by_participation_id(&ctx.db, part.id)
                .await
                .unwrap()
                .expect("ticket")
                .ticket_code,
        );
    }
    let event = events::Entity::find()
        .filter(events::Column::Pid.eq(Uuid::parse_str(&pid).unwrap()))
        .one(&ctx.db)
        .await
        .unwrap()
        .expect("event");
    CheckInEvent {
        pid: event.pid,
        id: event.id,
        codes,
    }
}

/// An active check-in staff assignment of `user` for the event.
async fn grant_check_in_staff(
    ctx: &AppContext,
    admin: &users::Model,
    event: &CheckInEvent,
    user: &users::Model,
) {
    execute(
        ctx,
        "INSERT INTO event_staff_assignments \
           (pid, event_id, event_pid, user_id, staff_role, status, granted_by) \
         VALUES (gen_random_uuid(), $1, $2, $3, 'check_in_staff', 'active', $4)",
        vec![
            event.id.into(),
            event.pid.into(),
            user.id.into(),
            admin.id.into(),
        ],
    )
    .await;
}

/// Revoke every staff assignment of `user` for the event.
async fn revoke_check_in_staff(
    ctx: &AppContext,
    admin: &users::Model,
    event: &CheckInEvent,
    user: &users::Model,
) {
    execute(
        ctx,
        "UPDATE event_staff_assignments \
         SET status = 'revoked', revoked_at = now(), revoked_by = $3, updated_at = now() \
         WHERE event_id = $1 AND user_id = $2",
        vec![event.id.into(), user.id.into(), admin.id.into()],
    )
    .await;
}

/// An RFC 3339 scan time `minutes` before now, at second precision (what the device stores).
fn scanned(minutes: i64) -> String {
    (Utc::now() - Duration::minutes(minutes)).to_rfc3339_opts(SecondsFormat::Secs, true)
}

fn batch(codes: &[String], scanned_at: &str) -> Value {
    json!({
        "entries": codes
            .iter()
            .map(|code| json!({ "ticket_id": code, "method": "qr", "scanned_at": scanned_at }))
            .collect::<Vec<_>>()
    })
}

/// The sync request of a check-in page: the tab's cookie and CSRF token, and the owner of the
/// pending records in `X-Account-Context` (INV-16).
async fn sync(
    server: &TestServer,
    tab: &TestSession,
    owner: &users::Model,
    event_pid: Uuid,
    body: &Value,
) -> axum_test::TestResponse {
    server
        .post(&format!("/api/v1/admin/events/{event_pid}/check-ins/sync"))
        .with_session(tab)
        .add_header("x-account-context", owner.pid.to_string())
        .json(body)
        .await
}

/// The discard request of the owner's tab, declaring the owner in `X-Account-Context`.
async fn discard(
    server: &TestServer,
    tab: &TestSession,
    owner: &users::Model,
    body: &Value,
) -> axum_test::TestResponse {
    server
        .post(DISCARDS)
        .with_session(tab)
        .add_header("x-account-context", owner.pid.to_string())
        .json(body)
        .await
}

fn discard_body(event: &CheckInEvent, count: u32) -> Value {
    json!({ "event_id": event.pid, "count": count })
}

/// A tab still holding a session cookie by its raw value, with that session's CSRF token.
async fn tab_of(ctx: &AppContext, raw: &str) -> TestSession {
    let session = session_of(ctx, raw).await;
    TestSession {
        cookie_name: SESSION.to_string(),
        secret: raw.to_string(),
        csrf_token: csrf_for(ctx, &session),
    }
}

async fn check_in_rows(ctx: &AppContext, event: &CheckInEvent) -> Vec<event_check_ins::Model> {
    event_check_ins::Entity::find()
        .filter(event_check_ins::Column::EventId.eq(event.id))
        .order_by_asc(event_check_ins::Column::Id)
        .all(&ctx.db)
        .await
        .expect("check-in rows")
}

async fn discard_rows(ctx: &AppContext) -> Vec<admin_audit_logs::Model> {
    admin_audit_logs::Entity::find()
        .filter(admin_audit_logs::Column::Action.eq(DISCARDED))
        .order_by_asc(admin_audit_logs::Column::Id)
        .all(&ctx.db)
        .await
        .expect("audit rows")
}

fn rfc3339_secs(at: DateTime<FixedOffset>) -> String {
    at.to_rfc3339_opts(SecondsFormat::Secs, true)
}

// ---------------------------------------------------------------------------------------------
// Discard (R7)
// ---------------------------------------------------------------------------------------------

/// MA-T13-07 (request part): the owner's discard answers 204 with `Cache-Control: no-store` and
/// writes exactly one `check_in.offline_discarded` row (actor = owner, target = the event,
/// `{count}`). Without a session (401, or 409 `signed_out` when the tab still declares the
/// owner), with an ended session (401), with another account's cookie (409) and for an unknown
/// event (404) it writes none, so the device deletes nothing.
#[tokio::test]
#[serial]
async fn ma_t13_07_owner_discard_is_audited_once_and_failures_write_nothing() {
    request::<App, _, _>(|server, ctx| async move {
        let admin = create_admin(&ctx, "ma-t13-07-admin@example.test").await;
        let owner = create_user(&ctx, "ma-t13-07-owner@example.test", TEST_PASSWORD, true).await;
        let other = create_user(&ctx, "ma-t13-07-other@example.test", TEST_PASSWORD, true).await;
        let event = check_in_event(&ctx, &admin, "ma-t13-07", 0).await;
        grant_check_in_staff(&ctx, &admin, &event, &owner).await;
        grant_check_in_staff(&ctx, &admin, &event, &other).await;
        let body = discard_body(&event, 3);

        let anonymous = server.post(DISCARDS).with_csrf_origin().json(&body).await;
        assert_error(&anonymous, 401, "unauthorized");
        let signed_out = server
            .post(DISCARDS)
            .with_csrf_origin()
            .add_header("x-account-context", owner.pid.to_string())
            .json(&body)
            .await;
        assert_error(&signed_out, 409, "account_context_mismatch");
        assert_eq!(
            json_body(&signed_out.text())["errors"]["reason"],
            "signed_out"
        );

        let ended = create_session_for_user(&ctx, &owner).await;
        execute(
            &ctx,
            "UPDATE user_sessions SET revoked_at = now(), revoked_reason = 'logout' WHERE id = $1",
            vec![session_of(&ctx, &ended.secret).await.id.into()],
        )
        .await;
        assert_error(
            &discard(&server, &ended, &owner, &body).await,
            401,
            "unauthorized",
        );

        let other_tab = create_session_for_user(&ctx, &other).await;
        let mismatch = discard(&server, &other_tab, &owner, &body).await;
        assert_error(&mismatch, 409, "account_context_mismatch");
        assert_eq!(
            json_body(&mismatch.text())["errors"]["reason"],
            "identity_changed"
        );

        let tab = create_session_for_user(&ctx, &owner).await;
        let unknown = discard(
            &server,
            &tab,
            &owner,
            &json!({ "event_id": Uuid::new_v4(), "count": 3 }),
        )
        .await;
        assert_error(&unknown, 404, "not_found");
        assert!(discard_rows(&ctx).await.is_empty(), "failures write no row");

        let done = discard(&server, &tab, &owner, &body).await;
        assert_eq!(done.status_code(), 204, "{}", done.text());
        assert_eq!(
            done.maybe_header("cache-control")
                .and_then(|v| v.to_str().ok().map(str::to_owned))
                .as_deref(),
            Some("no-store")
        );
        let rows = discard_rows(&ctx).await;
        assert_eq!(rows.len(), 1, "exactly one audit row");
        assert_eq!(rows[0].actor_user_id, owner.id);
        assert_eq!(rows[0].target_type, "event");
        assert_eq!(rows[0].target_pid, event.pid);
        assert_eq!(rows[0].metadata, json!({ "count": 3 }));
    })
    .await;
}

/// MA-T13-26 (A6): a discard needs an admin or a staff assignment for that event in any status.
/// No assignment, and an assignment for another event only, answer 403 with no row; a revoked
/// former staff member and an admin get 204 and one row each.
#[tokio::test]
#[serial]
async fn ma_t13_26_discard_needs_a_staff_row_for_the_event_in_any_status() {
    request::<App, _, _>(|server, ctx| async move {
        let admin = create_admin(&ctx, "ma-t13-26-admin@example.test").await;
        let outsider =
            create_user(&ctx, "ma-t13-26-outsider@example.test", TEST_PASSWORD, true).await;
        let elsewhere = create_user(
            &ctx,
            "ma-t13-26-elsewhere@example.test",
            TEST_PASSWORD,
            true,
        )
        .await;
        let former = create_user(&ctx, "ma-t13-26-former@example.test", TEST_PASSWORD, true).await;
        let event = check_in_event(&ctx, &admin, "ma-t13-26", 0).await;
        let other_event = check_in_event(&ctx, &admin, "ma-t13-26-other", 0).await;
        grant_check_in_staff(&ctx, &admin, &other_event, &elsewhere).await;
        grant_check_in_staff(&ctx, &admin, &event, &former).await;
        revoke_check_in_staff(&ctx, &admin, &event, &former).await;
        let body = discard_body(&event, 2);

        for user in [&outsider, &elsewhere] {
            let tab = create_session_for_user(&ctx, user).await;
            assert_error(&discard(&server, &tab, user, &body).await, 403, "forbidden");
        }
        assert!(discard_rows(&ctx).await.is_empty());

        let tab = create_session_for_user(&ctx, &former).await;
        let resp = discard(&server, &tab, &former, &body).await;
        assert_eq!(resp.status_code(), 204, "{}", resp.text());
        let tab = create_session_for_user(&ctx, &admin).await;
        let resp = discard(&server, &tab, &admin, &body).await;
        assert_eq!(resp.status_code(), 204, "{}", resp.text());

        let rows = discard_rows(&ctx).await;
        let actors: Vec<i64> = rows.iter().map(|r| r.actor_user_id).collect();
        assert_eq!(actors, vec![former.id, admin.id]);
        assert!(rows.iter().all(|r| r.target_pid == event.pid));
    })
    .await;
}

/// MA-T12-06, MA-T13-17 (request parts): a kiosk-locked session cannot discard pending check-ins;
/// the discard endpoint is outside the kiosk allowlist and answers 403 `kiosk_session_locked`.
#[tokio::test]
#[serial]
async fn ma_t12_06_ma_t13_17_kiosk_locked_session_cannot_discard() {
    request::<App, _, _>(|server, ctx| async move {
        let admin = create_admin(&ctx, "ma-t12-06-admin@example.test").await;
        let event = check_in_event(&ctx, &admin, "ma-t12-06", 0).await;
        let tab = create_session_for_user(&ctx, &admin).await;
        let config = server
            .put(&format!("/api/v1/admin/events/{}/kiosk/config", event.pid))
            .with_session(&tab)
            .json(&json!({
                "exit_pin": "654321",
                "auto_reset_seconds": 4,
                "allow_manual_lookup": true,
                "allow_badge_print": true,
                "default_badge_layout": "a4_8up"
            }))
            .await;
        assert_eq!(config.status_code(), 200, "{}", config.text());
        let lock = server
            .post(&format!("/api/v1/admin/events/{}/kiosk/lock", event.pid))
            .with_session(&tab)
            .await;
        assert_eq!(lock.status_code(), 200, "{}", lock.text());

        let resp = discard(&server, &tab, &admin, &discard_body(&event, 4)).await;
        assert_error(&resp, 403, "kiosk_session_locked");
        assert!(discard_rows(&ctx).await.is_empty());
    })
    .await;
}

/// ADR 3.13 (A14): the discard body is `{event_id, count}` with `deny_unknown_fields`. Unknown
/// fields, malformed JSON, wrong types and missing fields answer 400 `invalid_request`; a count
/// outside 1..=10000 answers 400 `validation_failed` on `count`; no request writes a row.
#[tokio::test]
#[serial]
async fn discard_bodies_are_validated_with_400() {
    request::<App, _, _>(|server, ctx| async move {
        let admin = create_admin(&ctx, "discard-body-admin@example.test").await;
        let owner = create_user(&ctx, "discard-body-owner@example.test", TEST_PASSWORD, true).await;
        let event = check_in_event(&ctx, &admin, "discard-body", 0).await;
        grant_check_in_staff(&ctx, &admin, &event, &owner).await;
        let tab = create_session_for_user(&ctx, &owner).await;

        for bad in [
            json!({ "event_id": event.pid, "count": 3, "owner": owner.pid }),
            json!({ "event_id": "not-a-uuid", "count": 3 }),
            json!({ "event_id": event.pid, "count": "3" }),
            json!({ "event_id": event.pid, "count": -1 }),
            json!({ "event_id": event.pid, "count": 1.5 }),
            json!({ "event_id": event.pid }),
            json!({ "count": 3 }),
        ] {
            let resp = discard(&server, &tab, &owner, &bad).await;
            assert_error(&resp, 400, "invalid_request");
        }
        let malformed = server
            .post(DISCARDS)
            .with_session(&tab)
            .add_header("x-account-context", owner.pid.to_string())
            .add_header("content-type", "application/json")
            .text("{\"event_id\":")
            .await;
        assert_error(&malformed, 400, "invalid_request");

        for count in [0, 10_001] {
            let resp = discard(
                &server,
                &tab,
                &owner,
                &json!({ "event_id": event.pid, "count": count }),
            )
            .await;
            assert_error(&resp, 400, "validation_failed");
            assert!(
                json_body(&resp.text())["errors"]["count"].is_array(),
                "{}",
                resp.text()
            );
        }
        let max = discard(&server, &tab, &owner, &discard_body(&event, 10_000)).await;
        assert_eq!(max.status_code(), 204, "{}", max.text());
        assert_eq!(discard_rows(&ctx).await.len(), 1);
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// Sync of retained records (R3, R8, R9)
// ---------------------------------------------------------------------------------------------

/// MA-T13-16: with another account's session in the cookie, a sync of A's records and a discard
/// of A's records (both declaring A in `X-Account-Context`) answer 409 `account_context_mismatch`;
/// nothing is recorded.
#[tokio::test]
#[serial]
async fn ma_t13_16_sync_and_discard_under_another_accounts_cookie_are_409() {
    request::<App, _, _>(|server, ctx| async move {
        let admin = create_admin(&ctx, "ma-t13-16-admin@example.test").await;
        let a = create_user(&ctx, "ma-t13-16-a@example.test", TEST_PASSWORD, true).await;
        let b = create_user(&ctx, "ma-t13-16-b@example.test", TEST_PASSWORD, true).await;
        let event = check_in_event(&ctx, &admin, "ma-t13-16", 2).await;
        grant_check_in_staff(&ctx, &admin, &event, &a).await;
        grant_check_in_staff(&ctx, &admin, &event, &b).await;
        let b_tab = create_session_for_user(&ctx, &b).await;

        let resp = sync(
            &server,
            &b_tab,
            &a,
            event.pid,
            &batch(&event.codes, &scanned(10)),
        )
        .await;
        assert_error(&resp, 409, "account_context_mismatch");
        assert!(!resp.text().contains(&b.email));
        let resp = discard(&server, &b_tab, &a, &discard_body(&event, 2)).await;
        assert_error(&resp, 409, "account_context_mismatch");

        assert!(check_in_rows(&ctx, &event).await.is_empty());
        assert!(discard_rows(&ctx).await.is_empty());
    })
    .await;
}

/// MA-T13-03 (request part): a sync with the owner's old cookie answers 401 and records nothing
/// after the owner's password changed on another device, after Logout All Devices elsewhere, and
/// after a switch away from the privileged owner (its session revoked
/// `privileged_switched_away`; the list shows it `session_ended`).
#[tokio::test]
#[serial]
async fn ma_t13_03_sync_with_a_revoked_owner_session_records_nothing() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let admin = create_admin(&ctx, "ma-t13-03-admin@example.test").await;
        let changed = create_user(&ctx, "ma-t13-03-pw@example.test", TEST_PASSWORD, true).await;
        let logged_out = create_user(&ctx, "ma-t13-03-lad@example.test", TEST_PASSWORD, true).await;
        let switched = create_user(&ctx, "ma-t13-03-sw@example.test", TEST_PASSWORD, true).await;
        let other = create_user(&ctx, "ma-t13-03-other@example.test", TEST_PASSWORD, true).await;
        let event = check_in_event(&ctx, &admin, "ma-t13-03", 2).await;
        for owner in [&changed, &logged_out, &switched] {
            grant_check_in_staff(&ctx, &admin, &event, owner).await;
        }
        let records = batch(&event.codes, &scanned(15));

        // Password changed on another device.
        let tab = create_session_for_user(&ctx, &changed).await;
        let device = create_session_for_user(&ctx, &changed).await;
        let resp = server
            .post("/api/v1/me/password")
            .with_session(&device)
            .json(&json!({ "current_password": TEST_PASSWORD, "new_password": NEW_PASSWORD }))
            .await;
        assert_ok(&resp);
        assert_error(
            &sync(&server, &tab, &changed, event.pid, &records).await,
            401,
            "unauthorized",
        );

        // Logout All Devices from another device.
        let tab = create_session_for_user(&ctx, &logged_out).await;
        let device = create_session_for_user(&ctx, &logged_out).await;
        let resp = server
            .post("/api/v1/auth/logout-all")
            .with_session(&device)
            .await;
        assert_eq!(resp.status_code(), 204, "{}", resp.text());
        assert_error(
            &sync(&server, &tab, &logged_out, event.pid, &records).await,
            401,
            "unauthorized",
        );

        // A switch away from the privileged owner (staff of the event).
        let mut browser = Browser::default();
        assert_ok(&browser.login(&server, &other.email, None, None).await);
        assert_ok(&browser.add_account(&server, &switched.email).await);
        let owner_cookie = browser.session.clone().expect("owner session");
        let (_, list) = browser.list(&server).await;
        let owner_id = account_id(&list, &switched);
        assert_ok(&browser.switch_to(&server, account_id(&list, &other)).await);
        assert_eq!(
            session_of(&ctx, &owner_cookie)
                .await
                .revoked_reason
                .as_deref(),
            Some("privileged_switched_away")
        );
        let (_, list) = browser.list(&server).await;
        assert_eq!(
            entry(&list, &switched)["state"],
            "reauth_required",
            "{list}"
        );
        assert_eq!(entry(&list, &switched)["reason"], "session_ended", "{list}");
        assert_eq!(entry(&list, &switched)["id"], owner_id.to_string());
        let tab = tab_of(&ctx, &owner_cookie).await;
        assert_error(
            &sync(&server, &tab, &switched, event.pid, &records).await,
            401,
            "unauthorized",
        );

        assert!(
            check_in_rows(&ctx, &event).await.is_empty(),
            "nothing recorded"
        );
    })
    .await;
}

/// MA-T13-04 (request part): a suspended owner's old session answers 401 and records nothing,
/// and signing in is refused (403 `account_suspended`); after an admin restores the account and
/// the owner signs in again, the retained records sync before the deadline as the owner.
#[tokio::test]
#[serial]
async fn ma_t13_04_suspended_owner_syncs_only_after_restore_and_sign_in() {
    request::<App, _, _>(|server, ctx| async move {
        let admin = create_admin(&ctx, "ma-t13-04-admin@example.test").await;
        let owner = create_user(&ctx, "ma-t13-04-owner@example.test", TEST_PASSWORD, true).await;
        let event = check_in_event(&ctx, &admin, "ma-t13-04", 2).await;
        grant_check_in_staff(&ctx, &admin, &event, &owner).await;
        let admin_tab = create_session_for_user(&ctx, &admin).await;
        let tab = create_session_for_user(&ctx, &owner).await;
        let records = batch(&event.codes, &scanned(20));

        let resp = server
            .post(&format!("/api/v1/admin/users/{}/suspend", owner.pid))
            .with_session(&admin_tab)
            .json(&json!({ "reason": "Offline check-in retention test" }))
            .await;
        assert_ok(&resp);
        assert_error(
            &sync(&server, &tab, &owner, event.pid, &records).await,
            401,
            "unauthorized",
        );
        let mut browser = Browser::default();
        assert_error(
            &browser.login(&server, &owner.email, None, None).await,
            403,
            "account_suspended",
        );
        assert!(check_in_rows(&ctx, &event).await.is_empty());

        let resp = server
            .post(&format!("/api/v1/admin/users/{}/reactivate", owner.pid))
            .with_session(&admin_tab)
            .json(&json!({}))
            .await;
        assert_ok(&resp);
        assert_ok(&browser.login(&server, &owner.email, None, None).await);
        let fresh = tab_of(&ctx, browser.session.as_deref().expect("session")).await;
        let resp = sync(&server, &fresh, &owner, event.pid, &records).await;
        assert_ok(&resp);
        assert_eq!(json_body(&resp.text())["checked_in_count"], 2);
        let rows = check_in_rows(&ctx, &event).await;
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().all(|r| r.checked_in_by == owner.id));
    })
    .await;
}

/// MA-T13-05 (request part): after the owner deactivated the account, the old session answers 401
/// and records nothing, signing in is refused (403 `account_deactivated`), and an admin cannot
/// reactivate it (deactivation is terminal, 409), so without a restore the records end at their
/// deadline on the device. After an operator's database restore and a new sign-in the sync
/// succeeds before the deadline.
#[tokio::test]
#[serial]
async fn ma_t13_05_deactivated_owner_cannot_sync_until_restored() {
    request::<App, _, _>(|server, ctx| async move {
        let admin = create_admin(&ctx, "ma-t13-05-admin@example.test").await;
        let owner = create_user(&ctx, "ma-t13-05-owner@example.test", TEST_PASSWORD, true).await;
        let event = check_in_event(&ctx, &admin, "ma-t13-05", 1).await;
        grant_check_in_staff(&ctx, &admin, &event, &owner).await;
        let tab = create_session_for_user(&ctx, &owner).await;
        let records = batch(&event.codes, &scanned(20));

        let resp = server
            .post("/api/v1/me/deactivate")
            .with_session(&tab)
            .json(&json!({ "current_password": TEST_PASSWORD }))
            .await;
        assert_ok(&resp);
        assert_error(
            &sync(&server, &tab, &owner, event.pid, &records).await,
            401,
            "unauthorized",
        );
        let mut browser = Browser::default();
        assert_error(
            &browser.login(&server, &owner.email, None, None).await,
            403,
            "account_deactivated",
        );
        let admin_tab = create_session_for_user(&ctx, &admin).await;
        let resp = server
            .post(&format!("/api/v1/admin/users/{}/reactivate", owner.pid))
            .with_session(&admin_tab)
            .json(&json!({}))
            .await;
        assert_error(&resp, 409, "invalid_state_transition");
        assert!(check_in_rows(&ctx, &event).await.is_empty());

        execute(
            &ctx,
            "UPDATE users SET status = 'active', deactivated_at = NULL, status_reason = NULL \
             WHERE id = $1",
            vec![owner.id.into()],
        )
        .await;
        assert_ok(&browser.login(&server, &owner.email, None, None).await);
        let fresh = tab_of(&ctx, browser.session.as_deref().expect("session")).await;
        let resp = sync(&server, &fresh, &owner, event.pid, &records).await;
        assert_ok(&resp);
        assert_eq!(json_body(&resp.text())["checked_in_count"], 1);
        assert_eq!(check_in_rows(&ctx, &event).await[0].checked_in_by, owner.id);
    })
    .await;
}

/// MA-T13-10 (request part): the privileged owner is switched away from (session revoked), then
/// re-authenticates at step-up strength (password, `reauth_account_id`); the sync of the records
/// it scanned before records `checked_in_by` = the owner, `checked_in_at` = the scan time and
/// `synced_at` = the server time of the sync.
#[tokio::test]
#[serial]
async fn ma_t13_10_reauthenticated_owner_syncs_as_the_original_scanner() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let admin = create_admin(&ctx, "ma-t13-10-admin@example.test").await;
        let owner = create_user(&ctx, "ma-t13-10-owner@example.test", TEST_PASSWORD, true).await;
        let other = create_user(&ctx, "ma-t13-10-other@example.test", TEST_PASSWORD, true).await;
        let event = check_in_event(&ctx, &admin, "ma-t13-10", 2).await;
        grant_check_in_staff(&ctx, &admin, &event, &owner).await;

        let mut browser = Browser::default();
        assert_ok(&browser.login(&server, &other.email, None, None).await);
        assert_ok(&browser.add_account(&server, &owner.email).await);
        let scan_time = scanned(25);
        let (_, list) = browser.list(&server).await;
        let owner_id = account_id(&list, &owner);
        assert_ok(&browser.switch_to(&server, account_id(&list, &other)).await);
        let resp = browser.switch_to(&server, owner_id).await;
        assert_error(&resp, 403, "account_reauth_required");

        assert_ok(
            &browser
                .login(&server, &owner.email, Some("add_account"), Some(owner_id))
                .await,
        );
        let tab = tab_of(&ctx, browser.session.as_deref().expect("session")).await;
        let before = Utc::now();
        let resp = sync(
            &server,
            &tab,
            &owner,
            event.pid,
            &batch(&event.codes, &scan_time),
        )
        .await;
        let after = Utc::now();
        assert_ok(&resp);
        assert_eq!(json_body(&resp.text())["checked_in_count"], 2);

        let rows = check_in_rows(&ctx, &event).await;
        assert_eq!(rows.len(), 2);
        for row in &rows {
            assert_eq!(row.checked_in_by, owner.id);
            assert_eq!(rfc3339_secs(row.checked_in_at), scan_time);
            let synced = row.synced_at.expect("synced_at").to_utc();
            assert!(
                synced >= before - Duration::seconds(1) && synced <= after + Duration::seconds(1),
                "synced_at is the sync's server time: {synced}"
            );
        }
    })
    .await;
}

/// MA-T13-12 (request part): a retried batch (its first response was lost) answers
/// `already_checked_in` for every entry and leaves the rows unchanged: one per person, the first
/// scan time and the first `synced_at`.
#[tokio::test]
#[serial]
async fn ma_t13_12_replayed_sync_batch_changes_nothing() {
    request::<App, _, _>(|server, ctx| async move {
        let admin = create_admin(&ctx, "ma-t13-12-admin@example.test").await;
        let owner = create_user(&ctx, "ma-t13-12-owner@example.test", TEST_PASSWORD, true).await;
        let event = check_in_event(&ctx, &admin, "ma-t13-12", 3).await;
        grant_check_in_staff(&ctx, &admin, &event, &owner).await;
        let tab = create_session_for_user(&ctx, &owner).await;
        let records = batch(&event.codes, &scanned(30));

        let first = sync(&server, &tab, &owner, event.pid, &records).await;
        assert_ok(&first);
        assert_eq!(json_body(&first.text())["checked_in_count"], 3);
        let before = check_in_rows(&ctx, &event).await;

        let retry = sync(&server, &tab, &owner, event.pid, &records).await;
        assert_ok(&retry);
        let body = json_body(&retry.text());
        assert_eq!(body["checked_in_count"], 0);
        assert_eq!(body["already_checked_in_count"], 3);
        let outcomes: Vec<&str> = body["results"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["outcome"].as_str().unwrap())
            .collect();
        assert_eq!(outcomes, vec!["already_checked_in"; 3]);

        let after = check_in_rows(&ctx, &event).await;
        assert_eq!(after.len(), 3, "one row per person");
        for (old, new) in before.iter().zip(&after) {
            assert_eq!(old.id, new.id);
            assert_eq!(old.checked_in_at, new.checked_in_at, "first scan time");
            assert_eq!(old.synced_at, new.synced_at, "first synced_at");
            assert_eq!(old.checked_in_by, new.checked_in_by);
        }
    })
    .await;
}

/// MA-T13-24 (request part): each sync batch is authorized now. An owner whose staff assignment
/// was revoked gets 403; an admin gets 200; a cancelled event answers 409 `check_in_unavailable`
/// and a closed sync window 409 `check_in_window_closed`, both from the sync endpoint. Refused
/// requests record nothing.
#[tokio::test]
#[serial]
async fn ma_t13_24_sync_rechecks_event_access_and_the_window() {
    request::<App, _, _>(|server, ctx| async move {
        let admin = create_admin(&ctx, "ma-t13-24-admin@example.test").await;
        let revoked =
            create_user(&ctx, "ma-t13-24-revoked@example.test", TEST_PASSWORD, true).await;
        let staff = create_user(&ctx, "ma-t13-24-staff@example.test", TEST_PASSWORD, true).await;
        let event = check_in_event(&ctx, &admin, "ma-t13-24", 1).await;
        let cancelled = check_in_event(&ctx, &admin, "ma-t13-24-cancelled", 1).await;
        let closed = check_in_event(&ctx, &admin, "ma-t13-24-closed", 1).await;
        grant_check_in_staff(&ctx, &admin, &event, &revoked).await;
        grant_check_in_staff(&ctx, &admin, &cancelled, &staff).await;
        grant_check_in_staff(&ctx, &admin, &closed, &staff).await;
        let records = batch(&event.codes, &scanned(10));

        revoke_check_in_staff(&ctx, &admin, &event, &revoked).await;
        let tab = create_session_for_user(&ctx, &revoked).await;
        assert_error(
            &sync(&server, &tab, &revoked, event.pid, &records).await,
            403,
            "forbidden",
        );
        assert!(check_in_rows(&ctx, &event).await.is_empty());

        execute(
            &ctx,
            "UPDATE events SET status = 'cancelled', cancelled_at = now(), \
               cancellation_reason = 'was cancelled' WHERE id = $1",
            vec![cancelled.id.into()],
        )
        .await;
        execute(
            &ctx,
            "UPDATE events SET status = 'completed', completed_at = now(), \
               starts_at = now() - interval '27 hours', ends_at = now() - interval '25 hours' \
             WHERE id = $1",
            vec![closed.id.into()],
        )
        .await;
        let tab = create_session_for_user(&ctx, &staff).await;
        let resp = sync(
            &server,
            &tab,
            &staff,
            cancelled.pid,
            &batch(&cancelled.codes, &scanned(10)),
        )
        .await;
        assert_error(&resp, 409, "check_in_unavailable");
        assert_eq!(json_body(&resp.text())["errors"]["reason"], "cancelled");
        let resp = sync(
            &server,
            &tab,
            &staff,
            closed.pid,
            &batch(&closed.codes, &scanned(26 * 60)),
        )
        .await;
        assert_error(&resp, 409, "check_in_window_closed");
        assert!(check_in_rows(&ctx, &cancelled).await.is_empty());
        assert!(check_in_rows(&ctx, &closed).await.is_empty());

        let admin_tab = create_session_for_user(&ctx, &admin).await;
        let resp = sync(&server, &admin_tab, &admin, event.pid, &records).await;
        assert_ok(&resp);
        assert_eq!(json_body(&resp.text())["checked_in_count"], 1);
        assert_eq!(check_in_rows(&ctx, &event).await[0].checked_in_by, admin.id);
    })
    .await;
}
