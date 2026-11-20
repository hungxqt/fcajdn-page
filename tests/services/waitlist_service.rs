//! v1.7 waiting list service tests (design 6.11.10, 8.21, 9.13; D1..D3, D7, D9, D10).
//!
//! Service functions are called directly with raw-SQL fixtures. After every scenario the 19.3.1
//! counter invariant (`registered_count = COUNT(registered) <= capacity`) and the 19.3.6
//! reconciliation report are checked, and outbox rows are asserted by type and dedupe key.

use event_platform::{
    app::App,
    authz::{AccountStatus, Actor, Role},
    errors::AppError,
    extractors::listing::PageParams,
    models::{
        _entities::users,
        attendee_applications::Model as AttendeeAppModel,
        event_participations::RegistrationStatus,
        events::Model as EventModel,
        outbox_events::{
            attendee_application_reviewed_dedupe_key, waitlist_joined_dedupe_key,
            waitlist_promoted_dedupe_key,
        },
    },
    services::{
        events::{self, EventPatch},
        registrations::{self, AdminQueueFilter, AttendeeFilter, MyRegistrationFilter},
        waitlist::{self, WaitlistFilter},
    },
};
use loco_rs::{app::AppContext, hash, testing::prelude::*};
use sea_orm::{ConnectionTrait, DbBackend, EntityTrait, Statement};
use serial_test::serial;

use crate::support::{create_admin, insert_event, registration_insert_sql, row, TEST_PASSWORD};

pub(crate) const VALID_REASON: &str = "Tôi muốn tham gia sự kiện để học thêm kinh nghiệm thực tế.";

pub(crate) struct World {
    pub(crate) ctx: AppContext,
    pub(crate) admin: users::Model,
    pub(crate) admin_actor: Actor,
    password_hash: String,
}

pub(crate) async fn world() -> World {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context.clone();
    let admin = create_admin(&ctx, "boss@example.test").await;
    let admin_actor = actor_of(&admin);
    World {
        ctx,
        admin,
        admin_actor,
        password_hash: hash::hash_password(TEST_PASSWORD).expect("hash"),
    }
}

pub(crate) fn actor_of(user: &users::Model) -> Actor {
    Actor {
        id: user.id,
        pid: user.pid,
        role: user.role().unwrap(),
        status: user.account_status().unwrap(),
    }
}

pub(crate) async fn exec(ctx: &AppContext, sql: &str) {
    ctx.db
        .execute_unprepared(sql)
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"));
}

pub(crate) async fn scalar(ctx: &AppContext, sql: &str) -> i64 {
    ctx.db
        .query_one_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await
        .unwrap()
        .unwrap()
        .try_get("", "n")
        .unwrap()
}

pub(crate) fn page() -> PageParams {
    PageParams {
        page: 1,
        page_size: 25,
    }
}

impl World {
    pub(crate) async fn bulk_accounts(&self, tag: &str, n: usize, role: Role) -> Vec<Actor> {
        let role_str = match role {
            Role::Admin => "admin",
            Role::User => "user",
        };
        let rows = self
            .ctx
            .db
            .query_all_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "INSERT INTO users (pid, email, password, name, role, status, email_verified_at, api_key, occupation_status, cloud_experience_band, job_title, linkedin_url, facebook_url) \
                 SELECT gen_random_uuid(), $1 || g || '@example.test', $2, 'Bulk ' || $1 || g, $3, \
                        'active', now(), 'bulk-' || gen_random_uuid(), 'working', '1_3', 'Engineer', 'https://www.linkedin.com/in/bulk', 'https://www.facebook.com/bulk' \
                 FROM generate_series(1, $4) AS g RETURNING id, pid",
                [
                    tag.into(),
                    self.password_hash.clone().into(),
                    role_str.into(),
                    i32::try_from(n).unwrap().into(),
                ],
            ))
            .await
            .unwrap();
        let mut actors: Vec<Actor> = rows
            .iter()
            .map(|r| Actor {
                id: r.try_get("", "id").unwrap(),
                pid: r.try_get("", "pid").unwrap(),
                role,
                status: AccountStatus::Active,
            })
            .collect();
        actors.sort_by_key(|a| a.id);
        actors
    }

    pub(crate) async fn users(&self, tag: &str, n: usize) -> Vec<Actor> {
        self.bulk_accounts(tag, n, Role::User).await
    }

    pub(crate) async fn admins(&self, tag: &str, n: usize) -> Vec<Actor> {
        self.bulk_accounts(tag, n, Role::Admin).await
    }

    pub(crate) async fn suspend(&self, actor: &Actor) {
        exec(
            &self.ctx,
            &format!(
                "UPDATE users SET status = 'suspended', status_reason = 'test' WHERE id = {}",
                actor.id
            ),
        )
        .await;
    }

    pub(crate) async fn unsuspend(&self, actor: &Actor) {
        exec(
            &self.ctx,
            &format!(
                "UPDATE users SET status = 'active', status_reason = NULL WHERE id = {}",
                actor.id
            ),
        )
        .await;
    }

    /// Published event with `capacity`, `holders` seeded as `registered` (with applications) and
    /// `registered_count = holders.len()`.
    pub(crate) async fn event(
        &self,
        capacity: i32,
        holders: &[Actor],
        extra: &[(&str, &str)],
    ) -> (String, i64) {
        let capacity_literal = capacity.to_string();
        let count_literal = holders.len().to_string();
        let mut overrides: Vec<(&str, &str)> = vec![
            ("capacity", capacity_literal.as_str()),
            ("registered_count", count_literal.as_str()),
        ];
        overrides.extend_from_slice(extra);
        let pid = insert_event(&self.ctx, self.admin.id, "published", &overrides).await;
        let id = row(&self.ctx, &pid).await.id;
        for holder in holders {
            exec(&self.ctx, &registration_insert_sql(id, holder.id, &[])).await;
            self.ctx
                .db
                .execute_raw(Statement::from_sql_and_values(
                    DbBackend::Postgres,
                    "INSERT INTO attendee_applications \
                       (pid, participation_id, participation_type, reason, submitted_at, reviewed_by, reviewed_at) \
                     SELECT gen_random_uuid(), p.id, 'attendee', $1, p.registered_at, $2, p.registered_at \
                     FROM event_participations p \
                     WHERE p.event_id = $3 AND p.user_id = $4 AND p.participation_type = 'attendee' AND p.status = 'registered' \
                     ON CONFLICT (participation_id) DO NOTHING",
                    [
                        VALID_REASON.into(),
                        self.admin.id.into(),
                        id.into(),
                        holder.id.into(),
                    ],
                ))
                .await
                .unwrap();
        }
        (pid, id)
    }

    pub(crate) async fn join(&self, actor: &Actor, event_pid: &str) -> String {
        let (part, app, _) = waitlist::join(&self.ctx, actor, event_pid, VALID_REASON)
            .await
            .expect("join waiting list");
        assert_eq!(part.status, "waitlisted");
        assert_eq!(app.source_type, "direct");
        part.pid.to_string()
    }

    pub(crate) async fn join_all(&self, actors: &[Actor], event_pid: &str) -> Vec<String> {
        let mut pids = Vec::new();
        for actor in actors {
            pids.push(self.join(actor, event_pid).await);
        }
        pids
    }

    pub(crate) async fn status_of(&self, reg_pid: &str) -> String {
        self.ctx
            .db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT status FROM event_participations WHERE pid = $1::uuid",
                [reg_pid.into()],
            ))
            .await
            .unwrap()
            .expect("participation exists")
            .try_get("", "status")
            .unwrap()
    }

    pub(crate) async fn app_of(&self, reg_pid: &str) -> AttendeeAppModel {
        let part = registrations::admin_get_application(&self.ctx, &self.admin_actor, reg_pid)
            .await
            .unwrap();
        part.application.expect("application")
    }

    pub(crate) async fn outbox_count(&self, event_type: &str, dedupe_key: &str) -> i64 {
        scalar(
            &self.ctx,
            &format!(
                "SELECT count(*) AS n FROM outbox_events \
                 WHERE event_type = '{event_type}' AND dedupe_key = '{dedupe_key}'"
            ),
        )
        .await
    }

    pub(crate) async fn outbox_type_count(&self, event_type: &str) -> i64 {
        scalar(
            &self.ctx,
            &format!("SELECT count(*) AS n FROM outbox_events WHERE event_type = '{event_type}'"),
        )
        .await
    }

    pub(crate) async fn event_row(&self, event_pid: &str) -> EventModel {
        row(&self.ctx, event_pid).await
    }

    pub(crate) async fn assert_invariant(&self) {
        let mismatches = EventModel::registration_counter_mismatches(&self.ctx.db)
            .await
            .unwrap();
        assert!(
            mismatches.is_empty(),
            "19.3.1 counter mismatches: {mismatches:?}"
        );
        let report = AttendeeAppModel::reconcile_invariants(&self.ctx.db)
            .await
            .unwrap();
        assert!(report.is_clean(), "19.3.6 reconciliation dirty: {report:?}");
        assert_eq!(
            scalar(
                &self.ctx,
                "SELECT count(*) AS n FROM events e WHERE e.general_registered_count > e.capacity"
            )
            .await,
            0
        );
        let v110 = EventModel::reconcile_v110_invariants(&self.ctx.db)
            .await
            .unwrap();
        assert!(v110.is_clean(), "19.3.10 reconciliation dirty: {v110:?}");
    }

    pub(crate) async fn set_event(&self, event_id: i64, assignment: &str) {
        exec(
            &self.ctx,
            &format!("UPDATE events SET {assignment} WHERE id = {event_id}"),
        )
        .await;
    }
}

