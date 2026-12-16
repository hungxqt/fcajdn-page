//! Read model for the global Admin's per-user registration history.

use chrono::{DateTime, FixedOffset};
use loco_rs::{controller::views::pagination::PagerMeta, model::query::PageResponse};
use sea_orm::{ConnectionTrait, DbBackend, FromQueryResult, Statement};
use uuid::Uuid;

use crate::{errors::AppError, extractors::listing::PageParams};

#[derive(FromQueryResult)]
pub struct UserRegistrationHistoryRow {
    pub registration_pid: Uuid,
    pub status: String,
    pub applied_at: DateTime<FixedOffset>,
    pub event_pid: Uuid,
    pub event_title: String,
    pub event_status: String,
    pub event_starts_at: DateTime<FixedOffset>,
    pub event_ends_at: DateTime<FixedOffset>,
    pub reason: Option<String>,
    pub can_view_application: bool,
}

// Each participation has one event and at most one application. Keep the predicate aligned with
// API-44's registration_count so history includes every attendee attempt, including legacy rows.
const REGISTRATION_HISTORY_FROM: &str = "
    FROM event_participations ep
    JOIN events e ON e.id = ep.event_id
    LEFT JOIN attendee_applications aa ON aa.participation_id = ep.id
    WHERE ep.user_id = $1 AND ep.participation_type = 'attendee'";

/// Fetch a page using the caller's repeatable-read snapshot and validated pagination.
///
/// # Errors
/// Returns database errors from the count or page query.
pub(crate) async fn find_page<C: ConnectionTrait>(
    db: &C,
    user_id: i64,
    can_view_event_attendees: bool,
    page: &PageParams,
) -> Result<PageResponse<UserRegistrationHistoryRow>, AppError> {
    let count_row = db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            format!("SELECT COUNT(*) AS total_items {REGISTRATION_HISTORY_FROM}"),
            [user_id.into()],
        ))
        .await?
        .ok_or_else(|| AppError::Internal("registration history count returned no row".into()))?;
    let count: i64 = count_row.try_get("", "total_items")?;
    let total_items = u64::try_from(count).unwrap_or(0);
    let total_pages = total_items.div_ceil(page.page_size);

    let rows = if page.page > total_pages {
        Vec::new()
    } else {
        let limit = i64::try_from(page.page_size).unwrap_or(100);
        let offset = i64::try_from(page.page.saturating_sub(1).saturating_mul(page.page_size))
            .unwrap_or(i64::MAX);
        UserRegistrationHistoryRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            format!(
                "SELECT ep.pid AS registration_pid, ep.status, ep.registered_at AS applied_at,
                        e.pid AS event_pid, e.title AS event_title, e.status AS event_status,
                        e.starts_at AS event_starts_at, e.ends_at AS event_ends_at,
                        CASE WHEN $4 THEN aa.reason END AS reason,
                        ($4 AND aa.id IS NOT NULL) AS can_view_application
                 {REGISTRATION_HISTORY_FROM}
                 ORDER BY ep.registered_at DESC, ep.id DESC
                 LIMIT $2 OFFSET $3"
            ),
            [
                user_id.into(),
                limit.into(),
                offset.into(),
                can_view_event_attendees.into(),
            ],
        ))
        .all(db)
        .await?
    };

    Ok(PageResponse {
        page: rows,
        meta: PagerMeta {
            page: page.page,
            page_size: page.page_size,
            total_pages,
            total_items,
        },
    })
}
