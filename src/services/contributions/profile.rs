//! A member's public contribution page (design 4.10, FR-LB-20..25): the summary (totals,
//! all-time rank, latest badge, breakdown, trend) and the paged history.
//!
//! Access: a publicly eligible member, or the active owner; anything else answers 404 with the
//! member profile's shape. Public viewers get `counted` history rows only, always with
//! `replaces_earlier_entry: false`. Both reads run in the caller's `REPEATABLE READ READ ONLY`
//! transaction and always use the current revision (no `as_of`).

use std::collections::HashMap;

use chrono::{DateTime, FixedOffset, TimeZone, Utc};
use sea_orm::{
    ConnectionTrait, DatabaseTransaction, DbBackend, EntityTrait, QueryFilter, Statement,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{
    ranking::{self, add_months, business_date, business_month_of, month_start, Period},
    ContributionKind,
};
use crate::{
    authz::{policies, AccountStatus, Actor},
    errors::AppError,
    models::_entities::users,
    views::{
        common::PageMeta,
        contributions::{
            ContributionAdjustmentsView, ContributionBadgeView, ContributionBreakdownItemView,
            ContributionHistoryEventView, ContributionHistoryItemView,
            ContributionHistoryTopicView, ContributionHistoryView, ContributionMemberRefView,
            ContributionSummaryView, ContributionTrendPointView,
        },
    },
};

/// `GET /api/v1/members/{member_id}/contributions` query. It has no `as_of`: the summary always
/// answers for the current revision (AC 22).
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct ContributionSummaryQuery {
    pub months: Option<String>,
}

/// `GET /api/v1/members/{member_id}/contributions/history` query.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct ContributionHistoryQuery {
    pub page: Option<String>,
    pub page_size: Option<String>,
}

/// Default and largest history page size.
pub const HISTORY_DEFAULT_PAGE_SIZE: u64 = 20;
pub const HISTORY_MAX_PAGE_SIZE: u64 = 50;

impl ContributionSummaryQuery {
    /// `months`: 12 (default) or 24.
    ///
    /// # Errors
    /// 400 `months` `invalid`.
    pub fn months(&self) -> Result<u32, AppError> {
        match self.months.as_deref().map(str::trim) {
            None | Some("") | Some("12") => Ok(12),
            Some("24") => Ok(24),
            Some(_) => Err(AppError::validation(
                "months",
                "invalid",
                "months must be 12 or 24.",
            )),
        }
    }
}

impl ContributionHistoryQuery {
    /// `(page, page_size)`: 1..1000 (default 1) and 1..50 (default 20).
    ///
    /// # Errors
    /// 400 per field.
    pub fn paging(&self) -> Result<(u64, u64), AppError> {
        Ok((
            ranking::parse_bounded("page", self.page.as_deref(), 1, 1_000)?,
            ranking::parse_bounded(
                "page_size",
                self.page_size.as_deref(),
                HISTORY_DEFAULT_PAGE_SIZE,
                HISTORY_MAX_PAGE_SIZE,
            )?,
        ))
    }
}

/// Active award and adjustment points of one member by kind (`$1` member id).
pub const BREAKDOWN_SQL: &str =
    "SELECT e.kind, e.entry_type, SUM(e.points)::bigint AS points, COUNT(*)::bigint AS entries
   FROM contribution_entries e
  WHERE e.member_user_id = $1
    AND e.entry_type IN ('award', 'adjustment')
    AND NOT EXISTS (SELECT 1 FROM contribution_entries r WHERE r.reverses_entry_id = e.id)
  GROUP BY e.kind, e.entry_type";

