use loco_rs::prelude::*;
use sea_orm::{ConnectionTrait, DbBackend, DbErr, Statement};

use crate::{
    models::account_session_audit_logs,
    settings::{AppSettings, NotificationSettings},
};

/// Rows deleted per statement, so a large backlog never holds one long transaction.
pub const PURGE_BATCH_SIZE: i64 = 1000;

/// How many rows one run deleted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PurgeReport {
    pub outbox_events: u64,
    pub email_notifications: u64,
    pub user_notifications: u64,
    pub http_rate_limits: u64,
    /// `account_session_audit_logs` rows past `auth_session.account_audit_retention_days`,
    /// filled by the task run (the retention lives in the auth session settings).
    pub account_session_audit_logs: u64,
}

/// Hard-delete technical history past its retention (design 6.12): `processed` outbox rows older
/// than `outbox_retention_days` (by `processed_at`) and terminal email notifications (`sent`, `failed`, `skipped`; never `pending` or `sending`) older than
/// `email_retention_days` (by `created_at`), `batch_size` rows per statement, each batch its own
/// transaction. Failed, pending and unprocessed outbox rows are never touched.
///
/// Emails go first. A deleted outbox row sets `email_notifications.outbox_event_id` to NULL
/// (`ON DELETE SET NULL`), so the order does not matter for correctness.
///
/// # Errors
/// A database error; the batches already deleted stay deleted.
pub async fn purge<C: ConnectionTrait>(
    db: &C,
    s: &NotificationSettings,
    batch_size: i64,
) -> Result<PurgeReport, DbErr> {
    let emails = delete_in_batches(
        db,
        r"DELETE FROM email_notifications
 WHERE id IN (SELECT id FROM email_notifications
               WHERE created_at < now() - make_interval(days => $1::integer)
                 AND status IN ('sent', 'failed', 'skipped')
               ORDER BY created_at ASC, id ASC LIMIT $2::bigint FOR UPDATE SKIP LOCKED)",
        s.email_retention_days,
        batch_size,
    )
    .await?;
    let outbox = delete_in_batches(
        db,
        r"DELETE FROM outbox_events
 WHERE id IN (SELECT id FROM outbox_events
               WHERE status = 'processed'
                 AND processed_at < now() - make_interval(days => $1::integer)
               ORDER BY processed_at ASC, id ASC LIMIT $2::bigint FOR UPDATE SKIP LOCKED)",
        s.outbox_retention_days,
        batch_size,
    )
    .await?;
    let in_app_read = delete_in_batches(
        db,
        r"DELETE FROM user_notifications
 WHERE id IN (SELECT id FROM user_notifications
               WHERE read_at IS NOT NULL
                 AND created_at < now() - make_interval(days => $1::integer)
               ORDER BY created_at ASC, id ASC LIMIT $2::bigint FOR UPDATE SKIP LOCKED)",
        s.in_app_retention_days,
        batch_size,
    )
    .await?;
    let in_app_unread = delete_in_batches(
        db,
        r"DELETE FROM user_notifications
 WHERE id IN (SELECT id FROM user_notifications
               WHERE read_at IS NULL
                 AND created_at < now() - make_interval(days => $1::integer)
               ORDER BY created_at ASC, id ASC LIMIT $2::bigint FOR UPDATE SKIP LOCKED)",
        s.in_app_unread_retention_days,
        batch_size,
    )
    .await?;
    let http_rl_batch = batch_size.clamp(1, 100_000);
    let http_rate_limits = crate::models::http_rate_limits::Model::purge_expired(db, http_rl_batch)
        .await
        .map_err(|err| match err {
            crate::errors::AppError::Internal(msg) => DbErr::Custom(msg),
            other => DbErr::Custom(other.to_string()),
        })?;
    let _webauthn_purged =
        crate::models::webauthn_challenges::Model::purge_stale(db, http_rl_batch).await?;
    let _oauth_tx_purged =
        crate::models::oauth_transactions::Model::purge_stale(db, http_rl_batch).await?;
    let _step_up_purged =
        crate::models::user_step_up_proofs::Model::purge_stale(db, http_rl_batch).await?;
    Ok(PurgeReport {
        outbox_events: outbox,
        email_notifications: emails,
        user_notifications: in_app_read.saturating_add(in_app_unread),
        http_rate_limits,
        account_session_audit_logs: 0,
    })
}