// ---------------------------------------------------------------------------------------------
// API-65
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn join_creates_waitlisted_row_without_touching_counter() {
    let w = world().await;
    let holders = w.users("hold", 2).await;
    let joiners = w.users("join", 2).await;
    let (pid, id) = w.event(2, &holders, &[]).await;

    let (part, app, event) = waitlist::join(&w.ctx, &joiners[0], &pid, VALID_REASON)
        .await
        .unwrap();
    assert_eq!(part.status, "waitlisted");
    assert_eq!(part.participation_type, "attendee");
    assert_eq!(app.source_type, "direct");
    assert!(app.source_speaker_submission_id.is_none());
    assert!(app.waitlisted_at.is_some());
    assert!(app.promoted_at.is_none());
    assert_eq!(app.reason, VALID_REASON);
    assert_eq!(event.registered_count, 2);
    assert_eq!(w.event_row(&pid).await.registered_count, 2);

    // exactly one waitlist.joined outbox row with the design dedupe key
    assert_eq!(
        w.outbox_count("waitlist.joined", &waitlist_joined_dedupe_key(app.id))
            .await,
        1
    );

    // double click: 409 already_waitlisted with the registration id, no second row, no mail
    let err = waitlist::join(&w.ctx, &joiners[0], &pid, VALID_REASON)
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        AppError::AlreadyWaitlisted { registration_id: Some(r) } if r == part.pid
    ));
    assert_eq!(w.outbox_type_count("waitlist.joined").await, 1);
    assert_eq!(
        scalar(
            &w.ctx,
            &format!(
                "SELECT count(*) AS n FROM event_participations WHERE event_id = {id} AND user_id = {}",
                joiners[0].id
            )
        )
        .await,
        1
    );

    // API-17 with an existing waitlisted row -> already_waitlisted
    let err = registrations::apply(&w.ctx, &joiners[0], &pid, VALID_REASON)
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        AppError::AlreadyWaitlisted { registration_id: Some(r) } if r == part.pid
    ));
    w.assert_invariant().await;
}

#[tokio::test]
#[serial]
async fn join_checks_in_d3_order() {
    let w = world().await;
    let users = w.users("u", 8).await;
    let (holder, pending_user, speaker, suspended, fresh) =
        (&users[0], &users[1], &users[2], &users[3], &users[4]);

    // Event with free seats and no waiting list -> event_not_full (guard comes last).
    let (open_pid, _) = w.event(5, &[], &[]).await;
    assert!(matches!(
        waitlist::join(&w.ctx, fresh, &open_pid, VALID_REASON)
            .await
            .unwrap_err(),
        AppError::EventNotFull
    ));

    // Full event.
    let (pid, id) = w.event(1, std::slice::from_ref(holder), &[]).await;

    // registered holder -> already_registered; pending applicant -> already_applied
    assert!(matches!(
        waitlist::join(&w.ctx, holder, &pid, VALID_REASON)
            .await
            .unwrap_err(),
        AppError::AlreadyRegistered { .. }
    ));
    exec(
        &w.ctx,
        &registration_insert_sql(id, pending_user.id, &[("status", "'pending'")]),
    )
    .await;
    exec(
        &w.ctx,
        &format!(
            "INSERT INTO attendee_applications (pid, participation_id, participation_type, reason, submitted_at)              SELECT gen_random_uuid(), p.id, 'attendee', 'Lý do đủ dài để hợp lệ', p.registered_at              FROM event_participations p WHERE p.event_id = {id} AND p.user_id = {}",
            pending_user.id
        ),
    )
    .await;
    assert!(matches!(
        waitlist::join(&w.ctx, pending_user, &pid, VALID_REASON)
            .await
            .unwrap_err(),
        AppError::AlreadyApplied { .. }
    ));
    // pending speaker -> participation_conflict
    exec(
        &w.ctx,
        &registration_insert_sql(
            id,
            speaker.id,
            &[("participation_type", "'speaker'"), ("status", "'pending'")],
        ),
    )
    .await;
    assert!(matches!(
        waitlist::join(&w.ctx, speaker, &pid, VALID_REASON)
            .await
            .unwrap_err(),
        AppError::ParticipationConflict { .. }
    ));

    // suspended actor, bad reason
    w.suspend(suspended).await;
    let mut suspended_actor = suspended.clone();
    suspended_actor.status = AccountStatus::Suspended;
    assert!(matches!(
        waitlist::join(&w.ctx, &suspended_actor, &pid, VALID_REASON)
            .await
            .unwrap_err(),
        AppError::AccountSuspended
    ));
    assert!(matches!(
        waitlist::join(&w.ctx, fresh, &pid, "short")
            .await
            .unwrap_err(),
        AppError::ValidationFailed(_)
    ));
    // unknown / malformed event ids
    assert!(matches!(
        waitlist::join(
            &w.ctx,
            fresh,
            &uuid::Uuid::new_v4().to_string(),
            VALID_REASON
        )
        .await
        .unwrap_err(),
        AppError::NotFound
    ));
    assert!(matches!(
        waitlist::join(&w.ctx, fresh, "not-a-uuid", VALID_REASON)
            .await
            .unwrap_err(),
        AppError::NotFound
    ));

    // draft -> 404, cancelled / completed -> event_not_open_for_registration
    for (status, expected_reason) in [
        ("cancelled", Some("cancelled")),
        ("completed", Some("completed")),
        ("draft", None),
    ] {
        let ev = insert_event(&w.ctx, w.admin.id, status, &[("capacity", "1")]).await;
        let res = waitlist::join(&w.ctx, fresh, &ev, VALID_REASON).await;
        match expected_reason {
            Some(r) => assert!(
                matches!(
                    res,
                    Err(AppError::EventNotOpenForRegistration { reason }) if reason == r
                ),
                "{status}: {res:?}"
            ),
            None => assert!(matches!(res, Err(AppError::NotFound)), "{status}: {res:?}"),
        }
    }

    // Registration window closed: no grandfathering for a direct join.
    w.set_event(id, "registration_closes_at = now() - interval '1 minute'")
        .await;
    assert!(matches!(
        waitlist::join(&w.ctx, fresh, &pid, VALID_REASON)
            .await
            .unwrap_err(),
        AppError::EventNotOpenForRegistration {
            reason: "registration_closed"
        }
    ));
    w.set_event(id, "registration_closes_at = NULL").await;

    // Success once every precondition holds.
    w.join(fresh, &pid).await;
    w.assert_invariant().await;
}

