//! Concurrent role transitions & last-active-admin protection (`BL-09 / V52`, `TC-ROLE-08/09`).
//!
//! Covers service-level serialization (`admin_users::change_role`) across staggered `Barrier`
//! rounds and deterministic lock-blocking proof (`pg_blocking_pids`), guaranteeing `>= 1` active
//! `admin` always survives and no deadlocks/lock timeouts (`503`) occur.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use chrono::Utc;
use event_platform::{
    app::App,
    authz::{policies, AccountStatus, Actor, Role},
    errors::AppError,
    models::{_entities::users, events::LocationType},
    services::{
        admin_users,
        events::{self, EventPatch, LocationInput, NewEvent},
    },
};
use loco_rs::{app::AppContext, testing::prelude::*};
use sea_orm::{ConnectionTrait, DbBackend, Statement, TransactionTrait};
use serial_test::serial;
use tokio::sync::Barrier;

use crate::support::{create_admin, create_user, execute, reload, TEST_PASSWORD};

const ROUNDS: u64 = 30;
const MIN_OVERLAP_PERCENT: u32 = 40;

fn stagger(round: u64) -> [Duration; 2] {
    let delay = Duration::from_micros((round / 2 % 20) * 120);
    if round.is_multiple_of(2) {
        [Duration::ZERO, delay]
    } else {
        [delay, Duration::ZERO]
    }
}

async fn spin(delay: Duration) {
    if !delay.is_zero() {
        tokio::time::sleep(delay).await;
    }
}

async fn active_admin_count(ctx: &AppContext) -> i64 {
    ctx.db
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            "SELECT count(*)::bigint AS n FROM users WHERE role = 'admin' AND status = 'active'",
        ))
        .await
        .expect("query active admins")
        .expect("count row")
        .try_get("", "n")
        .expect("count value")
}

async fn reset_user_authz(
    ctx: &AppContext,
    user_id: i64,
    role: &str,
    status: &str,
    token_version: i32,
) {
    let status_reason: Option<&str> = (status != "active").then_some("test suspension");
    execute(
        ctx,
        "UPDATE users SET role = $1, status = $2, status_reason = $3, token_version = $4 WHERE id = $5",
        vec![
            role.into(),
            status.into(),
            status_reason.into(),
            token_version.into(),
            user_id.into(),
        ],
    )
    .await;
}

