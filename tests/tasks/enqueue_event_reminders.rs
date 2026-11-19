//! Feature 3 task integration tests (`enqueue_event_reminders`):
//! window selection `(now + min_lead_minutes, now + lead_hours]`, status filtering (`published`
//! only), and `ON CONFLICT (dedupe_key) DO NOTHING` idempotency across repeated runs.

use event_platform::{
    app::App,
    models::{_entities::outbox_events, outbox_events::EVENT_REMINDER_24H},
};
use loco_rs::{boot::run_task, task, testing::prelude::*};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use serial_test::serial;

use crate::support::{create_admin, insert_event, row};

async fn run(ctx: &loco_rs::app::AppContext) {
    run_task::<App>(
        ctx,
        Some(&"enqueue_event_reminders".to_string()),
        &task::Vars::default(),
    )
    .await
    .expect("enqueue_event_reminders task succeeds");
}

#[tokio::test]
#[serial]
async fn selects_only_published_events_in_reminder_window_and_is_idempotent() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let admin = create_admin(ctx, "rem-task-admin@example.test").await;

    // 1. Eligible: published, starts in 12 hours (inside `(now + 60m, now + 24h]`).
    let in_window_pid = insert_event(
        ctx,
        admin.id,
        "published",
        &[
            ("title", "'in_window_published'"),
            ("starts_at", "now() + interval '12 hours'"),
            ("ends_at", "now() + interval '14 hours'"),
        ],
    )
    .await;
    let in_window_id = row(ctx, &in_window_pid).await.id;

    // 2. Too close: published, starts in 30 minutes (`<= now + 60m` min_lead guard).
    insert_event(
        ctx,
        admin.id,
        "published",
        &[
            ("title", "'too_close_published'"),
            ("starts_at", "now() + interval '30 minutes'"),
            ("ends_at", "now() + interval '2 hours'"),
        ],
    )
    .await;

    // 3. Too far: published, starts in 25 hours (`> now + 24h` lead_hours ceiling).
    insert_event(
        ctx,
        admin.id,
        "published",
        &[
            ("title", "'too_far_published'"),
            ("starts_at", "now() + interval '25 hours'"),
            ("ends_at", "now() + interval '27 hours'"),
        ],
    )
    .await;

    // 4. Non-published statuses inside the 12h window must be ignored.
    insert_event(
        ctx,
        admin.id,
        "draft",
        &[
            ("title", "'in_window_draft'"),
            ("starts_at", "now() + interval '12 hours'"),
            ("ends_at", "now() + interval '14 hours'"),
        ],
    )
    .await;
    insert_event(
        ctx,
        admin.id,
        "cancelled",
        &[
            ("title", "'in_window_cancelled'"),
            ("starts_at", "now() + interval '12 hours'"),
            ("ends_at", "now() + interval '14 hours'"),
        ],
    )
    .await;
    insert_event(ctx, admin.id, "completed", &[("title", "'past_completed'")]).await;

    // First run inserts exactly 1 outbox row for `in_window_id`.
    run(ctx).await;

    let rows = outbox_events::Entity::find()
        .filter(outbox_events::Column::EventType.eq(EVENT_REMINDER_24H))
        .all(&ctx.db)
        .await
        .unwrap();
    assert_eq!(rows.len(), 1, "only in_window_published is enqueued");
    assert_eq!(rows[0].aggregate_id, in_window_id);
    assert_eq!(
        rows[0].dedupe_key,
        format!("event.reminder_24h:{in_window_id}")
    );
    assert!(rows[0].fanout_upper_bound.is_some());

    // Second back-to-back run inserts zero duplicate outbox rows.
    run(ctx).await;
    let rows_after = outbox_events::Entity::find()
        .filter(outbox_events::Column::EventType.eq(EVENT_REMINDER_24H))
        .all(&ctx.db)
        .await
        .unwrap();
    assert_eq!(rows_after.len(), 1);
    assert_eq!(rows_after[0].id, rows[0].id);
}
