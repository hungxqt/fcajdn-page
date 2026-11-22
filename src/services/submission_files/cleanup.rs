//! Periodic cleanup, legacy ETag backfill, and active object integrity audit
//! (`submission_file_cleanup` task, design 4.5.6 & 4.5.9, V26).

use std::path::Path;

use chrono::Utc;
use loco_rs::app::AppContext;

use crate::{
    errors::AppError, models::speaker_submission_files, services::begin_locking_tx,
    settings::AppSettings,
};

use super::storage_driver::{
    classify_storage_error, log_permission_denied, probe_storage, resolve_submission_storage,
    verify_object_against_row, ObjectIntegrityCheck, ProbeOutcome, StorageFailureKind,
};

/// Summary metrics emitted by `run_cleanup` and `run_active_integrity_audit`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CleanupSummary {
    pub probe: Option<ProbeOutcome>,
    pub expired_pending: u64,
    pub soft_deleted_retention: u64,
    pub purged_objects: u64,
    pub failed_purge_objects: u64,
    pub backfilled_etags: u64,
    pub audited_active_files: u64,
    pub integrity_mismatches: u64,
}

/// Run one iteration of `submission_file_cleanup` (design 4.5.6 & 4.5.9).
pub async fn run_cleanup(ctx: &AppContext) -> Result<CleanupSummary, AppError> {
    let settings = AppSettings::get(ctx)?;
    let sf = &settings.submission_files;

    let probe = Some(probe_storage(ctx).await);

    let grace_i64 = i64::try_from(sf.pending_upload_grace_seconds).unwrap_or(i64::MAX);
    let expired_pending =
        speaker_submission_files::Model::expire_abandoned_pending(&ctx.db, grace_i64).await?;

    let soft_deleted_retention = speaker_submission_files::Model::soft_delete_expired_retention(
        &ctx.db,
        sf.ended_file_retention_days,
    )
    .await?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let candidates =
        speaker_submission_files::Model::claim_purge_batch(&tx, sf.cleanup_batch_size, grace_i64)
            .await?;
    tx.commit().await?;

    let mut deleted_ids = Vec::with_capacity(candidates.len());
    let mut failed_purge_objects = 0_u64;

    if !candidates.is_empty() {
        match resolve_submission_storage(ctx) {
            Ok(storage) => {
                for candidate in &candidates {
                    match storage
                        .delete_object(Path::new(&candidate.object_key))
                        .await
                    {
                        Ok(()) => deleted_ids.push(candidate.id),
                        Err(err) => match classify_storage_error(&err) {
                            StorageFailureKind::NotFound => deleted_ids.push(candidate.id),
                            StorageFailureKind::PermissionDenied => {
                                failed_purge_objects += 1;
                                log_permission_denied(
                                    "delete",
                                    candidate.pid,
                                    sf.missing_object_reported_as_not_found,
                                    &err.to_string(),
                                );
                            }
                            StorageFailureKind::Transient | StorageFailureKind::Other => {
                                failed_purge_objects += 1;
                                tracing::warn!(
                                    file_pid = %candidate.pid,
                                    error = %err,
                                    "storage object delete failed during cleanup"
                                );
                            }
                        },
                    }
                }
            }
            Err(err) => {
                failed_purge_objects += u64::try_from(candidates.len()).unwrap_or(0);
                tracing::warn!(error = %err, "storage unavailable for cleanup object delete");
            }
        }
    }

    let purged_objects = if deleted_ids.is_empty() {
        0
    } else {
        speaker_submission_files::Model::mark_objects_deleted(&ctx.db, &deleted_ids).await?
    };

    let mut backfilled_etags = 0_u64;
    let legacy_rows = speaker_submission_files::Model::list_active_without_etag_for_backfill(
        &ctx.db,
        sf.cleanup_batch_size,
    )
    .await?;
    if !legacy_rows.is_empty() {
        match resolve_submission_storage(ctx) {
            Ok(storage) => {
                for row in &legacy_rows {
                    match verify_object_against_row(&storage, row, sf, "stat_backfill").await {
                        Ok(ObjectIntegrityCheck::Match { etag: Some(actual) }) => {
                            match speaker_submission_files::Model::backfill_etag_if_null(
                                &ctx.db, row.id, &actual,
                            )
                            .await
                            {
                                Ok(n) => backfilled_etags += n,
                                Err(err) => {
                                    tracing::warn!(
                                        file_pid = %row.pid,
                                        error = %err,
                                        "failed persisting backfilled etag"
                                    );
                                }
                            }
                        }
                        Ok(ObjectIntegrityCheck::Match { etag: None }) => {
                            tracing::warn!(
                                file_pid = %row.pid,
                                "storage returned no strong etag during legacy backfill"
                            );
                        }
                        Ok(ObjectIntegrityCheck::Mismatch {
                            reason,
                            expected_etag,
                            actual_etag,
                            actual_size,
                        }) => {
                            tracing::error!(
                                security_alert = "submission_file_integrity_mismatch",
                                reason,
                                file_pid = %row.pid,
                                submission_id = row.submission_id,
                                expected_size = ?row.size_bytes,
                                actual_size = ?actual_size,
                                expected_etag = ?expected_etag,
                                actual_etag = ?actual_etag,
                                "legacy active submission file failed size check during etag backfill"
                            );
                        }
                        Err(err) => {
                            tracing::warn!(
                                file_pid = %row.pid,
                                error = %err,
                                "storage stat failed during legacy etag backfill"
                            );
                        }
                    }
                }
            }
            Err(err) => {
                tracing::warn!(error = %err, "storage unavailable for legacy etag backfill");
            }
        }
    }

    Ok(CleanupSummary {
        probe,
        expired_pending,
        soft_deleted_retention,
        purged_objects,
        failed_purge_objects,
        backfilled_etags,
        audited_active_files: 0,
        integrity_mismatches: 0,
    })
}