fn actor_of(id: i64, pid: uuid::Uuid, role: Role, status: AccountStatus) -> Actor {
    Actor {
        id,
        pid,
        role,
        status,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn tc_role_08_two_active_admins_concurrent_mutual_demote_never_leaves_zero_admins() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context;
    let a1 = create_admin(&ctx, "role-con-a1@example.test").await;
    let a2 = create_admin(&ctx, "role-con-a2@example.test").await;
    let pid1 = a1.pid.to_string();
    let pid2 = a2.pid.to_string();

    let mut overlapping = 0_u32;
    let mut a1_won = 0_u32;
    let mut a2_won = 0_u32;

    for round in 0..ROUNDS {
        reset_user_authz(&ctx, a1.id, "admin", "active", 1).await;
        reset_user_authz(&ctx, a2.id, "admin", "active", 1).await;

        let barrier = Arc::new(Barrier::new(2));
        let delays = stagger(round);
        let ctx1 = ctx.clone();
        let ctx2 = ctx.clone();
        let p2 = pid2.clone();
        let p1 = pid1.clone();
        let actor1 = actor_of(a1.id, a1.pid, Role::Admin, AccountStatus::Active);
        let actor2 = actor_of(a2.id, a2.pid, Role::Admin, AccountStatus::Active);
        let b1 = barrier.clone();
        let b2 = barrier;

        let t1 = tokio::spawn(async move {
            b1.wait().await;
            spin(delays[0]).await;
            let s = Instant::now();
            let res = admin_users::change_role(&ctx1, &actor1, &p2, Role::User).await;
            (res, s, Instant::now())
        });
        let t2 = tokio::spawn(async move {
            b2.wait().await;
            spin(delays[1]).await;
            let s = Instant::now();
            let res = admin_users::change_role(&ctx2, &actor2, &p1, Role::User).await;
            (res, s, Instant::now())
        });

        let (r1, s1, e1) = t1.await.expect("task 1");
        let (r2, s2, e2) = t2.await.expect("task 2");
        if s1.max(s2) < e1.min(e2) {
            overlapping += 1;
        }

        assert!(
            !matches!(r1, Err(AppError::ServiceUnavailable(_)))
                && !matches!(r2, Err(AppError::ServiceUnavailable(_))),
            "round {round}: unexpected 503/deadlock: r1={r1:?}, r2={r2:?}"
        );

        match (&r1, &r2) {
            (Ok(demoted_2), Err(AppError::Forbidden | AppError::LastAdminProtected)) => {
                assert_eq!(demoted_2.pid, a2.pid);
                assert_eq!(demoted_2.role, "user");
                assert_eq!(demoted_2.token_version, 2);
                a1_won += 1;
            }
            (Err(AppError::Forbidden | AppError::LastAdminProtected), Ok(demoted_1)) => {
                assert_eq!(demoted_1.pid, a1.pid);
                assert_eq!(demoted_1.role, "user");
                assert_eq!(demoted_1.token_version, 2);
                a2_won += 1;
            }
            other => panic!("round {round}: invalid mutual demote result: {other:?}"),
        }

        assert_eq!(
            active_admin_count(&ctx).await,
            1,
            "round {round}: must always leave exactly 1 active admin"
        );
    }

    eprintln!(
        "tc_role_08 ({ROUNDS} rounds): a1_won={a1_won}, a2_won={a2_won}, overlapping={overlapping}"
    );
    assert!(
        overlapping * 100 >= u32::try_from(ROUNDS).unwrap() * MIN_OVERLAP_PERCENT,
        "only {overlapping} of {ROUNDS} rounds overlapped"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn tc_role_09_three_admin_races_and_suspended_constraints() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context;
    let a1 = create_admin(&ctx, "role3-a1@example.test").await;
    let a2 = create_admin(&ctx, "role3-a2@example.test").await;
    let a3 = create_admin(&ctx, "role3-a3@example.test").await;
    let plain = create_user(&ctx, "role3-plain@example.test", TEST_PASSWORD, true).await;

    // Part (a1): 3 active admins; a1 and a3 concurrently demote a2 across 30 rounds.
    let mut overlap_a1 = 0_u32;
    for round in 0..ROUNDS {
        reset_user_authz(&ctx, a1.id, "admin", "active", 1).await;
        reset_user_authz(&ctx, a2.id, "admin", "active", 1).await;
        reset_user_authz(&ctx, a3.id, "admin", "active", 1).await;

        let barrier = Arc::new(Barrier::new(2));
        let delays = stagger(round);
        let (ctx1, ctx3) = (ctx.clone(), ctx.clone());
        let (p_a2_1, p_a2_3) = (a2.pid.to_string(), a2.pid.to_string());
        let actor1 = actor_of(a1.id, a1.pid, Role::Admin, AccountStatus::Active);
        let actor3 = actor_of(a3.id, a3.pid, Role::Admin, AccountStatus::Active);
        let (b1, b3) = (barrier.clone(), barrier);

        let h1 = tokio::spawn(async move {
            b1.wait().await;
            spin(delays[0]).await;
            let s = Instant::now();
            let res = admin_users::change_role(&ctx1, &actor1, &p_a2_1, Role::User).await;
            (res, s, Instant::now())
        });
        let h3 = tokio::spawn(async move {
            b3.wait().await;
            spin(delays[1]).await;
            let s = Instant::now();
            let res = admin_users::change_role(&ctx3, &actor3, &p_a2_3, Role::User).await;
            (res, s, Instant::now())
        });

        let (r1, s1, e1) = h1.await.expect("h1");
        let (r3, s3, e3) = h3.await.expect("h3");
        if s1.max(s3) < e1.min(e3) {
            overlap_a1 += 1;
        }
        assert!(r1.is_ok(), "round {round} a1 failed: {r1:?}");
        assert!(r3.is_ok(), "round {round} a3 failed: {r3:?}");
        let refreshed_a2 = reload(&ctx, a2.id).await;
        assert_eq!(refreshed_a2.role, "user");
        assert_eq!(
            refreshed_a2.token_version, 2,
            "second same-target call must be idempotent without double bump"
        );
        assert_eq!(active_admin_count(&ctx).await, 2);
    }
    assert!(
        overlap_a1 * 100 >= u32::try_from(ROUNDS).unwrap() * MIN_OVERLAP_PERCENT,
        "part a1 overlap too low: {overlap_a1}"
    );

    // Part (a2): a2 stays demoted; remaining two active admins a1 and a3 mutually demote.
    for round in 0..ROUNDS {
        reset_user_authz(&ctx, a1.id, "admin", "active", 1).await;
        reset_user_authz(&ctx, a2.id, "user", "active", 2).await;
        reset_user_authz(&ctx, a3.id, "admin", "active", 1).await;

        let barrier = Arc::new(Barrier::new(2));
        let delays = stagger(round);
        let (ctx1, ctx3) = (ctx.clone(), ctx.clone());
        let (p3, p1) = (a3.pid.to_string(), a1.pid.to_string());
        let actor1 = actor_of(a1.id, a1.pid, Role::Admin, AccountStatus::Active);
        let actor3 = actor_of(a3.id, a3.pid, Role::Admin, AccountStatus::Active);
        let (b1, b3) = (barrier.clone(), barrier);

        let h1 = tokio::spawn(async move {
            b1.wait().await;
            spin(delays[0]).await;
            admin_users::change_role(&ctx1, &actor1, &p3, Role::User).await
        });
        let h3 = tokio::spawn(async move {
            b3.wait().await;
            spin(delays[1]).await;
            admin_users::change_role(&ctx3, &actor3, &p1, Role::User).await
        });

        let (r1, r3) = (h1.await.expect("h1"), h3.await.expect("h3"));
        assert!(
            matches!(
                (&r1, &r3),
                (
                    Ok(_),
                    Err(AppError::Forbidden | AppError::LastAdminProtected)
                ) | (
                    Err(AppError::Forbidden | AppError::LastAdminProtected),
                    Ok(_)
                )
            ),
            "round {round} a2-step: r1={r1:?}, r3={r3:?}"
        );
        assert_eq!(active_admin_count(&ctx).await, 1);
    }

    // Part (b): admin suspension forbidden; suspended actor cannot demote; suspended admin target
    // can be demoted cleanly without affecting active admin count.
    reset_user_authz(&ctx, a1.id, "admin", "active", 1).await;
    reset_user_authz(&ctx, a2.id, "admin", "suspended", 1).await;
    reset_user_authz(&ctx, a3.id, "admin", "active", 1).await;

    let actor1 = actor_of(a1.id, a1.pid, Role::Admin, AccountStatus::Active);
    let actor2_suspended = actor_of(a2.id, a2.pid, Role::Admin, AccountStatus::Suspended);
    let actor_plain = actor_of(plain.id, plain.pid, Role::User, AccountStatus::Active);

    assert!(matches!(
        admin_users::suspend(
            &ctx,
            &actor1,
            &a3.pid.to_string(),
            "policy check".to_string()
        )
        .await,
        Err(AppError::Forbidden)
    ));
    assert!(matches!(
        admin_users::change_role(&ctx, &actor2_suspended, &a1.pid.to_string(), Role::User).await,
        Err(AppError::Forbidden)
    ));
    assert!(matches!(
        admin_users::change_role(&ctx, &actor_plain, &a1.pid.to_string(), Role::User).await,
        Err(AppError::Forbidden)
    ));

    let demoted_suspended =
        admin_users::change_role(&ctx, &actor1, &a2.pid.to_string(), Role::User)
            .await
            .expect("demoting a suspended admin is allowed");
    assert_eq!(demoted_suspended.role, "user");
    assert_eq!(active_admin_count(&ctx).await, 2);
}

async fn begin_locking_holder(
    ctx: &AppContext,
    user_id: i64,
) -> (sea_orm::DatabaseTransaction, i32) {
    let holder = ctx.db.begin().await.unwrap();
    let holder_pid: i32 = holder
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            "SELECT pg_backend_pid() AS pid",
        ))
        .await
        .unwrap()
        .unwrap()
        .try_get("", "pid")
        .unwrap();
    holder
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT id FROM users WHERE id = $1 FOR UPDATE",
            [user_id.into()],
        ))
        .await
        .unwrap();
    (holder, holder_pid)
}