#[tokio::test]
#[serial]
async fn join_application_limit_counts_every_attendee_row_including_waitlisted() {
    let w = world().await;
    let holders = w.users("hold", 1).await;
    let user = &w.users("lim", 1).await[0];
    let (pid, _) = w.event(1, &holders, &[]).await;

    // max_applications_per_event = 5 in test.yaml: join + leave five times.
    for _ in 0..5 {
        let reg = w.join(user, &pid).await;
        registrations::cancel(&w.ctx, user, &reg).await.unwrap();
        assert_eq!(w.status_of(&reg).await, "cancelled");
    }
    let err = waitlist::join(&w.ctx, user, &pid, VALID_REASON)
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        AppError::ApplicationLimitReached { limit: 5 }
    ));
    w.assert_invariant().await;
}

// ---------------------------------------------------------------------------------------------
// API-17 Bypass Guard
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn apply_bypass_guard_and_waitlist_available() {
    let w = world().await;
    let holders = w.users("hold", 1).await;
    let others = w.users("oth", 4).await;
    let (pid, id) = w.event(1, &holders, &[]).await;

    // Full event, empty waiting list: event_full with waitlist_available = true (window is open).
    let err = registrations::apply(&w.ctx, &others[0], &pid, VALID_REASON)
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        AppError::EventFull {
            capacity: Some(1),
            waitlist_available: Some(true)
        }
    ));

    // A waitlisted entry exists, then a seat appears (capacity raised by SQL, no promotion):
    // direct applications must not overtake the list.
    let waiting = w.join(&others[1], &pid).await;
    w.set_event(id, "capacity = 3").await;
    let err = registrations::apply(&w.ctx, &others[0], &pid, VALID_REASON)
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        AppError::EventFull {
            waitlist_available: Some(true),
            ..
        }
    ));
    // ... but a suspended-only waiting list does not block (not eligible).
    w.suspend(&others[1]).await;
    assert_eq!(
        waitlist::eligible_waitlist_count(&w.ctx.db, id)
            .await
            .unwrap(),
        0
    );
    let (part, _, _) = registrations::apply(&w.ctx, &others[0], &pid, VALID_REASON)
        .await
        .unwrap();
    assert_eq!(part.status, "pending");
    // the suspended entry is untouched
    assert_eq!(w.status_of(&waiting).await, "waitlisted");

    // API-65 is the mirror image: not allowed while a seat is free and nobody is eligible.
    assert!(matches!(
        waitlist::join(&w.ctx, &others[2], &pid, VALID_REASON)
            .await
            .unwrap_err(),
        AppError::EventNotFull
    ));
    w.unsuspend(&others[1]).await;
    // eligible entry again -> joins are accepted even with a free seat
    w.join(&others[2], &pid).await;

    // waitlist_available (D9)
    let event = w.event_row(&pid).await;
    assert!(waitlist::waitlist_available(&w.ctx.db, &event)
        .await
        .unwrap());
    w.set_event(id, "registration_closes_at = now() - interval '1 minute'")
        .await;
    let event = w.event_row(&pid).await;
    assert!(!waitlist::waitlist_available(&w.ctx.db, &event)
        .await
        .unwrap());
    w.set_event(id, "registration_closes_at = NULL").await;
    let (empty_pid, _) = w.event(5, &[], &[]).await;
    let empty = w.event_row(&empty_pid).await;
    assert!(!waitlist::waitlist_available(&w.ctx.db, &empty)
        .await
        .unwrap());
    w.assert_invariant().await;
}

// ---------------------------------------------------------------------------------------------
// T9 leave, effective status, FIFO position (D7)
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn leaving_the_waitlist_never_promotes_and_closes_at_start() {
    let w = world().await;
    let holders = w.users("hold", 1).await;
    let joiners = w.users("join", 3).await;
    let (pid, id) = w.event(1, &holders, &[]).await;
    let regs = w.join_all(&joiners, &pid).await;

    let (part, app, event) = registrations::cancel_with_application(&w.ctx, &joiners[0], &regs[0])
        .await
        .unwrap();
    assert_eq!(part.status, "cancelled");
    assert!(part.cancelled_at.is_some());
    assert!(app.is_some());
    assert_eq!(event.registered_count, 1);
    assert_eq!(w.status_of(&regs[1]).await, "waitlisted");
    assert_eq!(w.outbox_type_count("waitlist.promoted").await, 0);

    // idempotent repeat
    let (again, _, _) = registrations::cancel_with_application(&w.ctx, &joiners[0], &regs[0])
        .await
        .unwrap();
    assert_eq!(again.status, "cancelled");

    // positions shift for the others
    let second = registrations::get_mine_with_application(&w.ctx, &joiners[1], &regs[1])
        .await
        .unwrap();
    assert_eq!(second.waitlist_position, Some(1));
    let third = registrations::get_mine_with_application(&w.ctx, &joiners[2], &regs[2])
        .await
        .unwrap();
    assert_eq!(third.waitlist_position, Some(2));
    let cancelled = registrations::get_mine_with_application(&w.ctx, &joiners[0], &regs[0])
        .await
        .unwrap();
    assert_eq!(cancelled.waitlist_position, None);

    // Leaving is only possible before the event starts.
    w.set_event(
        id,
        "starts_at = now() - interval '1 minute', registration_closes_at = NULL",
    )
    .await;
    let err = registrations::cancel(&w.ctx, &joiners[1], &regs[1])
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::WithdrawalWindowClosed));
    assert_eq!(w.status_of(&regs[1]).await, "waitlisted");
    // position is not reported once the event started
    let started = registrations::get_mine_with_application(&w.ctx, &joiners[1], &regs[1])
        .await
        .unwrap();
    assert_eq!(started.waitlist_position, None);
    w.assert_invariant().await;
}

