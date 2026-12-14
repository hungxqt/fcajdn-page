//! Integration, concurrency, authorization, privacy, audit, hard-delete, and data export tests
//! for Lucky Draw / Swag Picker (`P1-F03`).

use event_platform::{
    app::App,
    models::{
        _entities::{
            admin_audit_logs, event_check_ins, event_lucky_draw_prizes, event_lucky_draw_winners,
            event_participations, event_tickets, events,
        },
        events::EventStatus,
    },
};
use loco_rs::testing::prelude::*;
use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, Statement};
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

use crate::support::{
    create_admin, create_user, execute, insert_event, login, row as event_row,
    TestRequestSessionExt, TestSession, TEST_PASSWORD,
};

fn cache_control(resp: &axum_test::TestResponse) -> Option<String> {
    resp.maybe_header("cache-control")
        .and_then(|v| v.to_str().ok().map(str::to_owned))
}

fn assert_no_pii_in_json(value: &Value) {
    match value {
        Value::Object(map) => {
            for (k, v) in map {
                let lower = k.to_ascii_lowercase();
                assert!(
                    !matches!(
                        lower.as_str(),
                        "email" | "phone" | "ticket_code" | "qr_payload" | "user_id" | "password"
                    ),
                    "forbidden PII/internal key `{k}` found in payload: {value}"
                );
                assert_no_pii_in_json(v);
            }
        }
        Value::Array(items) => {
            for item in items {
                assert_no_pii_in_json(item);
            }
        }
        Value::String(s) => {
            assert!(
                !s.contains('@'),
                "string value must never expose email-like PII `{s}`: {value}"
            );
        }
        _ => {}
    }
}

async fn create_named_user(
    ctx: &loco_rs::app::AppContext,
    email: &str,
    name: &str,
) -> event_platform::models::_entities::users::Model {
    let user = create_user(ctx, email, TEST_PASSWORD, true).await;
    execute(
        ctx,
        "UPDATE users SET name = $1 WHERE id = $2",
        vec![name.into(), user.id.into()],
    )
    .await;
    crate::support::reload(ctx, user.id).await
}

async fn admit_attendee(
    request: &axum_test::TestServer,
    ctx: &loco_rs::app::AppContext,
    admin_session: &TestSession,
    user_session: &TestSession,
    user_id: i64,
    event_pid: &str,
    event_id: i64,
) -> String {
    let reg_res = request
        .post(&format!("/api/v1/events/{event_pid}/registrations"))
        .with_session(user_session)
        .json(&json!({ "reason": "Attending meetup sessions and networking." }))
        .await;
    assert_eq!(reg_res.status_code(), 201, "{}", reg_res.text());
    let reg_pid = reg_res.json::<Value>()["id"].as_str().unwrap().to_string();

    let approve_res = request
        .post(&format!("/api/v1/admin/registrations/{reg_pid}/approve"))
        .with_session(admin_session)
        .json(&json!({}))
        .await;
    assert_eq!(approve_res.status_code(), 200, "{}", approve_res.text());

    let part = event_participations::Entity::find()
        .filter(event_participations::Column::EventId.eq(event_id))
        .filter(event_participations::Column::UserId.eq(user_id))
        .filter(event_participations::Column::ParticipationType.eq("attendee"))
        .one(&ctx.db)
        .await
        .unwrap()
        .unwrap();
    let ticket = event_tickets::Entity::find()
        .filter(event_tickets::Column::ParticipationId.eq(part.id))
        .one(&ctx.db)
        .await
        .unwrap()
        .expect("ticket");

    let checkin_res = request
        .post(&format!("/api/v1/admin/events/{event_pid}/check-ins"))
        .with_session(admin_session)
        .json(&json!({ "method": "manual", "ticket_id": ticket.ticket_code }))
        .await;
    assert_eq!(checkin_res.status_code(), 201, "{}", checkin_res.text());
    ticket.ticket_code
}

