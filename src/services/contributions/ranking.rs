//! Ranking (design 3.3, 3.6, 4.10, 4.11): business periods in `Asia/Ho_Chi_Minh`, the one ranking
//! statement, the `as_of` window, viewer standing and the display data of a board page.
//!
//! The ranking statement serves the podium, the list, My Ranking and the contribution page, so
//! the order (total descending, then the earlier time the current total was reached, then the
//! member id) is identical everywhere. Eligibility is the SQL fragment
//! [`PUBLIC_ELIGIBILITY_SQL`]; `policies::is_publicly_listed` mirrors it.

use std::collections::HashMap;

use chrono::{DateTime, Datelike, FixedOffset, TimeZone, Utc};
use chrono_tz::Tz;
use sea_orm::{ConnectionTrait, DatabaseTransaction, DbBackend, DbErr, Statement, Value};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{rules::RuleTimeline, ContributionKind, PUBLIC_ELIGIBILITY_SQL};
use crate::{
    authz::{policies, AccountStatus, Actor},
    errors::AppError,
    views::{
        common::{rfc3339, PageMeta},
        contributions::{
            ContributionMemberRefView, ContributionRuleSummaryView, ContributionsConfigView,
            LeaderboardEntryView, LeaderboardPeriodView, LeaderboardRangeView, LeaderboardView,
            LeaderboardViewerView,
        },
    },
};

/// The business time zone of periods, months and dates.
pub const BUSINESS_TZ: Tz = chrono_tz::Asia::Ho_Chi_Minh;

/// Ranks shown on the podium.
pub const PODIUM_SIZE: i64 = 3;

/// How long an `as_of` revision stays readable after its successor was committed.
pub const SNAPSHOT_WINDOW_MINUTES: i64 = 30;

const MONTH_NAMES: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// 00:00 business time on the first day of `year`-`month`, as a UTC instant.
#[must_use]
pub fn month_start(year: i32, month: u32) -> DateTime<FixedOffset> {
    BUSINESS_TZ
        .with_ymd_and_hms(year, month, 1, 0, 0, 0)
        .single()
        .map_or_else(
            || Utc.timestamp_opt(0, 0).unwrap().fixed_offset(),
            |t| t.with_timezone(&Utc).fixed_offset(),
        )
}

/// `(year, month)` shifted by `delta` months.
#[must_use]
pub const fn add_months(year: i32, month: u32, delta: i32) -> (i32, u32) {
    let index = year * 12 + (month as i32 - 1) + delta;
    (index.div_euclid(12), (index.rem_euclid(12) + 1) as u32)
}

/// The business `(year, month)` of an instant.
#[must_use]
pub fn business_month_of<T: TimeZone>(at: &DateTime<T>) -> (i32, u32) {
    let local = at.with_timezone(&BUSINESS_TZ);
    (local.year(), local.month())
}

/// `YYYY-MM` in business time.
#[must_use]
pub fn month_key<T: TimeZone>(at: &DateTime<T>) -> String {
    let (y, m) = business_month_of(at);
    format!("{y:04}-{m:02}")
}

/// `YYYY-MM-DD` in business time.
#[must_use]
pub fn business_date<T: TimeZone>(at: &DateTime<T>) -> String {
    at.with_timezone(&BUSINESS_TZ)
        .format("%Y-%m-%d")
        .to_string()
}

/// A leaderboard period (FR-LB-04).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Period {
    All,
    Year(i32),
    Month(i32, u32),
}