/// Signed points and events with a positive net per business month (`$1` member id, `$2` the
/// window start).
pub const TREND_SQL: &str = "WITH scoped AS (
   SELECT to_char(e.contributed_at AT TIME ZONE 'Asia/Ho_Chi_Minh', 'YYYY-MM') AS month,
          e.event_pid, e.points
     FROM contribution_entries e
    WHERE e.member_user_id = $1 AND e.contributed_at >= $2
 ), per_event AS (
   SELECT month, event_pid FROM scoped
    WHERE event_pid IS NOT NULL
    GROUP BY month, event_pid HAVING SUM(points) > 0
 )
 SELECT m.month, m.points, COALESCE(pe.events, 0)::bigint AS events
   FROM (SELECT month, SUM(points)::bigint AS points FROM scoped GROUP BY month) m
   LEFT JOIN (SELECT month, COUNT(*)::bigint AS events FROM per_event GROUP BY month) pe
     USING (month)";

/// The member's most recent badge, like the profile's badge section (`$1` member id).
pub const LATEST_BADGE_SQL: &str = "SELECT b.name, b.icon_key
   FROM user_badges ub
   JOIN badges b ON b.id = ub.badge_id
   LEFT JOIN events e ON e.id = ub.event_id
  WHERE ub.user_id = $1 AND (e.id IS NULL OR e.status <> 'draft')
  ORDER BY ub.awarded_at DESC, ub.id DESC
  LIMIT 1";

/// The member a contribution page shows, after the access check.
#[derive(Debug, Clone)]
pub struct Target {
    pub user: users::Model,
    pub is_owner: bool,
    pub publicly_listed: bool,
}

/// Resolve `member_id` for `viewer`: a publicly eligible member, or the active owner. Anything
/// else (bad id, unknown member, not eligible) is 404.
///
/// # Errors
/// `AppError::NotFound`; a database error.
pub async fn resolve_target<C: ConnectionTrait>(
    db: &C,
    viewer: Option<&Actor>,
    member_id_raw: &str,
) -> Result<Target, AppError> {
    let pid = Uuid::parse_str(member_id_raw.trim()).map_err(|_| AppError::NotFound)?;
    let user = users::Entity::find()
        .filter(sea_orm::ColumnTrait::eq(&users::Column::Pid, pid))
        .one(db)
        .await?
        .ok_or(AppError::NotFound)?;
    let (status, public, opted_in) = ranking::listing_state(db, user.id)
        .await?
        .ok_or(AppError::NotFound)?;
    let is_owner = viewer.is_some_and(|v| v.id == user.id && v.status == AccountStatus::Active);
    let publicly_listed = policies::is_publicly_listed(status, public, opted_in);
    if !publicly_listed && !is_owner {
        return Err(AppError::NotFound);
    }
    Ok(Target {
        user,
        is_owner,
        publicly_listed,
    })
}

async fn member_ref<C: ConnectionTrait>(
    db: &C,
    user: &users::Model,
) -> Result<ContributionMemberRefView, AppError> {
    let display = ranking::display_data(db, &[user.id]).await?;
    Ok(display
        .get(&user.id)
        .cloned()
        .unwrap_or(ContributionMemberRefView {
            id: user.pid,
            name: user.name.clone(),
            avatar_url: None,
        }))
}

/// `share_percent` with one decimal.
#[must_use]
pub fn share_percent(points: i64, total_positive: i64) -> f64 {
    if total_positive <= 0 {
        return 0.0;
    }
    #[allow(clippy::cast_precision_loss)]
    let raw = (points as f64) * 100.0 / (total_positive as f64);
    (raw * 10.0).round() / 10.0
}

/// The business months of a trend window ending with the month of `now`, oldest first.
#[must_use]
pub fn trend_months<T: TimeZone>(now: &DateTime<T>, months: u32) -> Vec<(i32, u32)> {
    let (y, m) = business_month_of(now);
    let span = i32::try_from(months).unwrap_or(12);
    (0..span)
        .rev()
        .map(|back| add_months(y, m, -back))
        .collect()
}

