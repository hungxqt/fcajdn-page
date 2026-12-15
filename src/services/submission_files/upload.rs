//! Upload initialization, verification/completion, and soft-deletion flows (API-26, API-27, API-28).

use std::{collections::BTreeMap, path::Path, time::Duration};

use chrono::{DateTime, Utc};
use loco_rs::{app::AppContext, storage::drivers::PresignPutOptions};
use sea_orm::{EntityTrait, IntoActiveModel, QuerySelect};
use uuid::Uuid;

use crate::{
    authz::{
        policies::{can_manage_own_submission_files, can_view_own_participation},
        AccountStatus, Actor,
    },
    errors::AppError,
    models::{
        _entities::{event_participations, events, speaker_submissions},
        speaker_submission_files::{
            self, FileStatus, NewPendingFileParams, RejectionReason, MAX_DECLARED_SIZE_BYTES,
        },
    },
    services::{
        begin_locking_tx,
        realtime::{self, EventAudience, RealtimeModule},
    },
    settings::AppSettings,
};

use super::{
    ensure_materials_editable, materials_deadline, parse_pid,
    storage_driver::{
        classify_storage_error, map_storage_verify_error, resolve_submission_storage,
    },
    validation::{
        has_valid_magic_bytes, validate_and_sanitize_metadata, InitUploadInput, MAX_MAGIC_BYTES,
    },
};

/// Result returned by `init_upload` (API-26).
#[derive(Debug, Clone)]
pub struct InitUploadResult {
    pub file: speaker_submission_files::Model,
    pub method: String,
    pub url: String,
    pub headers: BTreeMap<String, String>,
    pub expires_at: DateTime<Utc>,
}

fn rejection_validation_error(reason: RejectionReason) -> AppError {
    let (code, message) = match reason {
        RejectionReason::FileTooLarge => (
            "file_too_large",
            "The actual file size exceeds the allowed limit.",
        ),
        RejectionReason::FileSizeMismatch => (
            "file_size_mismatch",
            "The actual file size does not match the declared size.",
        ),
        RejectionReason::FileSignatureMismatch => (
            "file_signature_mismatch",
            "The file content does not match the declared format.",
        ),
        RejectionReason::FileMissing => ("file_missing", "The file was not found in storage."),
        RejectionReason::FileIntegrityMismatch => (
            "file_integrity_mismatch",
            "The stored document no longer matches its original integrity signature.",
        ),
    };
    AppError::validation("file", code, message)
}

async fn mark_pending_rejected_in_tx(
    ctx: &AppContext,
    file_pid: Uuid,
    reason: RejectionReason,
    actual_size: Option<i64>,
) -> Result<Option<speaker_submission_files::Model>, AppError> {
    let tx = begin_locking_tx(&ctx.db).await?;
    let Some(locked) =
        speaker_submission_files::Model::find_by_pid_for_update(&tx, file_pid).await?
    else {
        return Err(AppError::NotFound);
    };

    match locked.file_status_enum()? {
        FileStatus::Active => {
            tx.commit().await?;
            return Ok(Some(locked));
        }
        FileStatus::Pending => {}
        _ => {
            tx.commit().await?;
            return Err(AppError::UploadNotPending);
        }
    }

    let now = Utc::now().fixed_offset();
    locked
        .into_active_model()
        .mark_rejected(&tx, reason, actual_size, now)
        .await?;
    tx.commit().await?;
    Ok(None)
}

async fn reject_and_fail(
    ctx: &AppContext,
    file_pid: Uuid,
    reason: RejectionReason,
    actual_size: Option<i64>,
) -> Result<speaker_submission_files::Model, AppError> {
    if let Some(active) = mark_pending_rejected_in_tx(ctx, file_pid, reason, actual_size).await? {
        return Ok(active);
    }

    tracing::info!(
        file_pid = %file_pid,
        rejection_reason = reason.as_str(),
        "submission file rejected"
    );

    Err(rejection_validation_error(reason))
}

