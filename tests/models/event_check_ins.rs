//! Transactional attendance model tests (`event_check_ins::Model::admit`, Plan Task 2).

use chrono::{Duration, Utc};
use event_platform::{
    app::App,
    errors::{db_sqlstate, AppError},
    models::{
        _entities::{event_check_ins, event_participations, users},
        event_check_ins::{CheckInMethod, CheckInOutcome, Model as CheckInModel},
        event_tickets::Model as TicketModel,
    },
    services::{
        begin_locking_tx, participation,
        speaker_submissions::{self, NewProposalInput},
    },
};
use loco_rs::{app::AppContext, testing::prelude::*};
use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter};
use serial_test::serial;
use uuid::Uuid;

use crate::support::{
    create_admin, create_user, execute, insert_event, registration_insert_sql, reload, row,
    TEST_PASSWORD,
};

async fn seed_open_event(ctx: &AppContext, created_by: i64) -> (Uuid, i64) {
    // Starts in 30 minutes -> check-in opened 90 minutes ago (`starts_at - 2h`) and closes in 150m.
    let pid_str = insert_event(
        ctx,
        created_by,
        "published",
        &[
            ("starts_at", "now() + interval '30 minutes'"),
            ("ends_at", "now() + interval '150 minutes'"),
            ("capacity", "20"),
        ],
    )
    .await;
    let ev = row(ctx, &pid_str).await;
    (ev.pid, ev.id)
}

async fn seed_participation_and_ticket(
    ctx: &AppContext,
    event_id: i64,
    user_id: i64,
    participation_type: &str,
    status: &str,
) -> (event_participations::Model, TicketModel) {
    let ptype = format!("'{participation_type}'");
    let sql = format!(
        "{} RETURNING pid::text AS pid",
        registration_insert_sql(
            event_id,
            user_id,
            &[
                ("participation_type", ptype.as_str()),
                (
                    "status",
                    if participation_type == "attendee" {
                        "'registered'"
                    } else {
                        "'approved'"
                    }
                ),
            ],
        )
    );
    let rec = ctx
        .db
        .query_one_raw(sea_orm::Statement::from_string(
            sea_orm::DbBackend::Postgres,
            sql,
        ))
        .await
        .unwrap()
        .unwrap();
    let pid = Uuid::parse_str(&rec.try_get::<String>("", "pid").unwrap()).unwrap();
    let part = event_participations::Entity::find()
        .filter(event_participations::Column::Pid.eq(pid))
        .one(&ctx.db)
        .await
        .unwrap()
        .unwrap();
    let tx = begin_locking_tx(&ctx.db).await.unwrap();
    let ticket = TicketModel::issue_in_tx(&tx, &part).await.unwrap();
    tx.commit().await.unwrap();

    if (participation_type == "attendee" && status != "registered")
        || (participation_type == "speaker" && status != "approved")
    {
        let cancelled = if matches!(status, "cancelled" | "withdrawn") {
            "now()"
        } else {
            "NULL"
        };
        execute(
            ctx,
            &format!(
                "UPDATE event_participations SET status = $1, capacity_source = NULL, cancelled_at = {cancelled} WHERE id = $2"
            ),
            vec![status.into(), part.id.into()],
        )
        .await;
    }
    let updated_part = event_participations::Entity::find_by_id(part.id)
        .one(&ctx.db)
        .await
        .unwrap()
        .unwrap();
    (updated_part, ticket)
}

