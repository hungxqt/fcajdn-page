use event_platform::app::App;
use loco_rs::{boot::run_task, task, testing::prelude::*};
use sea_orm::{ConnectionTrait, DbBackend, Statement};
use serial_test::serial;

use crate::support::{
    create_admin, create_user, event_insert_sql, registration_insert_sql, TEST_PASSWORD,
};

async fn run(ctx: &loco_rs::app::AppContext) -> loco_rs::Result<()> {
    run_task::<App>(
        ctx,
        Some(&"check_registration_counters".to_string()),
        &task::Vars::default(),
    )
    .await
}

#[tokio::test]
#[serial]
async fn clean_database_succeeds() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    run(ctx).await.expect("no events: nothing to report");

    let admin = create_admin(ctx, "admin@example.test").await;
    let legacy_user = create_user(ctx, "legacy@example.test", TEST_PASSWORD, true).await;
    let applicant = create_user(ctx, "applicant@example.test", TEST_PASSWORD, true).await;
    let pending_user = create_user(ctx, "pending@example.test", TEST_PASSWORD, true).await;
    let rejected_user = create_user(ctx, "rejected@example.test", TEST_PASSWORD, true).await;
    ctx.db
        .execute_unprepared(&event_insert_sql(
            admin.id,
            &[
                ("status", "'published'"),
                ("published_at", "now()"),
                ("registered_count", "2"),
            ],
        ))
        .await
        .unwrap();
    let event_id: i64 = {
        use sea_orm::EntityTrait;
        event_platform::models::_entities::events::Entity::find()
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap()
            .id
    };

    // 1. Pre-v1.4 legacy attendee registration (`created_at` before cutover, no `attendee_applications`).
    ctx.db
        .execute_unprepared(&registration_insert_sql(
            event_id,
            legacy_user.id,
            &[
                ("created_at", "now() - interval '1 hour'"),
                ("registered_at", "now() - interval '1 hour'"),
            ],
        ))
        .await
        .unwrap();

    // 2. Post-v1.4 approved registration with a matching `attendee_applications` row.
    let approved_pid_row = ctx
        .db
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            format!(
                "{} RETURNING id",
                registration_insert_sql(event_id, applicant.id, &[])
            ),
        ))
        .await
        .unwrap()
        .unwrap();
    let approved_part_id: i64 = approved_pid_row.try_get("", "id").unwrap();
    ctx.db
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "INSERT INTO attendee_applications \
             (pid, participation_id, participation_type, reason, submitted_at, reviewed_by, reviewed_at, review_note) \
             VALUES (gen_random_uuid(), $1, 'attendee', 'Valid post-v1.4 attendee reason.', now(), $2, now(), 'Approved')",
            [approved_part_id.into(), admin.id.into()],
        ))
        .await
        .unwrap();

    // 3. Post-v1.4 pending & rejected applications do NOT affect `registered_count = 2`.
    for (uid, st, reviewed) in [
        (pending_user.id, "pending", false),
        (rejected_user.id, "rejected", true),
    ] {
        let st_sql = format!("'{st}'");
        let row = ctx
            .db
            .query_one_raw(Statement::from_string(
                DbBackend::Postgres,
                format!(
                    "{} RETURNING id",
                    registration_insert_sql(event_id, uid, &[("status", st_sql.as_str())])
                ),
            ))
            .await
            .unwrap()
            .unwrap();
        let part_id: i64 = row.try_get("", "id").unwrap();
        if reviewed {
            ctx.db
                .execute_raw(Statement::from_sql_and_values(
                    DbBackend::Postgres,
                    "INSERT INTO attendee_applications \
                     (pid, participation_id, participation_type, reason, submitted_at, reviewed_by, reviewed_at, review_note) \
                     VALUES (gen_random_uuid(), $1, 'attendee', 'Post-v1.4 rejected reason.', now(), $2, now(), 'Rejected')",
                    [part_id.into(), admin.id.into()],
                ))
                .await
                .unwrap();
        } else {
            ctx.db
                .execute_raw(Statement::from_sql_and_values(
                    DbBackend::Postgres,
                    "INSERT INTO attendee_applications \
                     (pid, participation_id, participation_type, reason, submitted_at) \
                     VALUES (gen_random_uuid(), $1, 'attendee', 'Post-v1.4 pending reason.', now())",
                    [part_id.into()],
                ))
                .await
                .unwrap();
        }
    }

    run(ctx)
        .await
        .expect("counter matches registered rows and §19.3.6 invariants hold");
}