async fn wait_until_blocked_on(ctx: &AppContext, holder_pid: i32, msg: &str) {
    let mut blocked = 0_i64;
    for _ in 0..60 {
        blocked = ctx
            .db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT count(*)::bigint AS n FROM pg_stat_activity \
                 WHERE wait_event_type = 'Lock' AND $1 = ANY(pg_blocking_pids(pid))",
                [holder_pid.into()],
            ))
            .await
            .unwrap()
            .unwrap()
            .try_get("", "n")
            .unwrap();
        if blocked > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(blocked > 0, "{msg}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[serial]
async fn change_role_waits_behind_locked_admin_and_rechecks_committed_actor_role() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context;
    let a1 = create_admin(&ctx, "det-a1@example.test").await;
    let a2 = create_admin(&ctx, "det-a2@example.test").await;
    assert!(a1.id < a2.id, "fixture expects a1 created before a2");

    // Lock a1 in a holder transaction (lower id -> acquired first by ascending order query).
    let (holder, holder_pid) = begin_locking_holder(&ctx, a1.id).await;

    // Spawn a2 attempting to demote a1. It must block waiting on holder's lock on a1.
    let ctx_wait = ctx.clone();
    let actor2 = actor_of(a2.id, a2.pid, Role::Admin, AccountStatus::Active);
    let pid1 = a1.pid.to_string();
    let waiter = tokio::spawn(async move {
        admin_users::change_role(&ctx_wait, &actor2, &pid1, Role::User).await
    });

    wait_until_blocked_on(
        &ctx,
        holder_pid,
        "change_role must wait for ascending id lock on active admins",
    )
    .await;

    // Holder demotes a2 in the DB (simulating a winning concurrent demote tx) and commits.
    holder
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE users SET role = 'user', token_version = token_version + 1 WHERE id = $1",
            [a2.id.into()],
        ))
        .await
        .unwrap();
    holder.commit().await.unwrap();

    // Waiter wakes up, sees a2 is no longer active admin on fresh locked rows, and returns Forbidden.
    let res = waiter.await.expect("waiter task");
    assert!(
        matches!(res, Err(AppError::Forbidden)),
        "expected Forbidden after holder demoted actor: {res:?}"
    );
    let fresh_a1: users::Model = reload(&ctx, a1.id).await;
    assert_eq!(fresh_a1.role, "admin");
    assert_eq!(active_admin_count(&ctx).await, 1);

    // Pure policy invariant: active_admin_count <= 1 blocks active-admin demotion.
    assert!(!policies::can_demote_active_admin(
        Role::Admin,
        AccountStatus::Active,
        Role::User,
        1
    ));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[serial]
