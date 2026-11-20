//! `attendee_applications` schema constraints, `CONSTRAINT_ERRORS` mapping, model hooks/helpers,
//! `App::truncate`, and §19.3.6 reconciliation checks (design 6.5.1, 12.2, 15.3.9 TC-APP-25, 19.3.6).

use std::collections::HashSet;

use event_platform::{
    app::App,
    errors::{db_constraint, db_sqlstate, AppError},
    models::{
        _entities::{attendee_applications, event_participations, events},
        attendee_applications::{
            Model as AttendeeApplicationModel, REASON_MAX_LENGTH, REASON_MIN_LENGTH,
            REVIEW_NOTE_MAX_LENGTH,
        },
        event_participations::{Model as ParticipationModel, RegistrationStatus},
    },
    services::ops,
};
use loco_rs::{
    app::{AppContext, Hooks},
    testing::prelude::*,
};
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ColumnTrait, ConnectionTrait, DbBackend, DbErr,
    EntityTrait, IntoActiveModel, QueryFilter, Statement, TransactionTrait,
};
use serial_test::serial;
use uuid::Uuid;

use crate::support::{
    create_admin, create_user, event_insert_sql, outbox_insert_sql, TEST_PASSWORD,
};

async fn db_error(db: &sea_orm::DatabaseConnection, sql: &str) -> DbErr {
    db.execute_unprepared(sql)
        .await
        .expect_err(&format!("statement should be rejected: {sql}"))
}

async fn expect_violation(
    db: &sea_orm::DatabaseConnection,
    sql: &str,
    state: &str,
    constraint: &str,
) -> DbErr {
    let err = db_error(db, sql).await;
    assert_eq!(db_sqlstate(&err).as_deref(), Some(state), "{err}");
    assert_eq!(db_constraint(&err).as_deref(), Some(constraint), "{err}");
    err
}

async fn insert_participation(
    ctx: &AppContext,
    event_id: i64,
    user_id: i64,
    participation_type: &str,
    status: &str,
) -> event_participations::Model {
    let now = chrono::Utc::now().fixed_offset();
    event_participations::ActiveModel {
        pid: Set(Uuid::new_v4()),
        event_id: Set(event_id),
        user_id: Set(user_id),
        participation_type: Set(participation_type.to_string()),
        status: Set(status.to_string()),
        registered_at: Set(now),
        cancelled_at: Set(matches!(status, "cancelled" | "withdrawn").then_some(now)),
        ..Default::default()
    }
    .insert(&ctx.db)
    .await
    .expect("insert participation")
}

