//! The ranking statement (ADR-057, FEAT-004; design 3.3, 4.11; AC 17-19) over crafted ledgers:
//! the reached-time table, ties, business-month boundaries, reversals attributed to the original
//! month, and equality with a naive reference computation.

use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, FixedOffset, TimeZone, Utc};
use event_platform::{
    app::App,
    services::contributions::{
        profile,
        ranking::{self, Period, Ranking},
    },
};
use loco_rs::{app::AppContext, testing::prelude::*};
use sea_orm::{ConnectionTrait, DbBackend, Statement, TransactionTrait, Value};
use serial_test::serial;
use uuid::Uuid;

use super::contributions_reconcile::{exec, member, scalar_i64};

// ---------------------------------------------------------------------------------------------
// Crafted ledgers (shared with `requests::community_leaderboard` and `contributions_perf`).
// Each helper call is one revision, like one writing transaction.
// ---------------------------------------------------------------------------------------------

pub(crate) fn at(y: i32, m: u32, d: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(y, m, d, 5, 0, 0).unwrap()
}

#[allow(clippy::too_many_arguments)]
async fn insert_one(
    ctx: &AppContext,
    member_id: i64,
    entry_type: &str,
    kind: &str,
    points: i32,
    contributed_at: DateTime<Utc>,
    event_pid: Option<Uuid>,
    recorded_at: Option<DateTime<Utc>>,
) -> i64 {
    scalar_i64(
        ctx,
        "WITH s AS (
           UPDATE contribution_ledger_state
              SET revision = revision + 1, public_revision = public_revision + 1, updated_at = now()
            WHERE id = 1 RETURNING revision
         )
         INSERT INTO contribution_entries
           (member_user_id, entry_type, kind, points, event_pid, event_title_snapshot,
            contributed_at, origin, revision, recorded_at)
         SELECT $1, $2, $3, $4, $5, CASE WHEN $5::uuid IS NULL THEN NULL ELSE 'Crafted event' END,
                $6, 'system', s.revision, COALESCE($7::timestamptz, now())
           FROM s
         RETURNING id",
        vec![
            member_id.into(),
            entry_type.into(),
            kind.into(),
            points.into(),
            event_pid.into(),
            contributed_at.fixed_offset().into(),
            recorded_at.map(|t| t.fixed_offset()).into(),
        ],
    )
    .await
}

/// A system award without a source: `event_attendance` with an event, else
/// `special_contribution`.
pub(crate) async fn award(
    ctx: &AppContext,
    member_id: i64,
    points: i32,
    contributed_at: DateTime<Utc>,
    event_pid: Option<Uuid>,
) -> i64 {
    let kind = if event_pid.is_some() {
        "event_attendance"
    } else {
        "special_contribution"
    };
    insert_one(
        ctx,
        member_id,
        "award",
        kind,
        points,
        contributed_at,
        event_pid,
        None,
    )
    .await
}

pub(crate) async fn award_recorded(
    ctx: &AppContext,
    member_id: i64,
    points: i32,
    contributed_at: DateTime<Utc>,
    recorded_at: DateTime<Utc>,
) -> i64 {
    insert_one(
        ctx,
        member_id,
        "award",
        "special_contribution",
        points,
        contributed_at,
        None,
        Some(recorded_at),
    )
    .await
}

pub(crate) async fn adjust(
    ctx: &AppContext,
    member_id: i64,
    points: i32,
    contributed_at: DateTime<Utc>,
) -> i64 {
    insert_one(
        ctx,
        member_id,
        "adjustment",
        "adjustment",
        points,
        contributed_at,
        None,
        None,
    )
    .await
}

/// A reversal of `entry_id`: same member, kind, event and `contributed_at`, negated points.
pub(crate) async fn reverse(ctx: &AppContext, entry_id: i64) -> i64 {
    scalar_i64(
        ctx,
        "WITH s AS (
           UPDATE contribution_ledger_state
              SET revision = revision + 1, public_revision = public_revision + 1, updated_at = now()
            WHERE id = 1 RETURNING revision
         )
         INSERT INTO contribution_entries
           (member_user_id, entry_type, kind, points, event_pid, event_title_snapshot,
            contributed_at, origin, revision, reverses_entry_id)
         SELECT t.member_user_id, 'reversal', t.kind, -t.points, t.event_pid, t.event_title_snapshot,
                t.contributed_at, 'system', s.revision, t.id
           FROM s, contribution_entries t WHERE t.id = $1
         RETURNING id",
        vec![entry_id.into()],
    )
    .await
}