async fn reject_with_integrity_mismatch(
    ctx: &AppContext,
    file_pid: Uuid,
    actual_size: Option<i64>,
) -> Result<speaker_submission_files::Model, AppError> {
    if let Some(active) = mark_pending_rejected_in_tx(
        ctx,
        file_pid,
        RejectionReason::FileIntegrityMismatch,
        actual_size,
    )
    .await?
    {
        return Ok(active);
    }

    Err(AppError::FileIntegrityMismatch)
}

fn compute_remaining_upload_presign_ttl(
    expires_at_utc: DateTime<Utc>,
    now_utc: DateTime<Utc>,
) -> Duration {
    let remaining_secs = (expires_at_utc - now_utc).num_seconds().max(1);
    Duration::from_secs(u64::try_from(remaining_secs).unwrap_or(1))
}

/// Initialize a presigned upload (`POST .../files`, API-26).
///
/// Follows "row first, URL second": inserts the `pending` DB row (after checking the
/// `(user, event)` hourly quota under `speaker_submissions FOR UPDATE` + transaction-scoped
/// advisory lock and superseding any prior `pending` row as `deleted`), commits, then calls
/// `ctx.storage.presign_put` with the remaining TTL so `X-Amz-Expires` never outlives
/// `upload_expires_at` (design 4.5.3, BL-01 / BL-03 / BL-06).
pub async fn init_upload(
    ctx: &AppContext,
    actor: &Actor,
    submission_pid: &str,
    input: InitUploadInput,
) -> Result<InitUploadResult, AppError> {
    if actor.status != AccountStatus::Active {
        return Err(AppError::Forbidden);
    }

    let settings = AppSettings::get(ctx)?;
    let validated = validate_and_sanitize_metadata(&input, &settings.submission_files)?;
    let sub_pid = parse_pid(submission_pid)?;

    // Anti-BOLA pre-check before acquiring locks
    let sub = speaker_submissions::Model::find_by_pid(&ctx.db, sub_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let part = event_participations::Entity::find_by_id(sub.participation_id)
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;
    if !can_view_own_participation(actor.id, part.user_id) {
        return Err(AppError::NotFound);
    }

    let tx = begin_locking_tx(&ctx.db).await?;

    // Global lock order: events FOR SHARE -> event_participations FOR SHARE -> speaker_submissions FOR UPDATE
    let event = events::Entity::find_by_id(part.event_id)
        .lock_shared()
        .one(&tx)
        .await?
        .ok_or(AppError::NotFound)?;
    let part = event_participations::Entity::find_by_id(part.id)
        .lock_shared()
        .one(&tx)
        .await?
        .ok_or(AppError::NotFound)?;
    if !can_view_own_participation(actor.id, part.user_id) {
        return Err(AppError::NotFound);
    }
    let sub = speaker_submissions::Model::find_by_pid_for_update(&tx, sub_pid)
        .await?
        .ok_or(AppError::NotFound)?;

    let pre_lock_now = Utc::now();
    ensure_materials_editable(&event, &part, pre_lock_now)?;
    if !can_manage_own_submission_files(
        actor,
        part.user_id,
        &part.status,
        event.status_enum()?,
        pre_lock_now,
        materials_deadline(&event),
    ) {
        return Err(AppError::Forbidden);
    }

    // Serialize upload-init quota across submissions of `(actor.id, event.id)` AFTER
    // `speaker_submissions FOR UPDATE` and BEFORE reading/mutating `speaker_submission_files`.
    speaker_submission_files::Model::acquire_user_event_upload_quota_lock(&tx, actor.id, event.id)
        .await?;

    let now_utc = Utc::now();
    let one_hour_ago = (now_utc - chrono::Duration::hours(1)).fixed_offset();
    let recent_inits = speaker_submission_files::Model::count_inits_since_for_user_event(
        &tx,
        actor.id,
        event.id,
        one_hour_ago,
    )
    .await?;
    let max_inits = settings.submission_files.max_upload_inits_per_hour;
    if recent_inits >= max_inits {
        return Err(AppError::UploadLimitReached {
            limit: max_inits,
            window_seconds: 3600,
        });
    }

    let now_fixed = now_utc.fixed_offset();
    speaker_submission_files::Model::supersede_pending_for_submission(&tx, sub.id, now_fixed)
        .await?;

    let file_pid = Uuid::new_v4();
    let ttl_secs = settings.submission_files.upload_url_ttl_seconds;
    let ttl_i64 = i64::try_from(ttl_secs).unwrap_or(600);
    let expires_at_utc = now_utc + chrono::Duration::seconds(ttl_i64);
    let expires_at_fixed = expires_at_utc.fixed_offset();

    let file = speaker_submission_files::Model::insert_pending(
        &tx,
        NewPendingFileParams {
            pid: file_pid,
            submission_id: sub.id,
            uploaded_by: actor.id,
            original_filename: validated.original_filename,
            file_kind: validated.file_kind,
            content_type: validated.content_type.clone(),
            declared_size_bytes: validated.declared_size_bytes,
            upload_expires_at: expires_at_fixed,
        },
    )
    .await?;
    tx.commit().await?;

    // URL second (outside DB tx; never network-blocking, local SigV4 failure is 500).
    // Sign only with remaining lifetime (`>= 1s`) so `X-Amz-Expires` never outlives DB `upload_expires_at`.
    let remaining_ttl = compute_remaining_upload_presign_ttl(expires_at_utc, Utc::now());
    let mut opts = PresignPutOptions::default();
    opts.content_type = Some(validated.content_type.clone());
    let presigned = ctx
        .storage
        .presign_put(Path::new(&file.object_key), remaining_ttl, opts)
        .await
        .map_err(|e| {
            AppError::Internal(format!(
                "storage presign_put failed for file_pid={}: {e}",
                file.pid
            ))
        })?;

    let mut headers = BTreeMap::new();
    for (name, val) in &presigned.headers {
        if let Ok(v) = val.to_str() {
            let key = if name.as_str().eq_ignore_ascii_case("content-type") {
                "Content-Type".to_string()
            } else {
                name.as_str().to_string()
            };
            headers.insert(key, v.to_string());
        }
    }
    headers
        .entry("Content-Type".to_string())
        .or_insert(validated.content_type);

    tracing::info!(
        file_pid = %file.pid,
        submission_pid = %sub.pid,
        user_pid = %actor.pid,
        file_kind = %file.file_kind,
        declared_size_bytes = file.declared_size_bytes,
        "submission file upload initialized"
    );

    Ok(InitUploadResult {
        file,
        method: presigned.method.to_string(),
        url: presigned.url(),
        headers,
        expires_at: expires_at_utc,
    })
}

/// Complete and verify an uploaded presentation file (`POST .../files/{file_id}/complete`, API-27).
pub async fn complete_upload(
    ctx: &AppContext,
    actor: &Actor,
    submission_pid: &str,
    file_pid: &str,
) -> Result<speaker_submission_files::Model, AppError> {
    if actor.status != AccountStatus::Active {
        return Err(AppError::Forbidden);
    }

    let sub_pid = parse_pid(submission_pid)?;
    let f_pid = parse_pid(file_pid)?;

    // 1. Unlocked pre-checks BEFORE touching storage (design 4.5.3)
    let sub = speaker_submissions::Model::find_by_pid(&ctx.db, sub_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let part = event_participations::Entity::find_by_id(sub.participation_id)
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;
    if !can_view_own_participation(actor.id, part.user_id) {
        return Err(AppError::NotFound);
    }

    let file = speaker_submission_files::Model::find_by_pid_and_submission(&ctx.db, f_pid, sub.id)
        .await?
        .ok_or(AppError::NotFound)?;

    match file.file_status_enum()? {
        FileStatus::Active => return Ok(file),
        FileStatus::Pending => {}
        _ => return Err(AppError::UploadNotPending),
    }

    let settings = AppSettings::get(ctx)?;
    let sf_settings = &settings.submission_files;
    let grace_i64 = i64::try_from(sf_settings.pending_upload_grace_seconds).unwrap_or(i64::MAX);
    let grace = chrono::Duration::seconds(grace_i64);
    if Utc::now() >= file.upload_expires_at.to_utc() + grace {
        return Err(AppError::UploadExpired);
    }

    let file_kind = file.file_kind_enum()?;
    let object_path = Path::new(&file.object_key);
    let storage = match resolve_submission_storage(ctx) {
        Ok(s) => s,
        Err(err) => {
            let reason = map_storage_verify_error(
                classify_storage_error(&err),
                "stat",
                file.pid,
                sf_settings,
                err.to_string(),
            )?;
            return reject_and_fail(ctx, file.pid, reason, None).await;
        }
    };

    // 2. Storage stat & prefix verification OUTSIDE any DB transaction (TOCTOU-fenced, V26)
    let stat_before = match storage.stat_object(object_path).await {
        Ok(stat) => stat,
        Err(err) => {
            let reason = map_storage_verify_error(
                classify_storage_error(&err),
                "stat",
                file.pid,
                sf_settings,
                err.to_string(),
            )?;
            return reject_and_fail(ctx, file.pid, reason, None).await;
        }
    };

    let Some(actual_size_u64) = stat_before.content_length else {
        tracing::error!(
            file_pid = %file.pid,
            "storage_metadata_missing"
        );
        return Err(AppError::Internal(format!(
            "storage stat returned no content_length for file_pid={}",
            file.pid
        )));
    };

    let max_allowed_u64 =
        u64::try_from(sf_settings.max_size_bytes.min(MAX_DECLARED_SIZE_BYTES)).unwrap_or(0);
    let actual_size_i64 = i64::try_from(actual_size_u64).ok();

    if actual_size_u64 > max_allowed_u64 {
        return reject_and_fail(
            ctx,
            file.pid,
            RejectionReason::FileTooLarge,
            actual_size_i64,
        )
        .await;
    }

    let declared_u64 = u64::try_from(file.declared_size_bytes).unwrap_or(0);
    if actual_size_u64 != declared_u64 {
        return reject_and_fail(
            ctx,
            file.pid,
            RejectionReason::FileSizeMismatch,
            actual_size_i64,
        )
        .await;
    }

    let Some(etag_before) = stat_before.etag else {
        tracing::error!(
            file_pid = %file.pid,
            "storage_metadata_missing"
        );
        return Err(AppError::Internal(format!(
            "storage stat returned no etag for file_pid={}",
            file.pid
        )));
    };

    let verified_size_i64 = actual_size_i64.ok_or_else(|| {
        AppError::Internal(format!("file size overflow for file_pid={}", file.pid))
    })?;

    let prefix = match storage
        .read_magic_prefix(object_path, actual_size_u64, MAX_MAGIC_BYTES)
        .await
    {
        Ok(bytes) => bytes,
        Err(err) => {
            let reason = map_storage_verify_error(
                classify_storage_error(&err),
                "read_head",
                file.pid,
                sf_settings,
                err.to_string(),
            )?;
            return reject_and_fail(ctx, file.pid, reason, Some(verified_size_i64)).await;
        }
    };

    if !has_valid_magic_bytes(file_kind, &prefix) {
        return reject_and_fail(
            ctx,
            file.pid,
            RejectionReason::FileSignatureMismatch,
            Some(verified_size_i64),
        )
        .await;
    }

    // Step 2c: Post-read `stat_object` TOCTOU fence before DB promotion (`V26`).
    let stat_after = match storage.stat_object(object_path).await {
        Ok(stat) => stat,
        Err(err) => match classify_storage_error(&err) {
            super::storage_driver::StorageFailureKind::NotFound => {
                tracing::warn!(
                    security_alert = "submission_file_toctou_overwrite",
                    file_pid = %file.pid,
                    etag_before = %etag_before,
                    reason = "object_disappeared",
                    "submission file disappeared between pre-stat and post-stat"
                );
                return reject_with_integrity_mismatch(ctx, file.pid, Some(verified_size_i64))
                    .await;
            }
            kind => {
                let reason = map_storage_verify_error(
                    kind,
                    "stat_after",
                    file.pid,
                    sf_settings,
                    err.to_string(),
                )?;
                return reject_and_fail(ctx, file.pid, reason, Some(verified_size_i64)).await;
            }
        },
    };
    if stat_after.content_length != Some(actual_size_u64)
        || stat_after.etag.as_deref() != Some(etag_before.as_str())
    {
        tracing::warn!(
            security_alert = "submission_file_toctou_overwrite",
            file_pid = %file.pid,
            etag_before = %etag_before,
            etag_after = ?stat_after.etag,
            size_before = actual_size_u64,
            size_after = ?stat_after.content_length,
            "submission file changed between pre-stat and post-stat"
        );
        let post_size_i64 = stat_after
            .content_length
            .and_then(|n| i64::try_from(n).ok());
        return reject_with_integrity_mismatch(
            ctx,
            file.pid,
            post_size_i64.or(Some(verified_size_i64)),
        )
        .await;
    }

    // 3. Final promotion inside locking tx (global lock order)
    let tx = begin_locking_tx(&ctx.db).await?;
    let event = events::Entity::find_by_id(part.event_id)
        .lock_shared()
        .one(&tx)
        .await?
        .ok_or(AppError::NotFound)?;
    let part = event_participations::Entity::find_by_id(part.id)
        .lock_shared()
        .one(&tx)
        .await?
        .ok_or(AppError::NotFound)?;
    if !can_view_own_participation(actor.id, part.user_id) {
        return Err(AppError::NotFound);
    }
    let sub = speaker_submissions::Model::find_by_pid_for_update(&tx, sub_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let locked_file =
        speaker_submission_files::Model::find_by_pid_and_submission_for_update(&tx, f_pid, sub.id)
            .await?
            .ok_or(AppError::NotFound)?;

    match locked_file.file_status_enum()? {
        FileStatus::Active => {
            tx.commit().await?;
            return Ok(locked_file);
        }
        FileStatus::Pending => {}
        _ => return Err(AppError::UploadNotPending),
    }

    let now_utc = Utc::now();
    if now_utc >= locked_file.upload_expires_at.to_utc() + grace {
        return Err(AppError::UploadExpired);
    }

    ensure_materials_editable(&event, &part, now_utc)?;
    if !can_manage_own_submission_files(
        actor,
        part.user_id,
        &part.status,
        event.status_enum()?,
        now_utc,
        materials_deadline(&event),
    ) {
        return Err(AppError::Forbidden);
    }

    let now_fixed = now_utc.fixed_offset();

    if let Some(prev_active) =
        speaker_submission_files::Model::find_active_for_submission_for_update(&tx, sub.id).await?
    {
        prev_active
            .into_active_model()
            .mark_superseded(&tx, now_fixed)
            .await?;
    }

    let promoted = locked_file
        .into_active_model()
        .mark_active(&tx, verified_size_i64, etag_before, now_fixed)
        .await?;

    // ADR-022 bait-and-switch defense: promoting a new file resets prior Admin slide-share approval.
    let prev_shared = sub.speaker_share_slides && sub.admin_share_slides_approved;
    let prev_public = sub.speaker_allow_public_slides && sub.admin_public_slides_approved;
    let updated_sub = sub
        .into_active_model()
        .reset_admin_slide_sharing(&tx, now_fixed)
        .await?;

    tx.commit().await?;

    realtime::notify_submission_changed(ctx, event.pid, &[part.user_id], prev_shared, prev_public);
    if prev_shared {
        realtime::publish_event_scoped(
            ctx,
            RealtimeModule::EventResources,
            event.pid,
            format!("event:{}:resources", event.pid),
            EventAudience::Public,
        );
    }

    tracing::info!(
        file_pid = %promoted.pid,
        submission_pid = %updated_sub.pid,
        user_pid = %actor.pid,
        size_bytes = verified_size_i64,
        "submission file completed"
    );

    Ok(promoted)
}

/// Soft-delete an active or pending presentation file (`DELETE .../files/{file_id}`, API-28).
///
/// Idempotent `Ok(())` (204) if already `deleted`.
pub async fn delete_file(
    ctx: &AppContext,
    actor: &Actor,
    submission_pid: &str,
    file_pid: &str,
) -> Result<(), AppError> {
    if actor.status != AccountStatus::Active {
        return Err(AppError::Forbidden);
    }

    let sub_pid = parse_pid(submission_pid)?;
    let f_pid = parse_pid(file_pid)?;

    let sub = speaker_submissions::Model::find_by_pid(&ctx.db, sub_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let part = event_participations::Entity::find_by_id(sub.participation_id)
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;
    if !can_view_own_participation(actor.id, part.user_id) {
        return Err(AppError::NotFound);
    }

    let tx = begin_locking_tx(&ctx.db).await?;
    let event = events::Entity::find_by_id(part.event_id)
        .lock_shared()
        .one(&tx)
        .await?
        .ok_or(AppError::NotFound)?;
    let part = event_participations::Entity::find_by_id(part.id)
        .lock_shared()
        .one(&tx)
        .await?
        .ok_or(AppError::NotFound)?;
    if !can_view_own_participation(actor.id, part.user_id) {
        return Err(AppError::NotFound);
    }
    let sub = speaker_submissions::Model::find_by_pid_for_update(&tx, sub_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let locked_file =
        speaker_submission_files::Model::find_by_pid_and_submission_for_update(&tx, f_pid, sub.id)
            .await?
            .ok_or(AppError::NotFound)?;

    match locked_file.file_status_enum()? {
        FileStatus::Deleted => {
            tx.commit().await?;
            return Ok(());
        }
        FileStatus::Superseded | FileStatus::Rejected | FileStatus::Expired => {
            return Err(AppError::UploadNotPending);
        }
        FileStatus::Pending | FileStatus::Active => {}
    }

    let now_utc = Utc::now();
    ensure_materials_editable(&event, &part, now_utc)?;
    if !can_manage_own_submission_files(
        actor,
        part.user_id,
        &part.status,
        event.status_enum()?,
        now_utc,
        materials_deadline(&event),
    ) {
        return Err(AppError::Forbidden);
    }

    let now_fixed = now_utc.fixed_offset();
    let was_active = locked_file.file_status_enum()? == FileStatus::Active;
    locked_file
        .into_active_model()
        .mark_deleted(&tx, now_fixed)
        .await?;

    let prev_shared = sub.speaker_share_slides && sub.admin_share_slides_approved;
    let prev_public = sub.speaker_allow_public_slides && sub.admin_public_slides_approved;
    let updated_sub = if was_active {
        sub.into_active_model()
            .reset_admin_slide_sharing(&tx, now_fixed)
            .await?
    } else {
        sub.into_active_model()
            .touch_updated_at(&tx, now_fixed)
            .await?
    };

    tx.commit().await?;

    realtime::notify_submission_changed(
        ctx,
        event.pid,
        &[part.user_id],
        was_active && prev_shared,
        was_active && prev_public,
    );
    if was_active && prev_shared {
        realtime::publish_event_scoped(
            ctx,
            RealtimeModule::EventResources,
            event.pid,
            format!("event:{}:resources", event.pid),
            EventAudience::Public,
        );
    }

    tracing::info!(
        file_pid = %f_pid,
        submission_pid = %updated_sub.pid,
        user_pid = %actor.pid,
        "submission file deleted"
    );

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compute_remaining_upload_presign_ttl_clamps_and_truncates_safely() {
        let base = DateTime::parse_from_rfc3339("2026-11-15T12:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let expires = base + chrono::Duration::seconds(600);

        assert_eq!(
            compute_remaining_upload_presign_ttl(expires, base),
            Duration::from_secs(600)
        );
        assert_eq!(
            compute_remaining_upload_presign_ttl(expires, base + chrono::Duration::milliseconds(1)),
            Duration::from_secs(599)
        );
        assert_eq!(
            compute_remaining_upload_presign_ttl(expires, base + chrono::Duration::seconds(120)),
            Duration::from_secs(480)
        );
        assert_eq!(
            compute_remaining_upload_presign_ttl(expires, expires),
            Duration::from_secs(1)
        );
        assert_eq!(
            compute_remaining_upload_presign_ttl(expires, expires + chrono::Duration::seconds(30)),
            Duration::from_secs(1)
        );
    }
}
