//! Scheduled cleanup task for `event_banners` (`pending` expiry & `retired` object purge)
//! (Finding 7, design `2026-11-17-event-banners-and-safe-markdown.md`).

use std::{path::Path, time::Duration};

use chrono::{DateTime, Utc};
use loco_rs::{
    app::AppContext,
    config::StorageConfig,
    prelude::*,
    storage::{drivers::ListEntry, Storage, StorageResult},
};
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ColumnTrait, Condition, DatabaseConnection, EntityTrait,
    FromQueryResult, IntoActiveModel, QueryFilter, QueryOrder, QuerySelect, Statement,
};

use crate::{
    errors::AppError,
    models::_entities::{event_banners, events},
    services::{
        begin_locking_tx,
        submission_files::{classify_storage_error, StorageFailureKind},
    },
    settings::{AppSettings, EventBannersSettings},
};

const MAX_CLEANUP_BATCHES_PER_RUN: usize = 20;
const EXPIRE_BATCH_SIZE: u64 = 100;
const MAX_BACKOFF_MINUTES: u32 = 60;
const OVERDUE_CLEANUP_ALERT_HOURS: i64 = 1;
const STORAGE_TIMEOUT_SECS: u64 = 10;
const BANNER_OBJECT_PREFIX: &str = "event-banners/";
const ORPHAN_QUARANTINE_HOURS: i64 = 24;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EventBannerCleanupSummary {
    pub expired_pending: u64,
    pub purged_objects: u64,
    pub failed_purge_objects: u64,
    pub overdue_failures: u64,
    pub pending_oldest_age_secs: Option<i64>,
    pub retired_unpurged_count: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EventBannerInventorySummary {
    pub scanned_objects: u64,
    pub re_deleted_retired: u64,
    pub quarantined_orphans: u64,
    pub skipped_non_banner_prefix: u64,
    pub delete_failures: u64,
}

#[derive(Debug, FromQueryResult)]
struct CleanupMetricsRow {
    oldest_pending_age_secs: Option<i64>,
    retired_unpurged_count: i64,
}

enum BannerStorage<'a> {
    RawS3(opendal::Operator),
    Loco(&'a Storage),
}

fn non_empty(value: &Option<String>) -> Option<String> {
    value
        .as_ref()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
}

fn build_raw_s3_operator(
    cfg: &loco_rs::config::AwsStorageConfig,
) -> StorageResult<opendal::Operator> {
    let mut s3 = opendal::services::S3::default()
        .bucket(&cfg.bucket)
        .region(&cfg.region);
    if let Some(endpoint) = non_empty(&cfg.endpoint) {
        s3 = s3.endpoint(&endpoint);
    }
    if let (Some(ak), Some(sk)) = (
        non_empty(&cfg.access_key_id),
        non_empty(&cfg.secret_access_key),
    ) {
        s3 = s3.access_key_id(&ak).secret_access_key(&sk);
        if let Some(token) = non_empty(&cfg.session_token) {
            s3 = s3.session_token(&token);
        }
    }
    Ok(opendal::Operator::new(s3)?)
}

fn resolve_banner_storage(ctx: &AppContext) -> StorageResult<BannerStorage<'_>> {
    match &ctx.config.storage {
        StorageConfig::Aws(cfg) => Ok(BannerStorage::RawS3(build_raw_s3_operator(cfg)?)),
        _ => Ok(BannerStorage::Loco(&ctx.storage)),
    }
}

impl BannerStorage<'_> {
    async fn delete_object(&self, key: &str) -> StorageResult<()> {
        match self {
            Self::RawS3(op) => {
                op.delete(key).await?;
                Ok(())
            }
            Self::Loco(storage) => storage.delete(Path::new(key)).await,
        }
    }

    async fn list_prefix(&self, prefix: &str) -> StorageResult<Vec<ListEntry>> {
        match self {
            Self::RawS3(op) => {
                let normalized = if prefix.ends_with('/') {
                    prefix.to_string()
                } else {
                    format!("{prefix}/")
                };
                let entries = op.list_with(&normalized).recursive(true).await?;
                Ok(entries
                    .into_iter()
                    .map(|entry| {
                        let (path, meta) = entry.into_parts();
                        ListEntry::new(
                            path,
                            meta.is_dir(),
                            Some(meta.content_length()),
                            meta.last_modified()
                                .map(|ts| DateTime::<Utc>::from(std::time::SystemTime::from(ts))),
                            meta.etag().map(ToOwned::to_owned),
                        )
                    })
                    .collect())
            }
            Self::Loco(storage) => storage.list(Path::new(prefix), true).await,
        }
    }
}

