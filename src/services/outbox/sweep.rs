use crate::{
    services::outbox::{stmt, unique_key},
    settings::NotificationSettings,
    workers::outbox_dispatch::{OutboxDispatchArgs, OutboxDispatchWorker},
};
use loco_rs::{app::AppContext, bgworker::BackgroundWorker};
use sea_orm::{ConnectionTrait, DbErr};

/// (g) close abandoned rows that are out of attempts, then (h) mark and return the rows to
/// enqueue. Returns their ids; (i) is [`sweep_and_enqueue`].
///
/// # Errors
/// A database error.
pub async fn sweep<C: ConnectionTrait>(
    db: &C,
    s: &NotificationSettings,
) -> Result<Vec<i64>, DbErr> {
    // (g)
    db.execute_raw(stmt(
        r"UPDATE outbox_events
   SET status = 'failed', failed_at = now(), lease_token = NULL, lease_expires_at = NULL,
       last_error = 'lease_expired_after_max_attempts', updated_at = now()
 WHERE status = 'processing' AND lease_expires_at <= now() AND attempts >= $1::integer",
        vec![s.outbox_max_attempts.into()],
    ))
    .await?;
    // (h)
    let rows = db
        .query_all_raw(stmt(
            r"UPDATE outbox_events SET queued_at = now(), updated_at = now()
 WHERE id IN (
     SELECT id FROM outbox_events
      WHERE attempts < $1::integer
        AND (   (status = 'pending'    AND available_at     <= now())
             OR (status = 'processing' AND lease_expires_at <= now()))
        AND (queued_at IS NULL
             OR queued_at <= now() - make_interval(secs => $2::double precision))
      ORDER BY id
      LIMIT $3::bigint
      FOR UPDATE SKIP LOCKED)
RETURNING id",
            vec![
                s.outbox_max_attempts.into(),
                (s.requeue_after_seconds as f64).into(),
                s.sweep_batch_size.into(),
            ],
        ))
        .await?;
    let mut ids = rows
        .iter()
        .map(|r| r.try_get::<i64>("", "id"))
        .collect::<Result<Vec<_>, _>>()?;
    ids.sort_unstable();
    Ok(ids)
}

/// Enqueue `OutboxDispatchWorker` for one outbox row (unique per row).
///
/// # Errors
/// The queue's error (in `ForegroundBlocking`, also the job's own error).
pub async fn enqueue(ctx: &AppContext, outbox_id: i64) -> loco_rs::Result<()> {
    OutboxDispatchWorker::perform_later_unique(
        ctx,
        OutboxDispatchArgs {
            outbox_event_id: outbox_id,
        },
        unique_key(outbox_id),
    )
    .await?;
    Ok(())
}

/// Outcome of one sweep run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SweepReport {
    /// Ids returned by (h).
    pub marked: Vec<i64>,
    /// How many of them could not be enqueued (logged; they carry `queued_at`, so they come back
    /// after `requeue_after_seconds`).
    pub enqueue_failures: usize,
}

/// Steps (g), (h), (i) of the `outbox_sweep` task.
///
/// # Errors
/// A database error from (g) or (h). Enqueue failures are counted, not raised.
pub async fn sweep_and_enqueue(
    ctx: &AppContext,
    s: &NotificationSettings,
) -> Result<SweepReport, DbErr> {
    let marked = sweep(&ctx.db, s).await?;
    let mut enqueue_failures = 0;
    for id in &marked {
        if let Err(err) = enqueue(ctx, *id).await {
            enqueue_failures += 1;
            tracing::warn!(outbox_event_id = *id, error = %err, "outbox_sweep: enqueue failed");
        }
    }
    tracing::info!(
        task = "outbox_sweep",
        marked = marked.len(),
        enqueue_failures,
        "outbox_sweep finished"
    );
    Ok(SweepReport {
        marked,
        enqueue_failures,
    })
}

/// Best-effort post-commit enqueue of `OutboxDispatchWorker`; a failure is logged only and the
/// outbox row remains `pending` for `outbox_sweep` to pick up.
pub async fn enqueue_after_commit(ctx: &AppContext, outbox_id: i64) {
    if let Err(err) = enqueue(ctx, outbox_id).await {
        tracing::warn!(
            outbox_event_id = outbox_id,
            error = %err,
            "outbox post-commit enqueue failed; outbox_sweep will recover"
        );
    }
}
