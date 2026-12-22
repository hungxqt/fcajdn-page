//! Integration tests for Kiosk Mode configuration, server-side session lock enforcement,
//! Argon2id PIN unlock cooldowns, password fallback, enriched offline packs, and masked lookup (`P3-F02`).

use chrono::Utc;
use event_platform::{
    app::App,
    models::{
        _entities::{
            account_session_groups, admin_audit_logs, event_kiosk_configs, event_participations,
            user_sessions, users,
        },
        event_tickets::{hash_ticket_code, Model as TicketModel},
    },
};
use loco_rs::{app::AppContext, testing::prelude::*, TestServer};
use sea_orm::{ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter};
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

use crate::{
    requests::multi_account::{
        assert_error, clears, enable_multi_account, member_rows, seed_group, GROUP,
    },
    support::{
        create_admin, create_session_for_user, create_user, execute, insert_event, login, row,
        TestRequestSessionExt, TEST_PASSWORD,
    },
};

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

#[tokio::test]
#[serial]
async fn kiosk_config_validation_argon2id_pin_and_role_permissions() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "kiosk-cfg-adm@example.test").await;
        let admin_sess = login(&request, &admin.email, TEST_PASSWORD).await;
        let gate_staff =
            create_user(&ctx, "kiosk-cfg-gate@example.test", TEST_PASSWORD, true).await;
        let gate_sess = login(&request, &gate_staff.email, TEST_PASSWORD).await;
        let co_org = create_user(&ctx, "kiosk-cfg-coorg@example.test", TEST_PASSWORD, true).await;
        let co_org_sess = login(&request, &co_org.email, TEST_PASSWORD).await;
        let outsider = create_user(&ctx, "kiosk-cfg-out@example.test", TEST_PASSWORD, true).await;
        let outsider_sess = login(&request, &outsider.email, TEST_PASSWORD).await;

        let ev_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("starts_at", "now() + interval '30 minutes'"),
                ("ends_at", "now() + interval '3 hours'"),
            ],
        )
        .await;
        let ev = row(&ctx, &ev_pid).await;

        assert_eq!(
            request
                .post(&format!("/api/v1/admin/events/{ev_pid}/staff"))
                .with_session(&admin_sess)
                .json(&json!({ "email": gate_staff.email, "staff_role": "check_in_staff" }))
                .await
                .status_code(),
            201
        );
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/events/{ev_pid}/staff"))
                .with_session(&admin_sess)
                .json(&json!({ "email": co_org.email, "staff_role": "co_organizer" }))
                .await
                .status_code(),
            201
        );

        // Outsider & check_in_staff cannot update config; outsider cannot read config.
        assert_eq!(
            request
                .get(&format!("/api/v1/admin/events/{ev_pid}/kiosk/config"))
                .with_session(&outsider_sess)
                .await
                .status_code(),
            403
        );
        assert_eq!(
            request
                .put(&format!("/api/v1/admin/events/{ev_pid}/kiosk/config"))
                .with_session(&gate_sess)
                .json(&json!({
                    "exit_pin": "123456",
                    "auto_reset_seconds": 4,
                    "allow_manual_lookup": true,
                    "allow_badge_print": true,
                    "default_badge_layout": "a4_8up"
                }))
                .await
                .status_code(),
            403
        );

        // Cannot lock draft or unconfigured event.
        let draft_pid = insert_event(&ctx, admin.id, "draft", &[]).await;
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/events/{draft_pid}/kiosk/lock"))
                .with_session(&admin_sess)
                .await
                .status_code(),
            409
        );
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/events/{ev_pid}/kiosk/lock"))
                .with_session(&admin_sess)
                .await
                .status_code(),
            400
        );

        // First config requires valid 6-8 digit PIN and valid auto_reset_seconds (2..=15).
        let no_pin = request
            .put(&format!("/api/v1/admin/events/{ev_pid}/kiosk/config"))
            .with_session(&admin_sess)
            .json(&json!({
                "auto_reset_seconds": 4,
                "allow_manual_lookup": true,
                "allow_badge_print": true,
                "default_badge_layout": "a4_8up"
            }))
            .await;
        assert_eq!(no_pin.status_code(), 400, "{}", no_pin.text());

        let bad_pin = request
            .put(&format!("/api/v1/admin/events/{ev_pid}/kiosk/config"))
            .with_session(&admin_sess)
            .json(&json!({
                "exit_pin": "12ab",
                "auto_reset_seconds": 4,
                "allow_manual_lookup": true,
                "allow_badge_print": true,
                "default_badge_layout": "a4_8up"
            }))
            .await;
        assert_eq!(bad_pin.status_code(), 400, "{}", bad_pin.text());

        let bad_reset = request
            .put(&format!("/api/v1/admin/events/{ev_pid}/kiosk/config"))
            .with_session(&admin_sess)
            .json(&json!({
                "exit_pin": "123456",
                "auto_reset_seconds": 16,
                "allow_manual_lookup": true,
                "allow_badge_print": true,
                "default_badge_layout": "a4_8up"
            }))
            .await;
        assert_eq!(bad_reset.status_code(), 400, "{}", bad_reset.text());

        // Co-organizer configures kiosk successfully; exit_pin_hash stored as Argon2id, never returned.
        let put_ok = request
            .put(&format!("/api/v1/admin/events/{ev_pid}/kiosk/config"))
            .with_session(&co_org_sess)
            .json(&json!({
                "exit_pin": "246810",
                "auto_reset_seconds": 6,
                "allow_manual_lookup": true,
                "allow_badge_print": false,
                "default_badge_layout": "thermal_100x62"
            }))
            .await;
        assert_eq!(put_ok.status_code(), 200, "{}", put_ok.text());
        assert!(!put_ok.text().contains("exit_pin_hash"));
        assert!(!put_ok.text().contains("246810"));
        let put_body = json_body(&put_ok.text());
        assert_eq!(put_body["has_exit_pin"], true);
        assert_eq!(put_body["auto_reset_seconds"], 6);
        assert_eq!(put_body["allow_badge_print"], false);
        assert_eq!(put_body["default_badge_layout"], "thermal_100x62");

        let db_cfg = event_kiosk_configs::Entity::find()
            .filter(event_kiosk_configs::Column::EventId.eq(ev.id))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert!(db_cfg.exit_pin_hash.starts_with("$argon2id$"));

        // check_in_staff can read GET /kiosk/config.
        let gate_get = request
            .get(&format!("/api/v1/admin/events/{ev_pid}/kiosk/config"))
            .with_session(&gate_sess)
            .await;
        assert_eq!(gate_get.status_code(), 200, "{}", gate_get.text());
        assert!(!gate_get.text().contains("exit_pin_hash"));
    })
    .await;
}