/// `GET /api/v1/members/{member_id}/contributions`.
///
/// # Errors
/// `AppError::NotFound`; a database error.
pub async fn summary(
    tx: &DatabaseTransaction,
    viewer: Option<&Actor>,
    member_id_raw: &str,
    months: u32,
    now: DateTime<Utc>,
) -> Result<ContributionSummaryView, AppError> {
    let target = resolve_target(tx, viewer, member_id_raw).await?;
    let member_id = target.user.id;
    let revision = ranking::current_revision(tx).await?;

    // Standing: the ranking statement for all time with the member as viewer.
    let standing = ranking::rank(tx, Period::All, revision, Some(member_id), 0, 0).await?;
    let (total_points, events_contributed, rank) = standing
        .viewer
        .as_ref()
        .map_or((0, 0, None), |v| (v.total, v.events_contributed, v.rank));

    // Breakdown over active rows.
    let rows = tx
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            BREAKDOWN_SQL,
            [member_id.into()],
        ))
        .await?;
    let mut awards: Vec<(String, i64, i64)> = Vec::new();
    let mut adjustments = ContributionAdjustmentsView {
        points: 0,
        entries: 0,
    };
    for row in rows {
        let kind: String = row.try_get("", "kind")?;
        let entry_type: String = row.try_get("", "entry_type")?;
        let points: i64 = row.try_get("", "points")?;
        let entries: i64 = row.try_get("", "entries")?;
        if entry_type == "adjustment" {
            adjustments.points += points;
            adjustments.entries += entries;
        } else {
            awards.push((kind, points, entries));
        }
    }
    let total_positive: i64 = awards.iter().map(|(_, p, _)| (*p).max(0)).sum();
    awards.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let breakdown = awards
        .into_iter()
        .map(|(kind, points, entries)| ContributionBreakdownItemView {
            label: ContributionKind::parse(&kind)
                .map_or_else(|| kind.clone(), |k| k.label().to_string()),
            share_percent: share_percent(points.max(0), total_positive),
            kind,
            points,
            entries,
        })
        .collect();

    // Trend: every business month of the window, zeros included, signed values.
    let window = trend_months(&now, months);
    let (first_year, first_month) = window.first().copied().unwrap_or((2000, 1));
    let rows = tx
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            TREND_SQL,
            [
                member_id.into(),
                month_start(first_year, first_month).into(),
            ],
        ))
        .await?;
    let mut by_month: HashMap<String, (i64, i64)> = HashMap::new();
    for row in rows {
        by_month.insert(
            row.try_get("", "month")?,
            (row.try_get("", "points")?, row.try_get("", "events")?),
        );
    }
    let trend = window
        .iter()
        .map(|(y, m)| {
            let month = format!("{y:04}-{m:02}");
            let (points, events) = by_month.get(&month).copied().unwrap_or((0, 0));
            ContributionTrendPointView {
                month,
                points,
                events,
            }
        })
        .collect();

    // Latest badge, gated like the profile's badge section.
    let latest_badge = if target.user.profile_show_badges || target.is_owner {
        tx.query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            LATEST_BADGE_SQL,
            [member_id.into()],
        ))
        .await?
        .map(|r| {
            Ok::<_, sea_orm::DbErr>(ContributionBadgeView {
                name: r.try_get("", "name")?,
                icon_key: r.try_get("", "icon_key")?,
            })
        })
        .transpose()?
    } else {
        None
    };

    Ok(ContributionSummaryView {
        member: member_ref(tx, &target.user).await?,
        is_owner: target.is_owner,
        publicly_listed: target.publicly_listed,
        revision,
        updated_at: ranking::revision_updated_at(tx, revision).await?,
        total_points,
        all_time_rank: rank,
        ranked_members: rank.map(|_| standing.ranked_members),
        honor_rank: rank.filter(|r| *r <= ranking::PODIUM_SIZE),
        events_contributed,
        latest_badge,
        breakdown,
        adjustments,
        trend,
    })
}

