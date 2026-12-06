//! Scheduled cleanup task for `sponsor_logos` (`pending` expiry & `retired` S3 purge, `P3-F01`).

use std::{path::Path, time::Duration};

use chrono::Utc;
use loco_rs::{
    app::AppContext,
    config::StorageConfig,
    prelude::*,
    storage::{Storage, StorageResult},
};
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ColumnTrait, Condition, DatabaseConnection, EntityTrait,
    IntoActiveModel, QueryFilter, QueryOrder, QuerySelect,
};

use crate::{
    errors::AppError,
    models::{
        _entities::sponsors,
        sponsor_logos::{self, SponsorLogoRetiredReason, SponsorLogoStatus},
    },
    services::{
        begin_locking_tx,
        sponsor_logos::build_raw_s3_operator,
        submission_files::{classify_storage_error, StorageFailureKind},
    },
    settings::{AppSettings, SponsorLogosSettings},
};

const MAX_CLEANUP_BATCHES_PER_RUN: usize = 20;
const EXPIRE_BATCH_SIZE: u64 = 100;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SponsorLogoCleanupSummary {
    pub expired_pending: u64,
    pub purged_objects: u64,
    pub failed_purge_objects: u64,
}

enum CleanupStorage<'a> {
    RawS3(opendal::Operator),
    Loco(&'a Storage),
}

fn resolve_cleanup_storage(ctx: &AppContext) -> StorageResult<CleanupStorage<'_>> {
    match &ctx.config.storage {
        StorageConfig::Aws(cfg) => Ok(CleanupStorage::RawS3(build_raw_s3_operator(cfg)?)),
        _ => Ok(CleanupStorage::Loco(&ctx.storage)),
    }
}

impl CleanupStorage<'_> {
    async fn delete_object(&self, key: &str) -> StorageResult<()> {
        match self {
            Self::RawS3(op) => {
                op.delete(key).await?;
                Ok(())
            }
            Self::Loco(storage) => storage.delete(Path::new(key)).await,
        }
    }
}

async fn retire_expired_pending_batch(db: &DatabaseConnection) -> Result<u64, AppError> {
    let tx = begin_locking_tx(db).await?;
    let now = Utc::now();
    let expired_candidates = sponsor_logos::Entity::find()
        .filter(sponsor_logos::Column::Status.eq(SponsorLogoStatus::Pending.as_str()))
        .filter(sponsor_logos::Column::UploadExpiresAt.lte(now))
        .order_by_asc(sponsor_logos::Column::SponsorId)
        .order_by_asc(sponsor_logos::Column::Id)
        .limit(EXPIRE_BATCH_SIZE)
        .all(&tx)
        .await?;

    if expired_candidates.is_empty() {
        tx.rollback().await?;
        return Ok(0);
    }

    // Lock `sponsors FOR UPDATE` before `sponsor_logos FOR UPDATE`.
    let mut sponsor_ids: Vec<i64> = expired_candidates.iter().map(|l| l.sponsor_id).collect();
    sponsor_ids.sort_unstable();
    sponsor_ids.dedup();
    let _ = sponsors::Entity::find()
        .filter(sponsors::Column::Id.is_in(sponsor_ids))
        .order_by_asc(sponsors::Column::Id)
        .lock_exclusive()
        .all(&tx)
        .await?;

    let candidate_ids: Vec<i64> = expired_candidates.iter().map(|l| l.id).collect();
    let locked = sponsor_logos::Entity::find()
        .filter(sponsor_logos::Column::Id.is_in(candidate_ids))
        .filter(sponsor_logos::Column::Status.eq(SponsorLogoStatus::Pending.as_str()))
        .order_by_asc(sponsor_logos::Column::Id)
        .lock_exclusive()
        .all(&tx)
        .await?;

    let mut expired_count = 0_u64;
    for row in locked {
        let mut am = row.into_active_model();
        am.status = Set(SponsorLogoStatus::Retired.as_str().to_string());
        am.retired_reason = Set(Some(SponsorLogoRetiredReason::Expired.as_str().to_string()));
        am.retired_at = Set(Some(now.into()));
        am.upload_expires_at = Set(None);
        am.updated_at = Set(now.into());
        am.update(&tx).await?;
        expired_count += 1;
    }

    tx.commit().await?;
    Ok(expired_count)
}

async fn mark_purged(
    db: &DatabaseConnection,
    logo_id: i64,
    sponsor_id: i64,
) -> Result<(), AppError> {
    let tx = begin_locking_tx(db).await?;
    let _ = sponsors::Entity::find_by_id(sponsor_id)
        .lock_exclusive()
        .one(&tx)
        .await?;
    let Some(row) = sponsor_logos::Entity::find_by_id(logo_id)
        .filter(sponsor_logos::Column::Status.eq(SponsorLogoStatus::Retired.as_str()))
        .filter(sponsor_logos::Column::PurgedAt.is_null())
        .lock_exclusive()
        .one(&tx)
        .await?
    else {
        tx.rollback().await?;
        return Ok(());
    };
    let now = Utc::now();
    let mut am = row.into_active_model();
    am.purged_at = Set(Some(now.into()));
    am.updated_at = Set(now.into());
    am.update(&tx).await?;
    tx.commit().await?;
    Ok(())
}