#[tokio::test]
#[serial]
async fn tc_app_25_db_constraints_and_error_mappings() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let db = &ctx.db;

    let admin = create_admin(ctx, "admin-app25@example.test").await;
    let u1 = create_user(ctx, "u1-app25@example.test", TEST_PASSWORD, true).await;
    let u2 = create_user(ctx, "u2-app25@example.test", TEST_PASSWORD, true).await;
    db.execute_unprepared(&event_insert_sql(
        admin.id,
        &[("status", "'published'"), ("published_at", "now()")],
    ))
    .await
    .unwrap();
    let event = events::Entity::find().one(db).await.unwrap().unwrap();
    db.execute_unprepared(&outbox_insert_sql(
        event.id,
        &[("status", "'processed'"), ("processed_at", "now()")],
    ))
    .await
    .unwrap();

    // P1: attendee participation, P2: speaker participation
    let p1 = insert_participation(ctx, event.id, u1.id, "attendee", "pending").await;
    let p2 = insert_participation(ctx, event.id, u2.id, "speaker", "pending").await;

    // 1. Inserting an attendee_application pointing to a `speaker` participation (`P2`) -> 23503 fk_attendee_applications_participation
    let err = expect_violation(
        db,
        &format!(
            "INSERT INTO attendee_applications (pid, participation_id, participation_type, reason) \
             VALUES (gen_random_uuid(), {}, 'attendee', 'Valid reason of ten plus chars')",
            p2.id
        ),
        "23503",
        "fk_attendee_applications_participation",
    )
    .await;
    assert!(matches!(AppError::from(err), AppError::Internal(_)));

    // Also reject if participation_type is explicitly passed as 'speaker' -> 23514 ck_attendee_applications_type
    expect_violation(
        db,
        &format!(
            "INSERT INTO attendee_applications (pid, participation_id, participation_type, reason) \
             VALUES (gen_random_uuid(), {}, 'speaker', 'Valid reason of ten plus chars')",
            p2.id
        ),
        "23514",
        "ck_attendee_applications_type",
    )
    .await;

    // 2. Reason too short (9 trimmed chars) or whitespace-only or > 1000 chars -> 23514 ck_attendee_applications_reason -> 400 validation_failed
    for bad_reason in [
        "123456789".to_string(),
        "   123456789   ".to_string(),
        "         ".to_string(),
        "x".repeat(REASON_MAX_LENGTH + 1),
    ] {
        let err = db
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "INSERT INTO attendee_applications (pid, participation_id, reason) \
                 VALUES (gen_random_uuid(), $1, $2)",
                [p1.id.into(), bad_reason.into()],
            ))
            .await
            .expect_err("invalid reason length must fail ck_attendee_applications_reason");
        assert_eq!(db_sqlstate(&err).as_deref(), Some("23514"), "{err}");
        assert_eq!(
            db_constraint(&err).as_deref(),
            Some("ck_attendee_applications_reason"),
            "{err}"
        );
        assert!(matches!(AppError::from(err), AppError::ValidationFailed(_)));
    }

    // 3. `reviewed_by` without `reviewed_at`, or `reviewed_at` without `reviewed_by` -> 23514 ck_attendee_applications_review
    expect_violation(
        db,
        &format!(
            "INSERT INTO attendee_applications (pid, participation_id, reason, reviewed_by) \
             VALUES (gen_random_uuid(), {}, 'Valid reason of ten plus chars', {})",
            p1.id, admin.id
        ),
        "23514",
        "ck_attendee_applications_review",
    )
    .await;
    expect_violation(
        db,
        &format!(
            "INSERT INTO attendee_applications (pid, participation_id, reason, reviewed_at) \
             VALUES (gen_random_uuid(), {}, 'Valid reason of ten plus chars', now())",
            p1.id
        ),
        "23514",
        "ck_attendee_applications_review",
    )
    .await;

    // 4. Empty or over-long `review_note` -> 23514 ck_attendee_applications_note -> 400 validation_failed
    for bad_note in [String::new(), "x".repeat(REVIEW_NOTE_MAX_LENGTH + 1)] {
        let err = db
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "INSERT INTO attendee_applications (pid, participation_id, reason, review_note) \
                 VALUES (gen_random_uuid(), $1, 'Valid reason of ten plus chars', $2)",
                [p1.id.into(), bad_note.into()],
            ))
            .await
            .expect_err("invalid review_note length must fail ck_attendee_applications_note");
        assert_eq!(db_sqlstate(&err).as_deref(), Some("23514"), "{err}");
        assert_eq!(
            db_constraint(&err).as_deref(),
            Some("ck_attendee_applications_note"),
            "{err}"
        );
        assert!(matches!(AppError::from(err), AppError::ValidationFailed(_)));
    }

    // Valid insertion succeeds at exact minimum length (10 chars)
    let min_reason = "a".repeat(REASON_MIN_LENGTH);
    let inserted = attendee_applications::ActiveModel {
        participation_id: Set(p1.id),
        participation_type: Set("attendee".to_string()),
        reason: Set(min_reason),
        submitted_at: Set(chrono::Utc::now().fixed_offset()),
        ..Default::default()
    }
    .insert(db)
    .await
    .expect("valid attendee_applications insert succeeds");
    assert_eq!(inserted.pid.get_version_num(), 4);

    // 5. Second attendee_application for the same P1 -> 23505 uq_attendee_applications_participation -> 500 Internal
    let dup_err = expect_violation(
        db,
        &format!(
            "INSERT INTO attendee_applications (pid, participation_id, reason) \
             VALUES (gen_random_uuid(), {}, 'Another valid reason here')",
            p1.id
        ),
        "23505",
        "uq_attendee_applications_participation",
    )
    .await;
    assert!(matches!(AppError::from(dup_err), AppError::Internal(_)));

    // 6. Changing P1's participation_type to 'speaker' while an attendee_application exists -> 23503 fk_attendee_applications_participation
    let mutate_type_err = expect_violation(
        db,
        &format!(
            "UPDATE event_participations SET participation_type = 'speaker' WHERE id = {}",
            p1.id
        ),
        "23503",
        "fk_attendee_applications_participation",
    )
    .await;
    assert!(matches!(
        AppError::from(mutate_type_err),
        AppError::Internal(_)
    ));
}

