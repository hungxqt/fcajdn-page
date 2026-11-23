//! Model and approval integration tests for `event_tickets` (Plan Task 1).

use std::sync::atomic::{AtomicUsize, Ordering};

use event_platform::{
    app::App,
    authz::Actor,
    errors::{db_sqlstate, AppError},
    models::{
        _entities::{event_participations, event_tickets, outbox_events},
        event_tickets::{
            format_qr_payload, normalize_ticket_id, parse_ticket_qr, Model as TicketModel,
        },
        events::Model as EventModel,
    },
    services::{
        begin_locking_tx, participation,
        speaker_submissions::{self, NewProposalInput},
    },
    settings::AppSettings,
};
use loco_rs::{app::AppContext, testing::prelude::*};
use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter};
use serial_test::serial;
use uuid::Uuid;

use crate::support::{
    create_admin, create_user, execute, insert_event, registration_insert_sql, row, TEST_PASSWORD,
};

fn actor_of(u: &event_platform::models::_entities::users::Model) -> Actor {
    u.to_actor().expect("valid actor")
}

async fn insert_participation(
    ctx: &AppContext,
    event_id: i64,
    user_id: i64,
    participation_type: &str,
    status: &str,
) -> event_participations::Model {
    let mut overrides = vec![
        ("participation_type", participation_type),
        ("status", status),
    ];
    let ptype = format!("'{participation_type}'");
    let st = format!("'{status}'");
    overrides[0].1 = &ptype;
    overrides[1].1 = &st;
    if matches!(status, "cancelled" | "withdrawn") {
        overrides.push(("cancelled_at", "now()"));
    }
    let sql = format!(
        "{} RETURNING pid::text AS pid",
        registration_insert_sql(event_id, user_id, &overrides)
    );
    let rec = ctx
        .db
        .query_one_raw(sea_orm::Statement::from_string(
            sea_orm::DbBackend::Postgres,
            sql,
        ))
        .await
        .expect("insert participation")
        .expect("returning pid");
    let pid = Uuid::parse_str(&rec.try_get::<String>("", "pid").unwrap()).unwrap();
    event_participations::Entity::find()
        .filter(event_participations::Column::Pid.eq(pid))
        .one(&ctx.db)
        .await
        .unwrap()
        .unwrap()
}

#[test]
fn ticket_normalization_and_qr_parser_boundaries() {
    // Exact boundary cases required by Plan Task 1:
    assert_eq!(
        normalize_ticket_id(" 7a2f-9c10-bd63-e084-52ac ").unwrap(),
        "7A2F9C10BD63E08452AC"
    );
    assert!(normalize_ticket_id("7A2F9C10BD63E08452AG").is_err());
    assert!(normalize_ticket_id(&"A".repeat(65)).is_err());
    assert_eq!(
        parse_ticket_qr("EH1:7A2F9C10BD63E08452AC").unwrap(),
        "7A2F9C10BD63E08452AC"
    );
    assert!(parse_ticket_qr("https://example.test/ticket").is_err());
    assert!(parse_ticket_qr("EH2:7A2F9C10BD63E08452AC").is_err());

    // Leading zeroes preserved, internal ASCII spaces & hyphens stripped, 64-byte bound respected:
    assert_eq!(
        normalize_ticket_id("0000-0000-0000-0000-0001").unwrap(),
        "00000000000000000001"
    );
    assert_eq!(
        normalize_ticket_id("7A2F 9C10 BD63 E084 52AC").unwrap(),
        "7A2F9C10BD63E08452AC"
    );
    let exactly_64 = format!("{:>64}", "7a2f9c10bd63e08452ac");
    assert_eq!(exactly_64.len(), 64);
    assert_eq!(
        normalize_ticket_id(&exactly_64).unwrap(),
        "7A2F9C10BD63E08452AC"
    );

    // Rejections on manual ID: empty, short, long, internal tab/newline, Unicode, punctuation
    for bad in [
        "",
        "   ",
        "----",
        "7A2F9C10BD63E08452A",
        "7A2F9C10BD63E08452ACC",
        "7A2F\t9C10BD63E08452AC",
        "7A2F\n9C10BD63E08452AC",
        "\u{00A0}7A2F9C10BD63E08452AC",
        "7A2F_9C10_BD63_E084_52AC",
        "EH1:7A2F9C10BD63E08452AC",
    ] {
        let err = normalize_ticket_id(bad).expect_err(bad);
        assert_eq!(err.code(), "validation_failed", "{bad}: {err:?}");
    }

    // Rejections on QR payload: lowercase, hyphens, whitespace, wrong version, oversized
    for bad in [
        "",
        "EH1:",
        "EH1:7a2f9c10bd63e08452ac",
        "EH1:7A2F-9C10-BD63-E084-52AC",
        " EH1:7A2F9C10BD63E08452AC",
        "EH1:7A2F9C10BD63E08452AC ",
        "eh1:7A2F9C10BD63E08452AC",
        "EH1:7A2F9C10BD63E08452A",
        "EH1:7A2F9C10BD63E08452ACC",
        &format!("EH1:{}", "A".repeat(80)),
    ] {
        let err = parse_ticket_qr(bad).expect_err(bad);
        assert_eq!(err.code(), "validation_failed", "{bad}: {err:?}");
    }

    assert_eq!(
        format_qr_payload("00000000000000000001"),
        "EH1:00000000000000000001"
    );
}