impl Period {
    #[must_use]
    pub const fn kind(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Year(_) => "year",
            Self::Month(..) => "month",
        }
    }

    /// `[from, to)` in UTC; `None` for all time.
    #[must_use]
    pub fn bounds(self) -> (Option<DateTime<FixedOffset>>, Option<DateTime<FixedOffset>>) {
        match self {
            Self::All => (None, None),
            Self::Year(y) => (Some(month_start(y, 1)), Some(month_start(y + 1, 1))),
            Self::Month(y, m) => {
                let (ny, nm) = add_months(y, m, 1);
                (Some(month_start(y, m)), Some(month_start(ny, nm)))
            }
        }
    }

    #[must_use]
    pub fn label(self) -> String {
        match self {
            Self::All => "All time".to_string(),
            Self::Year(y) => y.to_string(),
            Self::Month(y, m) => {
                format!("{} {y}", MONTH_NAMES[(m as usize).saturating_sub(1) % 12])
            }
        }
    }

    #[must_use]
    pub fn view(self) -> LeaderboardPeriodView {
        let (year, month) = match self {
            Self::All => (None, None),
            Self::Year(y) => (Some(y), None),
            Self::Month(y, m) => (Some(y), Some(m)),
        };
        LeaderboardPeriodView {
            kind: self.kind().to_string(),
            year,
            month,
            label: self.label(),
        }
    }

    /// Validate `period`, `year` and `month` (design 5.2) against the business time of `now`.
    ///
    /// # Errors
    /// 400 `period` `invalid_period`, `year` `out_of_range` or `month` `out_of_range`.
    pub fn parse<T: TimeZone>(
        period: Option<&str>,
        year: Option<&str>,
        month: Option<&str>,
        now: &DateTime<T>,
    ) -> Result<Self, AppError> {
        let (current_year, current_month) = business_month_of(now);
        let kind = match period.map(str::trim) {
            None | Some("" | "all") => "all",
            Some("year") => "year",
            Some("month") => "month",
            Some(_) => {
                return Err(AppError::validation(
                    "period",
                    "invalid_period",
                    "period must be all, year or month.",
                ))
            }
        };
        let month_given = month.is_some_and(|m| !m.trim().is_empty());
        if kind != "month" && month_given {
            return Err(AppError::validation(
                "month",
                "out_of_range",
                "month is only allowed with period=month.",
            ));
        }
        if kind == "all" {
            return Ok(Self::All);
        }
        let year = year
            .and_then(|y| y.trim().parse::<i32>().ok())
            .filter(|y| (2000..=current_year).contains(y))
            .ok_or_else(|| {
                AppError::validation(
                    "year",
                    "out_of_range",
                    "year must be between 2000 and the current year.",
                )
            })?;
        if kind == "year" {
            return Ok(Self::Year(year));
        }
        let month = month
            .and_then(|m| m.trim().parse::<u32>().ok())
            .filter(|m| (1..=12).contains(m))
            .filter(|m| year < current_year || *m <= current_month)
            .ok_or_else(|| {
                AppError::validation(
                    "month",
                    "out_of_range",
                    "month must be between 1 and 12 and not after the current month.",
                )
            })?;
        Ok(Self::Month(year, month))
    }
}

/// Raw `GET /api/v1/community/leaderboard` query. Values are parsed by [`LeaderboardParams::parse`]
/// so every invalid value answers the design 5.2 field error.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct LeaderboardQuery {
    pub period: Option<String>,
    pub year: Option<String>,
    pub month: Option<String>,
    pub page: Option<String>,
    pub page_size: Option<String>,
    pub as_of: Option<String>,
}

/// Validated leaderboard parameters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LeaderboardParams {
    pub period: Period,
    pub page: u64,
    pub page_size: u64,
    pub as_of: Option<i64>,
}

/// Default list page size (FR-LB-12).
pub const DEFAULT_PAGE_SIZE: u64 = 25;

/// Parse an optional bounded integer page parameter.
///
/// # Errors
/// 400 for the field when it is not an integer within `min..=max`.
pub fn parse_bounded(
    field: &str,
    raw: Option<&str>,
    default: u64,
    max: u64,
) -> Result<u64, AppError> {
    match raw.map(str::trim) {
        None | Some("") => Ok(default),
        Some(value) => value
            .parse::<u64>()
            .ok()
            .filter(|n| (1..=max).contains(n))
            .ok_or_else(|| {
                AppError::validation(
                    field,
                    "range",
                    &format!("{field} must be between 1 and {max}."),
                )
            }),
    }
}

impl LeaderboardParams {
    /// Validate the raw query (design 5.2).
    ///
    /// # Errors
    /// 400 with the field and code of design 5.2.
    pub fn parse<T: TimeZone>(
        query: &LeaderboardQuery,
        now: &DateTime<T>,
    ) -> Result<Self, AppError> {
        let period = Period::parse(
            query.period.as_deref(),
            query.year.as_deref(),
            query.month.as_deref(),
            now,
        )?;
        let page = parse_bounded("page", query.page.as_deref(), 1, 1_000)?;
        let page_size = parse_bounded(
            "page_size",
            query.page_size.as_deref(),
            DEFAULT_PAGE_SIZE,
            100,
        )?;
        let as_of = match query.as_of.as_deref().map(str::trim) {
            None | Some("") => None,
            Some(raw) => Some(raw.parse::<i64>().ok().filter(|n| *n >= 0).ok_or_else(|| {
                AppError::validation(
                    "as_of",
                    "invalid_revision",
                    "as_of must be a non-negative integer revision.",
                )
            })?),
        };
        Ok(Self {
            period,
            page,
            page_size,
            as_of,
        })
    }
}