fn purge_after_for(now: DateTime<Utc>, cfg: &EventBannersSettings) -> DateTime<Utc> {
    let grace = i64::try_from(cfg.retired_grace_seconds).unwrap_or(3600);
    now + chrono::Duration::seconds(grace)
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
    cfg: &EventBannersSettings,
) -> Result<u64, AppError> {
    let tx = begin_locking_tx(db).await?;
    let now = Utc::now();
    let expired_candidates = event_banners::Entity::find()
        .filter(event_banners::Column::Status.eq("pending"))
        .filter(event_banners::Column::UploadExpiresAt.lte(now))
        .order_by_asc(event_banners::Column::EventId)
        .order_by_asc(event_banners::Column::Id)
        .limit(EXPIRE_BATCH_SIZE)
        .all(&tx)
        .await?;
    if expired_candidates.is_empty() {
        tx.rollback().await?;
        return Ok(0);
    }

    // Respect global lock order: `events FOR UPDATE` before `event_banners FOR UPDATE`.
    let mut event_ids: Vec<i64> = expired_candidates
        .iter()
        .filter_map(|b| b.event_id)
        .collect();
    event_ids.sort_unstable();
    event_ids.dedup();
    if !event_ids.is_empty() {
        let _ = events::Entity::find()
            .filter(events::Column::Id.is_in(event_ids))
            .order_by_asc(events::Column::Id)
            .lock_exclusive()
            .all(&tx)
            .await?;
    }

    let candidate_ids: Vec<i64> = expired_candidates.iter().map(|b| b.id).collect();
    let locked_rows = event_banners::Entity::find()
        .filter(event_banners::Column::Id.is_in(candidate_ids))
        .filter(event_banners::Column::Status.eq("pending"))
        .filter(event_banners::Column::UploadExpiresAt.lte(now))
        .order_by_asc(event_banners::Column::Id)
        .lock_exclusive()
        .all(&tx)
        .await?;

    let purge_after = purge_after_for(now, cfg);
    let mut count = 0_u64;
    for row in locked_rows {
        let mut am = row.into_active_model();
        am.status = Set("retired".to_string());
        am.retired_reason = Set(Some("expired".to_string()));
        am.retired_at = Set(Some(now.into()));
        am.purge_after = Set(Some(purge_after.into()));
        am.next_cleanup_at = Set(Some(purge_after.into()));
        am.updated_at = Set(now.into());
        am.update(&tx).await?;
        count += 1;
    }
    tx.commit().await?;
    Ok(count)
}

async fn mark_object_deleted(
    db: &DatabaseConnection,
    row_id: i64,
    event_id: Option<i64>,
    purge_after: Option<chrono::DateTime<chrono::FixedOffset>>,
) -> Result<(), AppError> {
    let tx = begin_locking_tx(db).await?;
    if let Some(ev_id) = event_id {
        let _ = events::Entity::find_by_id(ev_id)
            .lock_exclusive()
            .one(&tx)
            .await?;
    }
    let Some(row) = event_banners::Entity::find_by_id(row_id)
        .filter(event_banners::Column::Status.eq("retired"))
        .filter(event_banners::Column::ObjectDeletedAt.is_null())
        .lock_exclusive()
        .one(&tx)
        .await?
    else {
        tx.rollback().await?;
        return Ok(());
    };
    let now = Utc::now();
    let deleted_ts = match purge_after {
        Some(p) if p.to_utc() > now => p.to_utc(),
        _ => now,
    };
    let mut am = row.into_active_model();
    am.object_deleted_at = Set(Some(deleted_ts.into()));
    am.next_cleanup_at = Set(None);
    am.updated_at = Set(now.into());
    am.update(&tx).await?;
    tx.commit().await?;
    Ok(())
}

