use crate::{
    services::email_notifications::stmt,
    settings::NotificationSettings,
    workers::send_email_notification::{SendEmailArgs, SendEmailNotificationWorker},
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
        r"UPDATE email_notifications
   SET status = 'failed', failed_at = now(), lease_token = NULL, lease_expires_at = NULL,
       last_error_code = CASE WHEN send_started_at IS NOT NULL THEN 'outcome_unknown'
                              ELSE 'lease_expired' END,
       last_error = 'lease expired after max attempts', updated_at = now()
 WHERE status = 'sending' AND lease_expires_at <= now() AND attempts >= $1::integer",
        vec![s.email_max_attempts.into()],
    ))
    .await?;
    // (h)
    let rows = db
        .query_all_raw(stmt(
            r"UPDATE email_notifications SET queued_at = now(), updated_at = now()
 WHERE id IN (
     SELECT id FROM email_notifications
      WHERE attempts < $1::integer
        AND (   (status = 'pending'    AND available_at     <= now())
             OR (status = 'sending' AND lease_expires_at <= now()))
        AND (queued_at IS NULL
             OR queued_at <= now() - make_interval(secs => $2::double precision))
      ORDER BY id
      LIMIT $3::bigint
      FOR UPDATE SKIP LOCKED)
RETURNING id",
            vec![
                s.email_max_attempts.into(),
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

/// Enqueue `SendEmailNotificationWorker` for one email row (unique key `email:<id>`).
///
/// # Errors
/// The queue's error (in `ForegroundBlocking`, also the job's own error).
pub async fn enqueue(ctx: &AppContext, id: i64) -> loco_rs::Result<()> {
    let args = SendEmailArgs {
        email_notification_id: id,
    };
    let key = args.unique_key();
    SendEmailNotificationWorker::perform_later_unique(ctx, args, key).await?;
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

/// Steps (g), (h), (i) of the `email_notification_sweep` task.
pub async fn sweep_and_enqueue(
    ctx: &AppContext,
    s: &NotificationSettings,
) -> Result<SweepReport, DbErr> {
    let marked = sweep(&ctx.db, s).await?;
    let mut enqueue_failures = 0;
    for id in &marked {
        if let Err(err) = enqueue(ctx, *id).await {
            enqueue_failures += 1;
            tracing::warn!(email_notification_id = *id, error = %err, "email_notification_sweep: enqueue failed");
        }
    }
    tracing::info!(
        task = "email_notification_sweep",
        marked = marked.len(),
        enqueue_failures,
        "email_notification_sweep finished"
    );
    Ok(SweepReport {
        marked,
        enqueue_failures,
    })
}