async fn delete_in_batches<C: ConnectionTrait>(
    db: &C,
    sql: &str,
    retention_days: i64,
    batch_size: i64,
) -> Result<u64, DbErr> {
    let days = i32::try_from(retention_days)
        .map_err(|_| DbErr::Custom("retention_days out of range".to_string()))?;
    let mut total = 0;
    loop {
        let deleted = db
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                sql,
                [days.into(), batch_size.into()],
            ))
            .await?
            .rows_affected();
        total += deleted;
        if deleted == 0 || i64::try_from(deleted).unwrap_or(i64::MAX) < batch_size {
            return Ok(total);
        }
    }
}

/// Delete aged finished (`sent` or `failed`) ChatOps deliveries older than `retention_days`.
/// Returns 0 cleanly if `chatops_deliveries` has not been migrated yet.
///
/// # Errors
/// Propagates any database error.
pub async fn purge_chatops_deliveries<C: ConnectionTrait>(
    db: &C,
    retention_days: u64,
    batch_size: i64,
) -> Result<u64, DbErr> {
    let exists = db
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            "SELECT to_regclass('public.chatops_deliveries') IS NOT NULL AS exists",
        ))
        .await?
        .is_some_and(|r| r.try_get::<bool>("", "exists").unwrap_or(false));
    if !exists {
        return Ok(0);
    }
    let days = i64::try_from(retention_days).unwrap_or(60);
    delete_in_batches(
        db,
        r"DELETE FROM chatops_deliveries
 WHERE id IN (SELECT id FROM chatops_deliveries
               WHERE status IN ('sent', 'failed')
                 AND created_at < now() - make_interval(days => $1::integer)
               ORDER BY created_at ASC, id ASC LIMIT $2::bigint FOR UPDATE SKIP LOCKED)",
        days,
        batch_size.clamp(1, 100_000),
    )
    .await
}

/// Scheduler job `purge_history` (daily, 03:00): retention of `outbox_events`,
/// `email_notifications` and `account_session_audit_logs`.
pub struct PurgeHistory;

#[async_trait]
impl Task for PurgeHistory {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: "purge_history".to_string(),
            detail: "Delete processed outbox rows and email notifications past their retention.
Usage:
cargo loco task purge_history"
                .to_string(),
        }
    }

    async fn run(&self, app_context: &AppContext, _vars: &task::Vars) -> Result<()> {
        let settings = AppSettings::get(app_context)?;
        let mut report = purge(&app_context.db, &settings.notifications, PURGE_BATCH_SIZE)
            .await
            .map_err(|e| {
                Error::string(&format!(
                    "purge_history failed: {}",
                    crate::services::email_notifications::error_code(&e)
                ))
            })?;
        report.account_session_audit_logs = account_session_audit_logs::purge_older_than_batches(
            &app_context.db,
            settings.auth_session.account_audit_retention_days,
            PURGE_BATCH_SIZE,
        )
        .await
        .map_err(|e| {
            Error::string(&format!(
                "purge_history account audit cleanup failed: {}",
                crate::services::email_notifications::error_code(&e)
            ))
        })?;
        let chatops_deliveries = purge_chatops_deliveries(
            &app_context.db,
            settings.chatops.delivery_retention_days,
            i64::try_from(settings.chatops.purge_batch_size).unwrap_or(PURGE_BATCH_SIZE),
        )
        .await
        .map_err(|e| {
            Error::string(&format!(
                "purge_history chatops cleanup failed: {}",
                crate::services::email_notifications::error_code(&e)
            ))
        })?;
        tracing::info!(
            task = "purge_history",
            outbox_events = report.outbox_events,
            email_notifications = report.email_notifications,
            user_notifications = report.user_notifications,
            http_rate_limits = report.http_rate_limits,
            account_session_audit_logs = report.account_session_audit_logs,
            chatops_deliveries,
            "purge_history finished"
        );
        Ok(())
    }
}