/// `GET /api/v1/members/{member_id}/contributions/history`: award and adjustment rows,
/// `contributed_at DESC, id DESC`. Reversal rows never appear on their own; each becomes the
/// `reversed_on` of the row it cancels.
///
/// # Errors
/// `AppError::NotFound`; a database error.
pub async fn history(
    tx: &DatabaseTransaction,
    viewer: Option<&Actor>,
    member_id_raw: &str,
    page: u64,
    page_size: u64,
) -> Result<ContributionHistoryView, AppError> {
    let target = resolve_target(tx, viewer, member_id_raw).await?;
    let owner = target.is_owner;
    let filter = "e.member_user_id = $1
                  AND e.entry_type IN ('award', 'adjustment')
                  AND ($2 OR NOT EXISTS (
                        SELECT 1 FROM contribution_entries r WHERE r.reverses_entry_id = e.id))";
    let total: i64 = tx
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            format!("SELECT COUNT(*)::bigint AS n FROM contribution_entries e WHERE {filter}"),
            [target.user.id.into(), owner.into()],
        ))
        .await?
        .map(|r| r.try_get::<i64>("", "n"))
        .transpose()?
        .unwrap_or(0);
    let total_items = u64::try_from(total).unwrap_or(0);
    let meta = PageMeta {
        page,
        page_size,
        total_pages: total_items.div_ceil(page_size),
        total_items,
    };
    let offset = (page - 1).saturating_mul(page_size);
    if offset >= total_items {
        return Ok(ContributionHistoryView {
            items: Vec::new(),
            meta,
        });
    }
    let rows = tx
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            format!(
                "SELECT e.pid, e.kind, e.points, e.contributed_at, e.public_description,
                        e.event_pid, e.event_title_snapshot, e.replaces_entry_id IS NOT NULL AS replaces,
                        ev.pid AS ev_pid, ev.status AS ev_status,
                        t.pid AS topic_pid, t.title AS topic_title, t.status AS topic_status,
                        rv.recorded_at AS reversed_at,
                        EXISTS (SELECT 1 FROM contribution_entries rp WHERE rp.replaces_entry_id = e.id)
                          AS replaced
                   FROM contribution_entries e
                   LEFT JOIN contribution_entries rv ON rv.reverses_entry_id = e.id
                   LEFT JOIN events ev ON ev.id = e.event_id
                   LEFT JOIN community_topic_requests t
                          ON e.source_type = 'topic_request' AND t.id = e.source_id
                  WHERE {filter}
                  ORDER BY e.contributed_at DESC, e.id DESC
                  OFFSET $3 LIMIT $4"
            ),
            [
                target.user.id.into(),
                owner.into(),
                i64::try_from(offset).unwrap_or(i64::MAX).into(),
                i64::try_from(page_size).unwrap_or(20).into(),
            ],
        ))
        .await?;
    let mut items = Vec::with_capacity(rows.len());
    for row in rows {
        let kind: String = row.try_get("", "kind")?;
        let contributed_at: DateTime<FixedOffset> = row.try_get("", "contributed_at")?;
        let reversed_at: Option<DateTime<FixedOffset>> = row.try_get("", "reversed_at")?;
        let replaced: bool = row.try_get("", "replaced")?;
        let status = match (replaced, reversed_at.is_some()) {
            (true, _) => "replaced",
            (false, true) => "reversed",
            (false, false) => "counted",
        };
        let event_pid: Option<Uuid> = row.try_get("", "event_pid")?;
        let title: Option<String> = row.try_get("", "event_title_snapshot")?;
        let ev_pid: Option<Uuid> = row.try_get("", "ev_pid")?;
        let ev_status: Option<String> = row.try_get("", "ev_status")?;
        let linkable = ev_pid.is_some() && ev_status.as_deref() != Some("draft");
        let event =
            (event_pid.is_some() || title.is_some()).then(|| ContributionHistoryEventView {
                id: if linkable { ev_pid } else { None },
                title: title.unwrap_or_default(),
                linkable,
            });
        let topic_pid: Option<Uuid> = row.try_get("", "topic_pid")?;
        let topic_status: Option<String> = row.try_get("", "topic_status")?;
        let topic = match (topic_pid, topic_status.as_deref()) {
            (Some(id), Some(s)) if s != "withdrawn" => Some(ContributionHistoryTopicView {
                id,
                title: row.try_get("", "topic_title")?,
            }),
            _ => None,
        };
        items.push(ContributionHistoryItemView {
            id: row.try_get("", "pid")?,
            contributed_on: business_date(&contributed_at),
            label: ContributionKind::parse(&kind)
                .map_or_else(|| kind.clone(), |k| k.label().to_string()),
            kind,
            points: row.try_get("", "points")?,
            status: status.to_string(),
            reversed_on: reversed_at.map(|t| business_date(&t)),
            replaces_earlier_entry: owner && row.try_get::<bool>("", "replaces")?,
            description: row.try_get("", "public_description")?,
            event,
            topic,
        });
    }
    Ok(ContributionHistoryView { items, meta })
}