#[tokio::test]
#[serial]
async fn position_ignores_suspended_and_non_applicable_rows() {
    let w = world().await;
    let holders = w.users("hold", 1).await;
    let joiners = w.users("join", 3).await;
    let (pid, id) = w.event(1, &holders, &[]).await;
    let regs = w.join_all(&joiners, &pid).await;
    let parts: Vec<_> = {
        let mut v = Vec::new();
        for r in &regs {
            v.push(
                registrations::get_mine_with_application(&w.ctx, &joiners[v.len()], r)
                    .await
                    .unwrap(),
            );
        }
        v
    };
    for (i, p) in parts.iter().enumerate() {
        assert_eq!(
            waitlist::waitlist_position(&w.ctx.db, &p.participation)
                .await
                .unwrap(),
            Some(i64::try_from(i + 1).unwrap())
        );
    }
    // a suspended entry has no position and is skipped when counting the others
    w.suspend(&joiners[0]).await;
    assert_eq!(
        waitlist::waitlist_position(&w.ctx.db, &parts[0].participation)
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        waitlist::waitlist_position(&w.ctx.db, &parts[1].participation)
            .await
            .unwrap(),
        Some(1)
    );
    // non-waitlisted rows never have one
    let holder_reg = scalar(
        &w.ctx,
        &format!(
            "SELECT id AS n FROM event_participations WHERE event_id = {id} AND user_id = {}",
            holders[0].id
        ),
    )
    .await;
    let holder_part =
        event_platform::models::_entities::event_participations::Entity::find_by_id(holder_reg)
            .one(&w.ctx.db)
            .await
            .unwrap()
            .unwrap();
    assert_eq!(
        waitlist::waitlist_position(&w.ctx.db, &holder_part)
            .await
            .unwrap(),
        None
    );
    w.assert_invariant().await;
}

// ---------------------------------------------------------------------------------------------
// D1 auto-promotion
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn auto_promotion_after_t5_t4_t3_follows_fifo() {
    let w = world().await;
    let holders = w.users("hold", 2).await;
    let joiners = w.users("join", 3).await;
    let (pid, id) = w.event(2, &holders, &[]).await;
    let regs = w.join_all(&joiners, &pid).await;

    // T5: a registered attendee cancels -> slots = 2 - 1 - 0 = 1 -> head of FIFO is promoted.
    let holder_reg = scalar(
        &w.ctx,
        &format!(
            "SELECT id AS n FROM event_participations WHERE event_id = {id} AND user_id = {}",
            holders[0].id
        ),
    )
    .await;
    let holder_pid: String = w
        .ctx
        .db
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            format!("SELECT pid::text AS pid FROM event_participations WHERE id = {holder_reg}"),
        ))
        .await
        .unwrap()
        .unwrap()
        .try_get("", "pid")
        .unwrap();
    registrations::cancel(&w.ctx, &holders[0], &holder_pid)
        .await
        .unwrap();
    assert_eq!(w.event_row(&pid).await.registered_count, 1);
    assert_eq!(w.status_of(&regs[0]).await, "pending");
    assert_eq!(w.status_of(&regs[1]).await, "waitlisted");
    assert_eq!(w.status_of(&regs[2]).await, "waitlisted");
    let promoted = w.app_of(&regs[0]).await;
    assert!(promoted.promoted_at.is_some());
    assert!(promoted.promoted_by.is_none());
    assert!(promoted.promotion_override_reason.is_none());
    assert!(promoted.reviewed_at.is_none());
    assert_eq!(
        w.outbox_count(
            "waitlist.promoted",
            &waitlist_promoted_dedupe_key(promoted.id)
        )
        .await,
        1
    );
    let payload = w
        .ctx
        .db
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            format!(
                "SELECT payload->>'promoted_mode' AS mode FROM outbox_events WHERE dedupe_key = '{}'",
                waitlist_promoted_dedupe_key(promoted.id)
            ),
        ))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(payload.try_get::<String>("", "mode").unwrap(), "auto_fifo");

    // T4: the promoted (pending) applicant withdraws -> slot frees again -> next in FIFO.
    registrations::cancel(&w.ctx, &joiners[0], &regs[0])
        .await
        .unwrap();
    assert_eq!(w.status_of(&regs[0]).await, "cancelled");
    assert_eq!(w.status_of(&regs[1]).await, "pending");
    assert_eq!(w.status_of(&regs[2]).await, "waitlisted");

    // T3: admin rejects the promoted applicant -> next in FIFO.
    registrations::reject(&w.ctx, &w.admin_actor, &regs[1], "Không phù hợp")
        .await
        .unwrap();
    assert_eq!(w.status_of(&regs[1]).await, "rejected");
    assert_eq!(w.status_of(&regs[2]).await, "pending");
    assert_eq!(w.outbox_type_count("waitlist.promoted").await, 3);
    // every promoted row notified exactly once
    for reg in [&regs[0], &regs[1], &regs[2]] {
        let app = w.app_of(reg).await;
        assert_eq!(
            w.outbox_count("waitlist.promoted", &waitlist_promoted_dedupe_key(app.id))
                .await,
            1
        );
    }
    // promotion never touches the counter: only the T5 decrement happened.
    assert_eq!(w.event_row(&pid).await.registered_count, 1);
    w.assert_invariant().await;
}

#[tokio::test]
#[serial]
async fn auto_promotion_skips_suspended_and_keeps_their_place() {
    let w = world().await;
    let holders = w.users("hold", 1).await;
    let joiners = w.users("join", 2).await;
    let (pid, _) = w.event(1, &holders, &[]).await;
    let regs = w.join_all(&joiners, &pid).await;
    w.suspend(&joiners[0]).await;

    let holder_pid = w_registered_pid(&w, &holders[0], &pid).await;
    registrations::cancel(&w.ctx, &holders[0], &holder_pid)
        .await
        .unwrap();
    // suspended head is skipped; the next active one gets the only slot
    assert_eq!(w.status_of(&regs[0]).await, "waitlisted");
    assert_eq!(w.status_of(&regs[1]).await, "pending");

    // the suspended user keeps the original FIFO place: once reactivated and a slot opens, they go first
    w.unsuspend(&joiners[0]).await;
    registrations::cancel(&w.ctx, &joiners[1], &regs[1])
        .await
        .unwrap();
    assert_eq!(w.status_of(&regs[0]).await, "pending");
    w.assert_invariant().await;
}

async fn w_registered_pid(w: &World, user: &Actor, event_pid: &str) -> String {
    let event = w.event_row(event_pid).await;
    w.ctx
        .db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT pid::text AS pid FROM event_participations \
             WHERE event_id = $1 AND user_id = $2 ORDER BY id DESC LIMIT 1",
            [event.id.into(), user.id.into()],
        ))
        .await
        .unwrap()
        .expect("participation")
        .try_get("", "pid")
        .unwrap()
}

