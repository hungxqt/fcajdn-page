use std::time::Duration;

use chrono::{DateTime, FixedOffset, Utc};
use loco_rs::app::AppContext;
use sea_orm::{DatabaseConnection, DbBackend, FromQueryResult, IntoActiveModel, Statement};

use super::{
    purge_after_for, storage::resolve_avatar_storage, AvatarCleanupSummary, AvatarInventorySummary,
};
use crate::{
    errors::AppError,
    models::{
        _entities::users,
        user_avatars::{self, AvatarRetiredReason, AvatarStatus},
    },
    services::{
        begin_locking_tx,
        submission_files::{classify_storage_error, StorageFailureKind},
    },
    settings::{AppSettings, AvatarsSettings},
};

const ORPHAN_QUARANTINE_HOURS: i64 = 24;
const MAX_BACKOFF_MINUTES: u32 = 60;
const OVERDUE_CLEANUP_ALERT_HOURS: i64 = 1;
const MAX_CLEANUP_BATCHES_PER_RUN: usize = 20;

#[derive(Debug, FromQueryResult)]
struct CleanupUserRow {
    id: i64,
}

async fn retire_expired_pending_batch(
    db: &DatabaseConnection,
    cfg: &AvatarsSettings,
) -> Result<u64, AppError> {
    let now = Utc::now();
    let purge_after = purge_after_for(now, cfg);
    let tx = begin_locking_tx(db).await?;

    let locked_users = CleanupUserRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT u.id
           FROM users u
          WHERE EXISTS (
                SELECT 1
                  FROM user_avatars a
                 WHERE a.user_id = u.id
                   AND a.status = 'pending'
                   AND a.upload_expires_at < $1
          )
          ORDER BY u.id ASC
          FOR UPDATE OF u SKIP LOCKED
          LIMIT $2",
        [now.into(), cfg.cleanup_batch_size.into()],
    ))
    .all(&tx)
    .await?;

    if locked_users.is_empty() {
        tx.rollback().await?;
        return Ok(0);
    }

    let user_ids: Vec<i64> = locked_users.into_iter().map(|r| r.id).collect();
    let expired_rows =
        user_avatars::Model::find_expired_pending_for_users(&tx, &user_ids, now).await?;

    let mut count = 0_u64;
    for row in expired_rows {
        row.into_active_model()
            .mark_retired(&tx, AvatarRetiredReason::Expired, now, purge_after)
            .await?;
        count += 1;
    }
    tx.commit().await?;
    Ok(count)
}

fn backoff_minutes_for_attempt(attempt: i32) -> i64 {
    let exp = u32::try_from(attempt.saturating_sub(1)).unwrap_or(0).min(6);
    i64::from(
        1_u32
            .checked_shl(exp)
            .unwrap_or(MAX_BACKOFF_MINUTES)
            .min(MAX_BACKOFF_MINUTES),
    )
}

async fn mark_object_deleted(
    db: &DatabaseConnection,
    row_id: i64,
    user_id: i64,
    purge_after: Option<DateTime<FixedOffset>>,
) -> Result<(), AppError> {
    let tx = begin_locking_tx(db).await?;
    if users::Model::find_by_id_for_update(&tx, user_id)
        .await?
        .is_none()
    {
        tx.rollback().await?;
        return Ok(());
    }
    let Some(row) =
        user_avatars::Model::find_retired_unpurged_by_id_for_update(&tx, row_id).await?
    else {
        tx.rollback().await?;
        return Ok(());
    };
    let now = Utc::now();
    let deleted_ts = match purge_after {
        Some(p) if p.to_utc() > now => p.to_utc(),
        _ => now,
    };
    row.into_active_model()
        .mark_object_deleted(&tx, deleted_ts)
        .await?;
    tx.commit().await?;
    Ok(())
}