async fn insert_checked_in_speaker(
    ctx: &loco_rs::app::AppContext,
    admin_id: i64,
    user_id: i64,
    event_id: i64,
    ticket_code: &str,
) {
    let part_row = ctx
        .db
        .query_one_raw(Statement::from_sql_and_values(
            sea_orm::DbBackend::Postgres,
            "INSERT INTO event_participations (pid, event_id, user_id, participation_type, status) \
             VALUES (gen_random_uuid(), $1, $2, 'speaker', 'approved') \
             RETURNING id",
            [event_id.into(), user_id.into()],
        ))
        .await
        .unwrap()
        .unwrap();
    let part_id: i64 = part_row.try_get("", "id").unwrap();

    let tkt_row = ctx
        .db
        .query_one_raw(Statement::from_sql_and_values(
            sea_orm::DbBackend::Postgres,
            "INSERT INTO event_tickets (pid, participation_id, ticket_code) \
             VALUES (gen_random_uuid(), $1, $2) \
             RETURNING id",
            [part_id.into(), ticket_code.into()],
        ))
        .await
        .unwrap()
        .unwrap();
    let tkt_id: i64 = tkt_row.try_get("", "id").unwrap();

    execute(
        ctx,
        "INSERT INTO event_check_ins (pid, ticket_id, event_id, user_id, checked_in_by, method) \
         VALUES (gen_random_uuid(), $1, $2, $3, $4, 'manual')",
        vec![
            tkt_id.into(),
            event_id.into(),
            user_id.into(),
            admin_id.into(),
        ],
    )
    .await;
}

async fn assign_event_staff(
    request: &axum_test::TestServer,
    admin_session: &TestSession,
    event_pid: &str,
    user_pid: Uuid,
    staff_role: &str,
) {
    let res = request
        .post(&format!("/api/v1/admin/events/{event_pid}/staff"))
        .with_session(admin_session)
        .json(&json!({ "user_id": user_pid, "staff_role": staff_role }))
        .await;
    assert!(
        matches!(res.status_code().as_u16(), 200 | 201),
        "assign staff {staff_role} failed: {} {}",
        res.status_code(),
        res.text()
    );
}