async fn record_cleanup_delete_failure(
    db: &DatabaseConnection,
    row_id: i64,
    event_id: Option<i64>,
) -> Result<bool, AppError> {
    let tx = begin_locking_tx(db).await?;
    if let Some(ev_id) = event_id {
        let _ = events::Entity::find_by_id(ev_id)
            .lock_exclusive()
            .one(&tx)
            .await?;
    }
    let Some(row) = event_banners::Entity::find_by_id(row_id)
        .filter(event_banners::Column::Status.eq("retired"))
        .filter(event_banners::Column::ObjectDeletedAt.is_null())
        .lock_exclusive()
        .one(&tx)
        .await?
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
    let banner_pid = row.pid;

    let mut am = row.into_active_model();
    am.cleanup_attempts = Set(new_attempts);
    am.next_cleanup_at = Set(Some(next_at.into()));
    am.updated_at = Set(now.into());
    am.update(&tx).await?;
    tx.commit().await?;

    if overdue {
        tracing::error!(
            banner_pid = %banner_pid,
            cleanup_attempts = new_attempts,
            next_backoff_minutes = backoff_mins,
            "event banner cleanup purge overdue (>= 1h) and retrying with backoff"
        );
    }
    Ok(overdue)
}

/// Execute scheduled cleanup for `event_banners`.
pub async fn run_cleanup(ctx: &AppContext) -> Result<EventBannerCleanupSummary, AppError> {
    let settings = AppSettings::get(ctx).map_err(|e| AppError::Internal(e.to_string()))?;
    let cfg = &settings.event_banners;
    let mut summary = EventBannerCleanupSummary::default();

    for _ in 0..MAX_CLEANUP_BATCHES_PER_RUN {
        let expired = retire_expired_pending_batch(&ctx.db, cfg).await?;
        summary.expired_pending += expired;
        if expired == 0 {
            break;
        }
    }

    let limit = u64::try_from(cfg.cleanup_batch_size).unwrap_or(100).max(1);
    let now = Utc::now();
    let candidates = event_banners::Entity::find()
        .filter(event_banners::Column::Status.eq("retired"))
        .filter(event_banners::Column::ObjectDeletedAt.is_null())
        .filter(event_banners::Column::PurgeAfter.lte(now))
        .filter(
            Condition::any()
                .add(event_banners::Column::NextCleanupAt.is_null())
                .add(event_banners::Column::NextCleanupAt.lte(now)),
        )
        .order_by_asc(event_banners::Column::PurgeAfter)
        .order_by_asc(event_banners::Column::Id)
        .limit(limit)
        .all(&ctx.db)
        .await?;

    let storage_res = resolve_banner_storage(ctx);
    let timeout = Duration::from_secs(STORAGE_TIMEOUT_SECS);

    for candidate in candidates {
        let key = &candidate.object_key;
        if !key.starts_with(BANNER_OBJECT_PREFIX) {
            tracing::error!(
                banner_pid = %candidate.pid,
                "skipping event banner cleanup for unexpected object prefix"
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
                            banner_pid = %candidate.pid,
                            storage_status = 403,
                            "storage_permission_denied during event banner cleanup delete"
                        );
                        Err(())
                    }
                    StorageFailureKind::Transient | StorageFailureKind::Other => {
                        tracing::warn!(
                            banner_pid = %candidate.pid,
                            "event banner storage delete failed during cleanup"
                        );
                        Err(())
                    }
                },
                Err(_) => {
                    tracing::warn!(
                        banner_pid = %candidate.pid,
                        "event banner storage delete timed out during cleanup"
                    );
                    Err(())
                }
            },
            Err(err) => {
                tracing::warn!(
                    banner_pid = %candidate.pid,
                    error = %err,
                    "event banner storage unavailable during cleanup"
                );
                Err(())
            }
        };

        match delete_outcome {
            Ok(()) => {
                mark_object_deleted(
                    &ctx.db,
                    candidate.id,
                    candidate.event_id,
                    candidate.purge_after,
                )
                .await?;
                summary.purged_objects += 1;
            }
            Err(()) => {
                summary.failed_purge_objects += 1;
                if record_cleanup_delete_failure(&ctx.db, candidate.id, candidate.event_id).await? {
                    summary.overdue_failures += 1;
                }
            }
        }
    }

    if let Some(metrics) =
        CleanupMetricsRow::find_by_statement(Statement::from_sql_and_values(
            sea_orm::DbBackend::Postgres,
            "SELECT
                EXTRACT(EPOCH FROM ($1 - min(created_at) FILTER (WHERE status = 'pending')))::bigint AS oldest_pending_age_secs,
                count(*) FILTER (
                    WHERE status = 'retired'
                      AND object_deleted_at IS NULL
                )::bigint AS retired_unpurged_count
             FROM event_banners",
            [Utc::now().into()],
        ))
        .one(&ctx.db)
        .await?
    {
        summary.pending_oldest_age_secs = metrics.oldest_pending_age_secs;
        summary.retired_unpurged_count = metrics.retired_unpurged_count;
    }

    Ok(summary)
}

