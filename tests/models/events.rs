//! `events` schema, model hooks and lock helpers (design 6.6, 19.2).

use event_platform::{
    app::App,
    errors::{db_constraint, db_sqlstate, AppError},
    extractors::listing::PageParams,
    models::{
        _entities::events,
        events::{
            EventDateMode, EventFilter, EventStatus, EventStatusSelection, ListScope, LocationType,
            Model as EventModel, RawEventFilter,
        },
        users::Model as UserModel,
    },
};
use loco_rs::{app::Hooks, testing::prelude::*};
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ConnectionTrait, DatabaseConnection, DbErr, EntityTrait,
    IntoActiveModel, TransactionTrait,
};
use serial_test::serial;

use crate::support::{create_user, event_insert_sql, TEST_PASSWORD};

async fn expect_constraint(db: &DatabaseConnection, sql: &str, name: &str) {
    let err: DbErr = db
        .execute_unprepared(sql)
        .await
        .expect_err(&format!("statement should be rejected: {sql}"));
    assert_eq!(db_sqlstate(&err).as_deref(), Some("23514"), "{err}");
    assert_eq!(db_constraint(&err).as_deref(), Some(name), "{err}");
}

#[tokio::test]
#[serial]
async fn check_constraints_reject_bad_rows() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let db = &ctx.db;
    let owner = create_user(ctx, "owner@example.test", TEST_PASSWORD, true).await;
    let s = owner.id;
    let c = |o: &[(&str, &str)]| event_insert_sql(s, o);

    expect_constraint(db, &c(&[("status", "'archived'")]), "ck_events_status").await;
    expect_constraint(
        db,
        &c(&[
            ("location_type", "'moon'"),
            ("online_url", "'https://x.test'"),
        ]),
        "ck_events_location_type",
    )
    .await;
    // ends_at == starts_at, and ends_at < starts_at
    expect_constraint(
        db,
        &c(&[
            ("starts_at", "now() + interval '1 day'"),
            ("ends_at", "now() + interval '1 day'"),
        ]),
        "ck_events_time_range",
    )
    .await;
    expect_constraint(
        db,
        &c(&[("ends_at", "now() + interval '1 hour'")]),
        "ck_events_time_range",
    )
    .await;
    expect_constraint(db, &c(&[("capacity", "0")]), "ck_events_capacity").await;
    expect_constraint(db, &c(&[("capacity", "100001")]), "ck_events_capacity").await;
    expect_constraint(
        db,
        &c(&[("registered_count", "-1")]),
        "ck_events_registered_count_nonneg",
    )
    .await;
    // Curated registration: capacity is advisory, registrations above it are not a database error.
    db.execute_unprepared(&c(&[("capacity", "5"), ("registered_count", "6")]))
        .await
        .expect("registered_count above capacity is allowed");
    // The room limit is required and must cover the public target.
    expect_constraint(
        db,
        &c(&[("capacity", "20"), ("venue_capacity_limit", "19")]),
        "ck_events_venue_capacity_limit",
    )
    .await;
    let err = db
        .execute_unprepared(&c(&[("venue_capacity_limit", "NULL")]))
        .await
        .expect_err("venue_capacity_limit is NOT NULL");
    assert_eq!(db_sqlstate(&err).as_deref(), Some("23502"), "{err}");

    // ck_events_location_fields, branch 1: venue_name is required unless online.
    expect_constraint(
        db,
        &c(&[("venue_name", "NULL")]),
        "ck_events_location_fields",
    )
    .await;
    expect_constraint(
        db,
        &c(&[
            ("location_type", "'hybrid'"),
            ("venue_name", "NULL"),
            ("online_url", "'https://x.test'"),
        ]),
        "ck_events_location_fields",
    )
    .await;
    // branch 2: online_url is required unless in_person.
    expect_constraint(
        db,
        &c(&[("location_type", "'online'"), ("venue_name", "NULL")]),
        "ck_events_location_fields",
    )
    .await;
    expect_constraint(
        db,
        &c(&[("location_type", "'hybrid'")]),
        "ck_events_location_fields",
    )
    .await;

    // ck_events_deadlines, both columns.
    expect_constraint(
        db,
        &c(&[("registration_closes_at", "now() + interval '2 days'")]),
        "ck_events_deadlines",
    )
    .await;
    expect_constraint(
        db,
        &c(&[("speaker_materials_closes_at", "now() + interval '2 days'")]),
        "ck_events_deadlines",
    )
    .await;

    // ck_events_speaker_limit and ck_events_approved_speaker_count_nonneg (v1.3; the upper bound
    // against max_speakers is advisory since the curated registration model).
    expect_constraint(db, &c(&[("max_speakers", "0")]), "ck_events_speaker_limit").await;
    expect_constraint(
        db,
        &c(&[("max_speakers", "1001")]),
        "ck_events_speaker_limit",
    )
    .await;
    expect_constraint(
        db,
        &c(&[("approved_speaker_count", "-1")]),
        "ck_events_approved_speaker_count_nonneg",
    )
    .await;
    db.execute_unprepared(&c(&[
        ("max_speakers", "2"),
        ("approved_speaker_count", "3"),
    ]))
    .await
    .expect("approved_speaker_count above max_speakers is allowed");

    // ck_events_status_timestamps, at least one violation per status.
    expect_constraint(
        db,
        &c(&[("published_at", "now()")]),
        "ck_events_status_timestamps",
    )
    .await;
    expect_constraint(
        db,
        &c(&[("status", "'published'")]),
        "ck_events_status_timestamps",
    )
    .await;
    expect_constraint(
        db,
        &c(&[
            ("status", "'cancelled'"),
            ("published_at", "now()"),
            ("cancelled_at", "now()"),
        ]),
        "ck_events_status_timestamps",
    )
    .await;
    expect_constraint(
        db,
        &c(&[
            ("status", "'cancelled'"),
            ("published_at", "now()"),
            ("cancellation_reason", "'r'"),
        ]),
        "ck_events_status_timestamps",
    )
    .await;
    expect_constraint(
        db,
        &c(&[("status", "'completed'"), ("published_at", "now()")]),
        "ck_events_status_timestamps",
    )
    .await;
    expect_constraint(
        db,
        &c(&[("status", "'completed'"), ("completed_at", "now()")]),
        "ck_events_status_timestamps",
    )
    .await;
    // The allowed rows inserted above (over-capacity, over-speaker-limit) are cleaned up first.
    db.execute_unprepared("DELETE FROM events").await.unwrap();
    assert!(events::Entity::find().all(db).await.unwrap().is_empty());
}