/// Audit all `active` `speaker_submission_files` against object storage size & ETag (`mode:audit`, `V26`).
pub async fn run_active_integrity_audit(ctx: &AppContext) -> Result<CleanupSummary, AppError> {
    const AUDIT_BATCH_LIMIT: u64 = 100;

    let settings = AppSettings::get(ctx)?;
    let sf = &settings.submission_files;
    let storage = resolve_submission_storage(ctx).map_err(|err| {
        if classify_storage_error(&err) == StorageFailureKind::Transient {
            AppError::ServiceUnavailable(format!("storage initialization failed: {err}"))
        } else {
            AppError::Internal(format!("storage initialization failed: {err}"))
        }
    })?;

    let mut cursor = 0_i64;
    let mut audited_active_files = 0_u64;
    let mut integrity_mismatches = 0_u64;
    let mut backfilled_etags = 0_u64;

    loop {
        let batch = speaker_submission_files::Model::list_active_batch_after_id(
            &ctx.db,
            cursor,
            AUDIT_BATCH_LIMIT,
        )
        .await?;
        if batch.is_empty() {
            break;
        }
        for row in &batch {
            cursor = row.id;
            audited_active_files += 1;
            match verify_object_against_row(&storage, row, sf, "stat_audit").await? {
                ObjectIntegrityCheck::Match { etag } => {
                    if row.etag.is_none() && Utc::now() > row.upload_expires_at.to_utc() {
                        if let Some(actual) = etag {
                            if let Ok(n) = speaker_submission_files::Model::backfill_etag_if_null(
                                &ctx.db, row.id, &actual,
                            )
                            .await
                            {
                                backfilled_etags += n;
                            }
                        }
                    }
                }
                ObjectIntegrityCheck::Mismatch {
                    reason,
                    expected_etag,
                    actual_etag,
                    actual_size,
                } => {
                    integrity_mismatches += 1;
                    tracing::error!(
                        security_alert = "submission_file_integrity_mismatch",
                        reason,
                        file_pid = %row.pid,
                        submission_id = row.submission_id,
                        expected_size = ?row.size_bytes,
                        actual_size = ?actual_size,
                        expected_etag = ?expected_etag,
                        actual_etag = ?actual_etag,
                        "active submission file audit detected integrity mismatch"
                    );
                }
            }
        }
    }

    Ok(CleanupSummary {
        backfilled_etags,
        audited_active_files,
        integrity_mismatches,
        ..Default::default()
    })
}

/// Best-effort deletion of object-storage presentation files orphaned by hard-deleting an event.
/// Runs strictly after the database transaction has committed; storage failures are logged only.
pub async fn purge_deleted_event_objects(
    ctx: &AppContext,
    files: &[crate::models::events::OrphanedSubmissionFileObject],
) {
    if files.is_empty() {
        return;
    }
    let Ok(settings) = AppSettings::get(ctx) else {
        tracing::warn!(
            count = files.len(),
            "settings unavailable for post-delete submission object cleanup"
        );
        return;
    };
    let storage = match resolve_submission_storage(ctx) {
        Ok(s) => s,
        Err(err) => {
            tracing::warn!(
                count = files.len(),
                error = %err,
                "storage unavailable for post-delete submission object cleanup"
            );
            return;
        }
    };
    let sf = &settings.submission_files;
    for file in files {
        match storage.delete_object(Path::new(&file.object_key)).await {
            Ok(()) => {}
            Err(err) => match classify_storage_error(&err) {
                StorageFailureKind::NotFound => {}
                StorageFailureKind::PermissionDenied => {
                    log_permission_denied(
                        "delete",
                        file.file_pid,
                        sf.missing_object_reported_as_not_found,
                        &err.to_string(),
                    );
                }
                StorageFailureKind::Transient | StorageFailureKind::Other => {
                    tracing::warn!(
                        file_pid = %file.file_pid,
                        error = %err,
                        "storage object delete failed after event removal"
                    );
                }
            },
        }
    }
}