#[tokio::test]
#[serial]
async fn auto_promotion_on_capacity_increase_uses_slot_formula() {
    let w = world().await;
    let holders = w.users("hold", 1).await;
    let joiners = w.users("join", 3).await;
    let (pid, id) = w.event(1, &holders, &[]).await;
    let regs = w.join_all(&joiners, &pid).await;

    // capacity 1 -> 2: slots = 2 - 1 - 0 = 1
    events::update(
        &w.ctx,
        &w.admin_actor,
        &pid,
        EventPatch {
            capacity: Some(2),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(w.status_of(&regs[0]).await, "pending");
    assert_eq!(w.status_of(&regs[1]).await, "waitlisted");

    // a no-op update (or one that adds no slot) promotes nobody: slots = 2 - 1 - 1 = 0
    events::update(
        &w.ctx,
        &w.admin_actor,
        &pid,
        EventPatch {
            title: Some("Renamed".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(w.status_of(&regs[1]).await, "waitlisted");

    // capacity 2 -> 4: slots = 4 - 1 - 1 = 2 -> both remaining entries, in FIFO order
    events::update(
        &w.ctx,
        &w.admin_actor,
        &pid,
        EventPatch {
            capacity: Some(4),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(w.status_of(&regs[1]).await, "pending");
    assert_eq!(w.status_of(&regs[2]).await, "pending");
    assert_eq!(w.outbox_type_count("waitlist.promoted").await, 3);
    assert_eq!(w.event_row(&pid).await.registered_count, 1);
    // promoted rows are not seats: counter only changes through approval
    assert_eq!(
        scalar(
            &w.ctx,
            &format!(
                "SELECT count(*) AS n FROM event_participations WHERE event_id = {id} AND status = 'registered'"
            )
        )
        .await,
        1
    );
    w.assert_invariant().await;
}

#[tokio::test]
#[serial]
async fn draft_event_update_never_promotes() {
    let w = world().await;
    let ev = insert_event(&w.ctx, w.admin.id, "draft", &[("capacity", "1")]).await;
    events::update(
        &w.ctx,
        &w.admin_actor,
        &ev,
        EventPatch {
            capacity: Some(5),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(w.outbox_type_count("waitlist.promoted").await, 0);
}

// ---------------------------------------------------------------------------------------------
// API-67
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn promote_one_enforces_fifo_override_idempotency_and_self_guard() {
    let w = world().await;
    let holders = w.users("hold", 1).await;
    let joiners = w.users("join", 4).await;
    let others = w.admins("adm", 1).await;
    let (pid, id) = w.event(1, &holders, &[]).await;
    let regs = w.join_all(&joiners, &pid).await;
    // an admin on the waiting list (other admin joins last)
    let admin2_reg = w.join(&others[0], &pid).await;

    // FIFO violation reports the head of the line
    let head_pid = uuid::Uuid::parse_str(&regs[0]).unwrap();
    let err = waitlist::promote(&w.ctx, &w.admin_actor, &regs[1], false, None)
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        AppError::WaitlistFifoViolation { head_registration_id: Some(h) } if h == head_pid
    ));
    assert_eq!(w.status_of(&regs[1]).await, "waitlisted");

    // override needs a reason (400), then works and records the audit trail
    assert!(matches!(
        waitlist::promote(&w.ctx, &w.admin_actor, &regs[1], true, None)
            .await
            .unwrap_err(),
        AppError::ValidationFailed(_)
    ));
    assert!(matches!(
        waitlist::promote(&w.ctx, &w.admin_actor, &regs[1], true, Some("   "))
            .await
            .unwrap_err(),
        AppError::ValidationFailed(_)
    ));
    assert!(matches!(
        waitlist::promote(
            &w.ctx,
            &w.admin_actor,
            &regs[1],
            true,
            Some(&"x".repeat(501))
        )
        .await
        .unwrap_err(),
        AppError::ValidationFailed(_)
    ));
    let row = waitlist::promote(
        &w.ctx,
        &w.admin_actor,
        &regs[1],
        true,
        Some("  Khách mời đặc biệt  "),
    )
    .await
    .unwrap();
    assert_eq!(row.participation.status, "pending");
    let app = row.application.unwrap();
    assert!(app.promoted_at.is_some());
    assert_eq!(app.promoted_by, Some(w.admin.id));
    assert_eq!(
        app.promotion_override_reason.as_deref(),
        Some("Khách mời đặc biệt")
    );
    assert_eq!(row.promoted_by_user.unwrap().id, w.admin.id);
    assert_eq!(
        w.outbox_count("waitlist.promoted", &waitlist_promoted_dedupe_key(app.id))
            .await,
        1
    );
    let mode: String = w
        .ctx
        .db
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            format!(
                "SELECT payload->>'promoted_mode' AS mode, payload::text AS body FROM outbox_events WHERE dedupe_key = '{}'",
                waitlist_promoted_dedupe_key(app.id)
            ),
        ))
        .await
        .unwrap()
        .unwrap()
        .try_get("", "mode")
        .unwrap();
    assert_eq!(mode, "admin_override");
    let body: String = w
        .ctx
        .db
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            format!(
                "SELECT payload::text AS body FROM outbox_events WHERE dedupe_key = '{}'",
                waitlist_promoted_dedupe_key(app.id)
            ),
        ))
        .await
        .unwrap()
        .unwrap()
        .try_get("", "body")
        .unwrap();
    assert!(
        !body.contains("Khách mời"),
        "override reason leaked: {body}"
    );

    // idempotent: second call is a 200 without a second outbox row or audit overwrite
    let again = waitlist::promote(&w.ctx, &w.admin_actor, &regs[1], false, None)
        .await
        .unwrap();
    assert_eq!(again.participation.status, "pending");
    assert_eq!(
        again.application.as_ref().unwrap().promoted_at,
        app.promoted_at
    );
    assert_eq!(
        again
            .application
            .as_ref()
            .unwrap()
            .promotion_override_reason
            .as_deref(),
        Some("Khách mời đặc biệt")
    );
    assert_eq!(w.outbox_type_count("waitlist.promoted").await, 1);

    // head of the line promotes without override (admin_fifo); override_reason is ignored
    let head = waitlist::promote(&w.ctx, &w.admin_actor, &regs[0], false, Some("ignored"))
        .await
        .unwrap();
    let head_app = head.application.unwrap();
    assert_eq!(head_app.promoted_by, Some(w.admin.id));
    assert!(head_app.promotion_override_reason.is_none());
    let head_mode: String = w
        .ctx
        .db
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            format!(
                "SELECT payload->>'promoted_mode' AS mode FROM outbox_events WHERE dedupe_key = '{}'",
                waitlist_promoted_dedupe_key(head_app.id)
            ),
        ))
        .await
        .unwrap()
        .unwrap()
        .try_get("", "mode")
        .unwrap();
    assert_eq!(head_mode, "admin_fifo");

    // self-promotion guard: 403 before status checks, regardless of override_fifo
    for override_fifo in [false, true] {
        let res = waitlist::promote(&w.ctx, &others[0], &admin2_reg, override_fifo, Some("self"))
            .await
            .map(|_| ());
        assert!(
            matches!(res, Err(AppError::Forbidden)),
            "self promotion must be forbidden (override_fifo={override_fifo}): {res:?}"
        );
    }
    assert_eq!(w.status_of(&admin2_reg).await, "waitlisted");

    // non-waitlisted target -> registration_not_waitlisted
    let holder_pid = w_registered_pid(&w, &holders[0], &pid).await;
    let err = waitlist::promote(&w.ctx, &w.admin_actor, &holder_pid, true, Some("x"))
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        AppError::RegistrationNotWaitlisted { status: Some(ref s) } if s == "registered"
    ));
    // unknown id -> 404
    assert!(matches!(
        waitlist::promote(
            &w.ctx,
            &w.admin_actor,
            &uuid::Uuid::new_v4().to_string(),
            false,
            None
        )
        .await
        .unwrap_err(),
        AppError::NotFound
    ));
    // a plain user is forbidden
    assert!(matches!(
        waitlist::promote(&w.ctx, &joiners[2], &regs[2], false, None)
            .await
            .unwrap_err(),
        AppError::Forbidden
    ));

    // suspended applicant -> applicant_not_active
    w.suspend(&joiners[2]).await;
    assert!(matches!(
        waitlist::promote(&w.ctx, &w.admin_actor, &regs[2], true, Some("x"))
            .await
            .unwrap_err(),
        AppError::ApplicantNotActive
    ));
    w.unsuspend(&joiners[2]).await;

    // started event -> event_not_open_for_registration
    w.set_event(
        id,
        "starts_at = now() - interval '1 minute', registration_closes_at = NULL",
    )
    .await;
    assert!(matches!(
        waitlist::promote(&w.ctx, &w.admin_actor, &regs[2], true, Some("x"))
            .await
            .unwrap_err(),
        AppError::EventNotOpenForRegistration { reason: "started" }
    ));
    w.assert_invariant().await;
}