/// Run expired-pending retirement and retired-logo S3 deletion sweep.
///
/// # Errors
/// Returns `AppError` if DB queries or storage initialization fail.
pub async fn run_cleanup(ctx: &AppContext) -> Result<SponsorLogoCleanupSummary, AppError> {
    let settings = AppSettings::get(ctx).map_err(|e| AppError::Internal(e.to_string()))?;
    let cfg: &SponsorLogosSettings = &settings.sponsor_logos;
    let mut summary = SponsorLogoCleanupSummary::default();

    for _ in 0..MAX_CLEANUP_BATCHES_PER_RUN {
        let expired = retire_expired_pending_batch(&ctx.db).await?;
        summary.expired_pending += expired;
        if expired == 0 {
            break;
        }
    }

    let limit = u64::try_from(cfg.cleanup_batch_size).unwrap_or(100).max(1);
    let now = Utc::now();
    let grace = i64::try_from(cfg.purge_grace_seconds).unwrap_or(3600);
    let grace_cutoff = now - chrono::Duration::seconds(grace);

    let candidates = sponsor_logos::Entity::find()
        .filter(sponsor_logos::Column::Status.eq(SponsorLogoStatus::Retired.as_str()))
        .filter(sponsor_logos::Column::PurgedAt.is_null())
        .filter(
            Condition::any()
                .add(
                    sponsor_logos::Column::RetiredReason
                        .eq(SponsorLogoRetiredReason::UploadFailed.as_str()),
                )
                .add(sponsor_logos::Column::RetiredAt.lte(grace_cutoff)),
        )
        .order_by_asc(sponsor_logos::Column::RetiredAt)
        .order_by_asc(sponsor_logos::Column::Id)
        .limit(limit)
        .all(&ctx.db)
        .await?;

    if candidates.is_empty() {
        return Ok(summary);
    }

    let storage = resolve_cleanup_storage(ctx).map_err(|e| {
        AppError::ServiceUnavailable(format!("sponsor logo storage init failed: {e}"))
    })?;
    let timeout_dur = Duration::from_secs(cfg.storage_timeout_seconds);
    let missing_as_404 = settings
        .submission_files
        .missing_object_reported_as_not_found;

    for row in candidates {
        match tokio::time::timeout(timeout_dur, storage.delete_object(&row.object_key)).await {
            Ok(Ok(())) => {
                mark_purged(&ctx.db, row.id, row.sponsor_id).await?;
                summary.purged_objects += 1;
            }
            Ok(Err(err)) => match classify_storage_error(&err) {
                StorageFailureKind::NotFound => {
                    mark_purged(&ctx.db, row.id, row.sponsor_id).await?;
                    summary.purged_objects += 1;
                }
                StorageFailureKind::PermissionDenied if !missing_as_404 => {
                    mark_purged(&ctx.db, row.id, row.sponsor_id).await?;
                    summary.purged_objects += 1;
                }
                StorageFailureKind::PermissionDenied => {
                    tracing::error!(
                        logo_pid = %row.pid,
                        object_key = %row.object_key,
                        error = %err,
                        "storage_permission_denied during sponsor logo cleanup"
                    );
                    summary.failed_purge_objects += 1;
                }
                _ => {
                    tracing::warn!(
                        logo_pid = %row.pid,
                        object_key = %row.object_key,
                        error = %err,
                        "sponsor logo cleanup delete failed; will retry on next sweep"
                    );
                    summary.failed_purge_objects += 1;
                }
            },
            Err(_) => {
                tracing::warn!(
                    logo_pid = %row.pid,
                    object_key = %row.object_key,
                    "sponsor logo cleanup delete timed out"
                );
                summary.failed_purge_objects += 1;
            }
        }
    }

    Ok(summary)
}

pub struct SponsorLogoCleanup;

#[async_trait]
impl Task for SponsorLogoCleanup {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: "sponsor_logo_cleanup".to_string(),
            detail:
                "Expire timed-out pending sponsor logos and purge retired logo objects from S3."
                    .to_string(),
        }
    }

    async fn run(&self, app_context: &AppContext, _vars: &task::Vars) -> Result<()> {
        let summary = run_cleanup(app_context).await?;
        tracing::info!(
            expired_pending = summary.expired_pending,
            purged_objects = summary.purged_objects,
            failed_purge_objects = summary.failed_purge_objects,
            "sponsor_logo_cleanup task finished"
        );
        Ok(())
    }
}
