//! Scheduled task (`enqueue_rsvp_reconfirmations`): enqueue pre-event RSVP reconfirmation
//! outbox rows for published upcoming events entering their configurable lead window (default 48h).
//!
//! Runs every 5 minutes on the scheduler. Re-checks state inside `events FOR UPDATE` and
//! deduplicates on `event.rsvp_reconfirmation_open:<event_id>:<schedule_revision>` (`P1-F04-T05`).

use std::collections::BTreeMap;

use async_trait::async_trait;
use chrono::Utc;
use loco_rs::{prelude::*, task::TaskInfo};
use sea_orm::{DatabaseBackend, EntityTrait, QuerySelect, Statement, TransactionTrait};

use crate::{
    models::{_entities::events, events::EventStatus},
    services::{outbox, rsvp_reconfirmation},
};

pub struct EnqueueRsvpReconfirmations;

#[async_trait]
impl Task for EnqueueRsvpReconfirmations {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: "enqueue_rsvp_reconfirmations".to_string(),
            detail: "Enqueue RSVP reconfirmation prompts for upcoming published events"
                .to_string(),
        }
    }

    async fn run(&self, ctx: &AppContext, _vars: &task::Vars) -> Result<()> {
        let count = enqueue_pending_rsvp_reconfirmations(ctx).await?;
        tracing::info!(
            task = "enqueue_rsvp_reconfirmations",
            enqueued = count,
            "rsvp reconfirmation scan complete"
        );
        Ok(())
    }
}

/// Find published events inside their `rsvp_reconfirmation_lead_hours` window without an existing
/// outbox row for their current `schedule_revision`, lock each `FOR UPDATE`, insert one outbox row,
/// and enqueue `OutboxDispatchWorker` after commit. Returns the number of newly queued outbox rows.
pub async fn enqueue_pending_rsvp_reconfirmations(
    ctx: &AppContext,
) -> loco_rs::Result<u64> {
    let candidate_ids: Vec<i64> = ctx
        .db
        .query_all_raw(Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            r"SELECT e.id
  FROM events e
 WHERE e.status = 'published'
   AND e.rsvp_reconfirmation_enabled = TRUE
   AND e.starts_at > now()
   AND e.starts_at <= now() + make_interval(hours => e.rsvp_reconfirmation_lead_hours)
   AND NOT EXISTS (
       SELECT 1
         FROM outbox_events o
        WHERE o.dedupe_key = 'event.rsvp_reconfirmation_open:' || e.id::text || ':' || e.schedule_revision::text
   )
 ORDER BY e.starts_at ASC, e.id ASC
 LIMIT 100",
            vec![],
        ))
        .await?
        .into_iter()
        .map(|row| row.try_get::<i64>("", "id"))
        .collect::<std::result::Result<Vec<_>, _>>()?;

    let mut queued_count = 0_u64;
    for event_id in candidate_ids {
        let tx = ctx.db.begin().await?;
        tx.execute_unprepared("SET LOCAL lock_timeout = '5s'")
            .await?;

        let Some(event) = events::Entity::find_by_id(event_id)
            .lock_exclusive()
            .one(&tx)
            .await?
        else {
            tx.rollback().await?;
            continue;
        };

        let now = Utc::now();
        if !rsvp_reconfirmation::is_reconfirmation_window_open_at(&event, now)
            || event.status != EventStatus::Published.as_str()
        {
            tx.rollback().await?;
            continue;
        }

        let inserted = outbox::insert_event_rsvp_reconfirmation_open(
            &tx,
            event.id,
            event.pid,
            event.schedule_revision,
        )
        .await?;
        tx.commit().await?;

        if let Some(outbox_id) = inserted {
            outbox::enqueue_after_commit(ctx, outbox_id).await;
            queued_count += 1;
        }
    }

    let _: BTreeMap<String, String> = BTreeMap::new();
    Ok(queued_count)
}