/// The first reason that applies, in the order `profile_private`, `not_opted_in`, `no_points`
/// (FR-LB-14), or `None` for an eligible member with points.
#[must_use]
pub fn viewer_reason(
    status: AccountStatus,
    public_profile_enabled: bool,
    opted_in: bool,
    total: i64,
) -> Option<&'static str> {
    if status != AccountStatus::Active || !public_profile_enabled {
        Some("profile_private")
    } else if !opted_in {
        Some("not_opted_in")
    } else if total <= 0 {
        Some("no_points")
    } else {
        debug_assert!(policies::is_publicly_listed(
            status,
            public_profile_enabled,
            opted_in
        ));
        None
    }
}

/// The ranking statement of design 4.11. Parameters: `$1 from` (NULL for all time), `$2 to`
/// (exclusive), `$3 as_of`, `$4 viewer id` (NULL for guests), `$5 offset` and `$6 limit` of the
/// list (ranks 4 and up).
///
/// It computes the design's definitions with three changes of form, measured against the
/// 200,000-row budget (`tests/services/contributions_perf.rs`) and checked against a naive
/// reference over crafted ledgers (`tests/services/contributions_ranking.rs`):
///
/// - **Reached time without a window pass for most members.** Order a member's rows by
///   `(contributed_at, id)`. Points are never 0. When the last row is positive, the running total
///   before it is below the total, so the total was reached at the last row: `MAX(contributed_at)`.
///   The last row is positive whenever the newest positive row is strictly newer than the newest
///   negative one, which one plain, parallel-safe aggregate (`totals`) tells.
/// - **Suffix sums for the rest.** For the other members (newest row negative, or a tie at the
///   newest instant), let `S_k` be the sum of rows `k..n`. The running total after row `k - 1` is
///   `T - S_k`, so "the first row after the last row whose running total is below `T`" is the last
///   row with `S_k > 0`, and its `contributed_at` is the largest among rows with `S_k > 0`. One
///   descending window pass over those members' rows only (`late`, through the
///   `(member_user_id, contributed_at, id)` index) finds it.
/// - **Events contributed for the returned rows only.** The grouped `HAVING SUM(points) > 0`
///   aggregate runs per returned member (at most `3 + limit + 1`) through the same index, instead
///   of over every member. Ranking never depends on it.
///
/// Run it inside [`begin_public_read`], which turns JIT compilation off and plans with the actual
/// parameters (custom plans).
#[must_use]
pub fn ranking_sql() -> String {
    format!(
        "WITH totals AS (
           SELECT member_user_id, SUM(points)::bigint AS total,
                  MAX(contributed_at) AS last_at,
                  MAX(contributed_at) FILTER (WHERE points > 0) AS last_positive_at,
                  MAX(contributed_at) FILTER (WHERE points < 0) AS last_negative_at
             FROM contribution_entries
            WHERE revision <= $3
              AND ($1::timestamptz IS NULL OR contributed_at >= $1)
              AND ($2::timestamptz IS NULL OR contributed_at <  $2)
            GROUP BY member_user_id
         ), suffix AS (
           SELECT e.member_user_id, e.contributed_at,
                  SUM(e.points) OVER (PARTITION BY e.member_user_id ORDER BY e.contributed_at DESC, e.id DESC
                                      ROWS BETWEEN UNBOUNDED PRECEDING AND CURRENT ROW) AS suffix_total
             FROM contribution_entries e
            WHERE e.member_user_id IN (
                    SELECT member_user_id FROM totals
                     WHERE last_negative_at >= COALESCE(last_positive_at, '-infinity'::timestamptz))
              AND e.revision <= $3
              AND ($1::timestamptz IS NULL OR e.contributed_at >= $1)
              AND ($2::timestamptz IS NULL OR e.contributed_at <  $2)
         ), late AS (
           SELECT member_user_id,
                  COALESCE(MAX(contributed_at) FILTER (WHERE suffix_total > 0), MIN(contributed_at))
                    AS reached_at
             FROM suffix GROUP BY member_user_id
         ), standing AS (
           SELECT t.member_user_id, t.total, COALESCE(l.reached_at, t.last_at) AS reached_at
             FROM totals t LEFT JOIN late l ON l.member_user_id = t.member_user_id
         ), ranked AS MATERIALIZED (
           SELECT st.member_user_id, st.total, st.reached_at,
                  ROW_NUMBER() OVER (ORDER BY st.total DESC, st.reached_at ASC, st.member_user_id ASC) AS rank
             FROM standing st
             JOIN users u ON u.id = st.member_user_id
             LEFT JOIN member_leaderboard_settings s ON s.user_id = u.id
            WHERE {PUBLIC_ELIGIBILITY_SQL} AND st.total > 0
         ), picked AS (
           SELECT 'podium'::text AS section, r.member_user_id, r.total, r.reached_at, r.rank
             FROM ranked r WHERE r.rank <= {PODIUM_SIZE}
           UNION ALL (SELECT 'page'::text, r.member_user_id, r.total, r.reached_at, r.rank
                        FROM ranked r WHERE r.rank > {PODIUM_SIZE} ORDER BY r.rank OFFSET $5 LIMIT $6)
           UNION ALL SELECT 'viewer'::text, st.member_user_id, st.total, st.reached_at, r.rank
             FROM standing st LEFT JOIN ranked r ON r.member_user_id = st.member_user_id
            WHERE st.member_user_id = $4
         )
         SELECT p.section, p.member_user_id, p.total, p.reached_at, ev.events_contributed, p.rank
           FROM picked p
          CROSS JOIN LATERAL (
            SELECT COUNT(*)::bigint AS events_contributed
              FROM (SELECT e.event_pid
                      FROM contribution_entries e
                     WHERE e.member_user_id = p.member_user_id
                       AND e.event_pid IS NOT NULL
                       AND e.revision <= $3
                       AND ($1::timestamptz IS NULL OR e.contributed_at >= $1)
                       AND ($2::timestamptz IS NULL OR e.contributed_at <  $2)
                     GROUP BY e.event_pid HAVING SUM(e.points) > 0) n
          ) ev
         UNION ALL SELECT 'count'::text, NULL::bigint, COUNT(*)::bigint, NULL::timestamptz, NULL::bigint, NULL::bigint
           FROM ranked"
    )
}

