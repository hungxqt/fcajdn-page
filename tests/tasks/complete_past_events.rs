use event_platform::{app::App, models::_entities::events};
use loco_rs::{boot::run_task, task, testing::prelude::*};
use sea_orm::{ConnectionTrait, EntityTrait};
use serial_test::serial;

use crate::support::{create_user, event_insert_sql, make_speaker, TEST_PASSWORD};

const PAST: [(&str, &str); 2] = [
    ("starts_at", "now() - interval '3 hours'"),
    ("ends_at", "now() - interval '2 hours'"),
];

async fn run(ctx: &loco_rs::app::AppContext) {
    run_task::<App>(
        ctx,
        Some(&"complete_past_events".to_string()),
        &task::Vars::default(),
    )
    .await
    .expect("task succeeds");
}

fn by_title(all: &[events::Model], title: &str) -> events::Model {
    all.iter().find(|e| e.title == title).cloned().unwrap()
}

#[tokio::test]
#[serial]
async fn completes_only_published_events_that_have_ended() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let speaker = create_user(ctx, "speaker@example.test", TEST_PASSWORD, true).await;
    make_speaker(ctx, speaker.id).await;
    let sid = speaker.id.to_string();
    let sp = ("speaker_id", sid.as_str());

    let cases: Vec<(&str, Vec<(&str, &str)>)> = vec![
        (
            "past_published",
            vec![
                sp,
                ("status", "'published'"),
                ("published_at", "now() - interval '1 day'"),
            ],
        ),
        (
            "future_published",
            vec![sp, ("status", "'published'"), ("published_at", "now()")],
        ),
        ("past_draft", vec![]),
        (
            "past_cancelled",
            vec![
                sp,
                ("status", "'cancelled'"),
                ("published_at", "now() - interval '1 day'"),
                ("cancelled_at", "now()"),
                ("cancellation_reason", "'r'"),
            ],
        ),
        (
            "past_completed",
            vec![
                sp,
                ("status", "'completed'"),
                ("published_at", "now() - interval '1 day'"),
                ("completed_at", "now() - interval '1 hour'"),
            ],
        ),
    ];
    for (name, mut overrides) in cases {
        let title = format!("'{name}'");
        overrides.push(("title", title.as_str()));
        if name != "future_published" {
            overrides.extend(PAST);
        }
        ctx.db
            .execute_unprepared(&event_insert_sql(speaker.id, &overrides))
            .await
            .unwrap_or_else(|e| panic!("{name}: {e}"));
    }
    let before = events::Entity::find().all(&ctx.db).await.unwrap();

    run(ctx).await;

    let after = events::Entity::find().all(&ctx.db).await.unwrap();
    let done = by_title(&after, "past_published");
    assert_eq!(done.status, "completed");
    let completed_at = done.completed_at.expect("completed_at set");
    assert!(done.updated_at > by_title(&before, "past_published").updated_at);
    assert!(done.published_at.is_some());

    for untouched in [
        "future_published",
        "past_draft",
        "past_cancelled",
        "past_completed",
    ] {
        assert_eq!(
            by_title(&after, untouched),
            by_title(&before, untouched),
            "{untouched} must not change"
        );
    }

    // Idempotent: a second run changes nothing.
    run(ctx).await;
    let again = events::Entity::find().all(&ctx.db).await.unwrap();
    assert_eq!(by_title(&again, "past_published"), done);
    assert_eq!(
        by_title(&again, "past_published").completed_at,
        Some(completed_at)
    );
}

/// A running event (`starts_at < now < ends_at`) stays published: the task tests `ends_at`, not
/// `starts_at`.
#[tokio::test]
#[serial]
async fn a_running_published_event_is_left_alone() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let speaker = create_user(ctx, "speaker@example.test", TEST_PASSWORD, true).await;
    make_speaker(ctx, speaker.id).await;
    let sid = speaker.id.to_string();
    ctx.db
        .execute_unprepared(&event_insert_sql(
            speaker.id,
            &[
                ("speaker_id", sid.as_str()),
                ("status", "'published'"),
                ("published_at", "now() - interval '1 day'"),
                ("starts_at", "now() - interval '1 hour'"),
                ("ends_at", "now() + interval '1 hour'"),
            ],
        ))
        .await
        .unwrap();
    let before = events::Entity::find().all(&ctx.db).await.unwrap();

    run(ctx).await;

    let after = events::Entity::find().all(&ctx.db).await.unwrap();
    assert_eq!(after, before, "a running event must not change");
    assert_eq!(after[0].status, "published");
    assert!(after[0].completed_at.is_none());
}