async fn suspend_and_reactivate_wait_behind_locked_target_and_reject_demoted_actor() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context;
    let victim_active =
        create_user(&ctx, "susp-det-active@example.test", TEST_PASSWORD, true).await;
    let victim_susp = create_user(&ctx, "susp-det-frozen@example.test", TEST_PASSWORD, true).await;
    let a1 = create_admin(&ctx, "susp-det-a1@example.test").await;
    let a2 = create_admin(&ctx, "susp-det-a2@example.test").await;
    assert!(victim_active.id < a2.id);
    assert!(victim_susp.id < a2.id);

    let actor1 = actor_of(a1.id, a1.pid, Role::Admin, AccountStatus::Active);
    admin_users::suspend(
        &ctx,
        &actor1,
        &victim_susp.pid.to_string(),
        "initial freeze".to_string(),
    )
    .await
    .expect("seed suspended user");

    // 1. suspend blocks on lower-id target, rechecks fresh_actor after demotion, returns Forbidden.
    let (holder, holder_pid) = begin_locking_holder(&ctx, victim_active.id).await;
    let ctx_waiter = ctx.clone();
    let actor2 = actor_of(a2.id, a2.pid, Role::Admin, AccountStatus::Active);
    let actor2_suspend = actor2.clone();
    let target_pid = victim_active.pid.to_string();
    let waiter = tokio::spawn(async move {
        admin_users::suspend(
            &ctx_waiter,
            &actor2_suspend,
            &target_pid,
            "late".to_string(),
        )
        .await
    });
    wait_until_blocked_on(&ctx, holder_pid, "suspend must lock target inside tx").await;

    holder
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE users SET role = 'user', token_version = token_version + 1 WHERE id = $1",
            [a2.id.into()],
        ))
        .await
        .unwrap();
    holder.commit().await.unwrap();

    let susp_res = waiter.await.expect("suspend waiter");
    assert!(
        matches!(susp_res, Err(AppError::Forbidden)),
        "demoted actor must not suspend target: {susp_res:?}"
    );
    assert_eq!(reload(&ctx, victim_active.id).await.status, "active");

    // 2. reactivate blocks on lower-id target, rechecks fresh_actor after demotion, returns Forbidden.
    reset_user_authz(&ctx, a2.id, "admin", "active", 1).await;
    let (holder2, holder2_pid) = begin_locking_holder(&ctx, victim_susp.id).await;
    let ctx_waiter2 = ctx.clone();
    let target2_pid = victim_susp.pid.to_string();
    let waiter2 =
        tokio::spawn(
            async move { admin_users::reactivate(&ctx_waiter2, &actor2, &target2_pid).await },
        );
    wait_until_blocked_on(&ctx, holder2_pid, "reactivate must lock target inside tx").await;

    holder2
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE users SET role = 'user', token_version = token_version + 1 WHERE id = $1",
            [a2.id.into()],
        ))
        .await
        .unwrap();
    holder2.commit().await.unwrap();

    let react_res = waiter2.await.expect("reactivate waiter");
    assert!(
        matches!(react_res, Err(AppError::Forbidden)),
        "demoted actor must not reactivate target: {react_res:?}"
    );
    assert_eq!(reload(&ctx, victim_susp.id).await.status, "suspended");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[serial]