/// One row of the ranking statement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RankedRow {
    pub member_user_id: i64,
    pub total: i64,
    pub reached_at: DateTime<FixedOffset>,
    pub events_contributed: i64,
    /// `None` for a viewer who is not ranked.
    pub rank: Option<i64>,
}

/// The sections of one ranking statement.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ranking {
    pub podium: Vec<RankedRow>,
    pub page: Vec<RankedRow>,
    pub viewer: Option<RankedRow>,
    pub ranked_members: i64,
}

/// Run the ranking statement.
///
/// # Errors
/// A database error.
pub async fn rank<C: ConnectionTrait>(
    db: &C,
    period: Period,
    as_of: i64,
    viewer_id: Option<i64>,
    offset: i64,
    limit: i64,
) -> Result<Ranking, DbErr> {
    let (from, to) = period.bounds();
    let rows = db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            ranking_sql(),
            [
                from.into(),
                to.into(),
                as_of.into(),
                viewer_id.into(),
                offset.into(),
                limit.into(),
            ],
        ))
        .await?;
    let mut out = Ranking::default();
    for row in rows {
        let section: String = row.try_get("", "section")?;
        if section == "count" {
            out.ranked_members = row.try_get::<Option<i64>>("", "total")?.unwrap_or(0);
            continue;
        }
        let ranked = RankedRow {
            member_user_id: row.try_get("", "member_user_id")?,
            total: row.try_get("", "total")?,
            reached_at: row.try_get("", "reached_at")?,
            events_contributed: row.try_get("", "events_contributed")?,
            rank: row.try_get("", "rank")?,
        };
        match section.as_str() {
            "podium" => out.podium.push(ranked),
            "page" => out.page.push(ranked),
            _ => out.viewer = Some(ranked),
        }
    }
    out.podium.sort_by_key(|r| r.rank);
    out.page.sort_by_key(|r| r.rank);
    Ok(out)
}

/// The revision a read uses (design 3.6, 4.10 with plan R3-9).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RevisionChoice {
    pub revision: i64,
    pub latest: i64,
    pub snapshot_expired: bool,
}

/// Current ledger revision as seen by the read transaction.
///
/// # Errors
/// A database error.
pub async fn current_revision<C: ConnectionTrait>(db: &C) -> Result<i64, DbErr> {
    let row = db
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            "SELECT revision FROM contribution_ledger_state WHERE id = 1",
        ))
        .await?;
    row.map_or(Ok(0), |r| r.try_get("", "revision"))
}