/// Make a member publicly eligible (public profile and opt-in).
pub(crate) async fn list(ctx: &AppContext, user_id: i64) {
    exec(
        ctx,
        "UPDATE users SET public_profile_enabled = TRUE WHERE id = $1",
        vec![user_id.into()],
    )
    .await;
    exec(
        ctx,
        "INSERT INTO member_leaderboard_settings (user_id, opted_in, opted_in_at, updated_at)
         VALUES ($1, TRUE, now(), now())
         ON CONFLICT (user_id) DO UPDATE SET opted_in = TRUE, opted_in_at = now(), updated_at = now()",
        vec![user_id.into()],
    )
    .await;
}

pub(crate) async fn listed_member(ctx: &AppContext, email: &str) -> i64 {
    let user = member(ctx, email).await;
    list(ctx, user.id).await;
    user.id
}

async fn current(ctx: &AppContext) -> i64 {
    scalar_i64(
        ctx,
        "SELECT revision FROM contribution_ledger_state",
        vec![],
    )
    .await
}

async fn rank_all(ctx: &AppContext, period: Period, viewer: Option<i64>) -> Ranking {
    let revision = current(ctx).await;
    ranking::rank(&ctx.db, period, revision, viewer, 0, 1_000)
        .await
        .unwrap()
}

/// Every ranked member in rank order: `(member, total, reached_at, events, rank)`.
fn ordered(r: &Ranking) -> Vec<(i64, i64, DateTime<FixedOffset>, i64, i64)> {
    r.podium
        .iter()
        .chain(r.page.iter())
        .map(|x| {
            (
                x.member_user_id,
                x.total,
                x.reached_at,
                x.events_contributed,
                x.rank.unwrap(),
            )
        })
        .collect()
}

/// (contributed_at, id, points, event_pid) of one scoped row.
type NaiveRow = (DateTime<FixedOffset>, i64, i64, Option<Uuid>);

/// The naive reference: per member, order the scoped rows, take the total, the start of the
/// final stretch at or above it, and the events with a positive net; keep eligible members with
/// a positive total; sort.
async fn naive(
    ctx: &AppContext,
    period: Period,
) -> Vec<(i64, i64, DateTime<FixedOffset>, i64, i64)> {
    let (from, to) = period.bounds();
    let rows = ctx
        .db
        .query_all_raw(Statement::from_string(
            DbBackend::Postgres,
            "SELECT member_user_id, contributed_at, id, points, event_pid FROM contribution_entries",
        ))
        .await
        .unwrap();
    let eligible: Vec<i64> = ctx
        .db
        .query_all_raw(Statement::from_string(
            DbBackend::Postgres,
            "SELECT u.id FROM users u JOIN member_leaderboard_settings s ON s.user_id = u.id
              WHERE u.status = 'active' AND u.public_profile_enabled AND s.opted_in",
        ))
        .await
        .unwrap()
        .iter()
        .map(|r| r.try_get("", "id").unwrap())
        .collect();
    let mut per_member: BTreeMap<i64, Vec<NaiveRow>> = BTreeMap::new();
    for r in rows {
        let at: DateTime<FixedOffset> = r.try_get("", "contributed_at").unwrap();
        if from.is_some_and(|f| at < f) || to.is_some_and(|t| at >= t) {
            continue;
        }
        let points: i32 = r.try_get("", "points").unwrap();
        per_member
            .entry(r.try_get("", "member_user_id").unwrap())
            .or_default()
            .push((
                at,
                r.try_get("", "id").unwrap(),
                i64::from(points),
                r.try_get("", "event_pid").unwrap(),
            ));
    }
    let mut out = Vec::new();
    for (member_id, mut rows) in per_member {
        if !eligible.contains(&member_id) {
            continue;
        }
        rows.sort_by_key(|(at, id, _, _)| (*at, *id));
        let total: i64 = rows.iter().map(|r| r.2).sum();
        if total <= 0 {
            continue;
        }
        let mut running = 0;
        let mut reached = rows[0].0;
        for (i, row) in rows.iter().enumerate() {
            running += row.2;
            if running < total {
                if let Some(next) = rows.get(i + 1) {
                    reached = next.0;
                }
            }
        }
        let mut per_event: HashMap<Uuid, i64> = HashMap::new();
        for row in &rows {
            if let Some(e) = row.3 {
                *per_event.entry(e).or_default() += row.2;
            }
        }
        let events = per_event.values().filter(|p| **p > 0).count() as i64;
        out.push((member_id, total, reached, events));
    }
    out.sort_by(|a, b| b.1.cmp(&a.1).then(a.2.cmp(&b.2)).then(a.0.cmp(&b.0)));
    out.into_iter()
        .enumerate()
        .map(|(i, (m, t, r, e))| (m, t, r, e, i as i64 + 1))
        .collect()
}