/// `GET /api/v1/members/{member_id}/contributions` in one public read transaction.
///
/// # Errors
/// 400 for an invalid `months`; `AppError::NotFound`; a database error.
pub async fn read_summary(
    db: &sea_orm::DatabaseConnection,
    viewer: Option<&Actor>,
    member_id_raw: &str,
    query: &ContributionSummaryQuery,
) -> Result<ContributionSummaryView, AppError> {
    let months = query.months()?;
    let tx = ranking::begin_public_read(db).await?;
    let view = summary(&tx, viewer, member_id_raw, months, Utc::now()).await?;
    tx.commit().await?;
    Ok(view)
}

/// `GET /api/v1/members/{member_id}/contributions/history` in one public read transaction.
///
/// # Errors
/// 400 for invalid paging; `AppError::NotFound`; a database error.
pub async fn read_history(
    db: &sea_orm::DatabaseConnection,
    viewer: Option<&Actor>,
    member_id_raw: &str,
    query: &ContributionHistoryQuery,
) -> Result<ContributionHistoryView, AppError> {
    let (page, page_size) = query.paging()?;
    let tx = ranking::begin_public_read(db).await?;
    let view = history(&tx, viewer, member_id_raw, page, page_size).await?;
    tx.commit().await?;
    Ok(view)
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;

    #[test]
    fn summary_query_has_no_as_of_and_accepts_12_or_24_months() {
        let keys: Vec<String> = serde_json::to_value(ContributionSummaryQuery::default())
            .unwrap()
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect();
        assert_eq!(keys, vec!["months".to_string()]);
        let q: ContributionSummaryQuery =
            serde_json::from_value(serde_json::json!({ "months": "24", "as_of": "3" })).unwrap();
        assert_eq!(q.months().unwrap(), 24);
        assert_eq!(ContributionSummaryQuery::default().months().unwrap(), 12);
        let bad = ContributionSummaryQuery {
            months: Some("6".into()),
        };
        assert!(matches!(bad.months(), Err(AppError::ValidationFailed(_))));
    }

    #[test]
    fn history_paging_limits() {
        let q = |page: Option<&str>, size: Option<&str>| ContributionHistoryQuery {
            page: page.map(str::to_string),
            page_size: size.map(str::to_string),
        };
        assert_eq!(q(None, None).paging().unwrap(), (1, 20));
        assert_eq!(q(Some("1000"), Some("50")).paging().unwrap(), (1000, 50));
        assert!(q(Some("1001"), None).paging().is_err());
        assert!(q(Some("0"), None).paging().is_err());
        assert!(q(None, Some("51")).paging().is_err());
    }

    #[test]
    fn shares_and_trend_months() {
        assert!((share_percent(100, 140) - 71.4).abs() < f64::EPSILON);
        assert!((share_percent(5, 0)).abs() < f64::EPSILON);
        let now = Utc.with_ymd_and_hms(2026, 12, 20, 2, 0, 0).unwrap();
        let months = trend_months(&now, 12);
        assert_eq!(months.len(), 12);
        assert_eq!(months.first(), Some(&(2026, 1)));
        assert_eq!(months.last(), Some(&(2026, 12)));
        assert_eq!(trend_months(&now, 24).first(), Some(&(2025, 1)));
    }
}
