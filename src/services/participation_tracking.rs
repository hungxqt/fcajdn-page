//! Admin view of participation reliability across attendee and speaker roles (API-218).

use loco_rs::{app::AppContext, controller::views::pagination::PagerMeta};
use sea_orm::{ConnectionTrait, DbBackend, Statement};
use serde::Serialize;
use uuid::Uuid;

use crate::{
    authz::{AccountStatus, Actor, Role},
    errors::AppError,
    extractors::listing::{parse_vn_search_patterns, PageParams},
    views::common::ListResponse,
};

#[derive(Debug, Serialize)]
pub struct ParticipationTrackingRow {
    pub id: Uuid,
    pub name: String,
    pub email: String,
    pub cancelled_after_approval: i64,
    pub admin_revoked: i64,
    pub no_shows: i64,
    pub last_events: serde_json::Value,
    pub problem_events: serde_json::Value,
}

pub async fn list(
    ctx: &AppContext,
    actor: &Actor,
    search: Option<&str>,
    sort: Option<&str>,
    include_without_issues: bool,
    page: PageParams,
) -> Result<ListResponse<ParticipationTrackingRow>, AppError> {
    if actor.role != Role::Admin || actor.status != AccountStatus::Active {
        return Err(AppError::Forbidden);
    }
    let (folded, raw) = match search {
        Some(q) => parse_vn_search_patterns(q)?,
        None => (String::new(), String::new()),
    };
    let order = match sort.unwrap_or("-cancelled_after_approval") {
        "cancelled_after_approval" => "cancelled_after_approval ASC, user_id ASC",
        "-cancelled_after_approval" => "cancelled_after_approval DESC, user_id ASC",
        "admin_revoked" => "admin_revoked ASC, user_id ASC",
        "-admin_revoked" => "admin_revoked DESC, user_id ASC",
        "no_shows" => "no_shows ASC, user_id ASC",
        "-no_shows" => "no_shows DESC, user_id ASC",
        "name" => "name ASC, user_id ASC",
        _ => {
            return Err(AppError::validation(
                "sort",
                "invalid_sort",
                "The sort value is invalid.",
            ))
        }
    };
    let sql = format!(
        r#"
WITH searched_users AS (
  SELECT u.id, u.pid, u.name, u.email
    FROM users u
   WHERE ($1::text = '' OR public.f_vn_fold(u.name) LIKE $1 ESCAPE chr(92)
          OR lower(u.email) LIKE $2 ESCAPE chr(92))
), tracked_events AS (
  SELECT DISTINCT ci.event_id FROM event_check_ins ci JOIN events e ON e.id = ci.event_id
   WHERE e.status = 'completed'
), history AS (
  SELECT ep.user_id, ep.id AS participation_id, e.pid AS event_pid, e.title, e.status AS event_status,
         ep.status AS participation_status, ep.participation_type, e.starts_at,
         CASE WHEN ep.participation_type = 'attendee' AND (
                    (ep.status = 'cancelled'
                     AND ep.cancelled_from_status = 'registered'
                     AND ep.cancelled_by IN ('user','admin'))
                    OR ep.status = 'revoked') THEN 1
              WHEN ep.participation_type = 'speaker' AND ep.status = 'revoked' THEN 1
              ELSE 0 END AS cancellation,
         CASE WHEN ep.participation_type = 'attendee' AND (
                    ep.status = 'revoked'
                    OR (ep.status = 'cancelled'
                        AND ep.cancelled_from_status = 'registered'
                        AND ep.cancelled_by = 'admin')) THEN 1
              WHEN ep.participation_type = 'speaker' AND ep.status = 'revoked' THEN 1
              ELSE 0 END AS admin_revoke,
         CASE WHEN ep.status IN ('registered','approved') AND te.event_id IS NOT NULL
                    AND EXISTS (SELECT 1 FROM event_tickets t WHERE t.participation_id = ep.id)
                    AND NOT EXISTS (SELECT 1 FROM event_check_ins ci WHERE ci.event_id=ep.event_id AND ci.user_id=ep.user_id)
              THEN 1 ELSE 0 END AS no_show
    FROM searched_users u JOIN event_participations ep ON ep.user_id=u.id
    JOIN events e ON e.id=ep.event_id
    LEFT JOIN tracked_events te ON te.event_id=e.id
), people AS (
  SELECT u.id AS user_id, u.pid AS id, u.name, u.email,
         COALESCE(sum(h.cancellation), 0) AS cancelled_after_approval,
         COALESCE(sum(h.admin_revoke), 0) AS admin_revoked,
         COALESCE(sum(h.no_show), 0) AS no_shows
    FROM searched_users u LEFT JOIN history h ON h.user_id=u.id
   GROUP BY u.id, u.pid, u.name, u.email
  HAVING $3::bool OR COALESCE(sum(h.cancellation + h.admin_revoke + h.no_show), 0) > 0
), page_rows AS (
  SELECT * FROM people ORDER BY {order} LIMIT $4 OFFSET $5
), ranked_history AS (
  SELECT h.*,
         (h.cancellation + h.admin_revoke + h.no_show > 0) AS has_issue,
         row_number() OVER (
           PARTITION BY h.user_id ORDER BY h.starts_at DESC, h.participation_id DESC
         ) AS recent_rank,
         row_number() OVER (
           PARTITION BY h.user_id, (h.cancellation + h.admin_revoke + h.no_show > 0)
           ORDER BY h.starts_at DESC, h.participation_id DESC
         ) AS outcome_rank
    FROM history h JOIN page_rows p ON p.user_id=h.user_id
), event_entries AS (
  SELECT user_id, has_issue, recent_rank, outcome_rank, jsonb_build_object(
    'event_id', event_pid, 'title', title, 'status', event_status,
    'participation_type', participation_type, 'participation_status', participation_status,
    'starts_at', starts_at, 'outcome', CASE WHEN no_show=1 THEN 'no_show'
       WHEN admin_revoke=1 THEN 'revoked'
       WHEN cancellation=1 THEN 'cancelled_after_approval' ELSE 'participated' END
  ) AS event
    FROM ranked_history
   WHERE recent_rank <= 5 OR (has_issue AND outcome_rank <= 5)
), page_history AS (
  SELECT user_id,
         jsonb_agg(event ORDER BY recent_rank) FILTER (WHERE recent_rank <= 5) AS last_events,
         jsonb_agg(event ORDER BY outcome_rank) FILTER (WHERE has_issue AND outcome_rank <= 5) AS problem_events
    FROM event_entries
   GROUP BY user_id
)
SELECT p.*, totals.total_items,
       COALESCE(ph.last_events, '[]'::jsonb) AS last_events,
       COALESCE(ph.problem_events, '[]'::jsonb) AS problem_events
  FROM (SELECT count(*) AS total_items FROM people) totals
  LEFT JOIN page_rows p ON TRUE
  LEFT JOIN page_history ph USING (user_id)
 ORDER BY {order}
"#
    );
    let rows = ctx
        .db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            &sql,
            [
                folded.into(),
                raw.into(),
                include_without_issues.into(),
                (page.page_size as i64).into(),
                ((page.page.saturating_sub(1) * page.page_size) as i64).into(),
            ],
        ))
        .await?;
    let mut data = Vec::with_capacity(rows.len());
    let mut total_items = 0;
    // The totals row is still present when the requested page has no people.
    for row in rows {
        total_items = row.try_get::<i64>("", "total_items")?.unsigned_abs();
        let Some(id) = row.try_get::<Option<Uuid>>("", "id")? else {
            continue;
        };
        data.push(ParticipationTrackingRow {
            id,
            name: row.try_get("", "name")?,
            email: row.try_get("", "email")?,
            cancelled_after_approval: row.try_get("", "cancelled_after_approval")?,
            admin_revoked: row.try_get("", "admin_revoked")?,
            no_shows: row.try_get("", "no_shows")?,
            last_events: row.try_get("", "last_events")?,
            problem_events: row.try_get("", "problem_events")?,
        });
    }
    Ok(ListResponse {
        data,
        meta: PagerMeta {
            page: page.page,
            page_size: page.page_size,
            total_pages: total_items.div_ceil(page.page_size),
            total_items,
        },
    })
}