fn reached(r: &Ranking) -> DateTime<Utc> {
    r.viewer.as_ref().expect("viewer row").reached_at.to_utc()
}

// ---------------------------------------------------------------------------------------------
// AC 18: the design 3.3 table.
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn ac18_reached_time_follows_the_design_table() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let jan = at(2026, 1, 10);
    let feb = at(2026, 2, 10);
    let mar = at(2026, 3, 10);

    // Only awards: +10 Jan, +50 Mar -> Mar.
    let only = listed_member(ctx, "lb-rk-only@example.test").await;
    award(ctx, only, 10, jan, None).await;
    award(ctx, only, 50, mar, None).await;
    // Reversed award: +10 Jan, +50 Feb reversed later (carries Feb) -> Jan.
    let rev = listed_member(ctx, "lb-rk-rev@example.test").await;
    award(ctx, rev, 10, jan, None).await;
    let feb_award = award(ctx, rev, 50, feb, None).await;
    reverse(ctx, feb_award).await;
    // Negative adjustment: +60 Jan, -10 Mar (T = 50) -> Jan.
    let neg = listed_member(ctx, "lb-rk-neg@example.test").await;
    award(ctx, neg, 60, jan, None).await;
    adjust(ctx, neg, -10, mar).await;
    // Same total reached twice: +10 Jan, -10 Feb, +10 Mar (T = 10) -> Mar.
    let twice = listed_member(ctx, "lb-rk-twice@example.test").await;
    award(ctx, twice, 10, jan, None).await;
    adjust(ctx, twice, -10, feb).await;
    award(ctx, twice, 10, mar, None).await;
    // Reached by a later correction: +50 Jan, +20 Feb, -20 Mar (T = 50) -> Jan.
    let corr = listed_member(ctx, "lb-rk-corr@example.test").await;
    award(ctx, corr, 50, jan, None).await;
    award(ctx, corr, 20, feb, None).await;
    adjust(ctx, corr, -20, mar).await;

    for (member_id, total, expected) in [
        (only, 60, mar),
        (rev, 10, jan),
        (neg, 50, jan),
        (twice, 10, mar),
        (corr, 50, jan),
    ] {
        let r = rank_all(ctx, Period::All, Some(member_id)).await;
        assert_eq!(
            r.viewer.as_ref().unwrap().total,
            total,
            "member {member_id}"
        );
        assert_eq!(reached(&r), expected, "member {member_id}");
    }
    assert_eq!(
        ordered(&rank_all(ctx, Period::All, None).await),
        naive(ctx, Period::All).await
    );
}