async fn suspend_and_reactivate_racing_change_role_demotion_across_30_rounds() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context;
    let victim_active = create_user(&ctx, "sr-race-active@example.test", TEST_PASSWORD, true).await;
    let victim_susp = create_user(&ctx, "sr-race-susp@example.test", TEST_PASSWORD, true).await;
    let a1 = create_admin(&ctx, "sr-race-a1@example.test").await;
    let a2 = create_admin(&ctx, "sr-race-a2@example.test").await;
    assert!(victim_active.id < a2.id && victim_susp.id < a2.id);

    let actor1 = actor_of(a1.id, a1.pid, Role::Admin, AccountStatus::Active);
    let actor2 = actor_of(a2.id, a2.pid, Role::Admin, AccountStatus::Active);

    for round in 0..ROUNDS {
        reset_user_authz(&ctx, a1.id, "admin", "active", 1).await;
        reset_user_authz(&ctx, a2.id, "admin", "active", 1).await;
        reset_user_authz(&ctx, victim_active.id, "user", "active", 1).await;
        reset_user_authz(&ctx, victim_susp.id, "user", "suspended", 1).await;

        let barrier = Arc::new(Barrier::new(2));
        let [d1, d2] = stagger(round);
        let (ctx1, ctx2) = (ctx.clone(), ctx.clone());
        let (b1, b2) = (barrier.clone(), barrier.clone());
        let a2_pid = a2.pid.to_string();
        let act_pid = victim_active.pid.to_string();
        let susp_pid = victim_susp.pid.to_string();

        let (actor1_round, actor2_round) = (actor1.clone(), actor2.clone());
        let t_demote = tokio::spawn(async move {
            b1.wait().await;
            spin(d1).await;
            admin_users::change_role(&ctx1, &actor1_round, &a2_pid, Role::User).await
        });
        let t_action = tokio::spawn(async move {
            b2.wait().await;
            spin(d2).await;
            if round.is_multiple_of(2) {
                admin_users::suspend(&ctx2, &actor2_round, &act_pid, "race suspend".to_string())
                    .await
            } else {
                admin_users::reactivate(&ctx2, &actor2_round, &susp_pid).await
            }
        });

        let (r_demote, r_action) = tokio::join!(t_demote, t_action);
        let r_demote = r_demote.expect("demote task");
        let r_action = r_action.expect("suspend/reactivate task");
        assert!(
            r_demote.is_ok(),
            "round {round}: demote failed: {r_demote:?}"
        );
        assert!(
            matches!(r_action, Ok(_) | Err(AppError::Forbidden)),
            "round {round}: unexpected error (must never deadlock/503): {r_action:?}"
        );
        if matches!(r_action, Err(AppError::Forbidden)) {
            if round.is_multiple_of(2) {
                assert_eq!(reload(&ctx, victim_active.id).await.status, "active");
            } else {
                assert_eq!(reload(&ctx, victim_susp.id).await.status, "suspended");
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[serial]
async fn events_create_and_update_with_speaker_never_deadlock_against_change_role() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context;
    // speaker has a lower id than actor_admin so naive lock(actor)->lock(speaker) would deadlock
    // against change_role's ascending lock(speaker)->lock(actor).
    let speaker_admin = create_admin(&ctx, "ev-spk-low@example.test").await;
    let third_admin = create_admin(&ctx, "ev-third@example.test").await;
    let actor_admin = create_admin(&ctx, "ev-actor-high@example.test").await;
    assert!(speaker_admin.id < actor_admin.id);

    let third_actor = actor_of(
        third_admin.id,
        third_admin.pid,
        Role::Admin,
        AccountStatus::Active,
    );
    let actor = actor_of(
        actor_admin.id,
        actor_admin.pid,
        Role::Admin,
        AccountStatus::Active,
    );

    let starts_at = Utc::now() + chrono::Duration::days(3);
    let draft = events::create(
        &ctx,
        &third_actor,
        NewEvent {
            title: "Concurrency Target Draft".to_string(),
            description: "Target event for update lock ordering test".to_string(),
            starts_at,
            ends_at: starts_at + chrono::Duration::hours(2),
            timezone: Some("UTC".to_string()),
            location: LocationInput {
                kind: LocationType::Online,
                venue_name: None,
                venue_address: None,
                online_url: Some("https://meet.example.com/draft".to_string()),
            },
            capacity: 25,
            venue_capacity_limit: None,
            registration_opens_at: None,
            registration_closes_at: None,
            selection_criteria_note: None,
            speaker_id: None,
            rsvp_reconfirmation_enabled: None,
            rsvp_reconfirmation_lead_hours: None,
            rsvp_reconfirmation_auto_release_enabled: None,
            rsvp_reconfirmation_deadline_hours: None,
        },
    )
    .await
    .expect("seed draft event");
    let draft_pid = draft.pid.to_string();

    for round in 0..ROUNDS {
        reset_user_authz(&ctx, speaker_admin.id, "admin", "active", 1).await;
        reset_user_authz(&ctx, third_admin.id, "admin", "active", 1).await;
        reset_user_authz(&ctx, actor_admin.id, "admin", "active", 1).await;

        let barrier = Arc::new(Barrier::new(2));
        let [d1, d2] = stagger(round);
        let (ctx1, ctx2) = (ctx.clone(), ctx.clone());
        let (b1, b2) = (barrier.clone(), barrier.clone());
        let actor_pid = actor_admin.pid.to_string();
        let speaker_pid = speaker_admin.pid.to_string();
        let patch_pid = draft_pid.clone();

        let (third_round, actor_round) = (third_actor.clone(), actor.clone());
        let t_role = tokio::spawn(async move {
            b1.wait().await;
            spin(d1).await;
            admin_users::change_role(&ctx1, &third_round, &actor_pid, Role::User).await
        });
        let t_evt = tokio::spawn(async move {
            b2.wait().await;
            spin(d2).await;
            if round.is_multiple_of(2) {
                let st = Utc::now() + chrono::Duration::days(4);
                events::create(
                    &ctx2,
                    &actor_round,
                    NewEvent {
                        title: format!("Race Event {round}"),
                        description: "Testing sorted users FOR SHARE lock order".to_string(),
                        starts_at: st,
                        ends_at: st + chrono::Duration::hours(2),
                        timezone: Some("UTC".to_string()),
                        location: LocationInput {
                            kind: LocationType::Online,
                            venue_name: None,
                            venue_address: None,
                            online_url: Some("https://meet.example.com/race".to_string()),
                        },
                        capacity: 30,
                        venue_capacity_limit: None,
                        registration_opens_at: None,
                        registration_closes_at: None,
                        selection_criteria_note: None,
                        speaker_id: Some(speaker_pid),
                        rsvp_reconfirmation_enabled: None,
                        rsvp_reconfirmation_lead_hours: None,
                        rsvp_reconfirmation_auto_release_enabled: None,
                        rsvp_reconfirmation_deadline_hours: None,
                    },
                )
                .await
            } else {
                events::update(
                    &ctx2,
                    &actor_round,
                    &patch_pid,
                    EventPatch {
                        speaker_id: Some(Some(speaker_pid)),
                        ..Default::default()
                    },
                )
                .await
            }
        });

        let (r_role, r_evt) = tokio::join!(t_role, t_evt);
        let r_role = r_role.expect("change_role task");
        let r_evt = r_evt.expect("events task");
        assert!(r_role.is_ok(), "round {round}: role failed: {r_role:?}");
        assert!(
            matches!(r_evt, Ok(_) | Err(AppError::Forbidden)),
            "round {round}: unexpected events error (must never deadlock/503): {r_evt:?}"
        );
    }
}