/// Choose the revision: absent or equal to the current one, the current one; above it, the
/// current one with `snapshot_expired` (R3-9); below it, `as_of` while revision `as_of + 1` was
/// committed less than 30 minutes ago, else the current one with `snapshot_expired`.
///
/// # Errors
/// A database error.
pub async fn choose_revision<C: ConnectionTrait>(
    db: &C,
    as_of: Option<i64>,
) -> Result<RevisionChoice, DbErr> {
    let latest = current_revision(db).await?;
    let current = RevisionChoice {
        revision: latest,
        latest,
        snapshot_expired: false,
    };
    let Some(as_of) = as_of else {
        return Ok(current);
    };
    if as_of == latest {
        return Ok(current);
    }
    if as_of > latest {
        return Ok(RevisionChoice {
            snapshot_expired: true,
            ..current
        });
    }
    let fresh = db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            format!(
                "SELECT COALESCE(min(recorded_at) >= now() - interval '{SNAPSHOT_WINDOW_MINUTES} minutes', false) AS fresh
                   FROM contribution_entries
                  WHERE revision = $1 + 1"
            ),
            [as_of.into()],
        ))
        .await?
        .map(|r| r.try_get::<bool>("", "fresh"))
        .transpose()?
        .unwrap_or(false);
    Ok(if fresh {
        RevisionChoice {
            revision: as_of,
            latest,
            snapshot_expired: false,
        }
    } else {
        RevisionChoice {
            snapshot_expired: true,
            ..current
        }
    })
}

/// The newest `recorded_at` within `revision` (served by the `(revision)` index).
///
/// # Errors
/// A database error.
pub async fn revision_updated_at<C: ConnectionTrait>(
    db: &C,
    revision: i64,
) -> Result<Option<String>, DbErr> {
    if revision <= 0 {
        return Ok(None);
    }
    let row = db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT max(recorded_at) AS at FROM contribution_entries WHERE revision = $1",
            [revision.into()],
        ))
        .await?;
    Ok(row
        .map(|r| r.try_get::<Option<DateTime<FixedOffset>>>("", "at"))
        .transpose()?
        .flatten()
        .map(rfc3339))
}

/// The public avatar URL of a member's active avatar.
#[must_use]
pub fn avatar_url(member_pid: Uuid, avatar_pid: Option<Uuid>) -> Option<String> {
    avatar_pid.map(|a| format!("/api/v1/members/{member_pid}/avatar/{a}"))
}

/// Name, pid and active avatar of `member_ids`, in one statement (no N+1).
///
/// # Errors
/// A database error.
pub async fn display_data<C: ConnectionTrait>(
    db: &C,
    member_ids: &[i64],
) -> Result<HashMap<i64, ContributionMemberRefView>, DbErr> {
    if member_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows = db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT u.id, u.pid, u.name, a.pid AS avatar_pid
               FROM users u
               LEFT JOIN user_avatars a ON a.user_id = u.id AND a.status = 'active'
              WHERE u.id = ANY($1::bigint[])",
            vec![Value::from(member_ids.to_vec())],
        ))
        .await?;
    let mut out = HashMap::with_capacity(rows.len());
    for row in rows {
        let id: i64 = row.try_get("", "id")?;
        let pid: Uuid = row.try_get("", "pid")?;
        let avatar: Option<Uuid> = row.try_get("", "avatar_pid")?;
        out.insert(
            id,
            ContributionMemberRefView {
                id: pid,
                name: row.try_get("", "name")?,
                avatar_url: avatar_url(pid, avatar),
            },
        );
    }
    Ok(out)
}

/// Account status, profile visibility and opt-in of one member.
///
/// # Errors
/// A database error, or an unknown stored status.
pub async fn listing_state<C: ConnectionTrait>(
    db: &C,
    user_id: i64,
) -> Result<Option<(AccountStatus, bool, bool)>, AppError> {
    let row = db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT u.status, u.public_profile_enabled, COALESCE(s.opted_in, FALSE) AS opted_in
               FROM users u
               LEFT JOIN member_leaderboard_settings s ON s.user_id = u.id
              WHERE u.id = $1",
            [user_id.into()],
        ))
        .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let status: AccountStatus = row.try_get::<String>("", "status")?.parse()?;
    Ok(Some((
        status,
        row.try_get("", "public_profile_enabled")?,
        row.try_get("", "opted_in")?,
    )))
}

fn entry_view(
    row: &RankedRow,
    display: &HashMap<i64, ContributionMemberRefView>,
    viewer_id: Option<i64>,
) -> Option<LeaderboardEntryView> {
    Some(LeaderboardEntryView {
        rank: row.rank?,
        member: display.get(&row.member_user_id)?.clone(),
        total_points: row.total,
        events_contributed: row.events_contributed,
        is_viewer: viewer_id == Some(row.member_user_id),
    })
}

