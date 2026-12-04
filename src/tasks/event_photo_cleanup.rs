//! Scheduled cleanup task for `event_photos`:
//! 1. Retire expired `pending` uploads past `upload_expires_at`.
//! 2. Purge retired S3 `thumb` + `full` objects past `purge_after` with exponential backoff.
//! 3. In `mode:inventory`, scan `event-photos/` for unpurged retired objects or orphan keys.

use std::{collections::HashSet, time::Duration};

use async_trait::async_trait;
use chrono::{TimeDelta, Utc};
use loco_rs::{
    app::AppContext,
    prelude::{task, Result, Task, TaskInfo},
};
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ColumnTrait, Condition, DatabaseConnection, EntityTrait,
    QueryFilter, QueryOrder, QuerySelect,
};
use tokio::time::timeout;

use crate::{
    errors::AppError,
    models::{
        event_photos::{self, PhotoRetiredReason, PhotoStatus},
        events,
    },
    services::{begin_locking_tx, event_photos::PhotoStorage},
    settings::{AppSettings, EventPhotosSettings},
};

const MAX_CLEANUP_BATCHES_PER_RUN: usize = 20;
const EXPIRE_BATCH_SIZE: u64 = 100;
const MAX_BACKOFF_MINUTES: u32 = 60;
const OVERDUE_CLEANUP_ALERT_HOURS: i64 = 1;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EventPhotoCleanupSummary {
    pub expired_pending: u64,
    pub purged_photos: u64,
    pub purged_objects: u64,
    pub failed_purge_photos: u64,
    pub overdue_failures: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EventPhotoInventorySummary {
    pub scanned_objects: u64,
    pub re_deleted_retired: u64,
    pub quarantined_orphans: u64,
    pub delete_failures: u64,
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

async fn retire_expired_pending_batch(
    db: &DatabaseConnection,
    _cfg: &EventPhotosSettings,
) -> Result<u64, AppError> {
    let tx = begin_locking_tx(db).await?;
    let now = Utc::now().fixed_offset();
    let expired_candidates = event_photos::Entity::find()
        .filter(event_photos::Column::Status.eq(PhotoStatus::Pending.as_str()))
        .filter(event_photos::Column::UploadExpiresAt.lte(now))
        .order_by_asc(event_photos::Column::EventId)
        .order_by_asc(event_photos::Column::Id)
        .limit(EXPIRE_BATCH_SIZE)
        .all(&tx)
        .await?;
    if expired_candidates.is_empty() {
        tx.rollback().await?;
        return Ok(0);
    }

    // Acquire events FOR UPDATE before event_photos FOR UPDATE per global lock order.
    let mut event_ids: Vec<i64> = expired_candidates.iter().map(|p| p.event_id).collect();
    event_ids.sort_unstable();
    event_ids.dedup();
    let _locked_events = events::Entity::find()
        .filter(events::Column::Id.is_in(event_ids))
        .order_by_asc(events::Column::Id)
        .lock_exclusive()
        .all(&tx)
        .await?;

    let mut photo_ids: Vec<i64> = expired_candidates.iter().map(|p| p.id).collect();
    photo_ids.sort_unstable();
    photo_ids.dedup();
    let locked_photos = event_photos::Entity::find()
        .filter(event_photos::Column::Id.is_in(photo_ids))
        .order_by_asc(event_photos::Column::Id)
        .lock_exclusive()
        .all(&tx)
        .await?;

    let mut retired = 0_u64;
    for photo in locked_photos {
        if photo.status != PhotoStatus::Pending.as_str()
            || photo.upload_expires_at.is_none_or(|exp| exp > now)
        {
            continue;
        }
        let mut am: event_photos::ActiveModel = photo.into();
        am.status = Set(PhotoStatus::Retired.as_str().to_string());
        am.retired_reason = Set(Some(
            PhotoRetiredReason::PendingExpired.as_str().to_string(),
        ));
        am.retired_at = Set(Some(now));
        am.upload_expires_at = Set(None);
        am.purge_after = Set(Some(now));
        am.purge_next_attempt_at = Set(Some(now));
        am.update(&tx).await?;
        retired += 1;
    }

    tx.commit().await?;
    Ok(retired)
}

async fn mark_photo_purged_in_tx(
    db: &DatabaseConnection,
    photo_id: i64,
    event_id: i64,
) -> Result<(), AppError> {
    let tx = begin_locking_tx(db).await?;
    let _ev = events::Entity::find_by_id(event_id)
        .lock_exclusive()
        .one(&tx)
        .await?;
    let Some(photo) = event_photos::Entity::find_by_id(photo_id)
        .lock_exclusive()
        .one(&tx)
        .await?
    else {
        tx.rollback().await?;
        return Ok(());
    };
    if photo.status != PhotoStatus::Retired.as_str() || photo.purged_at.is_some() {
        tx.rollback().await?;
        return Ok(());
    }
    let now = Utc::now().fixed_offset();
    let mut am: event_photos::ActiveModel = photo.into();
    am.purged_at = Set(Some(now));
    am.purge_next_attempt_at = Set(None);
    am.update(&tx).await?;
    tx.commit().await?;
    Ok(())
}

async fn record_photo_purge_failure_in_tx(
    db: &DatabaseConnection,
    photo_id: i64,
    event_id: i64,
) -> Result<(i32, bool), AppError> {
    let tx = begin_locking_tx(db).await?;
    let _ev = events::Entity::find_by_id(event_id)
        .lock_exclusive()
        .one(&tx)
        .await?;
    let Some(photo) = event_photos::Entity::find_by_id(photo_id)
        .lock_exclusive()
        .one(&tx)
        .await?
    else {
        tx.rollback().await?;
        return Ok((0, false));
    };
    if photo.status != PhotoStatus::Retired.as_str() || photo.purged_at.is_some() {
        tx.rollback().await?;
        return Ok((0, false));
    }
    let now = Utc::now().fixed_offset();
    let next_attempts = photo.purge_attempts.saturating_add(1);
    let backoff_mins = backoff_minutes_for_attempt(next_attempts);
    let overdue = photo
        .purge_after
        .is_some_and(|pa| now - pa >= TimeDelta::hours(OVERDUE_CLEANUP_ALERT_HOURS));

    let mut am: event_photos::ActiveModel = photo.into();
    am.purge_attempts = Set(next_attempts);
    am.purge_next_attempt_at = Set(Some(now + TimeDelta::minutes(backoff_mins)));
    am.update(&tx).await?;
    tx.commit().await?;
    Ok((next_attempts, overdue))
}

/// Expire stale pending uploads and purge retired photo variant objects due now.
pub async fn run_cleanup(ctx: &AppContext) -> Result<EventPhotoCleanupSummary, AppError> {
    let settings = AppSettings::get(ctx).map_err(|e| AppError::Internal(e.to_string()))?;
    let cfg = &settings.event_photos;
    let mut summary = EventPhotoCleanupSummary::default();

    for _ in 0..MAX_CLEANUP_BATCHES_PER_RUN {
        let expired = retire_expired_pending_batch(&ctx.db, cfg).await?;
        summary.expired_pending += expired;
        if expired == 0 {
            break;
        }
    }

    let now = Utc::now().fixed_offset();
    let limit = cfg.cleanup_batch_size.max(1);
    let candidates = event_photos::Entity::find()
        .filter(event_photos::Column::Status.eq(PhotoStatus::Retired.as_str()))
        .filter(event_photos::Column::PurgedAt.is_null())
        .filter(
            Condition::any()
                .add(event_photos::Column::PurgeAfter.is_null())
                .add(event_photos::Column::PurgeAfter.lte(now)),
        )
        .filter(
            Condition::any()
                .add(event_photos::Column::PurgeNextAttemptAt.is_null())
                .add(event_photos::Column::PurgeNextAttemptAt.lte(now)),
        )
        .order_by_asc(event_photos::Column::PurgeNextAttemptAt)
        .order_by_asc(event_photos::Column::Id)
        .limit(limit)
        .all(&ctx.db)
        .await?;

    if candidates.is_empty() {
        return Ok(summary);
    }

    let storage = PhotoStorage::resolve(ctx)?;
    let storage_timeout = Duration::from_secs(cfg.storage_timeout_seconds);

    for photo in candidates {
        let mut all_deleted = true;
        for key in [&photo.thumb_object_key, &photo.full_object_key] {
            match timeout(storage_timeout, storage.delete_object(key)).await {
                Ok(Ok(())) => {
                    summary.purged_objects += 1;
                }
                Ok(Err(err)) => {
                    all_deleted = false;
                    tracing::warn!(
                        photo_pid = %photo.pid,
                        key = %key,
                        error = %err,
                        "failed to purge retired event photo object"
                    );
                }
                Err(_) => {
                    all_deleted = false;
                    tracing::warn!(
                        photo_pid = %photo.pid,
                        key = %key,
                        "timed out purging retired event photo object"
                    );
                }
            }
        }

        if all_deleted {
            mark_photo_purged_in_tx(&ctx.db, photo.id, photo.event_id).await?;
            summary.purged_photos += 1;
        } else {
            let (attempts, overdue) =
                record_photo_purge_failure_in_tx(&ctx.db, photo.id, photo.event_id).await?;
            summary.failed_purge_photos += 1;
            if overdue {
                summary.overdue_failures += 1;
                tracing::error!(
                    photo_pid = %photo.pid,
                    attempts,
                    "retired event photo purge overdue past 1h alert threshold"
                );
            }
        }
    }

    Ok(summary)
}

/// Reconcile `event-photos/` S3 prefix against database rows (`mode:inventory`).
pub async fn run_inventory_sweep(ctx: &AppContext) -> Result<EventPhotoInventorySummary, AppError> {
    let settings = AppSettings::get(ctx).map_err(|e| AppError::Internal(e.to_string()))?;
    let cfg = &settings.event_photos;
    let storage = PhotoStorage::resolve(ctx)?;
    let keys = storage.list_keys_under_prefix(&cfg.object_prefix).await?;

    let mut summary = EventPhotoInventorySummary::default();
    if keys.is_empty() {
        return Ok(summary);
    }

    let now = Utc::now().fixed_offset();
    let storage_timeout = Duration::from_secs(cfg.storage_timeout_seconds);

    // Load all non-purged DB keys in one query for O(1) lookup, falling back safely per unknown key.
    let active_or_unpurged = event_photos::Entity::find()
        .filter(
            Condition::any()
                .add(event_photos::Column::Status.eq(PhotoStatus::Active.as_str()))
                .add(event_photos::Column::Status.eq(PhotoStatus::Pending.as_str())),
        )
        .all(&ctx.db)
        .await?;
    let mut keep_keys: HashSet<String> = HashSet::with_capacity(active_or_unpurged.len() * 2);
    for p in active_or_unpurged {
        keep_keys.insert(p.thumb_object_key);
        keep_keys.insert(p.full_object_key);
    }

    for raw_key in keys {
        summary.scanned_objects += 1;
        let key = raw_key.trim_start_matches('/').to_string();
        if keep_keys.contains(&key) {
            continue;
        }

        let matched = event_photos::Entity::find()
            .filter(
                Condition::any()
                    .add(event_photos::Column::ThumbObjectKey.eq(&key))
                    .add(event_photos::Column::FullObjectKey.eq(&key)),
            )
            .one(&ctx.db)
            .await?;

        if let Some(photo) = matched {
            if photo.status == PhotoStatus::Retired.as_str()
                && photo.purge_after.is_none_or(|p| p <= now)
            {
                match timeout(storage_timeout, storage.delete_object(&key)).await {
                    Ok(Ok(())) => {
                        summary.re_deleted_retired += 1;
                    }
                    Ok(Err(err)) => {
                        summary.delete_failures += 1;
                        tracing::warn!(key = %key, error = %err, "inventory re-delete failed");
                    }
                    Err(_) => {
                        summary.delete_failures += 1;
                        tracing::warn!(key = %key, "inventory re-delete timed out");
                    }
                }
            }
        } else {
            summary.quarantined_orphans += 1;
            tracing::warn!(
                key = %key,
                "unindexed object under event-photos/ quarantined for reconciliation"
            );
        }
    }

    Ok(summary)
}

pub struct EventPhotoCleanup;

#[async_trait]
impl Task for EventPhotoCleanup {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: "event_photo_cleanup".to_string(),
            detail: "Expire stale pending event photos, purge retired variant objects, \
                     and optionally run event-photos/ inventory sweeps."
                .to_string(),
        }
    }

    async fn run(&self, app_context: &AppContext, vars: &task::Vars) -> Result<()> {
        let inventory_mode = vars
            .cli_arg("mode")
            .is_ok_and(|v| v.eq_ignore_ascii_case("inventory"))
            || vars.cli_arg("inventory").is_ok_and(|v| v == "true");

        let cleanup = run_cleanup(app_context).await?;
        let inventory = if inventory_mode {
            Some(run_inventory_sweep(app_context).await?)
        } else {
            None
        };

        tracing::info!(
            inventory_mode,
            expired_pending = cleanup.expired_pending,
            purged_photos = cleanup.purged_photos,
            purged_objects = cleanup.purged_objects,
            failed_purge_photos = cleanup.failed_purge_photos,
            overdue_failures = cleanup.overdue_failures,
            inventory_scanned = inventory.as_ref().map(|i| i.scanned_objects),
            inventory_re_deleted = inventory.as_ref().map(|i| i.re_deleted_retired),
            inventory_quarantined_orphans = inventory.as_ref().map(|i| i.quarantined_orphans),
            "event_photo_cleanup task finished"
        );
        Ok(())
    }
}
