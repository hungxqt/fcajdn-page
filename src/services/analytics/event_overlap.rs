//! Two-event comparison for global administrators.

use chrono::{DateTime, FixedOffset};
use sea_orm::{
    ConnectionTrait, DatabaseConnection, DbBackend, FromQueryResult, QueryResult, Statement,
};
use serde::Deserialize;
use uuid::Uuid;
use validator::Validate;

use crate::{
    authz::{policies, Actor},
    errors::AppError,
    services::email_notifications::mask_email,
    views::{
        admin_analytics::{
            EventOverlapEvent, EventOverlapEvents, EventOverlapResponse, EventOverlapSummary,
            EventOverlapUser,
        },
        common::{rfc3339, PageMeta},
    },
};

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Basis {
    #[default]
    Registered,
    CheckedIn,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Segment {
    #[default]
    Both,
    AOnly,
    BOnly,
}

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct EventOverlapQuery {
    event_a: Uuid,
    event_b: Uuid,
    #[serde(default)]
    basis: Basis,
    #[serde(default)]
    segment: Segment,
    #[validate(range(min = 1, max = 1_000_000))]
    page: Option<u32>,
    #[validate(range(min = 1, max = 100))]
    page_size: Option<u32>,
}

// One statement keeps the event headers, summary and page in the same snapshot, even during
// live check-in. Determine tracking coverage before selecting the basis. Group by account, so
// neither old registration attempts nor identical display names affect the set operations.
// The outer join keeps the totals available for an empty segment or an out-of-range page.
const OVERLAP_SQL: &str = r"
    WITH selected AS (
        SELECT id, pid, title, status, starts_at, ends_at
        FROM events
        WHERE pid IN ($1, $2) AND status IN ('published', 'completed')
    ), attendees AS (
        SELECT ep.user_id, e.pid = $1 AS in_a, ci.user_id IS NOT NULL AS checked_in
        FROM selected e
        JOIN event_participations ep ON ep.event_id = e.id
        LEFT JOIN event_check_ins ci ON ci.event_id = ep.event_id AND ci.user_id = ep.user_id
        WHERE ep.participation_type = 'attendee' AND ep.status = 'registered'
    ), segments AS (
        SELECT user_id,
               CASE WHEN bool_and(in_a) THEN 'a_only'
                    WHEN bool_and(NOT in_a) THEN 'b_only'
                    ELSE 'both' END AS segment
        FROM attendees
        WHERE $3 OR checked_in
        GROUP BY user_id
    ), summary AS (
        SELECT count(*) FILTER (WHERE segment = 'both') AS both,
               count(*) FILTER (WHERE segment = 'a_only') AS a_only,
               count(*) FILTER (WHERE segment = 'b_only') AS b_only
        FROM segments
    ), page AS (
        SELECT u.pid, u.name, u.email
        FROM segments s JOIN users u ON u.id = s.user_id
        WHERE s.segment = $4
        ORDER BY u.name, u.pid
        LIMIT $5 OFFSET $6
    )
    SELECT a.pid AS a_id, a.title AS a_title, a.status AS a_status,
           a.starts_at AS a_starts_at, a.ends_at AS a_ends_at,
           EXISTS (SELECT FROM attendees WHERE in_a AND checked_in) AS a_has_check_ins,
           b.pid AS b_id, b.title AS b_title, b.status AS b_status,
           b.starts_at AS b_starts_at, b.ends_at AS b_ends_at,
           EXISTS (SELECT FROM attendees WHERE NOT in_a AND checked_in) AS b_has_check_ins,
           summary.*, page.pid, page.name, page.email
    FROM selected a CROSS JOIN selected b CROSS JOIN summary
    LEFT JOIN page ON true
    WHERE a.pid = $1 AND b.pid = $2
    ORDER BY page.name, page.pid";

#[derive(FromQueryResult)]
struct EventRow {
    id: Uuid,
    title: String,
    status: String,
    starts_at: DateTime<FixedOffset>,
    ends_at: DateTime<FixedOffset>,
    has_check_ins: bool,
}

impl From<EventRow> for EventOverlapEvent {
    fn from(row: EventRow) -> Self {
        Self {
            id: row.id,
            title: row.title,
            status: row.status,
            starts_at: rfc3339(row.starts_at),
            ends_at: rfc3339(row.ends_at),
            has_check_ins: row.has_check_ins,
        }
    }
}

fn count(row: &QueryResult, key: &str) -> Result<u64, AppError> {
    let value: i64 = row.try_get("", key)?;
    u64::try_from(value).map_err(|_| AppError::Internal("Negative attendee count".into()))
}

pub async fn compare(
    db: &DatabaseConnection,
    actor: &Actor,
    query: EventOverlapQuery,
) -> Result<EventOverlapResponse, AppError> {
    if !policies::can_manage_events(actor.role, actor.status) {
        return Err(AppError::Forbidden);
    }
    if query.event_a == query.event_b {
        return Err(AppError::InvalidRequest(
            "Choose two different events.".into(),
        ));
    }

    let page = query.page.unwrap_or(1);
    let page_size = query.page_size.unwrap_or(20);
    let offset = i64::from(page - 1) * i64::from(page_size);
    let segment = match query.segment {
        Segment::Both => "both",
        Segment::AOnly => "a_only",
        Segment::BOnly => "b_only",
    };
    let rows = db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            OVERLAP_SQL,
            [
                query.event_a.into(),
                query.event_b.into(),
                matches!(query.basis, Basis::Registered).into(),
                segment.into(),
                i64::from(page_size).into(),
                offset.into(),
            ],
        ))
        .await?;

    let first = rows.first().ok_or(AppError::NotFound)?;
    let events = EventOverlapEvents {
        a: EventRow::from_query_result(first, "a_")?.into(),
        b: EventRow::from_query_result(first, "b_")?.into(),
    };
    let both = count(first, "both")?;
    let a_only = count(first, "a_only")?;
    let b_only = count(first, "b_only")?;
    let total_items = count(first, segment)?;
    let mut data = Vec::with_capacity(rows.len());
    for row in rows {
        if let Some(id) = row.try_get("", "pid")? {
            data.push(EventOverlapUser {
                id,
                name: row.try_get("", "name")?,
                masked_email: mask_email(&row.try_get::<String>("", "email")?),
            });
        }
    }

    Ok(EventOverlapResponse {
        events,
        summary: EventOverlapSummary {
            a_total: both + a_only,
            b_total: both + b_only,
            both,
            a_only,
            b_only,
        },
        data,
        meta: PageMeta {
            page: page.into(),
            page_size: page_size.into(),
            total_pages: total_items.div_ceil(page_size.into()),
            total_items,
        },
    })
}