/// `GET /api/v1/community/leaderboard`, inside the caller's `REPEATABLE READ READ ONLY`
/// transaction: the revision choice, one ranking statement, the display data and the viewer's
/// listing state.
///
/// # Errors
/// A database error.
pub async fn leaderboard(
    tx: &DatabaseTransaction,
    viewer: Option<&Actor>,
    params: &LeaderboardParams,
) -> Result<LeaderboardView, AppError> {
    let choice = choose_revision(tx, params.as_of).await?;
    let viewer_id = viewer.map(|v| v.id);
    let offset = i64::try_from((params.page - 1) * params.page_size).unwrap_or(i64::MAX);
    let limit = i64::try_from(params.page_size).unwrap_or(25);
    let ranking = rank(tx, params.period, choice.revision, viewer_id, offset, limit).await?;
    let mut ids: Vec<i64> = ranking
        .podium
        .iter()
        .chain(ranking.page.iter())
        .map(|r| r.member_user_id)
        .collect();
    ids.sort_unstable();
    ids.dedup();
    let display = display_data(tx, &ids).await?;
    let podium: Vec<LeaderboardEntryView> = ranking
        .podium
        .iter()
        .filter_map(|r| entry_view(r, &display, viewer_id))
        .collect();
    let items: Vec<LeaderboardEntryView> = ranking
        .page
        .iter()
        .filter_map(|r| entry_view(r, &display, viewer_id))
        .collect();
    let listed_items = u64::try_from((ranking.ranked_members - PODIUM_SIZE).max(0)).unwrap_or(0);
    let meta = PageMeta {
        page: params.page,
        page_size: params.page_size,
        total_pages: listed_items.div_ceil(params.page_size),
        total_items: listed_items,
    };
    let list_range = match (items.first(), items.last()) {
        (Some(first), Some(last)) => Some(LeaderboardRangeView {
            first: first.rank,
            last: last.rank,
        }),
        _ => None,
    };
    let viewer_view = match viewer {
        None => None,
        Some(actor) => {
            let (total, events, rank) = ranking
                .viewer
                .as_ref()
                .map_or((0, 0, None), |v| (v.total, v.events_contributed, v.rank));
            let (status, public, opted_in) =
                listing_state(tx, actor.id)
                    .await?
                    .unwrap_or((actor.status, false, false));
            let reason = if rank.is_some() {
                None
            } else {
                Some(viewer_reason(status, public, opted_in, total).unwrap_or("no_points"))
            };
            Some(LeaderboardViewerView {
                eligible: rank.is_some(),
                reason: reason.map(str::to_string),
                rank,
                total_points: total,
                events_contributed: events,
                contributions_url: format!("/members/{}/contributions", actor.pid),
            })
        }
    };
    Ok(LeaderboardView {
        period: params.period.view(),
        revision: choice.revision,
        latest_revision: choice.latest,
        snapshot_expired: choice.snapshot_expired,
        updated_at: revision_updated_at(tx, choice.revision).await?,
        podium,
        items,
        meta,
        ranked_members: ranking.ranked_members,
        list_range,
        viewer: viewer_view,
    })
}

/// `GET /api/v1/community/contributions/config`. With the switch off, the disabled shape.
///
/// # Errors
/// A database error.
pub async fn config<C: ConnectionTrait, T: TimeZone>(
    db: &C,
    enabled: bool,
    now: &DateTime<T>,
) -> Result<ContributionsConfigView, AppError> {
    if !enabled {
        return Ok(ContributionsConfigView {
            leaderboard_enabled: false,
            earliest_period: None,
            rules: Vec::new(),
        });
    }
    let earliest: Option<DateTime<FixedOffset>> = db
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            "SELECT min(contributed_at) AS at FROM contribution_entries",
        ))
        .await?
        .map(|r| r.try_get::<Option<DateTime<FixedOffset>>>("", "at"))
        .transpose()?
        .flatten();
    let timeline = RuleTimeline::load(db).await?;
    let now = now.with_timezone(&Utc).fixed_offset();
    let rules = ContributionKind::RULE_KINDS
        .iter()
        .filter_map(|kind| {
            let rule = timeline.rule_at(*kind, now)?;
            rule.enabled.then(|| ContributionRuleSummaryView {
                kind: kind.as_str().to_string(),
                label: kind.label().to_string(),
                points: rule.points,
                automatic: !matches!(
                    kind,
                    ContributionKind::OrganizerDuty | ContributionKind::SpecialContribution
                ),
            })
        })
        .collect();
    Ok(ContributionsConfigView {
        leaderboard_enabled: true,
        earliest_period: earliest.map(|t| month_key(&t)),
        rules,
    })
}

