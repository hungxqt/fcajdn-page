//! Model and cloning unit/DB tests for `event_prep_templates` & `event_prep_tasks` (`P3-F04`).

use chrono::{Duration, Utc};
use event_platform::{
    app::App,
    models::{
        _entities::{event_prep_tasks, event_prep_templates, events},
        event_prep_tasks::{clone_for_event, PrepTaskStatus},
    },
};
use loco_rs::testing::prelude::*;
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ColumnTrait, EntityTrait, QueryFilter, QueryOrder,
    TransactionTrait,
};
use serial_test::serial;
use uuid::Uuid;

use crate::support::{create_admin, create_user, insert_event, TEST_PASSWORD};

#[tokio::test]
#[serial]
async fn event_prep_model_constraints_and_clone_due_shift() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;

    let admin = create_admin(ctx, "prep-model-admin@example.test").await;
    let assignee = create_user(ctx, "prep-model-staff@example.test", TEST_PASSWORD, true).await;

    let now = Utc::now();
    let src_start = now + Duration::days(10);
    let dst_start = now + Duration::days(40);
    let src_start_lit = format!("'{}'::timestamptz", src_start.to_rfc3339());
    let src_end_lit = format!(
        "'{}'::timestamptz",
        (src_start + Duration::hours(2)).to_rfc3339()
    );
    let dst_start_lit = format!("'{}'::timestamptz", dst_start.to_rfc3339());
    let dst_end_lit = format!(
        "'{}'::timestamptz",
        (dst_start + Duration::hours(2)).to_rfc3339()
    );

    let src_pid = insert_event(
        ctx,
        admin.id,
        "published",
        &[("starts_at", &src_start_lit), ("ends_at", &src_end_lit)],
    )
    .await;
    let dst_pid = insert_event(
        ctx,
        admin.id,
        "draft",
        &[("starts_at", &dst_start_lit), ("ends_at", &dst_end_lit)],
    )
    .await;

    let src_event = events::Entity::find()
        .filter(events::Column::Pid.eq(Uuid::parse_str(&src_pid).unwrap()))
        .one(&ctx.db)
        .await
        .unwrap()
        .unwrap();
    let dst_event = events::Entity::find()
        .filter(events::Column::Pid.eq(Uuid::parse_str(&dst_pid).unwrap()))
        .one(&ctx.db)
        .await
        .unwrap()
        .unwrap();

    // Seeded default template is present.
    let seeded = event_prep_templates::Entity::find()
        .filter(event_prep_templates::Column::Slug.eq("standard-in-person-aws-meetup"))
        .one(&ctx.db)
        .await
        .unwrap();
    assert!(seeded.is_some());

    // `ck_event_prep_tasks_completed` forbids `done` without `completed_at` and non-done with `completed_at`.
    let invalid_done = event_prep_tasks::ActiveModel {
        pid: Set(Uuid::new_v4()),
        event_id: Set(src_event.id),
        category: Set("venue".to_string()),
        title: Set("Invalid done task".to_string()),
        status: Set("done".to_string()),
        completed_at: Set(None),
        completed_by: Set(None),
        created_by: Set(admin.id),
        updated_by: Set(Some(admin.id)),
        created_at: Set(now.into()),
        updated_at: Set(now.into()),
        ..Default::default()
    }
    .insert(&ctx.db)
    .await;
    assert!(invalid_done.is_err());

    let invalid_todo = event_prep_tasks::ActiveModel {
        pid: Set(Uuid::new_v4()),
        event_id: Set(src_event.id),
        category: Set("venue".to_string()),
        title: Set("Invalid todo timestamp".to_string()),
        status: Set("todo".to_string()),
        completed_at: Set(Some(now.into())),
        completed_by: Set(Some(admin.id)),
        created_by: Set(admin.id),
        updated_by: Set(Some(admin.id)),
        created_at: Set(now.into()),
        updated_at: Set(now.into()),
        ..Default::default()
    }
    .insert(&ctx.db)
    .await;
    assert!(invalid_todo.is_err());

    // Insert completed + open tasks with assignee & due dates, then clone into `dst_event`.
    let due_1 = src_start - Duration::days(7);
    event_prep_tasks::ActiveModel {
        pid: Set(Uuid::new_v4()),
        event_id: Set(src_event.id),
        source_template_id: Set(seeded.as_ref().map(|s| s.id)),
        category: Set("speakers".to_string()),
        title: Set("Collect slides".to_string()),
        notes: Set(Some("Send deadline reminder".to_string())),
        status: Set(PrepTaskStatus::Done.as_str().to_string()),
        assignee_user_id: Set(Some(assignee.id)),
        due_at: Set(Some(due_1.into())),
        display_order: Set(10),
        completed_at: Set(Some(now.into())),
        completed_by: Set(Some(assignee.id)),
        created_by: Set(admin.id),
        updated_by: Set(Some(admin.id)),
        created_at: Set(now.into()),
        updated_at: Set(now.into()),
        ..Default::default()
    }
    .insert(&ctx.db)
    .await
    .unwrap();

    event_prep_tasks::ActiveModel {
        pid: Set(Uuid::new_v4()),
        event_id: Set(src_event.id),
        source_template_id: Set(None),
        category: Set("post_event".to_string()),
        title: Set("Upload photos".to_string()),
        notes: Set(None),
        status: Set(PrepTaskStatus::Skipped.as_str().to_string()),
        assignee_user_id: Set(None),
        due_at: Set(None),
        display_order: Set(20),
        completed_at: Set(None),
        completed_by: Set(None),
        created_by: Set(admin.id),
        updated_by: Set(Some(admin.id)),
        created_at: Set(now.into()),
        updated_at: Set(now.into()),
        ..Default::default()
    }
    .insert(&ctx.db)
    .await
    .unwrap();

    let tx = ctx.db.begin().await.unwrap();
    let cloned_count = clone_for_event(&tx, &src_event, &dst_event, admin.id, now)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(cloned_count, 2);

    let cloned_tasks = event_prep_tasks::Entity::find()
        .filter(event_prep_tasks::Column::EventId.eq(dst_event.id))
        .order_by_asc(event_prep_tasks::Column::DisplayOrder)
        .all(&ctx.db)
        .await
        .unwrap();
    assert_eq!(cloned_tasks.len(), 2);

    assert_eq!(cloned_tasks[0].title, "Collect slides");
    assert_eq!(cloned_tasks[0].status, "todo");
    assert!(cloned_tasks[0].assignee_user_id.is_none());
    assert!(cloned_tasks[0].completed_at.is_none());
    assert!(cloned_tasks[0].completed_by.is_none());
    let expected_shifted_due = dst_start - Duration::days(7);
    let actual_shifted_due = cloned_tasks[0].due_at.unwrap().to_utc();
    assert!(
        (actual_shifted_due - expected_shifted_due)
            .num_seconds()
            .abs()
            <= 1
    );

    assert_eq!(cloned_tasks[1].title, "Upload photos");
    assert_eq!(cloned_tasks[1].status, "todo");
    assert!(cloned_tasks[1].due_at.is_none());
}