// ---------------------------------------------------------------------------------------------
// AC 17: ties, and one order everywhere.
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn ac17_ties_fall_to_the_reached_time_then_the_member_id_everywhere() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let jan = at(2026, 1, 10);
    let feb = at(2026, 2, 10);
    let a = listed_member(ctx, "lb-tie-a@example.test").await;
    let b = listed_member(ctx, "lb-tie-b@example.test").await;
    let c = listed_member(ctx, "lb-tie-c@example.test").await;
    let d = listed_member(ctx, "lb-tie-d@example.test").await;
    let e = listed_member(ctx, "lb-tie-e@example.test").await;
    // a and b: 50 each, a reached in February, b in January -> b first.
    award(ctx, a, 50, feb, None).await;
    award(ctx, b, 50, jan, None).await;
    // c, d, e: 30 each at the same time (two speakers of one event) -> member id ascending.
    for m in [e, d, c] {
        award(ctx, m, 30, jan, None).await;
    }
    let expected = vec![b, a, c, d, e];
    let all = rank_all(ctx, Period::All, None).await;
    let order: Vec<i64> = ordered(&all).iter().map(|x| x.0).collect();
    assert_eq!(order, expected);
    assert_eq!(all.ranked_members, 5);
    assert_eq!(ordered(&all), naive(ctx, Period::All).await);

    // The list pages and My Ranking agree with the podium order.
    let revision = current(ctx).await;
    let page1 = ranking::rank(&ctx.db, Period::All, revision, None, 0, 1)
        .await
        .unwrap();
    let page2 = ranking::rank(&ctx.db, Period::All, revision, None, 1, 1)
        .await
        .unwrap();
    assert_eq!(
        page1
            .podium
            .iter()
            .map(|x| x.member_user_id)
            .collect::<Vec<_>>(),
        expected[..3]
    );
    assert_eq!(page1.page[0].member_user_id, expected[3]);
    assert_eq!(page1.page[0].rank, Some(4));
    assert_eq!(page2.page[0].member_user_id, expected[4]);
    assert_eq!(page2.page[0].rank, Some(5));
    for (i, m) in expected.iter().enumerate() {
        let r = rank_all(ctx, Period::All, Some(*m)).await;
        assert_eq!(r.viewer.unwrap().rank, Some(i as i64 + 1));
        // The contribution page shows the same all-time rank.
        let pid: Uuid = ctx
            .db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT pid FROM users WHERE id = $1",
                [(*m).into()],
            ))
            .await
            .unwrap()
            .unwrap()
            .try_get("", "pid")
            .unwrap();
        let tx = ranking::begin_public_read(&ctx.db).await.unwrap();
        let view = profile::summary(&tx, None, &pid.to_string(), 12, Utc::now())
            .await
            .unwrap();
        tx.commit().await.unwrap();
        assert_eq!(view.all_time_rank, Some(i as i64 + 1));
        assert_eq!(view.ranked_members, Some(5));
    }
}

// ---------------------------------------------------------------------------------------------
// AC 19: business-month boundaries and reversals attributed to the original month.
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn ac19_months_and_years_use_ho_chi_minh_boundaries() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let late = listed_member(ctx, "lb-bd-late@example.test").await;
    let early = listed_member(ctx, "lb-bd-early@example.test").await;
    // 23:59:59 on 31 January in Ho Chi Minh (16:59:59 UTC) belongs to January.
    award(
        ctx,
        late,
        10,
        Utc.with_ymd_and_hms(2026, 1, 31, 16, 59, 59).unwrap(),
        None,
    )
    .await;
    // 00:00 on 1 February in Ho Chi Minh (17:00 UTC on 31 January) belongs to February.
    award(
        ctx,
        early,
        20,
        Utc.with_ymd_and_hms(2026, 1, 31, 17, 0, 0).unwrap(),
        None,
    )
    .await;
    // 00:00 on 1 January 2026 in Ho Chi Minh (17:00 UTC on 31 December 2025) belongs to 2026.
    award(
        ctx,
        late,
        5,
        Utc.with_ymd_and_hms(2025, 12, 31, 17, 0, 0).unwrap(),
        None,
    )
    .await;
    award(
        ctx,
        early,
        7,
        Utc.with_ymd_and_hms(2025, 12, 31, 16, 59, 59).unwrap(),
        None,
    )
    .await;

    let members = |r: &Ranking| ordered(r).iter().map(|x| (x.0, x.1)).collect::<Vec<_>>();
    assert_eq!(
        members(&rank_all(ctx, Period::Month(2026, 1), None).await),
        vec![(late, 15)]
    );
    assert_eq!(
        members(&rank_all(ctx, Period::Month(2026, 2), None).await),
        vec![(early, 20)]
    );
    assert_eq!(
        members(&rank_all(ctx, Period::Year(2026), None).await),
        vec![(early, 20), (late, 15)]
    );
    assert_eq!(
        members(&rank_all(ctx, Period::Year(2025), None).await),
        vec![(early, 7)]
    );
    for period in [
        Period::Month(2026, 1),
        Period::Year(2026),
        Period::Year(2025),
    ] {
        assert_eq!(
            ordered(&rank_all(ctx, period, None).await),
            naive(ctx, period).await
        );
    }
}