/// MA-T12-05: the existing lock, allowlist and unlock behavior stays unchanged for ungrouped
/// sessions (PIN cooldown, password fallback, audit rows).
#[tokio::test]
#[serial]
async fn kiosk_session_lock_enforces_strict_isolation_lookup_bounds_and_cooldown() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "kiosk-lock-adm@example.test").await;
        let admin_sess = login(&request, &admin.email, TEST_PASSWORD).await;
        let staff = create_user(&ctx, "kiosk-lock-staff@example.test", TEST_PASSWORD, true).await;
        let staff_sess = login(&request, &staff.email, TEST_PASSWORD).await;

        let att = create_user(&ctx, "nguyen.bao@example.test", TEST_PASSWORD, true).await;
        let att_sess = login(&request, &att.email, TEST_PASSWORD).await;
        execute(
            &ctx,
            "UPDATE users SET name = 'Nguyễn Gia Bảo', company_name = 'CloudCo', job_title = 'DevOps' WHERE id = $1",
            vec![att.id.into()],
        )
        .await;

        let ev_a_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("starts_at", "now() + interval '30 minutes'"),
                ("ends_at", "now() + interval '3 hours'"),
                ("capacity", "50"),
            ],
        )
        .await;
        let ev_b_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("starts_at", "now() + interval '30 minutes'"),
                ("ends_at", "now() + interval '3 hours'"),
                ("capacity", "50"),
            ],
        )
        .await;
        let ev_a = row(&ctx, &ev_a_pid).await;

        // Assign check_in_staff to event A, register att in event A.
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/events/{ev_a_pid}/staff"))
                .with_session(&admin_sess)
                .json(&json!({ "email": staff.email, "staff_role": "check_in_staff" }))
                .await
                .status_code(),
            201
        );

        let reg_resp = request
            .post(&format!("/api/v1/events/{ev_a_pid}/registrations"))
            .with_session(&att_sess)
            .json(&json!({ "reason": "Kiosk test guest" }))
            .await;
        let reg_pid = json_body(&reg_resp.text())["id"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/registrations/{reg_pid}/approve"))
                .with_session(&admin_sess)
                .await
                .status_code(),
            200
        );
        let att_part = event_participations::Entity::find()
            .filter(event_participations::Column::EventId.eq(ev_a.id))
            .filter(event_participations::Column::UserId.eq(att.id))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        let ticket_code = TicketModel::find_by_participation_id(&ctx.db, att_part.id)
            .await
            .unwrap()
            .unwrap()
            .ticket_code;

        // Configure event A kiosk (allow_manual_lookup = true, allow_badge_print = true).
        assert_eq!(
            request
                .put(&format!("/api/v1/admin/events/{ev_a_pid}/kiosk/config"))
                .with_session(&admin_sess)
                .json(&json!({
                    "exit_pin": "654321",
                    "auto_reset_seconds": 4,
                    "allow_manual_lookup": true,
                    "allow_badge_print": true,
                    "default_badge_layout": "a4_8up"
                }))
                .await
                .status_code(),
            200
        );

        // Lock staff session to event A.
        let lock_resp = request
            .post(&format!("/api/v1/admin/events/{ev_a_pid}/kiosk/lock"))
            .with_session(&staff_sess)
            .await;
        assert_eq!(lock_resp.status_code(), 200, "{}", lock_resp.text());
        assert_eq!(json_body(&lock_resp.text())["locked_event_id"], ev_a_pid);

        // /auth/bootstrap reports kiosk_locked_event_id.
        let boot = request
            .get("/api/v1/auth/bootstrap")
            .with_session(&staff_sess)
            .await;
        assert_eq!(boot.status_code(), 200);
        assert_eq!(json_body(&boot.text())["kiosk_locked_event_id"], ev_a_pid);

        // Every non-kiosk endpoint uniformly fails with 403 kiosk_session_locked!
        for blocked_get in [
            "/api/v1/admin/users".to_string(),
            format!("/api/v1/admin/events/{ev_a_pid}/attendees.csv"),
            format!("/api/v1/admin/events/{ev_a_pid}/attendees"),
            format!("/api/v1/admin/events/{ev_a_pid}/check-ins"),
            format!("/api/v1/admin/events/{ev_a_pid}/badges"),
            format!("/api/v1/admin/events/{ev_b_pid}/kiosk/config"),
            "/api/v1/me".to_string(),
        ] {
            let r = request.get(&blocked_get).with_session(&staff_sess).await;
            assert_eq!(r.status_code(), 403, "{blocked_get}: {}", r.text());
            assert_eq!(json_body(&r.text())["error"], "kiosk_session_locked", "{blocked_get}");
        }
        let blocked_put_cfg = request
            .put(&format!("/api/v1/admin/events/{ev_a_pid}/kiosk/config"))
            .with_session(&staff_sess)
            .json(&json!({
                "auto_reset_seconds": 3,
                "allow_manual_lookup": false,
                "allow_badge_print": true,
                "default_badge_layout": "a4_8up"
            }))
            .await;
        assert_eq!(blocked_put_cfg.status_code(), 403);
        assert_eq!(json_body(&blocked_put_cfg.text())["error"], "kiosk_session_locked");

        let blocked_other_ci = request
            .post(&format!("/api/v1/admin/events/{ev_b_pid}/check-ins"))
            .with_session(&staff_sess)
            .json(&json!({ "method": "manual", "ticket_id": ticket_code }))
            .await;
        assert_eq!(blocked_other_ci.status_code(), 403);
        assert_eq!(json_body(&blocked_other_ci.text())["error"], "kiosk_session_locked");

        // Enriched check-in-pack works while locked, carries masked_email + affiliation, zero plaintext email/code.
        let pack_resp = request
            .get(&format!("/api/v1/admin/events/{ev_a_pid}/check-in-pack"))
            .with_session(&staff_sess)
            .await;
        assert_eq!(pack_resp.status_code(), 200, "{}", pack_resp.text());
        assert!(!pack_resp.text().contains(&att.email));
        assert!(!pack_resp.text().contains(&ticket_code));
        let pack = json_body(&pack_resp.text());
        assert_eq!(
            pack["entries"][0]["ticket_code_hash"],
            hash_ticket_code(&ticket_code)
        );
        assert!(pack["entries"][0]["masked_email"].as_str().unwrap().contains("***"));
        assert_eq!(pack["entries"][0]["affiliation"], "DevOps · CloudCo");

        // Masked lookup rejects < 3 chars, allows Vietnamese-folded match, redacts email & code.
        let short_q = request
            .get(&format!("/api/v1/admin/events/{ev_a_pid}/kiosk/lookup?q=gi"))
            .with_session(&staff_sess)
            .await;
        assert_eq!(short_q.status_code(), 400);

        let lookup_ok = request
            .get(&format!("/api/v1/admin/events/{ev_a_pid}/kiosk/lookup?q=gia%20bao"))
            .with_session(&staff_sess)
            .await;
        assert_eq!(lookup_ok.status_code(), 200, "{}", lookup_ok.text());
        assert!(!lookup_ok.text().contains(&att.email));
        assert!(!lookup_ok.text().contains(&ticket_code));
        let lookup_json = json_body(&lookup_ok.text());
        assert_eq!(lookup_json["data"].as_array().unwrap().len(), 1);
        assert_eq!(lookup_json["data"][0]["participation_id"], reg_pid);
        assert_eq!(lookup_json["data"][0]["affiliation"], "DevOps · CloudCo");
        assert_eq!(
            lookup_json["data"][0]["ticket_last4"],
            &ticket_code[ticket_code.len() - 4..]
        );

        // Single-badge print works while locked (when participation_id is supplied & allow_badge_print=true).
        let single_badge = request
            .get(&format!(
                "/api/v1/admin/events/{ev_a_pid}/badges?participation_id={reg_pid}"
            ))
            .with_session(&staff_sess)
            .await;
        assert_eq!(single_badge.status_code(), 200, "{}", single_badge.text());
        assert_eq!(
            json_body(&single_badge.text())["data"].as_array().unwrap().len(),
            1
        );

        // Kiosk QR check-in admission succeeds while locked.
        let admit = request
            .post(&format!("/api/v1/admin/events/{ev_a_pid}/check-ins"))
            .with_session(&staff_sess)
            .json(&json!({ "method": "qr", "qr_payload": format!("EH1:{ticket_code}") }))
            .await;
        assert_eq!(admit.status_code(), 201, "{}", admit.text());

        // 4 wrong PIN attempts -> 401 invalid_kiosk_pin; 5th wrong PIN -> 429 kiosk_unlock_cooldown + Retry-After.
        for attempt in 1..=4 {
            let fail = request
                .post(&format!("/api/v1/admin/events/{ev_a_pid}/kiosk/unlock"))
                .with_session(&staff_sess)
                .json(&json!({ "method": "pin", "pin": "000000" }))
                .await;
            assert_eq!(fail.status_code(), 401, "attempt {attempt}: {}", fail.text());
            assert_eq!(json_body(&fail.text())["error"], "invalid_kiosk_pin");
        }
        let fifth = request
            .post(&format!("/api/v1/admin/events/{ev_a_pid}/kiosk/unlock"))
            .with_session(&staff_sess)
            .json(&json!({ "method": "pin", "pin": "000000" }))
            .await;
        assert_eq!(fifth.status_code(), 429, "{}", fifth.text());
        assert_eq!(json_body(&fifth.text())["error"], "kiosk_unlock_cooldown");
        assert!(fifth.maybe_header("retry-after").is_some());

        // Even the RIGHT PIN fails with 429 while cooldown is active.
        let during_cooldown = request
            .post(&format!("/api/v1/admin/events/{ev_a_pid}/kiosk/unlock"))
            .with_session(&staff_sess)
            .json(&json!({ "method": "pin", "pin": "654321" }))
            .await;
        assert_eq!(during_cooldown.status_code(), 429);

        // Simulate cooldown expiration, then unlock cleanly with PIN.
        execute(
            &ctx,
            "UPDATE user_sessions SET kiosk_unlock_locked_until = $1 WHERE user_id = $2",
            vec![(Utc::now() - chrono::Duration::seconds(5)).into(), staff.id.into()],
        )
        .await;
        let unlocked = request
            .post(&format!("/api/v1/admin/events/{ev_a_pid}/kiosk/unlock"))
            .with_session(&staff_sess)
            .json(&json!({ "method": "pin", "pin": "654321" }))
            .await;
        assert_eq!(unlocked.status_code(), 200, "{}", unlocked.text());

        let boot_after = request
            .get("/api/v1/auth/bootstrap")
            .with_session(&staff_sess)
            .await;
        assert!(json_body(&boot_after.text())["kiosk_locked_event_id"].is_null());

        // Non-kiosk routes work again once unlocked; /me returns 200.
        assert_eq!(
            request.get("/api/v1/me").with_session(&staff_sess).await.status_code(),
            200
        );

        // Also test locking admin session and unlocking via password fallback + disabling badge print/lookup.
        assert_eq!(
            request
                .put(&format!("/api/v1/admin/events/{ev_a_pid}/kiosk/config"))
                .with_session(&admin_sess)
                .json(&json!({
                    "auto_reset_seconds": 5,
                    "allow_manual_lookup": false,
                    "allow_badge_print": false,
                    "default_badge_layout": "a4_8up"
                }))
                .await
                .status_code(),
            200
        );
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/events/{ev_a_pid}/kiosk/lock"))
                .with_session(&admin_sess)
                .await
                .status_code(),
            200
        );
        let lookup_disabled = request
            .get(&format!("/api/v1/admin/events/{ev_a_pid}/kiosk/lookup?q=Nguyen"))
            .with_session(&admin_sess)
            .await;
        assert_eq!(lookup_disabled.status_code(), 403);
        assert_eq!(json_body(&lookup_disabled.text())["error"], "kiosk_manual_lookup_disabled");

        let manual_admit_disabled = request
            .post(&format!(
                "/api/v1/admin/events/{ev_a_pid}/check-in/participations/{reg_pid}"
            ))
            .with_session(&admin_sess)
            .await;
        assert_eq!(manual_admit_disabled.status_code(), 403);
        assert_eq!(
            json_body(&manual_admit_disabled.text())["error"],
            "kiosk_manual_lookup_disabled"
        );

        let badge_disabled = request
            .get(&format!(
                "/api/v1/admin/events/{ev_a_pid}/badges?participation_id={reg_pid}"
            ))
            .with_session(&admin_sess)
            .await;
        assert_eq!(badge_disabled.status_code(), 403);
        assert_eq!(json_body(&badge_disabled.text())["error"], "kiosk_badge_print_disabled");

        let pw_unlock = request
            .post(&format!("/api/v1/admin/events/{ev_a_pid}/kiosk/unlock"))
            .with_session(&admin_sess)
            .json(&json!({ "method": "password", "password": TEST_PASSWORD }))
            .await;
        assert_eq!(pw_unlock.status_code(), 200, "{}", pw_unlock.text());

        // Unlocked admin /admin/users succeeds again & audit logs contain lock/unlock/config events.
        assert_eq!(
            request
                .get("/api/v1/admin/users")
                .with_session(&admin_sess)
                .await
                .status_code(),
            200
        );

        let audits = admin_audit_logs::Entity::find()
            .filter(admin_audit_logs::Column::TargetPid.eq(ev_a.pid))
            .all(&ctx.db)
            .await
            .unwrap();
        let actions: std::collections::HashSet<&str> =
            audits.iter().map(|a| a.action.as_str()).collect();
        for expected in [
            "kiosk.config_updated",
            "kiosk.session_locked",
            "kiosk.session_unlocked",
        ] {
            assert!(actions.contains(expected), "missing audit {expected}: {actions:?}");
        }
        assert!(user_sessions::Entity::find()
            .filter(user_sessions::Column::KioskLockedEventId.is_not_null())
            .all(&ctx.db)
            .await
            .unwrap()
            .is_empty());
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// Multi-account Switch: a kiosk-locked session is never grouped (INV-8, ADR-multi-account 3.7)
// ---------------------------------------------------------------------------------------------