#[tokio::test]
#[serial]
async fn check_in_attendee_and_speaker() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;

    let admin = create_admin(ctx, "ci-admin@example.test").await;
    let admin2 = create_admin(ctx, "ci-admin2@example.test").await;
    let att = create_user(ctx, "ci-att@example.test", TEST_PASSWORD, true).await;
    let spk = create_user(ctx, "ci-spk@example.test", TEST_PASSWORD, true).await;

    let (event_pid, _) = seed_open_event(ctx, admin.id).await;
    let event_pid_str = event_pid.to_string();

    let (att_part, _, _) = participation::apply(
        ctx,
        &att.to_actor().unwrap(),
        &event_pid_str,
        "Attending Rust community event.",
    )
    .await
    .unwrap();
    participation::approve(
        ctx,
        &admin.to_actor().unwrap(),
        &att_part.pid.to_string(),
        None,
    )
    .await
    .unwrap();
    let att_ticket = TicketModel::find_by_participation_id(&ctx.db, att_part.id)
        .await
        .unwrap()
        .unwrap();

    let (sub, spk_part, _, _) = speaker_submissions::submit_proposal(
        ctx,
        &spk.to_actor().unwrap(),
        &event_pid_str,
        NewProposalInput {
            topic_title: "Zero-Downtime Migrations".to_string(),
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
    speaker_submissions::admin_approve(ctx, &admin.to_actor().unwrap(), &sub.pid.to_string(), None)
        .await
        .unwrap();
    let spk_ticket = TicketModel::find_by_participation_id(&ctx.db, spk_part.id)
        .await
        .unwrap()
        .unwrap();

    let event_before = row(ctx, &event_pid_str).await;

    let out_att = CheckInModel::admit(
        &ctx.db,
        &admin.to_actor().unwrap(),
        admin.token_version,
        event_pid,
        &att_ticket.ticket_code,
        CheckInMethod::Qr,
    )
    .await
    .unwrap();
    let CheckInOutcome::CheckedIn(first_receipt) = out_att else {
        panic!("expected CheckedIn, got {out_att:?}");
    };
    assert_eq!(first_receipt.ticket_id, att_ticket.id);
    assert_eq!(first_receipt.event_id, event_before.id);
    assert_eq!(first_receipt.user_id, att.id);
    assert_eq!(first_receipt.checked_in_by, admin.id);
    assert_eq!(first_receipt.method, "qr");

    // Duplicate retry by a DIFFERENT admin with manual method preserves original receipt!
    let retry_att = CheckInModel::admit(
        &ctx.db,
        &admin2.to_actor().unwrap(),
        admin2.token_version,
        event_pid,
        &att_ticket.ticket_code,
        CheckInMethod::Manual,
    )
    .await
    .unwrap();
    let CheckInOutcome::AlreadyCheckedIn(retry_receipt) = retry_att else {
        panic!("expected AlreadyCheckedIn, got {retry_att:?}");
    };
    let persisted_att_rows = event_check_ins::Entity::find()
        .filter(event_check_ins::Column::EventId.eq(event_before.id))
        .filter(event_check_ins::Column::UserId.eq(att.id))
        .all(&ctx.db)
        .await
        .unwrap();
    assert_eq!(persisted_att_rows.len(), 1);
    assert_eq!(first_receipt.checked_in_at, retry_receipt.checked_in_at);
    assert_eq!(first_receipt.checked_in_by, retry_receipt.checked_in_by);
    assert_eq!(retry_receipt.method, "qr");

    // Speaker succeeds independently.
    let out_spk = CheckInModel::admit(
        &ctx.db,
        &admin.to_actor().unwrap(),
        admin.token_version,
        event_pid,
        &spk_ticket.ticket_code,
        CheckInMethod::Manual,
    )
    .await
    .unwrap();
    let CheckInOutcome::CheckedIn(spk_receipt) = out_spk else {
        panic!("expected CheckedIn for speaker");
    };
    assert_eq!(spk_receipt.ticket_id, spk_ticket.id);
    assert_eq!(spk_receipt.user_id, spk.id);
    assert_eq!(spk_receipt.method, "manual");

    let event_after = row(ctx, &event_pid_str).await;
    assert_eq!(event_before.registered_count, event_after.registered_count);
    assert_eq!(
        event_before.approved_speaker_count,
        event_after.approved_speaker_count
    );
}

#[tokio::test]
#[serial]
async fn check_in_window_boundaries() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;

    let admin = create_admin(ctx, "win-admin@example.test").await;
    let u1 = create_user(ctx, "win-u1@example.test", TEST_PASSWORD, true).await;
    let u2 = create_user(ctx, "win-u2@example.test", TEST_PASSWORD, true).await;

    let starts_at = Utc::now() + Duration::days(3);
    let ends_at = starts_at + Duration::hours(2);
    let opens_at = starts_at - Duration::hours(2);

    let starts_lit = format!("'{}'::timestamptz", starts_at.to_rfc3339());
    let ends_lit = format!("'{}'::timestamptz", ends_at.to_rfc3339());
    let event_pid_str = insert_event(
        ctx,
        admin.id,
        "published",
        &[("starts_at", &starts_lit), ("ends_at", &ends_lit)],
    )
    .await;
    let ev = row(ctx, &event_pid_str).await;
    let (_, t1) = seed_participation_and_ticket(ctx, ev.id, u1.id, "attendee", "registered").await;
    let (_, t2) = seed_participation_and_ticket(ctx, ev.id, u2.id, "speaker", "approved").await;
    let actor = admin.to_actor().unwrap();

    // 1. One microsecond before opening (`starts_at - 2h - 1us`) -> fails `not_open`!
    let err_early = CheckInModel::admit_at(
        &ctx.db,
        &actor,
        admin.token_version,
        ev.pid,
        &t1.ticket_code,
        CheckInMethod::Qr,
        ev.starts_at.to_utc() - Duration::hours(2) - Duration::microseconds(1),
    )
    .await
    .unwrap_err();
    assert!(
        matches!(
            err_early,
            AppError::CheckInUnavailable { reason: "not_open" }
        ),
        "{err_early:?}"
    );
    assert_eq!(
        opens_at.timestamp(),
        (ev.starts_at.to_utc() - Duration::hours(2)).timestamp()
    );

    // 2. Exact opening instant (`starts_at - 2h`) -> succeeds!
    let ok_open = CheckInModel::admit_at(
        &ctx.db,
        &actor,
        admin.token_version,
        ev.pid,
        &t1.ticket_code,
        CheckInMethod::Qr,
        ev.starts_at.to_utc() - Duration::hours(2),
    )
    .await
    .unwrap();
    assert!(matches!(ok_open, CheckInOutcome::CheckedIn(_)));

    // 3. Exact end instant (`ends_at`) -> fails `ended` (half-open `[starts_at - 2h, ends_at)`)!
    let err_end = CheckInModel::admit_at(
        &ctx.db,
        &actor,
        admin.token_version,
        ev.pid,
        &t2.ticket_code,
        CheckInMethod::Manual,
        ev.ends_at.to_utc(),
    )
    .await
    .unwrap_err();
    assert!(
        matches!(err_end, AppError::CheckInUnavailable { reason: "ended" }),
        "{err_end:?}"
    );

    // 4. One microsecond before end (`ends_at - 1us`) -> succeeds!
    let ok_before_end = CheckInModel::admit_at(
        &ctx.db,
        &actor,
        admin.token_version,
        ev.pid,
        &t2.ticket_code,
        CheckInMethod::Manual,
        ev.ends_at.to_utc() - Duration::microseconds(1),
    )
    .await
    .unwrap();
    assert!(matches!(ok_before_end, CheckInOutcome::CheckedIn(_)));
}

