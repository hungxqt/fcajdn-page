//! Tests for `backfill_event_tickets` task and ticket reconciliation (Plan Task 1).

use std::sync::Arc;

use event_platform::{
    app::App,
    models::{
        _entities::{email_notifications, event_tickets, outbox_events},
        event_tickets::Model as TicketModel,
        events::Model as EventModel,
    },
    services::participation,
    tasks::backfill_event_tickets::{run_backfill, BACKFILL_BATCH_SIZE},
};
use loco_rs::{app::AppContext, boot::run_task, task, testing::prelude::*};
use sea_orm::{ConnectionTrait, DbBackend, EntityTrait, Statement};
use serial_test::serial;
use tokio::sync::Barrier;

use crate::support::{
    create_admin, create_user, execute, insert_event, registration_insert_sql, row, TEST_PASSWORD,
};

async fn seed_participation_sql(
    ctx: &AppContext,
    event_id: i64,
    user_id: i64,
    participation_type: &str,
    status: &str,
) -> i64 {
    let ptype = format!("'{participation_type}'");
    let st = format!("'{status}'");
    let mut overrides = vec![
        ("participation_type", ptype.as_str()),
        ("status", st.as_str()),
    ];
    if matches!(status, "cancelled" | "withdrawn") {
        overrides.push(("cancelled_at", "now()"));
    }
    let sql = format!(
        "{} RETURNING id",
        registration_insert_sql(event_id, user_id, &overrides)
    );
    ctx.db
        .query_one_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await
        .unwrap()
        .unwrap()
        .try_get("", "id")
        .unwrap()
}