#[tokio::test]
#[serial]
async fn approving_a_promoted_row_increments_registered_count_once() {
    let w = world().await;
    let holders = w.users("hold", 1).await;
    let joiner = &w.users("join", 1).await[0];
    let (pid, id) = w.event(2, &holders, &[]).await;
    // make the waitlist reachable: full first, then a seat appears (SQL, no promotion)
    w.set_event(id, "capacity = 1").await;
    let reg = w.join(joiner, &pid).await;
    w.set_event(id, "capacity = 2").await;

    let row = waitlist::promote(&w.ctx, &w.admin_actor, &reg, false, None)
        .await
        .unwrap();
    assert_eq!(row.participation.status, "pending");
    assert_eq!(w.event_row(&pid).await.registered_count, 1);

    let outcome = registrations::approve(&w.ctx, &w.admin_actor, &reg, None)
        .await
        .unwrap();
    assert!(outcome.transitioned);
    assert_eq!(outcome.participation.status, "registered");
    assert_eq!(w.event_row(&pid).await.registered_count, 2);
    // repeated approval is idempotent: no second increment
    let repeat = registrations::approve(&w.ctx, &w.admin_actor, &reg, None)
        .await
        .unwrap();
    assert!(!repeat.transitioned);
    assert_eq!(w.event_row(&pid).await.registered_count, 2);
    // promotion trail is preserved after approval
    assert!(w.app_of(&reg).await.promoted_at.is_some());
    w.assert_invariant().await;
}

// ---------------------------------------------------------------------------------------------
// API-68
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn promote_next_validates_count_and_promotes_in_fifo_order() {
    let w = world().await;
    let holders = w.users("hold", 1).await;
    let joiners = w.users("join", 4).await;
    let (pid, id) = w.event(1, &holders, &[]).await;
    let regs = w.join_all(&joiners, &pid).await;

    for bad in [0_i64, -1, 51, 1000] {
        let err = waitlist::promote_next(&w.ctx, &w.admin_actor, &pid, Some(bad), true)
            .await
            .unwrap_err();
        assert!(matches!(err, AppError::ValidationFailed(_)), "count {bad}");
    }
    // Without confirm_over_capacity on a 0-open-slot event, v1.10 requires confirmation:
    assert!(matches!(
        waitlist::promote_next(&w.ctx, &w.admin_actor, &pid, Some(1), false)
            .await
            .unwrap_err(),
        AppError::OverCapacityConfirmationRequired { .. }
    ));
    assert!(matches!(
        waitlist::promote_next(&w.ctx, &w.admin_actor, &pid, Some(1), true)
            .await
            .map(|o| o.promoted.len()),
        Ok(1)
    ));
    // default count = 1 -> the next head; suspended users are skipped
    w.suspend(&joiners[1]).await;
    let out = waitlist::promote_next(&w.ctx, &w.admin_actor, &pid, None, true)
        .await
        .unwrap();
    assert_eq!(out.requested_count, 1);
    assert_eq!(out.promoted.len(), 1);
    assert_eq!(out.promoted[0].registration_pid.to_string(), regs[2]);
    assert_eq!(out.promoted[0].user_pid, joiners[2].pid);
    assert_eq!(out.remaining_eligible_waitlist_count, 1);
    assert_eq!(w.status_of(&regs[0]).await, "pending");
    assert_eq!(w.status_of(&regs[1]).await, "waitlisted");
    assert_eq!(w.status_of(&regs[2]).await, "pending");
    let app = w.app_of(&regs[0]).await;
    assert_eq!(app.promoted_by, Some(w.admin.id));
    assert!(app.promotion_override_reason.is_none());
    assert_eq!(
        w.outbox_count("waitlist.promoted", &waitlist_promoted_dedupe_key(app.id))
            .await,
        1
    );

    // count larger than the eligible queue promotes what exists; an empty queue is a 200
    let out = waitlist::promote_next(&w.ctx, &w.admin_actor, &pid, Some(5), true)
        .await
        .unwrap();
    assert_eq!(out.requested_count, 5);
    assert_eq!(out.promoted.len(), 1);
    assert_eq!(out.promoted[0].registration_pid.to_string(), regs[3]);
    assert_eq!(out.remaining_eligible_waitlist_count, 0);
    let out = waitlist::promote_next(&w.ctx, &w.admin_actor, &pid, Some(5), false)
        .await
        .unwrap();
    assert!(out.promoted.is_empty());
    assert_eq!(out.remaining_eligible_waitlist_count, 0);
    assert_eq!(w.outbox_type_count("waitlist.promoted").await, 3);
    // admin promotion is not limited by free seats: registered_count is untouched
    assert_eq!(w.event_row(&pid).await.registered_count, 1);

    // event state
    assert!(matches!(
        waitlist::promote_next(
            &w.ctx,
            &w.admin_actor,
            &uuid::Uuid::new_v4().to_string(),
            None,
            false,
        )
        .await
        .unwrap_err(),
        AppError::NotFound
    ));
    w.set_event(
        id,
        "starts_at = now() - interval '1 minute', registration_closes_at = NULL",
    )
    .await;
    assert!(matches!(
        waitlist::promote_next(&w.ctx, &w.admin_actor, &pid, None, false)
            .await
            .unwrap_err(),
        AppError::EventNotOpenForRegistration { reason: "started" }
    ));
    // non-admins are forbidden
    assert!(matches!(
        waitlist::promote_next(&w.ctx, &joiners[0], &pid, None, false)
            .await
            .unwrap_err(),
        AppError::Forbidden
    ));
    w.assert_invariant().await;
}

#[tokio::test]
#[serial]
async fn promote_next_refuses_the_whole_request_when_own_row_is_selected() {
    let w = world().await;
    let holders = w.users("hold", 1).await;
    let admins = w.admins("adm", 1).await;
    let joiners = w.users("join", 2).await;
    let (pid, _) = w.event(1, &holders, &[]).await;
    // the admin joins first, then two users
    let own = w.join(&admins[0], &pid).await;
    let regs = w.join_all(&joiners, &pid).await;

    // count = 1 selects the admin's own row -> forbidden, nothing changed
    let err = waitlist::promote_next(&w.ctx, &admins[0], &pid, Some(1), true)
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::Forbidden));
    assert_eq!(w.status_of(&own).await, "waitlisted");
    assert_eq!(w.status_of(&regs[0]).await, "waitlisted");
    assert_eq!(w.outbox_type_count("waitlist.promoted").await, 0);

    // a different admin is fine
    let out = waitlist::promote_next(&w.ctx, &w.admin_actor, &pid, Some(1), true)
        .await
        .unwrap();
    assert_eq!(out.promoted.len(), 1);
    assert_eq!(out.promoted[0].registration_pid.to_string(), own);
    // now the admin's row is pending, count = 2 does not include it -> allowed
    let out = waitlist::promote_next(&w.ctx, &admins[0], &pid, Some(2), true)
        .await
        .unwrap();
    assert_eq!(out.promoted.len(), 2);
    w.assert_invariant().await;
}