#[tokio::test]
#[serial]
async fn issue_in_tx_idempotency_roles_and_ineligible_statuses() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;

    let admin = create_admin(ctx, "tkt-admin@example.test").await;
    let attendee = create_user(ctx, "tkt-att@example.test", TEST_PASSWORD, true).await;
    let speaker = create_user(ctx, "tkt-spk@example.test", TEST_PASSWORD, true).await;
    let event_pid = insert_event(ctx, admin.id, "published", &[]).await;
    let ev = row(ctx, &event_pid).await;

    let att_reg = insert_participation(ctx, ev.id, attendee.id, "attendee", "registered").await;
    let spk_app = insert_participation(ctx, ev.id, speaker.id, "speaker", "approved").await;

    let tx = begin_locking_tx(&ctx.db).await.unwrap();
    let t_att_1 = TicketModel::issue_in_tx(&tx, &att_reg).await.unwrap();
    let t_att_2 = TicketModel::issue_in_tx(&tx, &att_reg).await.unwrap();
    let t_spk = TicketModel::issue_in_tx(&tx, &spk_app).await.unwrap();
    tx.commit().await.unwrap();

    assert_eq!(t_att_1.id, t_att_2.id);
    assert_eq!(t_att_1.pid, t_att_2.pid);
    assert_eq!(t_att_1.ticket_code, t_att_2.ticket_code);
    assert_eq!(t_att_1.issued_at, t_att_2.issued_at);
    assert_eq!(t_att_1.ticket_code.len(), 20);
    assert!(t_att_1
        .ticket_code
        .bytes()
        .all(|b| matches!(b, b'0'..=b'9' | b'A'..=b'F')));
    assert_ne!(t_att_1.ticket_code, t_spk.ticket_code);

    // Repeating in a fresh transaction also returns the exact original ticket.
    let tx2 = begin_locking_tx(&ctx.db).await.unwrap();
    let t_att_3 = TicketModel::issue_in_tx(&tx2, &att_reg).await.unwrap();
    tx2.commit().await.unwrap();
    assert_eq!(t_att_3.ticket_code, t_att_1.ticket_code);

    // Every non-admissible role/status is denied (including v1.7 waitlisted).
    for (i, (ptype, st)) in [
        ("attendee", "pending"),
        ("attendee", "waitlisted"),
        ("attendee", "rejected"),
        ("attendee", "cancelled"),
        ("speaker", "pending"),
        ("speaker", "rejected"),
        ("speaker", "withdrawn"),
    ]
    .into_iter()
    .enumerate()
    {
        let u = create_user(
            ctx,
            &format!("ineligible-{i}@example.test"),
            TEST_PASSWORD,
            true,
        )
        .await;
        let p = insert_participation(ctx, ev.id, u.id, ptype, st).await;
        let tx_bad = begin_locking_tx(&ctx.db).await.unwrap();
        let err = TicketModel::issue_in_tx(&tx_bad, &p).await.unwrap_err();
        assert_eq!(err.code(), "participation_ineligible", "{ptype}/{st}");
        tx_bad.rollback().await.unwrap();
        assert!(TicketModel::find_by_participation_id(&ctx.db, p.id)
            .await
            .unwrap()
            .is_none());
    }
}