#[tokio::test]
#[serial]
async fn valid_rows_of_every_status_insert() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let db = &ctx.db;
    let owner = create_user(ctx, "owner@example.test", TEST_PASSWORD, true).await;
    let s = owner.id;

    for sql in [
        event_insert_sql(s, &[]),
        event_insert_sql(
            s,
            &[
                ("status", "'published'"),
                ("published_at", "now()"),
                ("registration_closes_at", "now() + interval '1 day'"),
            ],
        ),
        event_insert_sql(
            s,
            &[
                ("status", "'cancelled'"),
                ("published_at", "now()"),
                ("cancelled_at", "now()"),
                ("cancellation_reason", "'weather'"),
            ],
        ),
        event_insert_sql(
            s,
            &[
                ("status", "'completed'"),
                ("published_at", "now()"),
                ("completed_at", "now()"),
            ],
        ),
        event_insert_sql(
            s,
            &[
                ("location_type", "'online'"),
                ("venue_name", "NULL"),
                ("online_url", "'https://x.test/room'"),
            ],
        ),
        event_insert_sql(
            s,
            &[
                ("location_type", "'hybrid'"),
                ("online_url", "'https://x.test'"),
            ],
        ),
    ] {
        db.execute_unprepared(&sql)
            .await
            .unwrap_or_else(|e| panic!("{sql}: {e}"));
    }
    let rows = events::Entity::find().all(db).await.unwrap();
    assert_eq!(rows.len(), 6);
    assert!(rows
        .iter()
        .all(|r| r.timezone == "UTC" && r.registered_count == 0));
    for status in ["draft", "published", "cancelled", "completed"] {
        assert!(rows.iter().any(|r| r.status == status), "{status}");
    }
    for row in &rows {
        assert!(row.status.parse::<EventStatus>().is_ok());
        assert!(row.location_type.parse::<LocationType>().is_ok());
    }
}