#[tokio::test]
#[serial]
async fn a_broken_counter_makes_the_task_fail() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let user = create_user(ctx, "u@example.test", TEST_PASSWORD, true).await;
    // registered_count 1 with no registered row.
    ctx.db
        .execute_unprepared(&event_insert_sql(user.id, &[("registered_count", "1")]))
        .await
        .unwrap();
    let err = run(ctx).await.expect_err("mismatch must fail the task");
    let text = err.to_string();
    assert!(text.contains("registration counter mismatch"), "{text}");
    assert!(
        !text.contains("example.test"),
        "no personal data in the error: {text}"
    );
}

#[tokio::test]
#[serial]
async fn section_19_3_6_invariant_violation_makes_the_task_fail() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let user = create_user(ctx, "orphan@example.test", TEST_PASSWORD, true).await;
    ctx.db
        .execute_unprepared(&event_insert_sql(
            user.id,
            &[
                ("status", "'published'"),
                ("published_at", "now()"),
                ("registered_count", "0"),
            ],
        ))
        .await
        .unwrap();
    let event_id: i64 = {
        use sea_orm::EntityTrait;
        event_platform::models::_entities::events::Entity::find()
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap()
            .id
    };
    // Post-cutover `pending` attendee participation without `attendee_applications` row violates §19.3.6 (1).
    ctx.db
        .execute_unprepared(&registration_insert_sql(
            event_id,
            user.id,
            &[("status", "'pending'")],
        ))
        .await
        .unwrap();

    let err = run(ctx)
        .await
        .expect_err("missing attendee_applications after cutover must fail");
    let text = err.to_string();
    assert!(
        text.contains("attendee_application") || text.contains("19.3.6"),
        "{text}"
    );
    assert!(
        !text.contains("example.test"),
        "no personal data in the error: {text}"
    );
}

/// 19.3.7 (v1.7): a fallback intent still `requested` although its speaker row is `rejected`
/// (activation lost) makes the task fail; a promotion stall alone only warns.
#[tokio::test]
#[serial]
async fn section_19_3_7_stuck_fallback_makes_the_task_fail() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let admin = create_admin(ctx, "admin@example.test").await;
    let speaker = create_user(ctx, "speaker@example.test", TEST_PASSWORD, true).await;
    let waiter = create_user(ctx, "waiter@example.test", TEST_PASSWORD, true).await;
    ctx.db
        .execute_unprepared(&event_insert_sql(
            admin.id,
            &[
                ("status", "'published'"),
                ("published_at", "now()"),
                ("capacity", "2"),
            ],
        ))
        .await
        .unwrap();

    // A waiting user while seats are free and no pending row exists: advisory stall only.
    ctx.db
        .execute_unprepared(&format!(
            "WITH e AS (SELECT id FROM events LIMIT 1), \
             p AS (INSERT INTO event_participations (pid, event_id, user_id, participation_type, status, registered_at) \
                   SELECT gen_random_uuid(), e.id, {}, 'attendee', 'waitlisted', now() FROM e RETURNING id) \
             INSERT INTO attendee_applications (pid, participation_id, participation_type, reason, waitlisted_at) \
             SELECT gen_random_uuid(), p.id, 'attendee', 'Một lý do đủ dài để tham dự.', now() FROM p",
            waiter.id
        ))
        .await
        .unwrap();
    run(ctx).await.expect("a promotion stall only warns");

    // A rejected speaker whose fallback was never resolved.
    ctx.db
        .execute_unprepared(&format!(
            "WITH e AS (SELECT id FROM events LIMIT 1), \
             p AS (INSERT INTO event_participations (pid, event_id, user_id, participation_type, status, registered_at) \
                   SELECT gen_random_uuid(), e.id, {}, 'speaker', 'rejected', now() FROM e RETURNING id), \
             s AS (INSERT INTO speaker_submissions (pid, participation_id, participation_type, topic_title, tags, submitted_at, reviewed_by, reviewed_at, review_note) \
                   SELECT gen_random_uuid(), p.id, 'speaker', 'Chủ đề', '{{}}', now(), {}, now(), 'Không phù hợp' FROM p RETURNING id) \
             INSERT INTO speaker_submission_fallbacks (pid, submission_id, attendee_reason) \
             SELECT gen_random_uuid(), s.id, 'Một lý do đủ dài để tham dự.' FROM s",
            speaker.id, admin.id
        ))
        .await
        .unwrap();
    let err = run(ctx)
        .await
        .expect_err("stuck fallback must fail the task");
    assert!(err.to_string().contains("fallback_stuck=1"), "{err}");
}