/// The public read transaction: `REPEATABLE READ READ ONLY` (design 4.10).
///
/// Two planner settings are local to it, for the ranking statement's 150 ms budget (design 2.3):
///
/// - `jit = off`. The statement's estimated cost passes `jit_above_cost`, and compiling it took
///   about 115 ms of a 245 ms run over 200,000 rows, more than it saved.
/// - `plan_cache_mode = force_custom_plan`. Prepared statements are cached per connection, and the
///   generic plan of the `$1 IS NULL OR ...` period filter cannot use the actual bounds, which
///   made the all-time board about 1.7 times slower.
///
/// # Errors
/// A database error.
pub async fn begin_public_read(
    db: &sea_orm::DatabaseConnection,
) -> Result<DatabaseTransaction, AppError> {
    use sea_orm::TransactionTrait;
    let tx = db
        .begin_with_config(
            Some(sea_orm::IsolationLevel::RepeatableRead),
            Some(sea_orm::AccessMode::ReadOnly),
        )
        .await?;
    tx.execute_unprepared("SET LOCAL jit = off; SET LOCAL plan_cache_mode = force_custom_plan")
        .await?;
    Ok(tx)
}

/// `GET /api/v1/community/leaderboard`: validate the query, then read in one public read
/// transaction.
///
/// # Errors
/// 400 for invalid parameters; a database error.
pub async fn read_leaderboard(
    db: &sea_orm::DatabaseConnection,
    viewer: Option<&Actor>,
    query: &LeaderboardQuery,
) -> Result<LeaderboardView, AppError> {
    let params = LeaderboardParams::parse(query, &Utc::now())?;
    let tx = begin_public_read(db).await?;
    let view = leaderboard(&tx, viewer, &params).await?;
    tx.commit().await?;
    Ok(view)
}