#[test]
fn enums_round_trip_and_reject_unknown() {
    for s in [
        EventStatus::Draft,
        EventStatus::Published,
        EventStatus::Cancelled,
        EventStatus::Completed,
    ] {
        assert_eq!(s.as_str().parse::<EventStatus>().unwrap(), s);
    }
    for l in [
        LocationType::InPerson,
        LocationType::Online,
        LocationType::Hybrid,
    ] {
        assert_eq!(l.as_str().parse::<LocationType>().unwrap(), l);
    }
    assert!("nope".parse::<EventStatus>().is_err());
    assert!("nope".parse::<LocationType>().is_err());
}

#[tokio::test]
#[serial]
async fn event_hooks_set_pid_and_updated_at() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let user = create_user(ctx, "creator@example.test", TEST_PASSWORD, true).await;
    let now = chrono::Utc::now().fixed_offset();
    let caller_pid = uuid::Uuid::nil();
    let created = events::ActiveModel {
        pid: Set(caller_pid),
        title: Set("T".to_string()),
        description: Set("D".to_string()),
        starts_at: Set(now + chrono::Duration::days(1)),
        ends_at: Set(now + chrono::Duration::days(2)),
        timezone: Set("UTC".to_string()),
        location_type: Set("in_person".to_string()),
        venue_name: Set(Some("V".to_string())),
        capacity: Set(5),
        venue_capacity_limit: Set(5),
        registered_count: Set(0),
        created_by: Set(user.id),
        status: Set("draft".to_string()),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(&ctx.db)
    .await
    .unwrap();
    // Whatever pid the caller passes is replaced on insert.
    assert_ne!(created.pid, caller_pid);
    assert_eq!(created.pid.get_version_num(), 4);

    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    let mut active = created.clone().into_active_model();
    active.title = Set("Changed".to_string());
    let updated = active.update(&ctx.db).await.unwrap();
    assert_eq!(updated.pid, created.pid, "pid is not touched on update");
    assert!(updated.updated_at > created.updated_at);
}