#[tokio::test]
#[serial]
async fn issue_in_tx_collision_retries_exhaustion_and_db_constraints() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;

    let admin = create_admin(ctx, "col-admin@example.test").await;
    let u1 = create_user(ctx, "col-u1@example.test", TEST_PASSWORD, true).await;
    let u2 = create_user(ctx, "col-u2@example.test", TEST_PASSWORD, true).await;
    let u3 = create_user(ctx, "col-u3@example.test", TEST_PASSWORD, true).await;
    let event_pid = insert_event(ctx, admin.id, "published", &[]).await;
    let ev = row(ctx, &event_pid).await;

    let p1 = insert_participation(ctx, ev.id, u1.id, "attendee", "registered").await;
    let p2 = insert_participation(ctx, ev.id, u2.id, "attendee", "registered").await;
    let p3 = insert_participation(ctx, ev.id, u3.id, "speaker", "approved").await;

    let tx1 = begin_locking_tx(&ctx.db).await.unwrap();
    let t1 = TicketModel::issue_with_generator_in_tx(&tx1, &p1, || {
        Ok("00001111222233334444".to_string())
    })
    .await
    .unwrap();
    tx1.commit().await.unwrap();
    assert_eq!(t1.ticket_code, "00001111222233334444");

    // Forced collision on first 2 attempts, unique on 3rd: outer Postgres tx stays healthy and
    // never mistakes p1's colliding code for p2's participation!
    let calls = AtomicUsize::new(0);
    let tx2 = begin_locking_tx(&ctx.db).await.unwrap();
    let t2 = TicketModel::issue_with_generator_in_tx(&tx2, &p2, || {
        let n = calls.fetch_add(1, Ordering::SeqCst);
        if n < 2 {
            Ok("00001111222233334444".to_string())
        } else {
            Ok("55556666777788889999".to_string())
        }
    })
    .await
    .unwrap();
    tx2.commit().await.unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 3);
    assert_eq!(t2.participation_id, p2.id);
    assert_eq!(t2.ticket_code, "55556666777788889999");

    // Exhausting all 5 collision attempts fails with Internal (500) and inserts nothing.
    let exhaust_calls = AtomicUsize::new(0);
    let tx3 = begin_locking_tx(&ctx.db).await.unwrap();
    let err = TicketModel::issue_with_generator_in_tx(&tx3, &p3, || {
        exhaust_calls.fetch_add(1, Ordering::SeqCst);
        Ok("00001111222233334444".to_string())
    })
    .await
    .unwrap_err();
    assert_eq!(exhaust_calls.load(Ordering::SeqCst), 5);
    assert!(matches!(err, AppError::Internal(_)), "{err:?}");
    tx3.rollback().await.unwrap();
    assert!(TicketModel::find_by_participation_id(&ctx.db, p3.id)
        .await
        .unwrap()
        .is_none());

    // Unrelated rollback leaves no ticket row behind.
    let tx_rb = begin_locking_tx(&ctx.db).await.unwrap();
    let _ = TicketModel::issue_in_tx(&tx_rb, &p3).await.unwrap();
    tx_rb.rollback().await.unwrap();
    assert!(TicketModel::find_by_participation_id(&ctx.db, p3.id)
        .await
        .unwrap()
        .is_none());

    // Direct SQL constraints: two participations cannot share a code (`23505`), and lowercase /
    // wrong-length codes violate `^[0-9A-F]{20}$` (`23514`).
    let dup_err = ctx
        .db
        .execute_unprepared(&format!(
            "INSERT INTO event_tickets (pid, participation_id, ticket_code) \
             VALUES (gen_random_uuid(), {}, '00001111222233334444')",
            p3.id
        ))
        .await
        .unwrap_err();
    assert_eq!(db_sqlstate(&dup_err).as_deref(), Some("23505"));

    for bad_code in ["7a2f9c10bd63e08452ac", "SHORT", "7A2F9C10BD63E08452AG"] {
        let chk_err = ctx
            .db
            .execute_unprepared(&format!(
                "INSERT INTO event_tickets (pid, participation_id, ticket_code) \
                 VALUES (gen_random_uuid(), {}, '{bad_code}')",
                p3.id
            ))
            .await
            .unwrap_err();
        assert_eq!(
            db_sqlstate(&chk_err).as_deref(),
            Some("23514"),
            "{bad_code}"
        );
    }
}