/// A published event with a kiosk exit PIN, configured by `admin` through its own session.
async fn kiosk_ready_event(request: &TestServer, ctx: &AppContext, admin: &users::Model) -> String {
    let ev_pid = insert_event(
        ctx,
        admin.id,
        "published",
        &[
            ("starts_at", "now() + interval '30 minutes'"),
            ("ends_at", "now() + interval '3 hours'"),
        ],
    )
    .await;
    let admin_session = create_session_for_user(ctx, admin).await;
    let put = request
        .put(&format!("/api/v1/admin/events/{ev_pid}/kiosk/config"))
        .with_session(&admin_session)
        .json(&json!({
            "exit_pin": "654321",
            "auto_reset_seconds": 4,
            "allow_manual_lookup": true,
            "allow_badge_print": true,
            "default_badge_layout": "a4_8up"
        }))
        .await;
    assert_eq!(put.status_code(), 200, "{}", put.text());
    ev_pid
}

async fn kiosk_locked_event_id(ctx: &AppContext, session_id: i64) -> Option<i64> {
    user_sessions::Entity::find_by_id(session_id)
        .one(&ctx.db)
        .await
        .unwrap()
        .expect("session")
        .kiosk_locked_event_id
}

/// MA-T12-01: under a kiosk-locked session, the account list, switch, remove, Logout All
/// Accounts, regroup, an add-mode sign-in, passkey options and finish, and a Google add start
/// all answer 403 `kiosk_session_locked`; nothing changes.
#[tokio::test]
#[serial]
async fn ma_t12_01_kiosk_locked_session_cannot_use_account_operations() {
    request::<App, _, _>(|request, ctx| async move {
        enable_multi_account(&ctx).await;
        let admin = create_admin(&ctx, "ma-t12-01-admin@example.test").await;
        let other = create_user(&ctx, "ma-t12-01-other@example.test", TEST_PASSWORD, true).await;
        let ev_pid = kiosk_ready_event(&request, &ctx, &admin).await;
        let seeded = seed_group(&ctx, &[&admin]).await;
        let member_id = seeded.members[0].member.pid;
        let mut browser = seeded.browser(0);
        let lock = browser
            .post_empty(
                &request,
                &format!("/api/v1/admin/events/{ev_pid}/kiosk/lock"),
            )
            .await;
        assert_eq!(lock.status_code(), 200, "{}", lock.text());
        let members_before = member_rows(&ctx).await;

        let responses = vec![
            browser.get(&request, "/api/v1/auth/accounts").await,
            browser.switch_to(&request, member_id).await,
            browser.remove(&request, member_id).await,
            browser.logout_all_accounts(&request).await,
            browser.regroup(&request).await,
            browser
                .login(&request, &other.email, Some("add_account"), None)
                .await,
            browser
                .post(
                    &request,
                    "/api/v1/auth/passkeys/login/options",
                    json!({ "reauth_account_id": member_id }),
                )
                .await,
            browser
                .post(
                    &request,
                    "/api/v1/auth/passkeys/login/finish",
                    json!({
                        "challenge_id": Uuid::new_v4(),
                        "intent": "add_account",
                        "credential": {
                            "id": "x",
                            "rawId": "x",
                            "type": "public-key",
                            "response": {
                                "clientDataJSON": "x",
                                "authenticatorData": "x",
                                "signature": "x"
                            }
                        }
                    }),
                )
                .await,
            browser
                .post(
                    &request,
                    "/api/v1/auth/oauth/google/start",
                    json!({ "intent": "add_account" }),
                )
                .await,
        ];
        for resp in &responses {
            assert_error(resp, 403, "kiosk_session_locked");
        }
        let members_after = member_rows(&ctx).await;
        assert_eq!(members_after.len(), members_before.len());
        assert_eq!(members_after[0].session_id, members_before[0].session_id);
        assert_eq!(browser.group.as_deref(), Some(seeded.group_token.as_str()));
        assert!(kiosk_locked_event_id(&ctx, seeded.members[0].session.id)
            .await
            .is_some());
    })
    .await;
}