#[tokio::test]
#[serial]
async fn ac19_a_reversal_recorded_in_march_lowers_january_not_march() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let alice = listed_member(ctx, "lb-rv-alice@example.test").await;
    let bob = listed_member(ctx, "lb-rv-bob@example.test").await;
    let january = award(ctx, alice, 10, at(2026, 1, 15), None).await;
    award(ctx, bob, 50, at(2026, 3, 5), None).await;
    award(ctx, alice, 5, at(2026, 3, 6), None).await;
    let jan_before = rank_all(ctx, Period::Month(2026, 1), None).await;
    assert_eq!(jan_before.ranked_members, 1);
    let march_before = ordered(&rank_all(ctx, Period::Month(2026, 3), None).await);

    reverse(ctx, january).await;

    let jan_after = rank_all(ctx, Period::Month(2026, 1), None).await;
    assert_eq!(
        jan_after.ranked_members, 0,
        "alice's January total is now 0"
    );
    assert_eq!(
        ordered(&rank_all(ctx, Period::Month(2026, 3), None).await),
        march_before
    );
    let all = ordered(&rank_all(ctx, Period::All, None).await);
    assert_eq!(
        all.iter().map(|x| (x.0, x.1)).collect::<Vec<_>>(),
        vec![(bob, 50), (alice, 5)]
    );
}

// ---------------------------------------------------------------------------------------------
// Equality with the naive reference over a mixed ledger, including members who are not
// eligible, events contributed and `as_of` snapshots.
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn the_grouped_statement_equals_the_naive_reference() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let events: Vec<Uuid> = (0..4).map(|_| Uuid::new_v4()).collect();
    let mut members = Vec::new();
    for i in 0..12 {
        members.push(listed_member(ctx, &format!("lb-nv-{i}@example.test")).await);
    }
    // Members who are not eligible keep their rows but never rank.
    exec(
        ctx,
        "UPDATE users SET public_profile_enabled = FALSE WHERE id = $1",
        vec![members[9].into()],
    )
    .await;
    exec(
        ctx,
        "UPDATE member_leaderboard_settings SET opted_in = FALSE WHERE user_id = $1",
        vec![members[10].into()],
    )
    .await;
    exec(ctx, "UPDATE users SET status = 'suspended', status_reason = 'Suspended for a test' WHERE id = $1", vec![members[11].into()]).await;

    let mut ids = Vec::new();
    for (i, m) in members.iter().enumerate() {
        let i32_i = i32::try_from(i).unwrap();
        for k in 0..4 {
            let day = 1 + u32::try_from((i * 7 + k * 5) % 27).unwrap();
            let month = 1 + u32::try_from((i + k) % 6).unwrap();
            let event = (k % 2 == 0).then(|| events[(i + k) % events.len()]);
            ids.push(
                award(
                    ctx,
                    *m,
                    5 + (i32_i * 3 + i32::try_from(k).unwrap() * 7) % 40,
                    at(2026, month, day),
                    event,
                )
                .await,
            );
        }
        if i % 3 == 0 {
            adjust(ctx, *m, -7, at(2026, 4, 2)).await;
        }
    }
    let as_of_before_reversals = current(ctx).await;
    for id in ids.iter().step_by(5) {
        reverse(ctx, *id).await;
    }
    // A member whose total goes to zero or below drops off.
    adjust(ctx, members[0], -1_000, at(2026, 5, 1)).await;

    for period in [
        Period::All,
        Period::Year(2026),
        Period::Month(2026, 1),
        Period::Month(2026, 3),
        Period::Month(2026, 6),
    ] {
        assert_eq!(
            ordered(&rank_all(ctx, period, None).await),
            naive(ctx, period).await,
            "{period:?}"
        );
    }
    let all = rank_all(ctx, Period::All, Some(members[10])).await;
    assert!(
        all.viewer.as_ref().unwrap().rank.is_none(),
        "not opted in: no rank"
    );
    assert!(
        all.viewer.unwrap().total > 0,
        "but the total is still reported"
    );
    assert!(ordered(&rank_all(ctx, Period::All, None).await)
        .iter()
        .all(|x| ![members[0], members[9], members[10], members[11]].contains(&x.0)));

    // An older revision ranks the ledger as it stood then.
    let snapshot = ranking::rank(&ctx.db, Period::All, as_of_before_reversals, None, 0, 1_000)
        .await
        .unwrap();
    let tx = ctx.db.begin().await.unwrap();
    tx.execute_raw(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "DELETE FROM contribution_entries WHERE revision > $1",
        [Value::from(as_of_before_reversals)],
    ))
    .await
    .unwrap();
    let reference = {
        let rows = ranking::rank(&tx, Period::All, as_of_before_reversals, None, 0, 1_000)
            .await
            .unwrap();
        ordered(&rows)
    };
    tx.rollback().await.unwrap();
    assert_eq!(ordered(&snapshot), reference);
}