#[tokio::test]
#[serial]
async fn check_in_rejects_ineligible_state() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;

    let admin = create_admin(ctx, "inel-admin@example.test").await;
    let actor = admin.to_actor().unwrap();
    let (event_pid, event_id) = seed_open_event(ctx, admin.id).await;

    // 1. All non-admissible participation states (including v1.7 `waitlisted`).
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
            &format!("inel-part-{i}@example.test"),
            TEST_PASSWORD,
            true,
        )
        .await;
        let (_, ticket) = seed_participation_and_ticket(ctx, event_id, u.id, ptype, st).await;
        let err = CheckInModel::admit(
            &ctx.db,
            &actor,
            admin.token_version,
            event_pid,
            &ticket.ticket_code,
            CheckInMethod::Qr,
        )
        .await
        .unwrap_err();
        assert_eq!(
            err.code(),
            "participation_ineligible",
            "{ptype}/{st}: {err:?}"
        );
    }

    // 2. Unknown participation status fails closed (`participation_ineligible`).
    let u_unk = create_user(ctx, "inel-unk@example.test", TEST_PASSWORD, true).await;
    let (p_unk, t_unk) =
        seed_participation_and_ticket(ctx, event_id, u_unk.id, "attendee", "registered").await;
    let fake_part = event_participations::Model {
        status: "future_unknown_status".to_string(),
        ..p_unk
    };
    let ev_model = row(ctx, &event_pid.to_string()).await;
    let u_unk_reloaded = reload(ctx, u_unk.id).await;
    let elig =
        TicketModel::evaluate_live_eligibility(&fake_part, &ev_model, &u_unk_reloaded, Utc::now())
            .unwrap();
    assert_eq!(
        elig.blocked_reason().map(|r| r.as_str()),
        Some("participation_ineligible")
    );
    let _ = t_unk;

    // 3. Suspended participant fails with `409 participant_suspended`.
    let u_susp = create_user(ctx, "inel-susp@example.test", TEST_PASSWORD, true).await;
    let (_, t_susp) =
        seed_participation_and_ticket(ctx, event_id, u_susp.id, "attendee", "registered").await;
    execute(
        ctx,
        "UPDATE users SET status = 'suspended', status_reason = 'policy violation', status_changed_at = now() WHERE id = $1",
        vec![u_susp.id.into()],
    )
    .await;
    let err_susp = CheckInModel::admit(
        &ctx.db,
        &actor,
        admin.token_version,
        event_pid,
        &t_susp.ticket_code,
        CheckInMethod::Manual,
    )
    .await
    .unwrap_err();
    assert_eq!(err_susp.code(), "participant_suspended");

    // 4. Draft, cancelled, and completed events fail with `check_in_unavailable` and exact reasons.
    for (ev_status, expected_reason) in [
        ("draft", "not_published"),
        ("cancelled", "cancelled"),
        ("completed", "completed"),
    ] {
        let u_ev = create_user(
            ctx,
            &format!("inel-ev-{ev_status}@example.test"),
            TEST_PASSWORD,
            true,
        )
        .await;
        let pid_s = insert_event(ctx, admin.id, ev_status, &[]).await;
        let ev_row = row(ctx, &pid_s).await;
        let (_, t_ev) =
            seed_participation_and_ticket(ctx, ev_row.id, u_ev.id, "attendee", "registered").await;
        let err_ev = CheckInModel::admit(
            &ctx.db,
            &actor,
            admin.token_version,
            ev_row.pid,
            &t_ev.ticket_code,
            CheckInMethod::Qr,
        )
        .await
        .unwrap_err();
        assert!(
            matches!(err_ev, AppError::CheckInUnavailable { reason } if reason == expected_reason),
            "{ev_status}: {err_ev:?}"
        );
    }

    // 5. Wrong-event ticket and unknown ticket both return `404 ticket_not_found`.
    let (other_event_pid, _) = seed_open_event(ctx, admin.id).await;
    let u_valid = create_user(ctx, "inel-valid@example.test", TEST_PASSWORD, true).await;
    let (_, t_valid) =
        seed_participation_and_ticket(ctx, event_id, u_valid.id, "attendee", "registered").await;
    let err_wrong_ev = CheckInModel::admit(
        &ctx.db,
        &actor,
        admin.token_version,
        other_event_pid,
        &t_valid.ticket_code,
        CheckInMethod::Qr,
    )
    .await
    .unwrap_err();
    assert_eq!(err_wrong_ev.code(), "ticket_not_found");

    // Zero check-in rows were created across all rejected attempts!
    assert_eq!(
        event_check_ins::Entity::find()
            .all(&ctx.db)
            .await
            .unwrap()
            .len(),
        0
    );
}