/// MA-T12-02: a kiosk lock while the session's group has another member, in any state, answers
/// 409 `kiosk_requires_single_account` and leaves the session unlocked.
#[tokio::test]
#[serial]
async fn ma_t12_02_kiosk_lock_refused_while_the_group_has_another_member() {
    request::<App, _, _>(|request, ctx| async move {
        enable_multi_account(&ctx).await;
        let admin = create_admin(&ctx, "ma-t12-02-admin@example.test").await;
        let b = create_user(&ctx, "ma-t12-02-b@example.test", TEST_PASSWORD, true).await;
        let ev_pid = kiosk_ready_event(&request, &ctx, &admin).await;
        let seeded = seed_group(&ctx, &[&admin, &b]).await;
        let mut browser = seeded.browser(0);
        let path = format!("/api/v1/admin/events/{ev_pid}/kiosk/lock");

        let resp = browser.post_empty(&request, &path).await;
        assert_error(&resp, 409, "kiosk_requires_single_account");
        assert!(kiosk_locked_event_id(&ctx, seeded.members[0].session.id)
            .await
            .is_none());

        // B's session ended: the member still counts.
        execute(
            &ctx,
            "UPDATE user_sessions SET revoked_at = now(), revoked_reason = 'logout' WHERE id = $1",
            vec![seeded.members[1].session.id.into()],
        )
        .await;
        let resp = browser.post_empty(&request, &path).await;
        assert_error(&resp, 409, "kiosk_requires_single_account");
        assert!(kiosk_locked_event_id(&ctx, seeded.members[0].session.id)
            .await
            .is_none());
    })
    .await;
}

