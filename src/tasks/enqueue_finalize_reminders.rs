//! Enqueue one Admin reminder per published event with overdue pending applications.
use crate::services::{begin_locking_tx, outbox};
use loco_rs::prelude::*;
use sea_orm::{ConnectionTrait, DbBackend, Statement};
use uuid::Uuid;

pub struct EnqueueFinalizeReminders;
#[async_trait]
impl Task for EnqueueFinalizeReminders {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: "enqueue_finalize_reminders".to_string(),
            detail: "Remind verified Admins of unfinalized attendee selections".into(),
        }
    }
    async fn run(&self, ctx: &AppContext, _vars: &task::Vars) -> Result<()> {
        let candidates = ctx.db.query_all_raw(Statement::from_string(DbBackend::Postgres,
            "SELECT e.id FROM events e WHERE e.status = 'published' AND e.registration_closes_at <= now() AND e.finalized_at IS NULL AND e.finalize_reminder_sent_at IS NULL AND EXISTS (SELECT 1 FROM event_participations p WHERE p.event_id = e.id AND p.participation_type = 'attendee' AND p.status = 'pending') ORDER BY e.id LIMIT 100".to_string())).await?;
        for candidate in candidates {
            let event_id: i64 = candidate.try_get("", "id")?;
            let tx = begin_locking_tx(&ctx.db).await?;
            let row = tx.query_one_raw(Statement::from_sql_and_values(DbBackend::Postgres,
                "SELECT pid FROM events e WHERE e.id = $1::bigint AND e.status = 'published' AND e.registration_closes_at <= now() AND e.finalized_at IS NULL AND e.finalize_reminder_sent_at IS NULL AND EXISTS (SELECT 1 FROM event_participations p WHERE p.event_id = e.id AND p.participation_type = 'attendee' AND p.status = 'pending') FOR UPDATE OF e",
                vec![event_id.into()])).await?;
            let Some(row) = row else {
                continue;
            };
            let pid: Uuid = row.try_get("", "pid")?;
            let outbox_id = outbox::insert_admin_finalize_reminder(&tx, event_id, pid).await?;
            tx.execute_raw(Statement::from_sql_and_values(DbBackend::Postgres,
                "UPDATE events SET finalize_reminder_sent_at = now(), updated_at = now() WHERE id = $1::bigint",
                vec![event_id.into()])).await?;
            tx.commit().await?;
            if let Some(id) = outbox_id {
                outbox::enqueue_after_commit(ctx, id).await;
            }
        }
        Ok(())
    }
}