#[tokio::test]
#[serial]
async fn model_hooks_finders_and_truncate_respect_fk_order() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let db = &ctx.db;

    let admin = create_admin(ctx, "admin-helpers@example.test").await;
    let u1 = create_user(ctx, "u1-helpers@example.test", TEST_PASSWORD, true).await;
    let u2 = create_user(ctx, "u2-helpers@example.test", TEST_PASSWORD, true).await;
    db.execute_unprepared(&event_insert_sql(
        admin.id,
        &[("status", "'published'"), ("published_at", "now()")],
    ))
    .await
    .unwrap();
    let event = events::Entity::find().one(db).await.unwrap().unwrap();
    db.execute_unprepared(&outbox_insert_sql(
        event.id,
        &[("status", "'processed'"), ("processed_at", "now()")],
    ))
    .await
    .unwrap();

    // Create historical rejected + new pending for u1, and pending for u2
    let p1_old = insert_participation(ctx, event.id, u1.id, "attendee", "rejected").await;
    let p1_new = insert_participation(ctx, event.id, u1.id, "attendee", "pending").await;
    let p2 = insert_participation(ctx, event.id, u2.id, "attendee", "pending").await;

    let now = chrono::Utc::now().fixed_offset();
    let caller_pid = Uuid::nil();
    let app_old = attendee_applications::ActiveModel {
        pid: Set(caller_pid),
        participation_id: Set(p1_old.id),
        participation_type: Set("attendee".to_string()),
        reason: Set("First attempt reason text".to_string()),
        submitted_at: Set(now - chrono::Duration::days(1)),
        reviewed_by: Set(Some(admin.id)),
        reviewed_at: Set(Some(now - chrono::Duration::hours(20))),
        review_note: Set(Some("Full for now".to_string())),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(db)
    .await
    .unwrap();
    assert_ne!(app_old.pid, caller_pid);
    assert_eq!(app_old.pid.get_version_num(), 4);

    let app_new = attendee_applications::ActiveModel {
        participation_id: Set(p1_new.id),
        participation_type: Set("attendee".to_string()),
        reason: Set("Second attempt reason text".to_string()),
        submitted_at: Set(now),
        ..Default::default()
    }
    .insert(db)
    .await
    .unwrap();

    // Update hook advances `updated_at` and preserves `pid`.
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    let mut active = app_new.clone().into_active_model();
    active.review_note = Set(Some("Looks good".to_string()));
    let updated = active.update(db).await.unwrap();
    assert_eq!(updated.pid, app_new.pid);
    assert!(updated.updated_at > app_new.updated_at);

    // Finders & batch loader
    assert_eq!(
        AttendeeApplicationModel::find_by_pid(db, app_old.pid)
            .await
            .unwrap()
            .map(|a| a.id),
        Some(app_old.id)
    );
    assert_eq!(
        AttendeeApplicationModel::find_by_participation_id(db, p1_new.id)
            .await
            .unwrap()
            .map(|a| a.id),
        Some(app_new.id)
    );
    let map =
        AttendeeApplicationModel::find_map_by_participation_ids(db, &[p1_old.id, p1_new.id, p2.id])
            .await
            .unwrap();
    assert_eq!(map.len(), 2);
    assert_eq!(map.get(&p1_old.id).map(|a| a.id), Some(app_old.id));
    assert_eq!(map.get(&p1_new.id).map(|a| a.id), Some(app_new.id));
    assert!(
        AttendeeApplicationModel::find_map_by_participation_ids(db, &[])
            .await
            .unwrap()
            .is_empty()
    );

    // Lock helpers
    let tx = db.begin().await.unwrap();
    let locked_app = AttendeeApplicationModel::find_by_participation_id_for_update(&tx, p1_new.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(locked_app.id, app_new.id);
    let locked_rows = ParticipationModel::find_attendee_rows_for_update(&tx, event.id, u1.id)
        .await
        .unwrap();
    assert_eq!(
        locked_rows.iter().map(|r| r.id).collect::<Vec<_>>(),
        vec![p1_old.id, p1_new.id]
    );
    let all_locked = ParticipationModel::find_all_for_update(&tx, event.id, u1.id)
        .await
        .unwrap();
    assert_eq!(all_locked.len(), 2);

    // Probe lock held on `attendee_applications` and `event_participations`
    for sql in [
        format!(
            "SELECT 1 FROM attendee_applications WHERE id = {} FOR UPDATE NOWAIT",
            app_new.id
        ),
        format!(
            "SELECT 1 FROM event_participations WHERE id = {} FOR UPDATE NOWAIT",
            p1_old.id
        ),
        format!(
            "SELECT 1 FROM event_participations WHERE id = {} FOR UPDATE NOWAIT",
            p1_new.id
        ),
    ] {
        let probe = db.begin().await.unwrap();
        let err = probe.execute_unprepared(&sql).await.unwrap_err();
        assert_eq!(db_sqlstate(&err).as_deref(), Some("55P03"), "{sql}");
    }
    tx.commit().await.unwrap();

    // Count helpers (no service dependency cycles)
    assert_eq!(
        ParticipationModel::count_attendee_for_event_user(db, event.id, u1.id)
            .await
            .unwrap(),
        2
    );
    assert_eq!(
        ParticipationModel::pending_application_count_for_event(db, event.id)
            .await
            .unwrap(),
        2
    );
    let batch_counts =
        ParticipationModel::pending_application_counts_by_event_ids(db, &[event.id, 999_999])
            .await
            .unwrap();
    assert_eq!(batch_counts.get(&event.id).copied(), Some(2));
    assert!(!batch_counts.contains_key(&999_999));
    assert_eq!(
        ParticipationModel::pending_application_count_for_user(db, u1.id)
            .await
            .unwrap(),
        1
    );

    // `pending` and `rejected` attendee rows do NOT count toward `registered_count`
    assert!(
        events::Model::registration_counter_mismatches(db)
            .await
            .unwrap()
            .is_empty(),
        "pending and rejected attendee rows must not trigger registration counter drift"
    );

    // Clean `App::truncate` empties `attendee_applications` before `event_participations` and `users`
    App::truncate(ctx)
        .await
        .expect("App::truncate deletes attendee_applications before parent tables");
    assert!(attendee_applications::Entity::find()
        .all(db)
        .await
        .unwrap()
        .is_empty());
    assert!(event_participations::Entity::find()
        .all(db)
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
#[serial]
async fn section_19_3_6_reconciliation_and_ops_snapshot_detect_violations() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let db = &ctx.db;

    let admin = create_admin(ctx, "admin-rec@example.test").await;
    let u1 = create_user(ctx, "u1-rec@example.test", TEST_PASSWORD, true).await;
    let u2 = create_user(ctx, "u2-rec@example.test", TEST_PASSWORD, true).await;
    let u3 = create_user(ctx, "u3-rec@example.test", TEST_PASSWORD, true).await;
    db.execute_unprepared(&event_insert_sql(
        admin.id,
        &[("status", "'published'"), ("published_at", "now()")],
    ))
    .await
    .unwrap();
    let event = events::Entity::find().one(db).await.unwrap().unwrap();
    let dedupe_key = format!("'event.published:{}'", event.id);
    db.execute_unprepared(&outbox_insert_sql(
        event.id,
        &[
            ("dedupe_key", dedupe_key.as_str()),
            ("status", "'processed'"),
            ("processed_at", "now()"),
        ],
    ))
    .await
    .unwrap();

    // 1. Valid pending application (created 120s ago) -> clean invariants, pending metrics populated
    let p_pending = insert_participation(ctx, event.id, u1.id, "attendee", "pending").await;
    db.execute_unprepared(&format!(
        "UPDATE event_participations SET registered_at = now() - interval '120 seconds' WHERE id = {}",
        p_pending.id
    ))
    .await
    .unwrap();
    attendee_applications::ActiveModel {
        participation_id: Set(p_pending.id),
        participation_type: Set("attendee".to_string()),
        reason: Set("Valid pending attendee reason".to_string()),
        submitted_at: Set((chrono::Utc::now() - chrono::Duration::seconds(120)).fixed_offset()),
        ..Default::default()
    }
    .insert(db)
    .await
    .unwrap();

    let clean_snap = ops::collect_snapshot(ctx).await.unwrap();
    assert!(
        clean_snap.breaches().is_empty(),
        "expected clean snapshot, got {:?}",
        clean_snap.breaches()
    );
    assert_eq!(clean_snap.pending_application_count, 1);
    assert!(
        clean_snap.pending_oldest_age_secs >= 115,
        "expected age >= 115s, got {}",
        clean_snap.pending_oldest_age_secs
    );

    // 2. Inject §19.3.6 (1) missing application post-cutover, (2) decision mismatch (`rejected` missing review_note),
    //    and (3) self-review (`reviewed_by = applicant`).
    let _p_orphan = insert_participation(ctx, event.id, u2.id, "attendee", "pending").await;
    let p_self_rej = insert_participation(ctx, event.id, u3.id, "attendee", "rejected").await;
    attendee_applications::ActiveModel {
        participation_id: Set(p_self_rej.id),
        participation_type: Set("attendee".to_string()),
        reason: Set("Valid reason for self review test".to_string()),
        submitted_at: Set(chrono::Utc::now().fixed_offset()),
        reviewed_by: Set(Some(u3.id)),
        reviewed_at: Set(Some(chrono::Utc::now().fixed_offset())),
        review_note: Set(None),
        ..Default::default()
    }
    .insert(db)
    .await
    .unwrap();

    let bad_snap = ops::collect_snapshot(ctx).await.unwrap();
    let breaches: HashSet<&str> = bad_snap.breaches().into_iter().collect();
    assert_eq!(bad_snap.attendee_without_application, 1);
    assert_eq!(bad_snap.attendee_decision_mismatch, 1);
    assert_eq!(bad_snap.attendee_self_review, 1);
    assert!(breaches.contains("attendee_without_application_gt_0"));
    assert!(breaches.contains("attendee_decision_mismatch_gt_0"));
    assert!(breaches.contains("attendee_self_review_gt_0"));
    assert_eq!(
        p_self_rej.registration_status_enum().unwrap(),
        RegistrationStatus::Rejected
    );
}

#[tokio::test]
#[serial]
async fn participation_guarded_transitions_and_application_record_review_helpers() {
    use event_platform::models::attendee_applications::NewAttendeeApplicationRow;

    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let db = &ctx.db;

    let admin = create_admin(ctx, "admin-gtrans@example.test").await;
    let u1 = create_user(ctx, "u1-gtrans@example.test", TEST_PASSWORD, true).await;
    let u2 = create_user(ctx, "u2-gtrans@example.test", TEST_PASSWORD, true).await;
    db.execute_unprepared(&event_insert_sql(
        admin.id,
        &[("status", "'published'"), ("published_at", "now()")],
    ))
    .await
    .unwrap();
    let event = events::Entity::find().one(db).await.unwrap().unwrap();

    let now_utc = chrono::Utc::now();
    let now = now_utc.fixed_offset();
    let tx = db.begin().await.unwrap();

    let p1 =
        ParticipationModel::insert_attendee(&tx, event.id, u1.id, RegistrationStatus::Pending, now)
            .await
            .unwrap();
    assert!(ParticipationModel::find_by_id(&tx, p1.id)
        .await
        .unwrap()
        .is_some());
    assert!(ParticipationModel::find_by_id_for_share(&tx, p1.id)
        .await
        .unwrap()
        .is_some());
    assert!(ParticipationModel::find_by_id_for_update(&tx, p1.id)
        .await
        .unwrap()
        .is_some());

    let app1 = AttendeeApplicationModel::insert_application(
        &tx,
        NewAttendeeApplicationRow {
            participation_id: p1.id,
            reason: "Interested in Rust backend workshops".to_string(),
            submitted_at: now,
            source_type: None,
            source_speaker_submission_id: None,
            waitlisted_at: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(app1.participation_id, p1.id);
    assert_eq!(app1.source_type, "direct");
    assert!(app1.reviewed_by.is_none());

    // Guarded transition succeeds once (pending -> rejected), then fails stale guard
    let p1_rej = ParticipationModel::guarded_transition_attendee(
        &tx,
        p1.id,
        RegistrationStatus::Pending,
        RegistrationStatus::Rejected,
        None,
        now,
    )
    .await
    .unwrap();
    assert_eq!(p1_rej.status, RegistrationStatus::Rejected.as_str());
    assert!(p1_rej.cancelled_at.is_none());

    let stale = ParticipationModel::guarded_transition_attendee(
        &tx,
        p1.id,
        RegistrationStatus::Pending,
        RegistrationStatus::Rejected,
        None,
        now,
    )
    .await
    .unwrap_err();
    assert!(matches!(stale, AppError::Internal(_)));

    let app1_reviewed = app1
        .into_active_model()
        .record_review(
            &tx,
            admin.id,
            Some("Capacity full for track".to_string()),
            now,
        )
        .await
        .unwrap();
    assert_eq!(app1_reviewed.reviewed_by, Some(admin.id));
    assert!(app1_reviewed.reviewed_at.is_some());
    assert_eq!(
        app1_reviewed.review_note.as_deref(),
        Some("Capacity full for track")
    );

    // Waitlisted row can transition with explicit cancelled_at timestamp; status counts match
    let p2 = ParticipationModel::insert_attendee(
        &tx,
        event.id,
        u2.id,
        RegistrationStatus::Waitlisted,
        now,
    )
    .await
    .unwrap();
    let counts_before = ParticipationModel::attendee_status_counts_for_event(&tx, event.id)
        .await
        .unwrap();
    assert_eq!(counts_before.rejected, 1);
    assert_eq!(counts_before.waitlisted, 1);

    let p2_cancelled = ParticipationModel::guarded_transition_attendee(
        &tx,
        p2.id,
        RegistrationStatus::Waitlisted,
        RegistrationStatus::Cancelled,
        Some(now_utc),
        now,
    )
    .await
    .unwrap();
    assert_eq!(p2_cancelled.status, RegistrationStatus::Cancelled.as_str());
    assert!(p2_cancelled.cancelled_at.is_some());

    let counts_after = ParticipationModel::attendee_status_counts_for_event(&tx, event.id)
        .await
        .unwrap();
    assert_eq!(counts_after.rejected, 1);
    assert_eq!(counts_after.cancelled, 1);
    assert_eq!(counts_after.waitlisted, 0);

    tx.commit().await.unwrap();
    App::truncate(ctx).await.unwrap();
}

#[tokio::test]
#[serial]
async fn stale_pending_counts_respect_promoted_at_starts_at_and_status() {
    use event_platform::models::attendee_applications::NewAttendeeApplicationRow;

    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let db = &ctx.db;

    let admin = create_admin(ctx, "admin-stale-model@example.test").await;
    let u1 = create_user(ctx, "u1-stale@example.test", TEST_PASSWORD, true).await;
    let u2 = create_user(ctx, "u2-stale@example.test", TEST_PASSWORD, true).await;
    let u3 = create_user(ctx, "u3-stale@example.test", TEST_PASSWORD, true).await;
    let u4 = create_user(ctx, "u4-stale@example.test", TEST_PASSWORD, true).await;
    let u5 = create_user(ctx, "u5-stale@example.test", TEST_PASSWORD, true).await;

    db.execute_unprepared(&event_insert_sql(
        admin.id,
        &[
            ("title", "'stale-published-future'"),
            ("status", "'published'"),
            ("published_at", "now()"),
            ("starts_at", "now() + interval '5 days'"),
            ("ends_at", "now() + interval '5 days 2 hours'"),
        ],
    ))
    .await
    .unwrap();
    db.execute_unprepared(&event_insert_sql(
        admin.id,
        &[
            ("title", "'stale-cancelled-future'"),
            ("status", "'cancelled'"),
            ("published_at", "now()"),
            ("cancelled_at", "now()"),
            ("cancellation_reason", "'Cancelled for test'"),
            ("starts_at", "now() + interval '5 days'"),
            ("ends_at", "now() + interval '5 days 2 hours'"),
        ],
    ))
    .await
    .unwrap();
    db.execute_unprepared(&event_insert_sql(
        admin.id,
        &[
            ("title", "'stale-published-started'"),
            ("status", "'published'"),
            ("published_at", "now()"),
            ("starts_at", "now() - interval '1 hour'"),
            ("ends_at", "now() + interval '1 hour'"),
        ],
    ))
    .await
    .unwrap();

    let e_pub = events::Entity::find()
        .filter(events::Column::Title.eq("stale-published-future"))
        .one(db)
        .await
        .unwrap()
        .unwrap();
    let e_cancel = events::Entity::find()
        .filter(events::Column::Title.eq("stale-cancelled-future"))
        .one(db)
        .await
        .unwrap()
        .unwrap();
    let e_started = events::Entity::find()
        .filter(events::Column::Title.eq("stale-published-started"))
        .one(db)
        .await
        .unwrap()
        .unwrap();

    let now_utc = chrono::Utc::now();
    let ts_50h_ago = (now_utc - chrono::Duration::hours(50)).fixed_offset();
    let ts_80h_ago = (now_utc - chrono::Duration::hours(80)).fixed_offset();
    let ts_49h_ago = (now_utc - chrono::Duration::hours(49)).fixed_offset();
    let ts_10h_ago = (now_utc - chrono::Duration::hours(10)).fixed_offset();

    // u1: direct pending, registered 50h ago -> STALE
    let p1 = ParticipationModel::insert_attendee(
        db,
        e_pub.id,
        u1.id,
        RegistrationStatus::Pending,
        ts_50h_ago,
    )
    .await
    .unwrap();
    AttendeeApplicationModel::insert_application(
        db,
        NewAttendeeApplicationRow {
            participation_id: p1.id,
            reason: "Direct stale pending applicant".to_string(),
            submitted_at: ts_50h_ago,
            source_type: None,
            source_speaker_submission_id: None,
            waitlisted_at: None,
        },
    )
    .await
    .unwrap();

    // u2: registered 80h ago, promoted 10h ago -> NOT stale (COALESCE uses promoted_at)
    let p2 = ParticipationModel::insert_attendee(
        db,
        e_pub.id,
        u2.id,
        RegistrationStatus::Pending,
        ts_80h_ago,
    )
    .await
    .unwrap();
    let app2 = AttendeeApplicationModel::insert_application(
        db,
        NewAttendeeApplicationRow {
            participation_id: p2.id,
            reason: "Promoted recently from waitlist".to_string(),
            submitted_at: ts_80h_ago,
            source_type: None,
            source_speaker_submission_id: None,
            waitlisted_at: Some(ts_80h_ago),
        },
    )
    .await
    .unwrap();
    let mut app2_am = app2.into_active_model();
    app2_am.promoted_at = Set(Some(ts_10h_ago));
    app2_am.update(db).await.unwrap();

    // u3: registered 80h ago, promoted 49h ago -> STALE
    let p3 = ParticipationModel::insert_attendee(
        db,
        e_pub.id,
        u3.id,
        RegistrationStatus::Pending,
        ts_80h_ago,
    )
    .await
    .unwrap();
    let app3 = AttendeeApplicationModel::insert_application(
        db,
        NewAttendeeApplicationRow {
            participation_id: p3.id,
            reason: "Promoted long ago from waitlist".to_string(),
            submitted_at: ts_80h_ago,
            source_type: None,
            source_speaker_submission_id: None,
            waitlisted_at: Some(ts_80h_ago),
        },
    )
    .await
    .unwrap();
    let mut app3_am = app3.into_active_model();
    app3_am.promoted_at = Set(Some(ts_49h_ago));
    app3_am.update(db).await.unwrap();

    // u4: direct pending, registered 10h ago -> NOT stale
    let p4 = ParticipationModel::insert_attendee(
        db,
        e_pub.id,
        u4.id,
        RegistrationStatus::Pending,
        ts_10h_ago,
    )
    .await
    .unwrap();
    AttendeeApplicationModel::insert_application(
        db,
        NewAttendeeApplicationRow {
            participation_id: p4.id,
            reason: "Fresh direct pending applicant".to_string(),
            submitted_at: ts_10h_ago,
            source_type: None,
            source_speaker_submission_id: None,
            waitlisted_at: None,
        },
    )
    .await
    .unwrap();

    // u5: registered (non-pending) 50h ago -> NOT counted
    let p5 = ParticipationModel::insert_attendee(
        db,
        e_pub.id,
        u5.id,
        RegistrationStatus::Pending,
        ts_50h_ago,
    )
    .await
    .unwrap();
    AttendeeApplicationModel::insert_application(
        db,
        NewAttendeeApplicationRow {
            participation_id: p5.id,
            reason: "Already approved earlier".to_string(),
            submitted_at: ts_50h_ago,
            source_type: None,
            source_speaker_submission_id: None,
            waitlisted_at: None,
        },
    )
    .await
    .unwrap();
    let tx = db.begin().await.unwrap();
    ParticipationModel::guarded_approve_attendee(
        &tx,
        p5.id,
        event_platform::models::event_participations::CapacitySource::General,
        ts_10h_ago,
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();

    // Cancelled future event + started published event each have a 50h pending row -> must be 0
    for (ev_id, user_id) in [(e_cancel.id, u1.id), (e_started.id, u1.id)] {
        let p = ParticipationModel::insert_attendee(
            db,
            ev_id,
            user_id,
            RegistrationStatus::Pending,
            ts_50h_ago,
        )
        .await
        .unwrap();
        AttendeeApplicationModel::insert_application(
            db,
            NewAttendeeApplicationRow {
                participation_id: p.id,
                reason: "Non-live event stale pending row".to_string(),
                submitted_at: ts_50h_ago,
                source_type: None,
                source_speaker_submission_id: None,
                waitlisted_at: None,
            },
        )
        .await
        .unwrap();
    }

    assert_eq!(
        ParticipationModel::stale_pending_count_for_event(db, e_pub.id, 48)
            .await
            .unwrap(),
        2
    );
    assert_eq!(
        ParticipationModel::stale_pending_count_for_event(db, e_cancel.id, 48)
            .await
            .unwrap(),
        0
    );
    assert_eq!(
        ParticipationModel::stale_pending_count_for_event(db, e_started.id, 48)
            .await
            .unwrap(),
        0
    );

    let counts = ParticipationModel::stale_pending_counts_by_event_ids(
        db,
        &[e_pub.id, e_cancel.id, e_started.id],
        48,
    )
    .await
    .unwrap();
    assert_eq!(counts.get(&e_pub.id).copied().unwrap_or(0), 2);
    assert_eq!(counts.get(&e_cancel.id).copied().unwrap_or(0), 0);
    assert_eq!(counts.get(&e_started.id).copied().unwrap_or(0), 0);

    assert_eq!(
        ParticipationModel::stale_pending_count_for_queue(db, None, 48)
            .await
            .unwrap(),
        2
    );
    assert_eq!(
        ParticipationModel::stale_pending_count_for_queue(db, Some(e_pub.pid), 48)
            .await
            .unwrap(),
        2
    );
    assert_eq!(
        ParticipationModel::stale_pending_count_for_queue(db, Some(e_cancel.pid), 48)
            .await
            .unwrap(),
        0
    );

    App::truncate(ctx).await.unwrap();
}