/// MA-T12-03: a single-member group may lock a kiosk; Logout Current then deletes the group and
/// bootstrap reports no accounts (no chooser).
#[tokio::test]
#[serial]
async fn ma_t12_03_single_member_group_locks_then_logout_deletes_it() {
    request::<App, _, _>(|request, ctx| async move {
        enable_multi_account(&ctx).await;
        let admin = create_admin(&ctx, "ma-t12-03-admin@example.test").await;
        let ev_pid = kiosk_ready_event(&request, &ctx, &admin).await;
        let seeded = seed_group(&ctx, &[&admin]).await;
        let mut browser = seeded.browser(0);
        let lock = browser
            .post_empty(
                &request,
                &format!("/api/v1/admin/events/{ev_pid}/kiosk/lock"),
            )
            .await;
        assert_eq!(lock.status_code(), 200, "{}", lock.text());

        let logout = browser.logout(&request).await;
        assert_eq!(logout.status_code(), 204, "{}", logout.text());
        assert!(
            clears(&logout, GROUP),
            "the verified deletion clears the group cookie"
        );
        assert!(member_rows(&ctx).await.is_empty());
        let groups = account_session_groups::Entity::find()
            .count(&ctx.db)
            .await
            .unwrap();
        assert_eq!(groups, 0);
        let boot = browser.bootstrap(&request).await;
        assert_eq!(boot["authenticated"], false, "{boot}");
        assert!(boot["multi_account"]["account_count"].is_null(), "{boot}");
    })
    .await;
}