#[tokio::test]
#[serial]
async fn lock_helpers_lock_rows_in_order() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let a = create_user(ctx, "a@example.test", TEST_PASSWORD, true).await;
    let b = create_user(ctx, "b@example.test", TEST_PASSWORD, true).await;
    ctx.db
        .execute_unprepared(&event_insert_sql(a.id, &[]))
        .await
        .unwrap();
    let event = events::Entity::find().one(&ctx.db).await.unwrap().unwrap();

    let tx = ctx.db.begin().await.unwrap();
    let found = EventModel::find_by_pid_for_update(&tx, event.pid)
        .await
        .unwrap();
    assert_eq!(found.map(|e| e.id), Some(event.id));
    assert!(
        EventModel::find_by_pid_for_update(&tx, uuid::Uuid::new_v4())
            .await
            .unwrap()
            .is_none()
    );

    // Duplicates collapse, ascending id order, unknown ids are absent, empty input is empty.
    let users = UserModel::find_by_ids_for_share(&tx, &[b.id, a.id, b.id, 9_999_999])
        .await
        .unwrap();
    let mut expected = vec![a.id, b.id];
    expected.sort_unstable();
    assert_eq!(users.iter().map(|u| u.id).collect::<Vec<_>>(), expected);
    assert!(UserModel::find_by_ids_for_share(&tx, &[])
        .await
        .unwrap()
        .is_empty());

    // The rows are really locked: FOR UPDATE NOWAIT on the event and on both users fails
    // (55P03), while FOR SHARE NOWAIT on a user succeeds (share locks are compatible).
    for sql in [
        format!(
            "SELECT 1 FROM events WHERE id = {} FOR UPDATE NOWAIT",
            event.id
        ),
        format!("SELECT 1 FROM users WHERE id = {} FOR UPDATE NOWAIT", a.id),
        format!("SELECT 1 FROM users WHERE id = {} FOR UPDATE NOWAIT", b.id),
    ] {
        // A failed statement aborts its transaction, so each probe gets a fresh one.
        let other = ctx.db.begin().await.unwrap();
        let err = other
            .execute_unprepared(&sql)
            .await
            .expect_err("row must be locked");
        assert_eq!(db_sqlstate(&err).as_deref(), Some("55P03"), "{sql}");
    }
    // FOR SHARE (not FOR KEY SHARE, design 7.10.1): FOR NO KEY UPDATE, the lock that the
    // revoke-speaker UPDATE of `role` takes, conflicts with FOR SHARE but not with FOR KEY SHARE.
    for id in [a.id, b.id] {
        let other = ctx.db.begin().await.unwrap();
        let err = other
            .execute_unprepared(&format!(
                "SELECT 1 FROM users WHERE id = {id} FOR NO KEY UPDATE NOWAIT"
            ))
            .await
            .expect_err("FOR SHARE must block FOR NO KEY UPDATE");
        assert_eq!(db_sqlstate(&err).as_deref(), Some("55P03"), "user {id}");
    }
    let other = ctx.db.begin().await.unwrap();
    other
        .execute_unprepared(&format!(
            "SELECT 1 FROM users WHERE id = {} FOR SHARE NOWAIT",
            a.id
        ))
        .await
        .expect("share locks are compatible");
    drop(other);
    tx.commit().await.unwrap();
}

#[tokio::test]
#[serial]
async fn truncate_hook_clears_events_before_users() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let user = create_user(ctx, "trunc@example.test", TEST_PASSWORD, true).await;
    ctx.db
        .execute_unprepared(&event_insert_sql(user.id, &[]))
        .await
        .unwrap();
    App::truncate(ctx)
        .await
        .expect("truncate respects FK order");
    assert!(events::Entity::find()
        .all(&ctx.db)
        .await
        .unwrap()
        .is_empty());
}