#[tokio::test]
#[serial]
async fn lucky_draw_permissions_exclusions_pii_guard_and_lifecycle() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_named_user(&ctx, "ld-admin@example.test", "Lead Admin").await;
        execute(
            &ctx,
            "UPDATE users SET role = 'admin' WHERE id = $1",
            vec![admin.id.into()],
        )
        .await;
        let co_org = create_named_user(&ctx, "ld-coorg@example.test", "Co Organizer").await;
        let check_in_staff =
            create_named_user(&ctx, "ld-scanner@example.test", "Gate Scanner").await;
        let other_co_org =
            create_named_user(&ctx, "ld-other-coorg@example.test", "Event B Organizer").await;
        let unverified_co_org =
            create_named_user(&ctx, "ld-unverified@example.test", "Unverified Org").await;
        let regular_user =
            create_named_user(&ctx, "ld-member@example.test", "Checked-in Attendee One").await;
        let speaker_user =
            create_named_user(&ctx, "ld-speaker@example.test", "Keynote Speaker").await;
        let not_checked_in =
            create_named_user(&ctx, "ld-noshow@example.test", "Registered No-Show").await;

        let admin_session = login(&request, &admin.email, TEST_PASSWORD).await;
        let co_org_session = login(&request, &co_org.email, TEST_PASSWORD).await;
        let scanner_session = login(&request, &check_in_staff.email, TEST_PASSWORD).await;
        let other_co_org_session = login(&request, &other_co_org.email, TEST_PASSWORD).await;
        let unverified_session = login(&request, &unverified_co_org.email, TEST_PASSWORD).await;
        execute(
            &ctx,
            "UPDATE users SET email_verified_at = NULL, account_verification_method = NULL, email_ownership_verified_at = NULL WHERE id = $1",
            vec![unverified_co_org.id.into()],
        )
        .await;
        let regular_session = login(&request, &regular_user.email, TEST_PASSWORD).await;
        let noshow_session = login(&request, &not_checked_in.email, TEST_PASSWORD).await;

        let event_pid = insert_event(
            &ctx,
            admin.id,
            EventStatus::Published.as_str(),
            &[
                ("starts_at", "now() + interval '15 minutes'"),
                ("ends_at", "now() + interval '3 hours'"),
                ("capacity", "50"),
            ],
        )
        .await;
        let ev = event_row(&ctx, &event_pid).await;

        let draft_pid = insert_event(&ctx, admin.id, EventStatus::Draft.as_str(), &[]).await;
        let event_b_pid =
            insert_event(&ctx, admin.id, EventStatus::Published.as_str(), &[]).await;

        assign_event_staff(&request, &admin_session, &event_pid, co_org.pid, "co_organizer").await;
        assign_event_staff(
            &request,
            &admin_session,
            &event_pid,
            check_in_staff.pid,
            "check_in_staff",
        )
        .await;
        assign_event_staff(
            &request,
            &admin_session,
            &event_b_pid,
            other_co_org.pid,
            "co_organizer",
        )
        .await;
        // Temporarily assign unverified co-organizer directly via SQL to test verification gate.
        execute(
            &ctx,
            "INSERT INTO event_staff_assignments (pid, event_id, event_pid, user_id, staff_role, status, granted_by) \
             VALUES (gen_random_uuid(), $1, $2, $3, 'co_organizer', 'active', $4)",
            vec![ev.id.into(), ev.pid.into(), unverified_co_org.id.into(), admin.id.into()],
        )
        .await;

        // 1. Authorization gates: check_in_staff, regular user, unrelated co_organizer, unverified co_organizer denied.
        for (label, session) in [
            ("regular_user", &regular_session),
            ("check_in_staff", &scanner_session),
            ("other_co_org", &other_co_org_session),
            ("unverified_co_org", &unverified_session),
        ] {
            let get_res = request
                .get(&format!("/api/v1/admin/events/{event_pid}/lucky-draw"))
                .with_session(session)
                .await;
            assert_eq!(
                get_res.status_code(),
                403,
                "{label} GET lucky-draw expected 403, got {} {}",
                get_res.status_code(),
                get_res.text()
            );
            let post_res = request
                .post(&format!("/api/v1/admin/events/{event_pid}/lucky-draw/prizes"))
                .with_session(session)
                .json(&json!({ "title": "Unauthorized Prize", "quantity": 1 }))
                .await;
            assert_eq!(post_res.status_code(), 403, "{label} POST prize");
        }
        // Draft events return 404 to non-admin staff (zero draft existence leak).
        let draft_get = request
            .get(&format!("/api/v1/admin/events/{draft_pid}/lucky-draw"))
            .with_session(&co_org_session)
            .await;
        assert_eq!(draft_get.status_code(), 404, "{}", draft_get.text());

        // 2. Assigned co_organizer creates prize BEFORE check-ins exist -> draw blocked (409 event_not_eligible_for_draw).
        let prize_res = request
            .post(&format!("/api/v1/admin/events/{event_pid}/lucky-draw/prizes"))
            .with_session(&co_org_session)
            .json(&json!({
                "title": "AWS Credits Voucher",
                "description": "Free community workshop swag",
                "quantity": 1,
                "exclude_staff": true,
                "exclude_speakers": true,
                "exclude_prior_event_winners": true
            }))
            .await;
        assert_eq!(prize_res.status_code(), 201, "{}", prize_res.text());
        assert_eq!(cache_control(&prize_res).as_deref(), Some("no-store"));
        let prize = prize_res.json::<Value>();
        let prize_pid = prize["id"].as_str().unwrap().to_string();
        assert_eq!(prize["eligible_count"], 0);

        let blocked_draw = request
            .post(&format!(
                "/api/v1/admin/events/{event_pid}/lucky-draw/prizes/{prize_pid}/draw"
            ))
            .with_session(&co_org_session)
            .json(&json!({ "draw_request_id": Uuid::new_v4(), "count": 1 }))
            .await;
        assert_eq!(blocked_draw.status_code(), 409, "{}", blocked_draw.text());
        assert_eq!(blocked_draw.json::<Value>()["error"], "event_not_eligible_for_draw");

        // 3. Admit attendees: regular_user checked in, speaker checked in, scanner checked in, not_checked_in only approved.
        let att_ticket = admit_attendee(
            &request,
            &ctx,
            &admin_session,
            &regular_session,
            regular_user.id,
            &event_pid,
            ev.id,
        )
        .await;
        insert_checked_in_speaker(&ctx, admin.id, speaker_user.id, ev.id, "BEEF0000000000009F2A")
            .await;

        // Scanner (active staff) also checked in as attendee -> must be excluded while exclude_staff=true.
        admit_attendee(
            &request,
            &ctx,
            &admin_session,
            &scanner_session,
            check_in_staff.id,
            &event_pid,
            ev.id,
        )
        .await;

        // No-show registered & approved, NOT checked in -> NEVER eligible!
        let ns_reg = request
            .post(&format!("/api/v1/events/{event_pid}/registrations"))
            .with_session(&noshow_session)
            .json(&json!({ "reason": "Approved but absent." }))
            .await;
        assert_eq!(ns_reg.status_code(), 201);
        let ns_reg_pid = ns_reg.json::<Value>()["id"].as_str().unwrap().to_string();
        request
            .post(&format!("/api/v1/admin/registrations/{ns_reg_pid}/approve"))
            .with_session(&admin_session)
            .json(&json!({}))
            .await;

        // Verify eligible_count with exclude_staff=true & exclude_speakers=true -> ONLY regular_user (1).
        let overview_res = request
            .get(&format!("/api/v1/admin/events/{event_pid}/lucky-draw"))
            .with_session(&co_org_session)
            .await;
        assert_eq!(overview_res.status_code(), 200, "{}", overview_res.text());
        assert_eq!(cache_control(&overview_res).as_deref(), Some("no-store"));
        let overview = overview_res.json::<Value>();
        assert_no_pii_in_json(&overview);
        assert_eq!(overview["checked_in_count"], 3);
        assert_eq!(overview["prizes"][0]["eligible_count"], 1);

        // 4. Execute draw + verify deterministic pool picked the single eligible checked-in attendee & PII-free suffix.
        let req_id = Uuid::new_v4();
        let draw_res = request
            .post(&format!(
                "/api/v1/admin/events/{event_pid}/lucky-draw/prizes/{prize_pid}/draw"
            ))
            .with_session(&co_org_session)
            .json(&json!({ "draw_request_id": req_id, "count": 1 }))
            .await;
        assert_eq!(draw_res.status_code(), 201, "{}", draw_res.text());
        assert_eq!(cache_control(&draw_res).as_deref(), Some("no-store"));
        let draw_body = draw_res.json::<Value>();
        assert_no_pii_in_json(&draw_body);
        assert_eq!(draw_body["idempotent_replay"], false);
        assert_eq!(draw_body["remaining_slots"], 0);
        assert_eq!(draw_body["winners"].as_array().unwrap().len(), 1);
        assert_eq!(
            draw_body["winners"][0]["display_name"],
            "Checked-in Attendee One"
        );
        let expected_suffix = &att_ticket[att_ticket.len() - 4..];
        assert_eq!(draw_body["winners"][0]["ticket_suffix"], expected_suffix);
        assert_eq!(draw_body["winners"][0]["eligible_pool_size"], 1);
        assert_eq!(draw_body["winners"][0]["round_number"], 1);
        let first_winner_pid = draw_body["winners"][0]["winner_pid"]
            .as_str()
            .unwrap()
            .to_string();

        // Idempotent replay with same draw_request_id returns 200 OK even when remaining_slots == 0!
        let replay_res = request
            .post(&format!(
                "/api/v1/admin/events/{event_pid}/lucky-draw/prizes/{prize_pid}/draw"
            ))
            .with_session(&co_org_session)
            .json(&json!({ "draw_request_id": req_id, "count": 1 }))
            .await;
        assert_eq!(replay_res.status_code(), 200, "{}", replay_res.text());
        let replay_body = replay_res.json::<Value>();
        assert_eq!(replay_body["idempotent_replay"], true);
        assert_eq!(
            replay_body["winners"][0]["winner_pid"],
            first_winner_pid
        );

        // Cannot archive prize that already has a winner -> 409 prize_has_winners.
        let archive_blocked = request
            .delete(&format!(
                "/api/v1/admin/events/{event_pid}/lucky-draw/prizes/{prize_pid}"
            ))
            .with_session(&co_org_session)
            .await;
        assert_eq!(archive_blocked.status_code(), 409, "{}", archive_blocked.text());
        assert_eq!(archive_blocked.json::<Value>()["error"], "prize_has_winners");

        // Bump quantity to 2, then try lowering back to 0 -> 409 quantity_below_won_count.
        let lower_blocked = request
            .patch(&format!(
                "/api/v1/admin/events/{event_pid}/lucky-draw/prizes/{prize_pid}"
            ))
            .with_session(&co_org_session)
            .json(&json!({ "quantity": 2 }))
            .await;
        assert_eq!(lower_blocked.status_code(), 200);
        let draw_empty_pool = request
            .post(&format!(
                "/api/v1/admin/events/{event_pid}/lucky-draw/prizes/{prize_pid}/draw"
            ))
            .with_session(&co_org_session)
            .json(&json!({ "draw_request_id": Uuid::new_v4(), "count": 1 }))
            .await;
        assert_eq!(draw_empty_pool.status_code(), 409);
        assert_eq!(draw_empty_pool.json::<Value>()["error"], "no_eligible_participants");

        // 5. Claim winner, and verify claim prevents forfeit, whereas creating a temp prize allows archive.
        let claim_res = request
            .post(&format!(
                "/api/v1/admin/events/{event_pid}/lucky-draw/winners/{first_winner_pid}/claim"
            ))
            .with_session(&co_org_session)
            .json(&json!({}))
            .await;
        assert_eq!(claim_res.status_code(), 200, "{}", claim_res.text());
        assert_eq!(claim_res.json::<Value>()["status"], "claimed");

        let lower_one = request
            .patch(&format!(
                "/api/v1/admin/events/{event_pid}/lucky-draw/prizes/{prize_pid}"
            ))
            .with_session(&co_org_session)
            .json(&json!({ "quantity": 1, "exclude_speakers": false }))
            .await;
        assert_eq!(lower_one.status_code(), 200);

        // Increase to 2 and verify speaker IS eligible now while regular_user cannot re-win same prize!
        let bump_res = request
            .patch(&format!(
                "/api/v1/admin/events/{event_pid}/lucky-draw/prizes/{prize_pid}"
            ))
            .with_session(&co_org_session)
            .json(&json!({ "quantity": 2 }))
            .await;
        assert_eq!(bump_res.status_code(), 200);
        assert_eq!(bump_res.json::<Value>()["eligible_count"], 1);

        let speaker_draw = request
            .post(&format!(
                "/api/v1/admin/events/{event_pid}/lucky-draw/prizes/{prize_pid}/draw"
            ))
            .with_session(&co_org_session)
            .json(&json!({ "draw_request_id": Uuid::new_v4(), "count": 1 }))
            .await;
        assert_eq!(speaker_draw.status_code(), 201, "{}", speaker_draw.text());
        let speaker_winner_pid = speaker_draw.json::<Value>()["winners"][0]["winner_pid"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(speaker_draw.json::<Value>()["winners"][0]["display_name"], "Keynote Speaker");
        assert_eq!(speaker_draw.json::<Value>()["winners"][0]["ticket_suffix"], "9F2A");

        // Try lowering prize quantity to 1 while 2 winners exist -> 409 quantity_below_won_count.
        let below_won = request
            .patch(&format!(
                "/api/v1/admin/events/{event_pid}/lucky-draw/prizes/{prize_pid}"
            ))
            .with_session(&co_org_session)
            .json(&json!({ "quantity": 1 }))
            .await;
        assert_eq!(below_won.status_code(), 409);
        assert_eq!(below_won.json::<Value>()["error"], "quantity_below_won_count");

        // 6. Forfeit speaker winner with redraw_immediately=true when no one else is left -> atomic rollback!
        // Because exclude_staff=true excludes Gate Scanner, only Speaker was in pool -> forfeit+redraw rolls back 409!
        let atomic_fail = request
            .post(&format!(
                "/api/v1/admin/events/{event_pid}/lucky-draw/winners/{speaker_winner_pid}/forfeit"
            ))
            .with_session(&co_org_session)
            .json(&json!({
                "reason": "Left auditorium",
                "redraw_immediately": true
            }))
            .await;
        assert_eq!(atomic_fail.status_code(), 409, "{}", atomic_fail.text());
        assert_eq!(atomic_fail.json::<Value>()["error"], "no_eligible_participants");

        // Turn exclude_staff=false so Gate Scanner becomes eligible, then forfeit+redraw succeeds atomically!
        let staff_in = request
            .patch(&format!(
                "/api/v1/admin/events/{event_pid}/lucky-draw/prizes/{prize_pid}"
            ))
            .with_session(&co_org_session)
            .json(&json!({ "exclude_staff": false }))
            .await;
        assert_eq!(staff_in.status_code(), 200);
        let forfeit_redraw = request
            .post(&format!(
                "/api/v1/admin/events/{event_pid}/lucky-draw/winners/{speaker_winner_pid}/forfeit"
            ))
            .with_session(&co_org_session)
            .json(&json!({
                "reason": "Not present in room",
                "redraw_immediately": true,
                "redraw_request_id": Uuid::new_v4()
            }))
            .await;
        assert_eq!(forfeit_redraw.status_code(), 200, "{}", forfeit_redraw.text());
        let fr_body = forfeit_redraw.json::<Value>();
        assert_no_pii_in_json(&fr_body);
        assert_eq!(fr_body["forfeited_winner"]["status"], "forfeited_absent");
        assert_eq!(fr_body["forfeited_winner"]["forfeit_reason"], "Not present in room");
        assert_eq!(fr_body["replacement_winner"]["display_name"], "Gate Scanner");
        assert_eq!(fr_body["replacement_winner"]["round_number"], 3);

        // Repeating forfeit on forfeited winner returns 409 winner_already_forfeited.
        let forfeit_twice = request
            .post(&format!(
                "/api/v1/admin/events/{event_pid}/lucky-draw/winners/{speaker_winner_pid}/forfeit"
            ))
            .with_session(&co_org_session)
            .json(&json!({ "redraw_immediately": false }))
            .await;
        assert_eq!(forfeit_twice.status_code(), 409);
        assert_eq!(forfeit_twice.json::<Value>()["error"], "winner_already_forfeited");

        // Claiming a forfeited winner returns 409 winner_already_forfeited.
        let claim_forfeited = request
            .post(&format!(
                "/api/v1/admin/events/{event_pid}/lucky-draw/winners/{speaker_winner_pid}/claim"
            ))
            .with_session(&co_org_session)
            .json(&json!({}))
            .await;
        assert_eq!(claim_forfeited.status_code(), 409);
        assert_eq!(claim_forfeited.json::<Value>()["error"], "winner_already_forfeited");

        // 7. Soft-archive unused prize returns 204.
        let unused_prize = request
            .post(&format!("/api/v1/admin/events/{event_pid}/lucky-draw/prizes"))
            .with_session(&co_org_session)
            .json(&json!({ "title": "Sticker Pack", "quantity": 5 }))
            .await;
        assert_eq!(unused_prize.status_code(), 201);
        let unused_pid = unused_prize.json::<Value>()["id"].as_str().unwrap().to_string();
        let archived_res = request
            .delete(&format!(
                "/api/v1/admin/events/{event_pid}/lucky-draw/prizes/{unused_pid}"
            ))
            .with_session(&co_org_session)
            .await;
        assert_eq!(archived_res.status_code(), 204);

        // 8. Check prior-event winner exclusion vs allow-repeat on Prize 2!
        let prize2_excl = request
            .post(&format!("/api/v1/admin/events/{event_pid}/lucky-draw/prizes"))
            .with_session(&co_org_session)
            .json(&json!({
                "title": "Grand Prize T-Shirt",
                "quantity": 1,
                "exclude_staff": false,
                "exclude_speakers": false,
                "exclude_prior_event_winners": true
            }))
            .await;
        assert_eq!(prize2_excl.status_code(), 201);
        // regular_user & scanner hold claimed/won -> excluded; speaker only has forfeited_absent in Prize 1 -> eligible!
        assert_eq!(prize2_excl.json::<Value>()["eligible_count"], 1);

        // 9. Audit log contains every expected action with target_type = 'lucky_draw'.
        let audits = admin_audit_logs::Entity::find()
            .filter(admin_audit_logs::Column::TargetType.eq("lucky_draw"))
            .all(&ctx.db)
            .await
            .unwrap();
        let actions: std::collections::HashSet<&str> =
            audits.iter().map(|a| a.action.as_str()).collect();
        for expected in [
            "lucky_draw.prize_created",
            "lucky_draw.prize_updated",
            "lucky_draw.prize_archived",
            "lucky_draw.executed",
            "lucky_draw.winner_claimed",
            "lucky_draw.winner_forfeited",
        ] {
            assert!(
                actions.contains(expected),
                "missing audit action {expected}, found: {actions:?}"
            );
        }

        // 10. Personal data export includes user's lucky draw wins!
        let export_res = request
            .post("/api/v1/me/data-export")
            .with_session(&regular_session)
            .json(&json!({ "current_password": TEST_PASSWORD }))
            .await;
        assert_eq!(export_res.status_code(), 200, "{}", export_res.text());
        let export_json = export_res.json::<Value>();
        let wins = export_json["lucky_draw_wins"].as_array().unwrap();
        assert_eq!(wins.len(), 1);
        assert_eq!(wins[0]["prize_title"], "AWS Credits Voucher");
        assert_eq!(wins[0]["status"], "claimed");

        // 11. f_hard_delete_event cleans up lucky draw winners before check-ins and prizes cleanly!
        let delete_rows = ctx
            .db
            .query_all_raw(Statement::from_sql_and_values(
                sea_orm::DbBackend::Postgres,
                "SELECT * FROM public.f_hard_delete_event($1)",
                [ev.id.into()],
            ))
            .await;
        assert!(
            delete_rows.is_ok(),
            "f_hard_delete_event must succeed cleanly with lucky draw winners referencing check-ins: {delete_rows:?}"
        );
        assert_eq!(
            events::Entity::find_by_id(ev.id).one(&ctx.db).await.unwrap(),
            None
        );
        assert_eq!(
            event_lucky_draw_prizes::Entity::find()
                .filter(event_lucky_draw_prizes::Column::EventId.eq(ev.id))
                .all(&ctx.db)
                .await
                .unwrap()
                .len(),
            0
        );
        assert_eq!(
            event_lucky_draw_winners::Entity::find()
                .filter(event_lucky_draw_winners::Column::EventId.eq(ev.id))
                .all(&ctx.db)
                .await
                .unwrap()
                .len(),
            0
        );
        assert_eq!(
            event_check_ins::Entity::find()
                .filter(event_check_ins::Column::EventId.eq(ev.id))
                .all(&ctx.db)
                .await
                .unwrap()
                .len(),
            0
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn lucky_draw_concurrent_double_click_prevents_duplicate_or_over_draw() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "ld-conc-admin@example.test").await;
        let u1 = create_named_user(&ctx, "ld-conc-u1@example.test", "Alice Concurrent").await;
        let u2 = create_named_user(&ctx, "ld-conc-u2@example.test", "Bob Concurrent").await;

        let admin_session = login(&request, &admin.email, TEST_PASSWORD).await;
        let u1_session = login(&request, &u1.email, TEST_PASSWORD).await;
        let u2_session = login(&request, &u2.email, TEST_PASSWORD).await;

        let event_pid = insert_event(
            &ctx,
            admin.id,
            EventStatus::Published.as_str(),
            &[
                ("starts_at", "now() + interval '15 minutes'"),
                ("ends_at", "now() + interval '3 hours'"),
                ("capacity", "50"),
            ],
        )
        .await;
        let ev = event_row(&ctx, &event_pid).await;

        admit_attendee(
            &request,
            &ctx,
            &admin_session,
            &u1_session,
            u1.id,
            &event_pid,
            ev.id,
        )
        .await;
        admit_attendee(
            &request,
            &ctx,
            &admin_session,
            &u2_session,
            u2.id,
            &event_pid,
            ev.id,
        )
        .await;

        let prize_res = request
            .post(&format!(
                "/api/v1/admin/events/{event_pid}/lucky-draw/prizes"
            ))
            .with_session(&admin_session)
            .json(&json!({ "title": "Single Grand Swag", "quantity": 1 }))
            .await;
        assert_eq!(prize_res.status_code(), 201);
        let prize_pid = prize_res.json::<Value>()["id"]
            .as_str()
            .unwrap()
            .to_string();

        let url = format!("/api/v1/admin/events/{event_pid}/lucky-draw/prizes/{prize_pid}/draw");
        let (r1, r2) = tokio::join!(
            request
                .post(&url)
                .with_session(&admin_session)
                .json(&json!({ "draw_request_id": Uuid::new_v4(), "count": 1 })),
            request
                .post(&url)
                .with_session(&admin_session)
                .json(&json!({ "draw_request_id": Uuid::new_v4(), "count": 1 }))
        );

        let mut statuses = vec![r1.status_code().as_u16(), r2.status_code().as_u16()];
        statuses.sort_unstable();
        assert_eq!(
            statuses,
            vec![201, 409],
            "expected one 201 and one 409, got r1={} {}, r2={} {}",
            r1.status_code(),
            r1.text(),
            r2.status_code(),
            r2.text()
        );

        let rows = event_lucky_draw_winners::Entity::find()
            .filter(event_lucky_draw_winners::Column::EventId.eq(ev.id))
            .all(&ctx.db)
            .await
            .unwrap();
        assert_eq!(rows.len(), 1, "must persist strictly 1 winner row");
    })
    .await;
}
