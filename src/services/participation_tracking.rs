//! Admin view of participation reliability across attendee and speaker roles (API-218).

use loco_rs::app::AppContext;
use sea_orm::{ConnectionTrait, DbBackend, Statement};
use serde::Serialize;
use uuid::Uuid;

use crate::{
    authz::{AccountStatus, Actor, Role},
    errors::AppError,
    extractors::listing::parse_vn_search_patterns,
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
}

pub async fn list(
    ctx: &AppContext,
    actor: &Actor,
    search: Option<&str>,
    sort: Option<&str>,
) -> Result<Vec<ParticipationTrackingRow>, AppError> {
    if actor.role != Role::Admin || actor.status != AccountStatus::Active {
        return Err(AppError::Forbidden);
    }
    let (folded, raw) = match search {
        Some(q) => parse_vn_search_patterns(q)?,
        None => (String::new(), String::new()),
    };
    let order = match sort.unwrap_or("-cancelled_after_approval") {
        "cancelled_after_approval" => "cancelled_after_approval ASC, u.id ASC",
        "-cancelled_after_approval" => "cancelled_after_approval DESC, u.id ASC",
        "no_shows" => "no_shows ASC, u.id ASC",
        "-no_shows" => "no_shows DESC, u.id ASC",
        "name" => "u.name ASC, u.id ASC",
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
WITH tracked_events AS (
  SELECT DISTINCT ci.event_id FROM event_check_ins ci JOIN events e ON e.id = ci.event_id
   WHERE e.status = 'completed'
), history AS (
  SELECT ep.user_id, e.pid AS event_pid, e.title, e.status AS event_status,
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
    FROM event_participations ep JOIN events e ON e.id=ep.event_id
    LEFT JOIN tracked_events te ON te.event_id=e.id
)
SELECT u.pid AS id, u.name, u.email,
       COALESCE(sum(h.cancellation),0)::bigint AS cancelled_after_approval,
       COALESCE(sum(h.admin_revoke),0)::bigint AS admin_revoked,
       COALESCE(sum(h.no_show),0)::bigint AS no_shows,
       COALESCE((SELECT jsonb_agg(jsonb_build_object(
           'event_id', x.event_pid, 'title', x.title, 'status', x.event_status,
           'participation_type', x.participation_type, 'participation_status', x.participation_status,
           'starts_at', x.starts_at, 'outcome', CASE WHEN x.no_show=1 THEN 'no_show'
              WHEN x.cancellation=1 THEN 'cancelled_after_approval' ELSE 'participated' END
       ) ORDER BY x.starts_at DESC) FROM (SELECT * FROM history h2 WHERE h2.user_id=u.id
           ORDER BY h2.starts_at DESC LIMIT 5) x), '[]'::jsonb) AS last_events
  FROM users u LEFT JOIN history h ON h.user_id=u.id
 WHERE ($1::text = '' OR public.f_vn_fold(u.name) LIKE $1 ESCAPE chr(92)
        OR lower(u.email) LIKE $2 ESCAPE chr(92))
 GROUP BY u.id
 ORDER BY {order}
"#
    );
    let rows = ctx
        .db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            &sql,
            [folded.into(), raw.into()],
        ))
        .await?;
    rows.into_iter()
        .map(|row| {
            Ok(ParticipationTrackingRow {
                id: row.try_get("", "id")?,
                name: row.try_get("", "name")?,
                email: row.try_get("", "email")?,
                cancelled_after_approval: row.try_get("", "cancelled_after_approval")?,
                admin_revoked: row.try_get("", "admin_revoked")?,
                no_shows: row.try_get("", "no_shows")?,
                last_events: row.try_get("", "last_events")?,
            })
        })
        .collect()
}
