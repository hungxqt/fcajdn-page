//! Scheduled reminder task (`enqueue_event_reminders`, Wave 1 Feature 3): scans `published`
//! events whose `starts_at` falls in `(now + reminder_min_lead_minutes, now + reminder_lead_hours]`
//! and inserts at most one `event.reminder_24h:<event_id>` outbox row per event.

use loco_rs::prelude::*;
use sea_orm::{ConnectionTrait, DbBackend, Statement};
use uuid::Uuid;

use crate::{
    services::{begin_locking_tx, outbox},
    settings::AppSettings,
};

pub struct EnqueueEventReminders;

#[async_trait]
impl Task for EnqueueEventReminders {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: "enqueue_event_reminders".to_string(),
            detail: "Enqueue deduplicated 24-hour pre-event reminder outbox events.
Usage:
cargo loco task enqueue_event_reminders"
                .to_string(),
        }
    }

    async fn run(&self, app_context: &AppContext, _vars: &task::Vars) -> Result<()> {
        let settings = AppSettings::get(app_context)?;
        let min_lead_mins = settings.notifications.reminder_min_lead_minutes;
        let lead_hours = settings.notifications.reminder_lead_hours;

        let candidate_rows = app_context
            .db
            .query_all_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                r"SELECT e.id
  FROM events e
 WHERE e.status = 'published'
   AND e.starts_at >  now() + make_interval(mins  => $1::integer)
   AND e.starts_at <= now() + make_interval(hours => $2::integer)
   AND NOT EXISTS (
     SELECT 1 FROM outbox_events o
      WHERE o.dedupe_key = 'event.reminder_24h:' || e.id::text
   )
 ORDER BY e.starts_at ASC, e.id ASC
 LIMIT 100",
                vec![min_lead_mins.into(), lead_hours.into()],
            ))
            .await?;

        let scanned = candidate_rows.len();
        let mut inserted = 0usize;

        for row in candidate_rows {
            let event_id: i64 = row.try_get("", "id")?;
            let tx = begin_locking_tx(&app_context.db).await?;
            let locked = tx
                .query_one_raw(Statement::from_sql_and_values(
                    DbBackend::Postgres,
                    r"SELECT pid, status,
       (starts_at >  now() + make_interval(mins  => $2::integer)
        AND starts_at <= now() + make_interval(hours => $3::integer)) AS in_window
  FROM events
 WHERE id = $1::bigint
   FOR UPDATE",
                    vec![event_id.into(), min_lead_mins.into(), lead_hours.into()],
                ))
                .await?;

            let mut inserted_outbox_id = None;
            if let Some(ev) = locked {
                let status: String = ev.try_get("", "status")?;
                let in_window: bool = ev.try_get("", "in_window")?;
                let pid: Uuid = ev.try_get("", "pid")?;
                if status == "published" && in_window {
                    inserted_outbox_id =
                        outbox::insert_event_reminder_24h(&tx, event_id, pid).await?;
                }
            }
            tx.commit().await?;

            if let Some(outbox_id) = inserted_outbox_id {
                inserted += 1;
                outbox::enqueue_after_commit(app_context, outbox_id).await;
            }
        }

        // Also enqueue `volunteer.reminder:<event_id>` for published in-window events with approved volunteers.
        let volunteer_candidate_rows = app_context
            .db
            .query_all_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                r"SELECT e.id
  FROM events e
 WHERE e.status = 'published'
   AND e.starts_at >  now() + make_interval(mins  => $1::integer)
   AND e.starts_at <= now() + make_interval(hours => $2::integer)
   AND EXISTS (
     SELECT 1 FROM event_volunteer_assignments eva
      WHERE eva.event_id = e.id AND eva.status = 'approved'
   )
   AND NOT EXISTS (
     SELECT 1 FROM outbox_events o
      WHERE o.dedupe_key = 'volunteer.reminder:' || e.id::text
   )
 ORDER BY e.starts_at ASC, e.id ASC
 LIMIT 100",
                vec![min_lead_mins.into(), lead_hours.into()],
            ))
            .await?;

        let mut volunteer_inserted = 0usize;
        for row in volunteer_candidate_rows {
            let event_id: i64 = row.try_get("", "id")?;
            let tx = begin_locking_tx(&app_context.db).await?;
            let locked = tx
                .query_one_raw(Statement::from_sql_and_values(
                    DbBackend::Postgres,
                    r"SELECT pid, status,
       (starts_at >  now() + make_interval(mins  => $2::integer)
        AND starts_at <= now() + make_interval(hours => $3::integer)) AS in_window
  FROM events
 WHERE id = $1::bigint
   FOR UPDATE",
                    vec![event_id.into(), min_lead_mins.into(), lead_hours.into()],
                ))
                .await?;

            let mut inserted_outbox_id = None;
            if let Some(ev) = locked {
                let status: String = ev.try_get("", "status")?;
                let in_window: bool = ev.try_get("", "in_window")?;
                let pid: Uuid = ev.try_get("", "pid")?;
                if status == "published" && in_window {
                    inserted_outbox_id =
                        outbox::insert_volunteer_reminder(&tx, event_id, pid).await?;
                }
            }
            tx.commit().await?;

            if let Some(outbox_id) = inserted_outbox_id {
                volunteer_inserted += 1;
                outbox::enqueue_after_commit(app_context, outbox_id).await;
            }
        }

        tracing::info!(
            task = "enqueue_event_reminders",
            scanned,
            inserted,
            volunteer_inserted,
            "enqueue_event_reminders finished"
        );
        Ok(())
    }
}