/// Optional `event-banners/` object-storage inventory sweep.
pub async fn run_inventory_sweep(
    ctx: &AppContext,
) -> Result<EventBannerInventorySummary, AppError> {
    let storage = resolve_banner_storage(ctx)
        .map_err(|e| AppError::ServiceUnavailable(format!("banner storage init failed: {e}")))?;
    let entries = storage
        .list_prefix(BANNER_OBJECT_PREFIX)
        .await
        .map_err(|e| AppError::ServiceUnavailable(format!("banner inventory list failed: {e}")))?;

    let now = Utc::now();
    let timeout = Duration::from_secs(STORAGE_TIMEOUT_SECS);
    let mut summary = EventBannerInventorySummary::default();

    for entry in entries {
        if entry.is_dir || entry.path.ends_with('/') {
            continue;
        }
        let key = entry.path.trim_start_matches('/');
        if !key.starts_with(BANNER_OBJECT_PREFIX) {
            summary.skipped_non_banner_prefix += 1;
            continue;
        }
        summary.scanned_objects += 1;

        let row = event_banners::Entity::find()
            .filter(event_banners::Column::ObjectKey.eq(key))
            .one(&ctx.db)
            .await?;

        match row {
            Some(row) => {
                if row.status != "retired" {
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
                            mark_object_deleted(&ctx.db, row.id, row.event_id, row.purge_after)
                                .await?;
                        }
                    }
                    Ok(Err(err)) => {
                        if classify_storage_error(&err) == StorageFailureKind::NotFound {
                            if row.object_deleted_at.is_none() {
                                mark_object_deleted(&ctx.db, row.id, row.event_id, row.purge_after)
                                    .await?;
                            }
                        } else {
                            summary.delete_failures += 1;
                        }
                    }
                    Err(_) => {
                        summary.delete_failures += 1;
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
                    "unindexed object under event-banners/ quarantined for restore reconciliation"
                );
            }
        }
    }

    Ok(summary)
}

pub struct EventBannerCleanup;

#[async_trait]
impl Task for EventBannerCleanup {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: "event_banner_cleanup".to_string(),
            detail: "Expire timed-out pending event banner uploads, purge retired banner objects \
                     after grace, and optionally run event-banners/ inventory sweeps.
Usage:
cargo loco task event_banner_cleanup [mode:inventory]"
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
            purged_objects = cleanup.purged_objects,
            failed_purge_objects = cleanup.failed_purge_objects,
            overdue_failures = cleanup.overdue_failures,
            pending_oldest_age_secs = ?cleanup.pending_oldest_age_secs,
            retired_unpurged_count = cleanup.retired_unpurged_count,
            inventory_scanned = inventory.as_ref().map(|i| i.scanned_objects),
            inventory_re_deleted = inventory.as_ref().map(|i| i.re_deleted_retired),
            inventory_quarantined_orphans = inventory.as_ref().map(|i| i.quarantined_orphans),
            "event_banner_cleanup task finished"
        );
        Ok(())
    }
}