#[tokio::test]
#[serial]
async fn backfill_dry_run_live_batches_skip_ineligible_and_reconcile() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;

    let admin = create_admin(ctx, "bf-admin@example.test").await;

    // Published upcoming (+1d) and ongoing (-30m..+90m) events: both must be backfilled.
    let upcoming_pid = insert_event(
        ctx,
        admin.id,
        "published",
        &[("capacity", "300"), ("registered_count", "200")],
    )
    .await;
    let ongoing_pid = insert_event(
        ctx,
        admin.id,
        "published",
        &[
            ("starts_at", "now() - interval '30 minutes'"),
            ("ends_at", "now() + interval '90 minutes'"),
            ("capacity", "50"),
            ("registered_count", "3"),
            ("approved_speaker_count", "2"),
        ],
    )
    .await;

    // Events that must NOT be backfilled: draft, cancelled, completed, and published-but-ended.
    let draft_pid = insert_event(ctx, admin.id, "draft", &[]).await;
    let cancelled_pid = insert_event(ctx, admin.id, "cancelled", &[]).await;
    let completed_pid = insert_event(ctx, admin.id, "completed", &[]).await;
    let ended_pub_pid = insert_event(
        ctx,
        admin.id,
        "published",
        &[
            ("starts_at", "now() - interval '3 hours'"),
            ("ends_at", "now() - interval '1 minute'"),
            ("registered_count", "1"),
        ],
    )
    .await;

    let upcoming = row(ctx, &upcoming_pid).await;
    let ongoing = row(ctx, &ongoing_pid).await;
    let draft = row(ctx, &draft_pid).await;
    let cancelled = row(ctx, &cancelled_pid).await;
    let completed = row(ctx, &completed_pid).await;
    let ended_pub = row(ctx, &ended_pub_pid).await;

    // Bulk-insert 205 active users in SQL (fast: avoids 205 Argon2 hashes) to cross the 200-row batch boundary.
    ctx.db
        .execute_unprepared(
            "INSERT INTO users (pid, email, password, api_key, name, role, status, email_verified_at) \
             SELECT gen_random_uuid(), 'bf-u' || g || '@example.test', 'x', 'lo-' || gen_random_uuid()::text, \
                    'User ' || g, 'user', 'active', now() \
             FROM generate_series(1, 215) AS g",
        )
        .await
        .unwrap();
    let user_ids: Vec<i64> = ctx
        .db
        .query_all_raw(Statement::from_string(
            DbBackend::Postgres,
            "SELECT id FROM users WHERE email LIKE 'bf-u%@example.test' ORDER BY id ASC"
                .to_string(),
        ))
        .await
        .unwrap()
        .into_iter()
        .map(|r| r.try_get("", "id").unwrap())
        .collect();

    // 200 registered attendees on upcoming + 3 registered attendees & 2 approved speakers on ongoing = 205 eligible!
    for &uid in &user_ids[0..200] {
        seed_participation_sql(ctx, upcoming.id, uid, "attendee", "registered").await;
    }
    for &uid in &user_ids[200..203] {
        seed_participation_sql(ctx, ongoing.id, uid, "attendee", "registered").await;
    }
    for &uid in &user_ids[203..205] {
        seed_participation_sql(ctx, ongoing.id, uid, "speaker", "approved").await;
    }

    // Ineligible rows: suspended user on upcoming, plus non-approved statuses and non-eligible events.
    let susp_uid = user_ids[205];
    execute(
        ctx,
        "UPDATE users SET status = 'suspended', status_reason = 'suspended for test', status_changed_at = now() WHERE id = $1",
        vec![susp_uid.into()],
    )
    .await;
    let skipped_suspended =
        seed_participation_sql(ctx, upcoming.id, susp_uid, "attendee", "registered").await;
    let _ = seed_participation_sql(ctx, upcoming.id, user_ids[206], "attendee", "pending").await;
    let _ = seed_participation_sql(ctx, upcoming.id, user_ids[207], "attendee", "waitlisted").await;
    let _ = seed_participation_sql(ctx, upcoming.id, user_ids[208], "attendee", "rejected").await;
    let _ = seed_participation_sql(ctx, upcoming.id, user_ids[209], "attendee", "cancelled").await;
    let _ = seed_participation_sql(ctx, ongoing.id, user_ids[210], "speaker", "pending").await;
    let _ = seed_participation_sql(ctx, ongoing.id, user_ids[211], "speaker", "withdrawn").await;
    let _ = seed_participation_sql(ctx, draft.id, user_ids[212], "attendee", "registered").await;
    let _ =
        seed_participation_sql(ctx, cancelled.id, user_ids[213], "attendee", "registered").await;
    let _ =
        seed_participation_sql(ctx, completed.id, user_ids[214], "attendee", "registered").await;
    let _ =
        seed_participation_sql(ctx, ended_pub.id, user_ids[214], "attendee", "registered").await;

    assert_eq!(
        TicketModel::count_missing_eligible_tickets(&ctx.db)
            .await
            .unwrap(),
        205
    );
    // Reconcile mode must fail while eligible tickets are missing.
    let mut reconcile_vars = task::Vars::default();
    reconcile_vars
        .cli
        .insert("mode".to_string(), "reconcile".to_string());
    assert!(run_task::<App>(
        ctx,
        Some(&"backfill_event_tickets".to_string()),
        &reconcile_vars
    )
    .await
    .is_err());

    // Dry run reports 205 `would_issue`, 1 `skipped` (suspended user), writes 0 tickets and 0 outbox/emails.
    let dry = run_backfill(&ctx.db, true, BACKFILL_BATCH_SIZE, None)
        .await
        .unwrap();
    assert_eq!(dry.would_issue, 205);
    assert_eq!(dry.issued, 0);
    assert!(dry.skipped >= 1);
    assert_eq!(dry.missing_after, 205);
    assert_eq!(
        event_tickets::Entity::find()
            .all(&ctx.db)
            .await
            .unwrap()
            .len(),
        0
    );

    // Live CLI task run backfills all 205 across multiple 200-row batches and passes reconciliation.
    run_task::<App>(
        ctx,
        Some(&"backfill_event_tickets".to_string()),
        &task::Vars::default(),
    )
    .await
    .expect("live backfill_event_tickets succeeds");

    assert_eq!(
        TicketModel::count_missing_eligible_tickets(&ctx.db)
            .await
            .unwrap(),
        0
    );
    assert_eq!(
        event_tickets::Entity::find()
            .all(&ctx.db)
            .await
            .unwrap()
            .len(),
        205
    );
    assert!(
        TicketModel::find_by_participation_id(&ctx.db, skipped_suspended)
            .await
            .unwrap()
            .is_none()
    );

    // Reconcile mode now succeeds cleanly.
    run_task::<App>(
        ctx,
        Some(&"backfill_event_tickets".to_string()),
        &reconcile_vars,
    )
    .await
    .expect("reconcile succeeds once missing == 0");

    // Zero email fan-out and exact preservation of counters!
    assert_eq!(
        outbox_events::Entity::find()
            .all(&ctx.db)
            .await
            .unwrap()
            .len(),
        0
    );
    assert_eq!(
        email_notifications::Entity::find()
            .all(&ctx.db)
            .await
            .unwrap()
            .len(),
        0
    );
    assert_eq!(row(ctx, &upcoming_pid).await.registered_count, 200);
    assert_eq!(row(ctx, &ongoing_pid).await.registered_count, 3);
    assert_eq!(row(ctx, &ongoing_pid).await.approved_speaker_count, 2);

    // Rerun is idempotent and preserves every existing code.
    let rerun = run_backfill(&ctx.db, false, BACKFILL_BATCH_SIZE, None)
        .await
        .unwrap();
    assert_eq!(rerun.issued, 0);
    assert_eq!(rerun.missing_after, 0);
}