#[test]
fn event_filter_parse_enforces_scope_and_overlap_bounds() {
    let pub_default = EventFilter::parse(ListScope::Public, RawEventFilter::default()).unwrap();
    assert_eq!(
        pub_default.status,
        EventStatusSelection::Exact(EventStatus::Published)
    );
    assert_eq!(pub_default.date_mode, EventDateMode::Starts);
    assert!(pub_default.from.is_some());

    let pub_all = EventFilter::parse(
        ListScope::Public,
        RawEventFilter {
            status: Some("all".to_string()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(pub_all.status, EventStatusSelection::AllPublic);
    assert!(pub_all.from.is_none());

    let own_default = EventFilter::parse(ListScope::Own, RawEventFilter::default()).unwrap();
    assert_eq!(own_default.status, EventStatusSelection::AnyInternal);
    assert!(own_default.from.is_none());

    // Admin rejects literal "all"; Public rejects "draft".
    for (scope, status) in [
        (ListScope::Own, "all"),
        (ListScope::Public, "draft"),
        (ListScope::Public, "DRAFT"),
    ] {
        let Err(AppError::ValidationFailed(v)) = EventFilter::parse(
            scope,
            RawEventFilter {
                status: Some(status.to_string()),
                ..Default::default()
            },
        ) else {
            panic!("expected validation error for {scope:?} status={status}");
        };
        assert_eq!(v["status"][0]["code"], "invalid_status");
    }

    // Exactly 62 days accepted; 62 days + 1s rejected.
    let ok_62 = EventFilter::parse(
        ListScope::Public,
        RawEventFilter {
            date_mode: Some("overlap".to_string()),
            from: Some("2026-11-01T00:00:00Z".to_string()),
            to: Some("2027-01-02T00:00:00Z".to_string()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(ok_62.date_mode, EventDateMode::Overlap);

    let Err(AppError::ValidationFailed(v)) = EventFilter::parse(
        ListScope::Public,
        RawEventFilter {
            date_mode: Some("overlap".to_string()),
            from: Some("2026-11-01T00:00:00Z".to_string()),
            to: Some("2027-01-02T00:00:01Z".to_string()),
            ..Default::default()
        },
    ) else {
        panic!("expected range_too_large");
    };
    assert_eq!(v["to"][0]["code"], "range_too_large");
}

#[tokio::test]
#[serial]
async fn model_find_list_page_enforces_public_allowlist_and_overlap_validation() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let owner = create_user(ctx, "finder@example.test", TEST_PASSWORD, true).await;

    for (status, title) in [
        ("draft", "'Hidden draft'"),
        ("published", "'Visible published'"),
    ] {
        let mut overrides = vec![
            (
                "status",
                if status == "draft" {
                    "'draft'"
                } else {
                    "'published'"
                },
            ),
            ("title", title),
            ("starts_at", "'2031-11-10T10:00:00Z'"),
            ("ends_at", "'2031-11-10T12:00:00Z'"),
        ];
        if status == "published" {
            overrides.push(("published_at", "now()"));
        }
        ctx.db
            .execute_unprepared(&event_insert_sql(owner.id, &overrides))
            .await
            .unwrap();
    }

    // Even when manually constructed without EventFilter::parse, Public scope rejects AnyInternal and Exact(Draft).
    for bad_status in [
        EventStatusSelection::AnyInternal,
        EventStatusSelection::Exact(EventStatus::Draft),
    ] {
        let Err(AppError::ValidationFailed(v)) = EventModel::find_list_page(
            &ctx.db,
            ListScope::Public,
            EventFilter {
                status: bad_status,
                ..Default::default()
            },
            &PageParams::default(),
        )
        .await
        else {
            panic!("expected invalid_status for {bad_status:?}");
        };
        assert_eq!(v["status"][0]["code"], "invalid_status");
    }

    // Own scope rejects AllPublic if constructed manually.
    let Err(AppError::ValidationFailed(v)) = EventModel::find_list_page(
        &ctx.db,
        ListScope::Own,
        EventFilter {
            status: EventStatusSelection::AllPublic,
            ..Default::default()
        },
        &PageParams::default(),
    )
    .await
    else {
        panic!("expected invalid_status for Own AllPublic");
    };
    assert_eq!(v["status"][0]["code"], "invalid_status");

    // Manual overlap filter without bounds is rejected before querying.
    let Err(AppError::ValidationFailed(v)) = EventModel::find_list_page(
        &ctx.db,
        ListScope::Public,
        EventFilter {
            status: EventStatusSelection::AllPublic,
            date_mode: EventDateMode::Overlap,
            from: None,
            to: None,
            ..Default::default()
        },
        &PageParams::default(),
    )
    .await
    else {
        panic!("expected required error for unbounded overlap");
    };
    assert_eq!(v["from"][0]["code"], "required");
    assert_eq!(v["to"][0]["code"], "required");

    // Valid AllPublic under ListScope::Public returns published and excludes draft.
    let filter = EventFilter::parse(
        ListScope::Public,
        RawEventFilter {
            status: Some("all".to_string()),
            date_mode: Some("overlap".to_string()),
            from: Some("2031-11-01T00:00:00Z".to_string()),
            to: Some("2031-12-01T00:00:00Z".to_string()),
            ..Default::default()
        },
    )
    .unwrap();
    let res =
        EventModel::find_list_page(&ctx.db, ListScope::Public, filter, &PageParams::default())
            .await
            .unwrap();
    assert_eq!(res.page.len(), 1);
    assert_eq!(res.page[0].title, "Visible published");
}

#[tokio::test]
#[serial]
async fn registered_count_helpers_and_lifecycle_active_model_helpers() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let db = &ctx.db;
    let owner = create_user(ctx, "counters@example.test", TEST_PASSWORD, true).await;

    db.execute_unprepared(&event_insert_sql(owner.id, &[("capacity", "5")]))
        .await
        .unwrap();
    let event = events::Entity::find().one(db).await.unwrap().unwrap();

    // find_by_pid
    assert_eq!(
        EventModel::find_by_pid(db, event.pid)
            .await
            .unwrap()
            .map(|e| e.id),
        Some(event.id)
    );
    assert!(EventModel::find_by_pid(db, uuid::Uuid::new_v4())
        .await
        .unwrap()
        .is_none());

    // drop_registered_count underflow guard at 0
    let underflow = EventModel::drop_registered_count(db, event.id)
        .await
        .unwrap_err();
    assert!(matches!(underflow, AppError::Internal(_)));

    // bump & drop
    EventModel::bump_registered_count(db, event.id)
        .await
        .unwrap();
    EventModel::bump_registered_count(db, event.id)
        .await
        .unwrap();
    let after_bumps = EventModel::find_by_pid(db, event.pid)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(after_bumps.registered_count, 2);

    EventModel::drop_registered_count(db, event.id)
        .await
        .unwrap();
    EventModel::drop_registered_count(db, event.id)
        .await
        .unwrap();
    let after_drops = EventModel::find_by_pid(db, event.pid)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(after_drops.registered_count, 0);

    // ActiveModel::mark_published & ActiveModel::mark_cancelled
    let draft = EventModel::find_by_pid(db, event.pid)
        .await
        .unwrap()
        .unwrap();
    let now = chrono::Utc::now().fixed_offset();
    let published = draft
        .into_active_model()
        .mark_published(db, now)
        .await
        .unwrap();
    assert_eq!(published.status, "published");
    assert!(published.published_at.is_some());

    let cancelled = published
        .into_active_model()
        .mark_cancelled(db, "Venue unavailable".to_string(), now)
        .await
        .unwrap();
    assert_eq!(cancelled.status, "cancelled");
    assert!(cancelled.cancelled_at.is_some());
    assert_eq!(
        cancelled.cancellation_reason.as_deref(),
        Some("Venue unavailable")
    );
}

#[tokio::test]
#[serial]
async fn check_in_priority_includes_opening_instant_and_excludes_closing_instant() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let owner = create_user(ctx, "priority-model@example.test", TEST_PASSWORD, true).await;
    let txn = ctx.db.begin().await.unwrap();
    // CURRENT_TIMESTAMP is constant for both fixture inserts and the sort inside this transaction.
    for (title, start, end) in [
        (
            "'At opening'",
            "now() + interval '2 hours'",
            "now() + interval '3 hours'",
        ),
        (
            "'Before opening'",
            "now() + interval '2 hours 1 second'",
            "now() + interval '3 hours'",
        ),
        ("'At closing'", "now() - interval '1 hour'", "now()"),
        (
            "'Still open'",
            "now() - interval '2 hours'",
            "now() + interval '1 second'",
        ),
    ] {
        txn.execute_unprepared(&event_insert_sql(
            owner.id,
            &[
                ("status", "'published'"),
                ("published_at", "now()"),
                ("title", title),
                ("starts_at", start),
                ("ends_at", end),
                ("registration_opens_at", "NULL"),
                ("registration_closes_at", "NULL"),
                ("speaker_materials_closes_at", "NULL"),
            ],
        ))
        .await
        .unwrap();
    }
    let filter = EventFilter::parse(
        ListScope::Own,
        RawEventFilter {
            sort: Some("check_in_priority".to_owned()),
            ..Default::default()
        },
    )
    .unwrap();
    let result = EventModel::find_list_page(&txn, ListScope::Own, filter, &PageParams::default())
        .await
        .unwrap();
    assert_eq!(
        result
            .page
            .iter()
            .map(|event| event.title.as_str())
            .collect::<Vec<_>>(),
        ["Still open", "At opening", "Before opening", "At closing"]
    );
    txn.rollback().await.unwrap();
}