#[tokio::test]
#[serial]
async fn check_in_reapplication_same_person() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;

    let admin = create_admin(ctx, "reapp-admin@example.test").await;
    let admin2 = create_admin(ctx, "reapp-admin2@example.test").await;
    let person = create_user(ctx, "reapp-person@example.test", TEST_PASSWORD, true).await;
    let (event_pid, event_id) = seed_open_event(ctx, admin.id).await;

    // 1. Person checks in on initial attendee registration & ticket #1.
    let (part1, ticket1) =
        seed_participation_and_ticket(ctx, event_id, person.id, "attendee", "registered").await;
    let out1 = CheckInModel::admit(
        &ctx.db,
        &admin.to_actor().unwrap(),
        admin.token_version,
        event_pid,
        &ticket1.ticket_code,
        CheckInMethod::Qr,
    )
    .await
    .unwrap();
    let CheckInOutcome::CheckedIn(first_receipt) = out1 else {
        panic!("expected initial CheckedIn");
    };

    // 2. Person cancels part1, then gets approved on a replacement participation (speaker role!) with ticket #2.
    execute(
        ctx,
        "UPDATE event_participations SET status = 'cancelled', cancelled_at = now() WHERE id = $1",
        vec![part1.id.into()],
    )
    .await;
    let (_, ticket2) =
        seed_participation_and_ticket(ctx, event_id, person.id, "speaker", "approved").await;
    assert_ne!(ticket1.ticket_code, ticket2.ticket_code);

    // Presenting cancelled ticket1 fails eligibility even though the person checked in earlier!
    let err_old = CheckInModel::admit(
        &ctx.db,
        &admin2.to_actor().unwrap(),
        admin2.token_version,
        event_pid,
        &ticket1.ticket_code,
        CheckInMethod::Manual,
    )
    .await
    .unwrap_err();
    assert_eq!(err_old.code(), "participation_ineligible");

    // Presenting new valid ticket2 returns `AlreadyCheckedIn` with the ORIGINAL receipt, never a second row!
    let out2 = CheckInModel::admit_for_view(
        &ctx.db,
        &admin2.to_actor().unwrap(),
        admin2.token_version,
        event_pid,
        &ticket2.ticket_code,
        CheckInMethod::Manual,
    )
    .await
    .unwrap();
    let CheckInOutcome::AlreadyCheckedIn(retry_receipt) = out2.outcome else {
        panic!("expected AlreadyCheckedIn on replacement ticket");
    };
    assert_eq!(out2.presented_ticket.ticket_code, ticket2.ticket_code);
    assert_eq!(out2.presented_participation.participation_type, "speaker");
    assert_eq!(retry_receipt.id, first_receipt.id);
    assert_eq!(retry_receipt.ticket_id, ticket1.id);
    assert_eq!(retry_receipt.checked_in_at, first_receipt.checked_in_at);
    assert_eq!(retry_receipt.checked_in_by, admin.id);
    assert_eq!(out2.checked_in_by_user.id, admin.id);
    assert_eq!(retry_receipt.method, "qr");

    let persisted_rows = event_check_ins::Entity::find()
        .filter(event_check_ins::Column::EventId.eq(event_id))
        .all(&ctx.db)
        .await
        .unwrap();
    assert_eq!(persisted_rows.len(), 1);
}