#[tokio::test]
#[serial]
async fn approval_services_issue_tickets_preserve_idempotency_and_rollback() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let settings = AppSettings::get(ctx).unwrap();

    let admin = create_admin(ctx, "svc-admin@example.test").await;
    let admin_actor = actor_of(&admin);
    let att_user = create_user(ctx, "svc-att@example.test", TEST_PASSWORD, true).await;
    let spk_user = create_user(ctx, "svc-spk@example.test", TEST_PASSWORD, true).await;
    let rb_user = create_user(ctx, "svc-rb@example.test", TEST_PASSWORD, true).await;

    let event_pid = insert_event(ctx, admin.id, "published", &[("capacity", "10")]).await;

    // 1. Attendee apply -> pending (no ticket yet), then approve -> ticket issued; repeat -> same ticket.
    let (att_part, _, _) = participation::apply(
        ctx,
        &actor_of(&att_user),
        &event_pid,
        "Attending to learn production Rust patterns.",
    )
    .await
    .unwrap();
    assert!(TicketModel::find_by_participation_id(&ctx.db, att_part.id)
        .await
        .unwrap()
        .is_none());

    let out1 = participation::approve(ctx, &admin_actor, &att_part.pid.to_string(), None)
        .await
        .unwrap();
    assert!(out1.transitioned);
    let att_ticket_1 = TicketModel::find_by_participation_id(&ctx.db, att_part.id)
        .await
        .unwrap()
        .expect("attendee ticket issued on approve");

    let out2 = participation::approve(ctx, &admin_actor, &att_part.pid.to_string(), None)
        .await
        .unwrap();
    assert!(!out2.transitioned);
    let att_ticket_2 = TicketModel::find_by_participation_id(&ctx.db, att_part.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(att_ticket_1.ticket_code, att_ticket_2.ticket_code);

    // 2. Speaker submit -> pending (no ticket yet), then admin_approve -> ticket issued; repeat -> same ticket.
    let (sub, spk_part, _, _) = speaker_submissions::submit_proposal(
        ctx,
        &actor_of(&spk_user),
        &event_pid,
        NewProposalInput {
            topic_title: "Durable Ticket Issuance".to_string(),
            topic_description: None,
            speaker_bio: None,
            tags: vec![],
            estimated_duration_minutes: None,
            notes_to_admin: None,
            attendee_fallback_requested: None,
            attendee_fallback_reason: None,
            attendee_fallback_answers: vec![],
            speaker_share_slides: None,
            save_as_default_bio: None,
        },
    )
    .await
    .unwrap();
    assert!(TicketModel::find_by_participation_id(&ctx.db, spk_part.id)
        .await
        .unwrap()
        .is_none());

    speaker_submissions::admin_approve(ctx, &admin_actor, &sub.pid.to_string(), None)
        .await
        .unwrap();
    let spk_ticket_1 = TicketModel::find_by_participation_id(&ctx.db, spk_part.id)
        .await
        .unwrap()
        .expect("speaker ticket issued on admin_approve");

    speaker_submissions::admin_approve(ctx, &admin_actor, &sub.pid.to_string(), None)
        .await
        .unwrap();
    let spk_ticket_2 = TicketModel::find_by_participation_id(&ctx.db, spk_part.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(spk_ticket_1.ticket_code, spk_ticket_2.ticket_code);

    // 3. Approval rollback: rolling back `approve_in_tx_with_outbox` rolls back status, counter, ticket, and outbox.
    let (rb_part, _, _) = participation::apply(
        ctx,
        &actor_of(&rb_user),
        &event_pid,
        "Application whose approval tx will roll back.",
    )
    .await
    .unwrap();
    let outbox_before = outbox_events::Entity::find()
        .all(&ctx.db)
        .await
        .unwrap()
        .len();
    let ev_before = row(ctx, &event_pid).await;

    let tx = begin_locking_tx(&ctx.db).await.unwrap();
    let _ = participation::approve_in_tx_with_outbox(
        &tx,
        &admin_actor,
        &settings.registration,
        &rb_part.pid.to_string(),
        None,
    )
    .await
    .unwrap();
    tx.rollback().await.unwrap();

    let rb_reloaded = event_participations::Entity::find_by_id(rb_part.id)
        .one(&ctx.db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(rb_reloaded.status, "pending");
    assert!(TicketModel::find_by_participation_id(&ctx.db, rb_part.id)
        .await
        .unwrap()
        .is_none());
    assert_eq!(
        outbox_events::Entity::find()
            .all(&ctx.db)
            .await
            .unwrap()
            .len(),
        outbox_before
    );
    let ev_after = row(ctx, &event_pid).await;
    assert_eq!(ev_after.registered_count, ev_before.registered_count);
    assert_eq!(ev_after.approved_speaker_count, 1);
    assert!(EventModel::registration_counter_mismatches(&ctx.db)
        .await
        .unwrap()
        .is_empty());
    assert!(EventModel::speaker_counter_mismatches(&ctx.db)
        .await
        .unwrap()
        .is_empty());

    // Delete ticket via SQL to simulate a pre-existing approved row, and verify idempotent approve re-ensures it!
    execute(
        ctx,
        "DELETE FROM event_tickets WHERE participation_id = $1",
        vec![spk_part.id.into()],
    )
    .await;
    speaker_submissions::admin_approve(ctx, &admin_actor, &sub.pid.to_string(), None)
        .await
        .unwrap();
    assert!(TicketModel::find_by_participation_id(&ctx.db, spk_part.id)
        .await
        .unwrap()
        .is_some());
    assert_eq!(
        event_tickets::Entity::find()
            .all(&ctx.db)
            .await
            .unwrap()
            .len(),
        2
    );
}
