//! Periodic waiting-list FIFO reconciliation and stalled-pending admin alert task
//! (`reconcile_waitlist`, design `5.13.4`, `9.14`, `10.20.2`).
//!
//! Runs two independent bounded phases:
//! 1. Promotes eligible FIFO waiting-list candidates into open general review slots (`auto_fifo`,
//!    `promoted_by = NULL`) on live `published` events (`starts_at > now()`) that may have drifted
//!    after lock timeouts or account reactivations.
//! 2. Emits deduplicated `admin.stalled_pending_alert` outbox events (`24h` cooldown, 0 PII) for
//!    live `published` events with pending applications older than `pending_review_threshold_hours`.

use chrono::Utc;
use loco_rs::prelude::*;
use sea_orm::{ConnectionTrait, DbBackend, EntityTrait, Statement};

use crate::{
    errors::AppError,
    models::events,
    services::{begin_locking_tx, ops, outbox, waitlist},
    settings::AppSettings,
};

pub struct ReconcileWaitlist;

#[async_trait]
impl Task for ReconcileWaitlist {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: "reconcile_waitlist".to_string(),
            detail: "Auto-promote eligible FIFO waiting-list entries into open general review \
slots and emit deduplicated admin stalled-pending alerts.
Usage:
cargo loco task reconcile_waitlist [dry_run:true]"
                .to_string(),
        }
    }

    async fn run(&self, app_context: &AppContext, vars: &task::Vars) -> Result<()> {
        let dry_run = vars.cli_arg("dry_run").is_ok_and(|v| v == "true");
        let settings = AppSettings::get(app_context)?;
        let batch_size = settings.waitlist.reconcile_batch_size;

        // Phase 1 (`5.13.4`): select live published events with open general review slots AND at
        // least one active waitlisted candidate (`ORDER BY e.id ASC LIMIT batch_size`).
        let rows = app_context
            .db
            .query_all_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                r"SELECT e.id
  FROM events e
 WHERE e.status = 'published'
   AND e.starts_at > now()
   AND EXISTS (
     SELECT 1
       FROM event_participations ep
       JOIN users u ON u.id = ep.user_id
      WHERE ep.event_id = e.id
        AND ep.participation_type = 'attendee'
        AND ep.status = 'waitlisted'
        AND u.status = 'active'
   )
   AND (
     e.capacity
     - e.general_registered_count
     - (
         SELECT COUNT(*)
           FROM event_participations ep2
           JOIN users u2 ON u2.id = ep2.user_id
          WHERE ep2.event_id = e.id
            AND ep2.participation_type = 'attendee'
            AND ep2.status = 'pending'
            AND u2.status = 'active'
            AND NOT EXISTS (
              SELECT 1
                FROM event_extra_slot_allocations esa
               WHERE esa.participation_id = ep2.id
                 AND esa.status = 'allocated'
            )
       )
   ) > 0
 ORDER BY e.id ASC
 LIMIT $1::bigint",
                vec![batch_size.into()],
            ))
            .await?;

        let candidate_event_ids: Vec<i64> = rows
            .iter()
            .map(|r| r.try_get::<i64>("", "id"))
            .collect::<std::result::Result<Vec<_>, _>>()?;

        let mut promoted_events = 0_usize;
        let mut promoted_entries = 0_usize;

        if !dry_run {
            for event_id in &candidate_event_ids {
                let step: std::result::Result<Vec<i64>, AppError> = async {
                    let tx = begin_locking_tx(&app_context.db).await?;
                    let Some(event) = events::Entity::find_by_id(*event_id)
                        .lock_exclusive()
                        .one(&tx)
                        .await?
                    else {
                        return Ok(Vec::new());
                    };
                    if !event.is_live_published(Utc::now()) {
                        return Ok(Vec::new());
                    }
                    let outbox_ids = waitlist::auto_promote_fifo_in_tx(&tx, &event).await?;
                    tx.commit().await?;
                    Ok(outbox_ids)
                }
                .await;

                match step {
                    Ok(ids) => {
                        if !ids.is_empty() {
                            promoted_events += 1;
                            promoted_entries += ids.len();
                            for id in ids {
                                outbox::enqueue_after_commit(app_context, id).await;
                            }
                        }
                    }
                    Err(err) => {
                        tracing::warn!(
                            task = "reconcile_waitlist",
                            event_id = *event_id,
                            error_code = err.code(),
                            "reconcile_waitlist skipped event due to lock/tx contention"
                        );
                    }
                }
            }
        }

        // Phase 2 (`5.13.4`): scan stalled pending queues and emit deduplicated admin alerts.
        let (stalled_events, alerts_emitted) =
            ops::emit_stalled_pending_alerts(app_context, dry_run).await?;

        tracing::info!(
            task = "reconcile_waitlist",
            dry_run,
            candidate_events = candidate_event_ids.len(),
            promoted_events,
            promoted_entries,
            stalled_events,
            alerts_emitted,
            "reconcile_waitlist finished"
        );
        Ok(())
    }
}