async fn record_cleanup_delete_failure(
    db: &DatabaseConnection,
    row_id: i64,
    user_id: i64,
) -> Result<bool, AppError> {
    let tx = begin_locking_tx(db).await?;
    if users::Model::find_by_id_for_update(&tx, user_id)
        .await?
        .is_none()
    {
        tx.rollback().await?;
        return Ok(false);
    }
    let Some(row) =
        user_avatars::Model::find_retired_unpurged_by_id_for_update(&tx, row_id).await?
    else {
        tx.rollback().await?;
        return Ok(false);
    };

    let now = Utc::now();
    let new_attempts = row.cleanup_attempts.saturating_add(1);
    let backoff_mins = backoff_minutes_for_attempt(new_attempts);
    let next_at = now + chrono::Duration::minutes(backoff_mins);
    let overdue = row
        .retired_at
        .is_some_and(|r| now - r.to_utc() >= chrono::Duration::hours(OVERDUE_CLEANUP_ALERT_HOURS));
    let avatar_pid = row.pid;

    row.into_active_model()
        .record_cleanup_failure(&tx, new_attempts, next_at)
        .await?;
    tx.commit().await?;

    if overdue {
        tracing::error!(
            avatar_pid = %avatar_pid,
            cleanup_attempts = new_attempts,
            next_backoff_minutes = backoff_mins,
            "avatar cleanup purge overdue (>= 1h) and retrying with backoff"
        );
    }
    Ok(overdue)
}

/// Execute scheduled 10-minute avatar cleanup (design 4.6, 5.9, 8.18.3, 10.16).
pub async fn run_cleanup(ctx: &AppContext) -> Result<AvatarCleanupSummary, AppError> {
    let settings = AppSettings::get(ctx).map_err(|e| AppError::Internal(e.to_string()))?;
    let cfg = &settings.avatars;
    let mut summary = AvatarCleanupSummary::default();

    for _ in 0..MAX_CLEANUP_BATCHES_PER_RUN {
        let expired = retire_expired_pending_batch(&ctx.db, cfg).await?;
        summary.expired_pending += expired;
        if expired == 0 {
            break;
        }
    }

    let limit = u64::try_from(cfg.cleanup_batch_size).unwrap_or(100).max(1);
    let now = Utc::now();
    let candidates = user_avatars::Model::find_purge_candidates(&ctx.db, now, limit).await?;

    let storage_res = resolve_avatar_storage(ctx);
    let timeout = Duration::from_secs(cfg.storage_timeout_seconds);

    for candidate in candidates {
        let Some(ref key) = candidate.object_key else {
            continue;
        };
        if !key.starts_with(&cfg.object_prefix) {
            tracing::error!(
                avatar_pid = %candidate.pid,
                "skipping avatar cleanup for unexpected object prefix"
            );
            continue;
        }

        let delete_outcome = match &storage_res {
            Ok(storage) => match tokio::time::timeout(timeout, storage.delete_object(key)).await {
                Ok(Ok(())) => Ok(()),
                Ok(Err(err)) => match classify_storage_error(&err) {
                    StorageFailureKind::NotFound => Ok(()),
                    StorageFailureKind::PermissionDenied => {
                        tracing::error!(
                            avatar_pid = %candidate.pid,
                            storage_status = 403,
                            "storage_permission_denied during avatar cleanup delete"
                        );
                        Err(())
                    }
                    StorageFailureKind::Transient | StorageFailureKind::Other => {
                        tracing::warn!(
                            avatar_pid = %candidate.pid,
                            "avatar storage delete failed during cleanup"
                        );
                        Err(())
                    }
                },
                Err(_) => {
                    tracing::warn!(
                        avatar_pid = %candidate.pid,
                        "avatar storage delete timed out during cleanup"
                    );
                    Err(())
                }
            },
            Err(err) => {
                tracing::warn!(
                    avatar_pid = %candidate.pid,
                    error = %err,
                    "avatar storage unavailable during cleanup"
                );
                Err(())
            }
        };

        match delete_outcome {
            Ok(()) => {
                mark_object_deleted(
                    &ctx.db,
                    candidate.id,
                    candidate.user_id,
                    candidate.purge_after,
                )
                .await?;
                summary.purged_objects += 1;
            }
            Err(()) => {
                summary.failed_purge_objects += 1;
                if record_cleanup_delete_failure(&ctx.db, candidate.id, candidate.user_id).await? {
                    summary.overdue_failures += 1;
                }
            }
        }
    }

    let metrics = user_avatars::Model::cleanup_metrics(&ctx.db, Utc::now()).await?;
    summary.pending_oldest_age_secs = metrics.oldest_pending_age_secs;
    summary.retired_unpurged_count = metrics.retired_unpurged_count;

    tracing::info!(
        expired_pending = summary.expired_pending,
        purged_objects = summary.purged_objects,
        failed_purge_objects = summary.failed_purge_objects,
        overdue_failures = summary.overdue_failures,
        pending_oldest_age_secs = ?summary.pending_oldest_age_secs,
        retired_unpurged_count = summary.retired_unpurged_count,
        "avatar_cleanup finished"
    );

    Ok(summary)
}