// ---------------------------------------------------------------------------------------------
// API-69
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn reject_waitlisted_entry_is_idempotent_and_never_promotes() {
    let w = world().await;
    let holders = w.users("hold", 1).await;
    let joiners = w.users("join", 3).await;
    let admins = w.admins("adm", 1).await;
    let (pid, id) = w.event(2, &holders, &[]).await;
    w.set_event(id, "capacity = 1").await;
    let regs = w.join_all(&joiners, &pid).await;
    let admin_reg = w.join(&admins[0], &pid).await;
    // a seat appears (SQL): reject must not trigger promotion
    w.set_event(id, "capacity = 2").await;

    // validation
    assert!(matches!(
        waitlist::reject(&w.ctx, &w.admin_actor, &regs[0], "   ")
            .await
            .unwrap_err(),
        AppError::ValidationFailed(_)
    ));
    assert!(matches!(
        waitlist::reject(&w.ctx, &w.admin_actor, &regs[0], &"x".repeat(1001))
            .await
            .unwrap_err(),
        AppError::ValidationFailed(_)
    ));
    // self-reject guard
    assert!(matches!(
        waitlist::reject(&w.ctx, &admins[0], &admin_reg, "tự từ chối")
            .await
            .unwrap_err(),
        AppError::Forbidden
    ));
    assert_eq!(w.status_of(&admin_reg).await, "waitlisted");
    // non-admin
    assert!(matches!(
        waitlist::reject(&w.ctx, &joiners[1], &regs[0], "note")
            .await
            .unwrap_err(),
        AppError::Forbidden
    ));

    let row = waitlist::reject(&w.ctx, &w.admin_actor, &regs[0], "  Đóng đơn chờ  ")
        .await
        .unwrap();
    assert_eq!(row.participation.status, "rejected");
    let app = row.application.unwrap();
    assert_eq!(app.reviewed_by, Some(w.admin.id));
    assert!(app.reviewed_at.is_some());
    assert_eq!(app.review_note.as_deref(), Some("Đóng đơn chờ"));
    assert_eq!(
        w.outbox_count(
            "attendee_application.reviewed",
            &attendee_application_reviewed_dedupe_key(app.id, "rejected")
        )
        .await,
        1
    );
    // no promotion, registered_count untouched
    assert_eq!(w.status_of(&regs[1]).await, "waitlisted");
    assert_eq!(w.outbox_type_count("waitlist.promoted").await, 0);
    assert_eq!(w.event_row(&pid).await.registered_count, 1);

    // idempotent: note and reviewer preserved, no second outbox row
    let again = waitlist::reject(&w.ctx, &w.admin_actor, &regs[0], "Ghi chú khác")
        .await
        .unwrap();
    assert_eq!(again.participation.status, "rejected");
    assert_eq!(
        again.application.unwrap().review_note.as_deref(),
        Some("Đóng đơn chờ")
    );
    assert_eq!(
        w.outbox_type_count("attendee_application.reviewed").await,
        1
    );

    // registered row -> registration_not_waitlisted
    let holder_pid = w_registered_pid(&w, &holders[0], &pid).await;
    assert!(matches!(
        waitlist::reject(&w.ctx, &w.admin_actor, &holder_pid, "note")
            .await
            .unwrap_err(),
        AppError::RegistrationNotWaitlisted { .. }
    ));

    // allowed after starts_at while the event is published ...
    w.set_event(
        id,
        "starts_at = now() - interval '1 minute', registration_closes_at = NULL",
    )
    .await;
    let late = waitlist::reject(&w.ctx, &w.admin_actor, &regs[1], "Quá giờ")
        .await
        .unwrap();
    assert_eq!(late.participation.status, "rejected");
    // ... but not once the event is cancelled
    w.set_event(
        id,
        "status = 'cancelled', cancelled_at = now(), cancellation_reason = 'x'",
    )
    .await;
    assert!(matches!(
        waitlist::reject(&w.ctx, &w.admin_actor, &regs[2], "note")
            .await
            .unwrap_err(),
        AppError::EventNotOpenForRegistration {
            reason: "cancelled"
        }
    ));
    w.assert_invariant().await;
}