#[tokio::test]
#[serial]
async fn backfill_interrupted_restart_cancellation_and_concurrent_approval() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;

    let admin = create_admin(ctx, "bf-race-admin@example.test").await;
    let admin_actor = admin.to_actor().unwrap();
    let event_pid = insert_event(
        ctx,
        admin.id,
        "published",
        &[("capacity", "20"), ("registered_count", "5")],
    )
    .await;
    let ev = row(ctx, &event_pid).await;

    let mut pids = Vec::new();
    for i in 0..5 {
        let u = create_user(
            ctx,
            &format!("bf-int-{i}@example.test"),
            TEST_PASSWORD,
            true,
        )
        .await;
        pids.push(seed_participation_sql(ctx, ev.id, u.id, "attendee", "registered").await);
    }

    // 1. Interrupted after 2 candidates (batch size 2): 2 issued, 3 remaining.
    let partial = run_backfill(&ctx.db, false, 2, Some(2)).await.unwrap();
    assert_eq!(partial.issued, 2);
    assert_eq!(partial.missing_after, 3);
    let first_code = TicketModel::find_by_participation_id(&ctx.db, pids[0])
        .await
        .unwrap()
        .unwrap()
        .ticket_code;

    // 2. Simulate cancellation of pids[2] before restart: pids[2] must be skipped, pids[3..5] issued!
    execute(
        ctx,
        "UPDATE event_participations SET status = 'cancelled', cancelled_at = now() WHERE id = $1",
        vec![pids[2].into()],
    )
    .await;
    execute(
        ctx,
        "UPDATE events SET registered_count = 4, general_registered_count = 4 WHERE id = $1",
        vec![ev.id.into()],
    )
    .await;

    let resumed = run_backfill(&ctx.db, false, 2, None).await.unwrap();
    assert_eq!(resumed.issued, 2);
    assert_eq!(resumed.missing_after, 0);
    assert_eq!(
        TicketModel::find_by_participation_id(&ctx.db, pids[0])
            .await
            .unwrap()
            .unwrap()
            .ticket_code,
        first_code,
        "restarted backfill must preserve already-issued tickets"
    );
    assert!(TicketModel::find_by_participation_id(&ctx.db, pids[2])
        .await
        .unwrap()
        .is_none());

    // 3. Concurrent live approval vs backfill: both succeed cleanly with exact counter invariant.
    let pending_user = create_user(ctx, "bf-conc@example.test", TEST_PASSWORD, true).await;
    let (pending_part, _, _) = participation::apply(
        ctx,
        &pending_user.to_actor().unwrap(),
        &event_pid,
        "Concurrent approval during backfill run.",
    )
    .await
    .unwrap();
    let extra_user = create_user(ctx, "bf-extra@example.test", TEST_PASSWORD, true).await;
    let extra_id =
        seed_participation_sql(ctx, ev.id, extra_user.id, "attendee", "registered").await;
    execute(
        ctx,
        "UPDATE events SET registered_count = registered_count + 1, general_registered_count = general_registered_count + 1 WHERE id = $1",
        vec![ev.id.into()],
    )
    .await;

    let barrier = Arc::new(Barrier::new(2));
    let b1 = barrier.clone();
    let ctx1 = ctx.clone();
    let reg_pid = pending_part.pid.to_string();
    let t_approve = tokio::spawn(async move {
        b1.wait().await;
        participation::approve(&ctx1, &admin_actor, &reg_pid, None).await
    });

    let b2 = barrier.clone();
    let db2 = ctx.db.clone();
    let t_backfill = tokio::spawn(async move {
        b2.wait().await;
        run_backfill(&db2, false, 10, None).await
    });

    t_approve
        .await
        .unwrap()
        .expect("concurrent approve succeeds");
    let bf_res = t_backfill
        .await
        .unwrap()
        .expect("concurrent backfill succeeds");
    assert_eq!(bf_res.missing_after, 0);
    assert!(
        TicketModel::find_by_participation_id(&ctx.db, pending_part.id)
            .await
            .unwrap()
            .is_some()
    );
    assert!(TicketModel::find_by_participation_id(&ctx.db, extra_id)
        .await
        .unwrap()
        .is_some());
    assert!(EventModel::registration_counter_mismatches(&ctx.db)
        .await
        .unwrap()
        .is_empty());
}