/// Daily `avatars/` object-storage inventory sweep (design 4.6, 8.18.6, 15.8 TC-AV-06/12).
///
/// Re-deletes storage objects belonging to `retired` rows past `purge_after` (even if
/// `object_deleted_at` is already populated, catching ultra-late PUTs). Never deletes `active`,
/// `pending`, non-`avatars/` objects (such as `submission-files/`), or orphan objects lacking DB
/// rows (which are quarantined and logged for backup reconciliation, never auto-deleted before 24h).
pub async fn run_inventory_sweep(ctx: &AppContext) -> Result<AvatarInventorySummary, AppError> {
    let settings = AppSettings::get(ctx).map_err(|e| AppError::Internal(e.to_string()))?;
    let cfg = &settings.avatars;
    let storage = resolve_avatar_storage(ctx)
        .map_err(|e| AppError::ServiceUnavailable(format!("avatar storage init failed: {e}")))?;

    let entries = storage
        .list_prefix(&cfg.object_prefix)
        .await
        .map_err(|e| AppError::ServiceUnavailable(format!("avatar inventory list failed: {e}")))?;

    let now = Utc::now();
    let timeout = Duration::from_secs(cfg.storage_timeout_seconds);
    let mut summary = AvatarInventorySummary::default();

    for entry in entries {
        if entry.is_dir || entry.path.ends_with('/') {
            continue;
        }
        let key = entry.path.trim_start_matches('/');
        if !key.starts_with(&cfg.object_prefix) {
            summary.skipped_non_avatar_prefix += 1;
            continue;
        }
        summary.scanned_objects += 1;

        let row = user_avatars::Model::find_by_object_key(&ctx.db, key).await?;

        match row {
            Some(row) => {
                if row.status != AvatarStatus::Retired.as_str() {
                    continue;
                }
                let past_grace = row.purge_after.is_some_and(|p| p.to_utc() <= now);
                if !past_grace {
                    continue;
                }
                match tokio::time::timeout(timeout, storage.delete_object(key)).await {
                    Ok(Ok(())) => {
                        summary.re_deleted_retired += 1;
                        if row.object_deleted_at.is_none() {
                            mark_object_deleted(&ctx.db, row.id, row.user_id, row.purge_after)
                                .await?;
                        }
                    }
                    Ok(Err(err)) => {
                        if classify_storage_error(&err) == StorageFailureKind::NotFound {
                            if row.object_deleted_at.is_none() {
                                mark_object_deleted(&ctx.db, row.id, row.user_id, row.purge_after)
                                    .await?;
                            }
                        } else {
                            summary.delete_failures += 1;
                            tracing::warn!(
                                avatar_pid = %row.pid,
                                "avatar inventory re-delete failed"
                            );
                        }
                    }
                    Err(_) => {
                        summary.delete_failures += 1;
                        tracing::warn!(
                            avatar_pid = %row.pid,
                            "avatar inventory re-delete timed out"
                        );
                    }
                }
            }
            None => {
                summary.quarantined_orphans += 1;
                let age_hours = entry.last_modified.map(|ts| (now - ts).num_hours());
                let eligible_after_quarantine =
                    age_hours.is_some_and(|h| h >= ORPHAN_QUARANTINE_HOURS);
                tracing::warn!(
                    age_hours = ?age_hours,
                    eligible_after_quarantine,
                    "unindexed object under avatars/ quarantined for restore reconciliation"
                );
            }
        }
    }

    tracing::info!(
        scanned_objects = summary.scanned_objects,
        re_deleted_retired = summary.re_deleted_retired,
        quarantined_orphans = summary.quarantined_orphans,
        skipped_non_avatar_prefix = summary.skipped_non_avatar_prefix,
        delete_failures = summary.delete_failures,
        "avatar_inventory_sweep finished"
    );

    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleanup_exponential_backoff_caps_at_60_minutes() {
        assert_eq!(backoff_minutes_for_attempt(1), 1);
        assert_eq!(backoff_minutes_for_attempt(2), 2);
        assert_eq!(backoff_minutes_for_attempt(3), 4);
        assert_eq!(backoff_minutes_for_attempt(4), 8);
        assert_eq!(backoff_minutes_for_attempt(5), 16);
        assert_eq!(backoff_minutes_for_attempt(6), 32);
        assert_eq!(backoff_minutes_for_attempt(7), 60);
        assert_eq!(backoff_minutes_for_attempt(12), 60);
    }
}