/// `GET /api/v1/community/contributions/config`.
///
/// # Errors
/// A database error.
pub async fn read_config(
    db: &sea_orm::DatabaseConnection,
    enabled: bool,
) -> Result<ContributionsConfigView, AppError> {
    if !enabled {
        return config(db, false, &Utc::now()).await;
    }
    let tx = begin_public_read(db).await?;
    let view = config(&tx, true, &Utc::now()).await?;
    tx.commit().await?;
    Ok(view)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utc(y: i32, m: u32, d: u32, h: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(y, m, d, h, 0, 0).unwrap()
    }

    #[test]
    fn month_and_year_bounds_start_at_17_utc_the_day_before() {
        let (from, to) = Period::Month(2026, 1).bounds();
        assert_eq!(from.unwrap().to_utc(), utc(2025, 12, 31, 17));
        assert_eq!(to.unwrap().to_utc(), utc(2026, 1, 31, 17));
        let (from, to) = Period::Month(2026, 12).bounds();
        assert_eq!(from.unwrap().to_utc(), utc(2026, 11, 30, 17));
        assert_eq!(to.unwrap().to_utc(), utc(2026, 12, 31, 17));
        let (from, to) = Period::Year(2026).bounds();
        assert_eq!(from.unwrap().to_utc(), utc(2025, 12, 31, 17));
        assert_eq!(to.unwrap().to_utc(), utc(2026, 12, 31, 17));
        assert_eq!(Period::All.bounds(), (None, None));
    }

    #[test]
    fn business_month_and_date_follow_ho_chi_minh() {
        assert_eq!(business_month_of(&utc(2026, 1, 31, 16)), (2026, 1));
        assert_eq!(business_month_of(&utc(2026, 1, 31, 17)), (2026, 2));
        assert_eq!(month_key(&utc(2025, 12, 31, 17)), "2026-01");
        assert_eq!(business_date(&utc(2026, 3, 9, 18)), "2026-03-10");
        assert_eq!(add_months(2026, 1, -1), (2025, 12));
        assert_eq!(add_months(2026, 12, 1), (2027, 1));
        assert_eq!(add_months(2026, 3, -23), (2024, 4));
    }

    #[test]
    fn labels() {
        assert_eq!(Period::All.label(), "All time");
        assert_eq!(Period::Year(2026).label(), "2026");
        assert_eq!(Period::Month(2026, 12).label(), "December 2026");
    }

    #[test]
    fn period_parameters_are_validated() {
        let now = utc(2026, 12, 20, 2);
        assert_eq!(Period::parse(None, None, None, &now).unwrap(), Period::All);
        assert_eq!(
            Period::parse(Some("month"), Some("2026"), Some("12"), &now).unwrap(),
            Period::Month(2026, 12)
        );
        assert_eq!(
            Period::parse(Some("year"), Some("2000"), None, &now).unwrap(),
            Period::Year(2000)
        );
        let code = |r: Result<Period, AppError>| match r.unwrap_err() {
            AppError::ValidationFailed(v) => {
                let (field, errors) = v.as_object().unwrap().iter().next().unwrap();
                format!("{field}:{}", errors[0]["code"].as_str().unwrap())
            }
            other => panic!("{other:?}"),
        };
        assert_eq!(
            code(Period::parse(Some("week"), None, None, &now)),
            "period:invalid_period"
        );
        assert_eq!(
            code(Period::parse(Some("year"), None, None, &now)),
            "year:out_of_range"
        );
        assert_eq!(
            code(Period::parse(Some("year"), Some("1999"), None, &now)),
            "year:out_of_range"
        );
        assert_eq!(
            code(Period::parse(Some("year"), Some("2027"), None, &now)),
            "year:out_of_range"
        );
        assert_eq!(
            code(Period::parse(Some("year"), Some("2026"), Some("3"), &now)),
            "month:out_of_range"
        );
        assert_eq!(
            code(Period::parse(Some("all"), None, Some("3"), &now)),
            "month:out_of_range"
        );
        assert_eq!(
            code(Period::parse(Some("month"), Some("2026"), None, &now)),
            "month:out_of_range"
        );
        assert_eq!(
            code(Period::parse(Some("month"), Some("2026"), Some("13"), &now)),
            "month:out_of_range"
        );
        // December 2026 in Ho Chi Minh starts at 2026-11-30 17:00 UTC.
        let late_november = utc(2026, 11, 30, 16);
        assert_eq!(
            code(Period::parse(
                Some("month"),
                Some("2026"),
                Some("12"),
                &late_november
            )),
            "month:out_of_range"
        );
        let december = utc(2026, 11, 30, 17);
        assert!(Period::parse(Some("month"), Some("2026"), Some("12"), &december).is_ok());
    }

    #[test]
    fn page_and_as_of_parameters_are_validated() {
        let now = utc(2026, 12, 20, 2);
        let q = |page: Option<&str>, size: Option<&str>, as_of: Option<&str>| LeaderboardQuery {
            page: page.map(str::to_string),
            page_size: size.map(str::to_string),
            as_of: as_of.map(str::to_string),
            ..LeaderboardQuery::default()
        };
        let p = LeaderboardParams::parse(&q(None, None, None), &now).unwrap();
        assert_eq!((p.page, p.page_size, p.as_of), (1, 25, None));
        let p = LeaderboardParams::parse(&q(Some("1000"), Some("100"), Some("0")), &now).unwrap();
        assert_eq!((p.page, p.page_size, p.as_of), (1000, 100, Some(0)));
        for bad in [
            q(Some("0"), None, None),
            q(Some("1001"), None, None),
            q(None, Some("101"), None),
            q(None, Some("x"), None),
            q(None, None, Some("-1")),
            q(None, None, Some("1.5")),
        ] {
            assert!(matches!(
                LeaderboardParams::parse(&bad, &now),
                Err(AppError::ValidationFailed(_))
            ));
        }
    }

    #[test]
    fn viewer_reasons_follow_their_precedence() {
        use AccountStatus::Active;
        assert_eq!(
            viewer_reason(Active, false, false, 0),
            Some("profile_private")
        );
        assert_eq!(
            viewer_reason(Active, false, true, 50),
            Some("profile_private")
        );
        assert_eq!(
            viewer_reason(AccountStatus::Suspended, true, true, 50),
            Some("profile_private")
        );
        assert_eq!(viewer_reason(Active, true, false, 0), Some("not_opted_in"));
        assert_eq!(viewer_reason(Active, true, true, 0), Some("no_points"));
        assert_eq!(viewer_reason(Active, true, true, -5), Some("no_points"));
        assert_eq!(viewer_reason(Active, true, true, 5), None);
    }

    #[test]
    fn the_ranking_statement_uses_the_shared_eligibility_fragment() {
        let sql = ranking_sql();
        assert!(sql.contains(PUBLIC_ELIGIBILITY_SQL));
        assert!(sql.contains("ranked AS MATERIALIZED"));
        assert!(!sql.contains("SELECT COUNT(*) FROM contribution_entries"));
    }
}