// ---------------------------------------------------------------------------------------------
// API-66
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn admin_list_filters_sorts_and_derives_fields() {
    let w = world().await;
    let holders = w.users("hold", 1).await;
    let joiners = w.users("join", 3).await;
    let admins = w.admins("adm", 1).await;
    let (pid, id) = w
        .event(1, &holders, &[("title", "'Alpha_100% workshop'")])
        .await;
    let (pid2, _) = w.event(1, &holders, &[("title", "'Beta session'")]).await;
    let regs = w.join_all(&joiners, &pid).await;
    let other_reg = w.join(&joiners[0], &pid2).await;
    let admin_reg = w.join(&admins[0], &pid).await;
    w.suspend(&joiners[1]).await;

    // plain users cannot list
    assert!(matches!(
        waitlist::admin_list(&w.ctx, &joiners[0], WaitlistFilter::default(), &page())
            .await
            .unwrap_err(),
        AppError::Forbidden
    ));

    let filter = WaitlistFilter::parse(Some(&pid), None, None, None, None, None).unwrap();
    let res = waitlist::admin_list(&w.ctx, &w.admin_actor, filter, &page())
        .await
        .unwrap();
    assert_eq!(res.meta.total_items, 4);
    let ids: Vec<String> = res
        .page
        .iter()
        .map(|r| r.participation.pid.to_string())
        .collect();
    assert_eq!(
        ids,
        vec![
            regs[0].clone(),
            regs[1].clone(),
            regs[2].clone(),
            admin_reg.clone()
        ]
    );
    let positions: Vec<Option<i64>> = res.page.iter().map(|r| r.fifo_position).collect();
    // suspended second entry has no position and is not counted
    assert_eq!(positions, vec![Some(1), None, Some(2), Some(3)]);
    let first = &res.page[0];
    assert_eq!(first.effective_status, "waitlisted");
    assert!(first.is_eligible_for_auto_promote);
    assert!(first.can_promote_fifo);
    assert!(first.can_promote_with_override);
    assert_eq!(first.seats_remaining, 0);
    assert_eq!(first.active_pending_count, 0);
    assert_eq!(first.event.capacity, 1);
    assert_eq!(first.event.registered_count, 1);
    assert!(first.source_submission_pid.is_none());
    assert_eq!(first.applicant.id, joiners[0].id);
    assert_eq!(first.application.as_ref().unwrap().source_type, "direct");
    let suspended = &res.page[1];
    assert!(!suspended.is_eligible_for_auto_promote);
    assert!(!suspended.can_promote_fifo);
    assert!(!suspended.can_promote_with_override);
    // not the head -> override only
    assert!(!res.page[2].can_promote_fifo);
    assert!(res.page[2].can_promote_with_override);
    // the row of another admin can be promoted by this admin, but never by its owner
    let own = &res.page[3];
    assert!(own.can_promote_with_override && !own.can_promote_fifo);
    let as_owner = waitlist::admin_list(
        &w.ctx,
        &admins[0],
        WaitlistFilter::parse(Some(&pid), None, None, None, None, None).unwrap(),
        &page(),
    )
    .await
    .unwrap();
    let own_row = as_owner
        .page
        .iter()
        .find(|r| r.participation.pid.to_string() == admin_reg)
        .unwrap();
    assert!(!own_row.can_promote_fifo && !own_row.can_promote_with_override);

    // newest first
    let filter =
        WaitlistFilter::parse(Some(&pid), None, None, None, None, Some("-waitlisted_at")).unwrap();
    let res = waitlist::admin_list(&w.ctx, &w.admin_actor, filter, &page())
        .await
        .unwrap();
    assert_eq!(res.page[0].participation.pid.to_string(), admin_reg);

    // applicant_status / source_type / q (wildcards are literal) / cross-event
    let filter = WaitlistFilter::parse(None, None, Some("suspended"), None, None, None).unwrap();
    let res = waitlist::admin_list(&w.ctx, &w.admin_actor, filter, &page())
        .await
        .unwrap();
    assert_eq!(res.meta.total_items, 1);
    assert_eq!(res.page[0].participation.pid.to_string(), regs[1]);
    let filter =
        WaitlistFilter::parse(None, Some("speaker_fallback"), None, None, None, None).unwrap();
    let res = waitlist::admin_list(&w.ctx, &w.admin_actor, filter, &page())
        .await
        .unwrap();
    assert_eq!(res.meta.total_items, 0);
    let filter = WaitlistFilter::parse(None, Some("direct"), None, None, None, None).unwrap();
    assert_eq!(
        waitlist::admin_list(&w.ctx, &w.admin_actor, filter, &page())
            .await
            .unwrap()
            .meta
            .total_items,
        5
    );
    let filter = WaitlistFilter::parse(None, None, None, None, Some("100% work"), None).unwrap();
    let res = waitlist::admin_list(&w.ctx, &w.admin_actor, filter, &page())
        .await
        .unwrap();
    assert_eq!(
        res.meta.total_items, 4,
        "q matches the event title literally"
    );
    let filter = WaitlistFilter::parse(None, None, None, None, Some("100_ work"), None).unwrap();
    assert_eq!(
        waitlist::admin_list(&w.ctx, &w.admin_actor, filter, &page())
            .await
            .unwrap()
            .meta
            .total_items,
        0,
        "`_` is not a wildcard"
    );
    let short_filter = WaitlistFilter::parse(None, None, None, None, Some("%"), None).unwrap();
    assert!(matches!(
        waitlist::admin_list(&w.ctx, &w.admin_actor, short_filter, &page()).await,
        Err(AppError::ValidationFailed { .. })
    ));
    let filter = WaitlistFilter::parse(None, None, None, None, Some("100%"), None).unwrap();
    assert_eq!(
        waitlist::admin_list(&w.ctx, &w.admin_actor, filter, &page())
            .await
            .unwrap()
            .meta
            .total_items,
        4,
        "escaped % only matches the literal in the title"
    );
    let filter = WaitlistFilter::parse(Some(&pid2), None, None, None, None, None).unwrap();
    let res = waitlist::admin_list(&w.ctx, &w.admin_actor, filter, &page())
        .await
        .unwrap();
    assert_eq!(res.meta.total_items, 1);
    assert_eq!(res.page[0].participation.pid.to_string(), other_reg);
    assert_eq!(res.page[0].fifo_position, Some(1));

    // started events: effective status waitlist_expired, no position, nothing promotable
    w.set_event(
        id,
        "starts_at = now() - interval '1 minute', registration_closes_at = NULL",
    )
    .await;
    let filter = WaitlistFilter::parse(Some(&pid), None, None, None, None, None).unwrap();
    let res = waitlist::admin_list(&w.ctx, &w.admin_actor, filter, &page())
        .await
        .unwrap();
    for item in &res.page {
        assert_eq!(item.effective_status, "waitlist_expired");
        assert_eq!(item.fifo_position, None);
        assert!(!item.can_promote_fifo && !item.can_promote_with_override);
    }

    // invalid inputs
    for bad in [
        WaitlistFilter::parse(Some("nope"), None, None, None, None, None),
        WaitlistFilter::parse(None, Some("x"), None, None, None, None),
        WaitlistFilter::parse(None, None, Some("deleted"), None, None, None),
        WaitlistFilter::parse(None, None, None, Some("invalid_lifecycle"), None, None),
        WaitlistFilter::parse(None, None, None, None, Some(&"q".repeat(101)), None),
        WaitlistFilter::parse(None, None, None, None, None, Some("registered_at")),
    ] {
        assert!(matches!(bad, Err(AppError::ValidationFailed(_))));
    }
    // blank q is ignored
    assert!(
        WaitlistFilter::parse(None, None, None, None, Some("   "), None)
            .unwrap()
            .q
            .is_none()
    );
    w.assert_invariant().await;
}

// ---------------------------------------------------------------------------------------------
// Lists, filters, summaries accept `waitlisted`
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn lists_filters_and_summary_know_waitlisted() {
    let w = world().await;
    let holders = w.users("hold", 1).await;
    let joiners = w.users("join", 2).await;
    let (pid, _) = w.event(1, &holders, &[]).await;
    let regs = w.join_all(&joiners, &pid).await;

    assert_eq!(
        MyRegistrationFilter::parse(Some("waitlisted"), None, None)
            .unwrap()
            .status,
        Some(RegistrationStatus::Waitlisted)
    );
    assert!(MyRegistrationFilter::parse(Some("nonsense"), None, None).is_err());
    let mine = registrations::list_mine_with_applications(
        &w.ctx,
        &joiners[1],
        MyRegistrationFilter::parse(Some("waitlisted"), None, None).unwrap(),
        &page(),
    )
    .await
    .unwrap();
    assert_eq!(mine.page.len(), 1);
    assert_eq!(mine.page[0].participation.pid.to_string(), regs[1]);
    assert_eq!(mine.page[0].waitlist_position, Some(2));
    assert!(mine.page[0].source_submission_pid.is_none());

    let filter = AttendeeFilter::parse(Some("waitlisted"), None).unwrap();
    let (list, summary) =
        registrations::list_attendees_v14(&w.ctx, &w.admin_actor, &pid, filter, &page())
            .await
            .unwrap();
    // FIFO (registered_at asc) ordering of waitlisted lists
    let order: Vec<String> = list
        .page
        .iter()
        .map(|r| r.participation.pid.to_string())
        .collect();
    assert_eq!(order, regs);
    assert_eq!(summary.waitlisted, 2);
    assert_eq!(summary.pending, 0);
    assert_eq!(summary.registered, 1);

    let queue = registrations::admin_list_applications(
        &w.ctx,
        &w.admin_actor,
        AdminQueueFilter::parse(None, Some("waitlisted"), None).unwrap(),
        &page(),
    )
    .await
    .unwrap();
    assert_eq!(queue.page.len(), 2);
    let first = &queue.page[0];
    assert!(!first.can_approve);
    assert_eq!(
        first.approve_blocked_reason.map(|r| r.as_str()),
        Some("not_pending")
    );
    assert!(!first.can_reject);

    // API-50/51 on a waitlisted row -> registration_not_pending
    assert!(matches!(
        registrations::approve(&w.ctx, &w.admin_actor, &regs[0], None)
            .await
            .unwrap_err(),
        AppError::RegistrationNotPending { status: Some(ref s) } if s == "waitlisted"
    ));
    assert!(matches!(
        registrations::reject(&w.ctx, &w.admin_actor, &regs[0], "note")
            .await
            .unwrap_err(),
        AppError::RegistrationNotPending { .. }
    ));
    w.assert_invariant().await;
}