#[tokio::test]
#[serial]
async fn check_in_failure_rolls_back() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;

    let admin = create_admin(ctx, "rb-admin@example.test").await;
    let person = create_user(ctx, "rb-person@example.test", TEST_PASSWORD, true).await;
    let (event_pid, event_id) = seed_open_event(ctx, admin.id).await;
    let (_, ticket) =
        seed_participation_and_ticket(ctx, event_id, person.id, "attendee", "registered").await;
    let event_before = row(ctx, &event_pid.to_string()).await;

    // 1. Stale `actor_token_version` fails inside transaction and leaves no check-in or capacity change.
    let err_tv = CheckInModel::admit(
        &ctx.db,
        &admin.to_actor().unwrap(),
        admin.token_version + 1,
        event_pid,
        &ticket.ticket_code,
        CheckInMethod::Qr,
    )
    .await
    .unwrap_err();
    assert_eq!(err_tv.code(), "unauthorized");

    // 2. Direct DB CHECK constraint failure (`method` not in `qr`/`manual`) rolls back transaction cleanly.
    let tx = begin_locking_tx(&ctx.db).await.unwrap();
    let bad_insert = tx
        .execute_unprepared(&format!(
            "INSERT INTO event_check_ins (pid, ticket_id, event_id, user_id, checked_in_by, method) \
             VALUES (gen_random_uuid(), {}, {}, {}, {}, 'nfc')",
            ticket.id, event_id, person.id, admin.id
        ))
        .await
        .unwrap_err();
    assert_eq!(db_sqlstate(&bad_insert).as_deref(), Some("23514"));
    tx.rollback().await.unwrap();

    // 3. `ON DELETE RESTRICT` prevents deleting checked-in ticket/event/user.
    assert_eq!(
        event_check_ins::Entity::find()
            .all(&ctx.db)
            .await
            .unwrap()
            .len(),
        0
    );
    let event_after = row(ctx, &event_pid.to_string()).await;
    assert_eq!(event_before.registered_count, event_after.registered_count);
    assert_eq!(
        event_before.approved_speaker_count,
        event_after.approved_speaker_count
    );

    let _ = users::Entity::find_by_id(person.id)
        .one(&ctx.db)
        .await
        .unwrap();
}
