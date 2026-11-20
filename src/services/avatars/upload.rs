use std::time::{Duration, Instant};

use axum::extract::Request;
use chrono::{DateTime, Utc};
use loco_rs::app::AppContext;
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ConnectionTrait, DatabaseConnection, DatabaseTransaction,
    DbErr, IntoActiveModel, TransactionTrait,
};
use uuid::Uuid;

use super::{
    headers::{avatar_etag, ensure_avatars_enabled},
    purge_after_for,
    storage::resolve_avatar_storage,
    AvatarDownload, AvatarError, AvatarUploadSnapshot, RemovedAvatarResult, UploadedAvatarResult,
};
use crate::{
    authz::{policies, AccountStatus, Actor},
    errors::{db_constraint, AppError},
    models::{
        _entities::users,
        user_avatars::{self, AvatarRetiredReason, AvatarStatus, NewPendingAvatarParams},
    },
    services::{
        avatar_codec, begin_locking_tx,
        submission_files::{classify_storage_error, StorageFailureKind},
    },
    settings::{AppSettings, AvatarsSettings},
    views::common::rfc3339,
};

const MAX_LOCK_TIMEOUT_MS: u64 = 3_000;
const MIN_FINALIZE_BUDGET_MS: u64 = 150;

async fn begin_locking_tx_bounded(
    db: &DatabaseConnection,
    max_lock_wait: Duration,
) -> Result<DatabaseTransaction, AppError> {
    let ms = u64::try_from(max_lock_wait.as_millis())
        .unwrap_or(MAX_LOCK_TIMEOUT_MS)
        .clamp(1, MAX_LOCK_TIMEOUT_MS);
    let tx = db.begin().await?;
    tx.execute_unprepared(&format!("SET LOCAL lock_timeout = '{ms}ms'"))
        .await?;
    Ok(tx)
}

fn ensure_user_active_verified_matches(
    user: &users::Model,
    actor: &Actor,
    expected_tv: i32,
) -> Result<(), AppError> {
    if user.id != actor.id || user.token_version != expected_tv {
        return Err(AppError::Unauthorized);
    }
    if user.status != AccountStatus::Active.as_str() {
        return Err(AppError::AccountSuspended);
    }
    if !policies::can_manage_own_avatar(actor, user.id, user.email_verified_at.is_some()) {
        return Err(AppError::EmailNotVerified);
    }
    Ok(())
}

async fn lock_actor_verified_user(
    tx: &DatabaseTransaction,
    actor: &Actor,
    expected_tv: i32,
) -> Result<users::Model, AppError> {
    let user = users::Model::find_by_id_for_update(tx, actor.id)
        .await?
        .ok_or(AppError::Unauthorized)?;
    ensure_user_active_verified_matches(&user, actor, expected_tv)?;
    Ok(user)
}

fn map_attempt_row_conflict(row: &user_avatars::Model) -> Result<AppError, AppError> {
    match row.status_enum()? {
        AvatarStatus::Pending => Ok(AppError::AvatarUploadInProgress {
            attempt_id: row.attempt_id,
            upload_expires_at: row.upload_expires_at.map(rfc3339).unwrap_or_default(),
        }),
        AvatarStatus::Active => Ok(AppError::AvatarAlreadyCommitted),
        AvatarStatus::Retired => Ok(AppError::AvatarUploadRetired),
    }
}

async fn check_upload_preconditions_in_tx(
    tx: &DatabaseTransaction,
    user: &users::Model,
    expected_version: i64,
    attempt_id: Uuid,
    cfg: &AvatarsSettings,
    now: DateTime<Utc>,
) -> Result<(), AvatarError> {
    if user.avatar_version != expected_version {
        return Err(AppError::AvatarVersionConflict.into());
    }

    let existing_rows =
        user_avatars::Model::lock_non_retired_and_attempt_ordered(tx, user.id, Some(attempt_id))
            .await?;

    if let Some(same_attempt) = existing_rows.iter().find(|r| r.attempt_id == attempt_id) {
        return Err(map_attempt_row_conflict(same_attempt)?.into());
    }

    if let Some(other_pending) = existing_rows.iter().find(|r| r.status == "pending") {
        return Err(AppError::AvatarUploadInProgress {
            attempt_id: other_pending.attempt_id,
            upload_expires_at: other_pending
                .upload_expires_at
                .map(rfc3339)
                .unwrap_or_default(),
        }
        .into());
    }

    let window_start = now - chrono::Duration::hours(1);
    let used =
        user_avatars::Model::count_inits_since_for_user(tx, user.id, window_start.into()).await?;
    if used >= cfg.max_uploads_per_hour {
        let oldest =
            user_avatars::Model::oldest_init_since_for_user(tx, user.id, window_start.into())
                .await?;
        let retry_after = oldest
            .map(|ts| (ts.to_utc() + chrono::Duration::hours(1) - now).num_seconds())
            .unwrap_or(60)
            .clamp(1, 3600);
        return Err(AvatarError::RateLimited {
            retry_after_seconds: retry_after,
        });
    }

    Ok(())
}

async fn bump_user_avatar_version(
    tx: &DatabaseTransaction,
    user: users::Model,
) -> Result<users::Model, AppError> {
    let new_version = user
        .avatar_version
        .checked_add(1)
        .ok_or_else(|| AppError::ServiceUnavailable("avatar_version overflow".to_string()))?;
    let mut active = user.into_active_model();
    active.avatar_version = Set(new_version);
    Ok(active.update(tx).await?)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RetirePendingOutcome {
    RetiredFailed,
    AlreadyRetired(Option<AvatarRetiredReason>),
    AlreadyActive,
    Missing,
}

/// Retire ONLY the given `attempt_id` if still `pending`, leaving `users.avatar_version`
/// unchanged (design 8.18.3, TC-AV-09). Must succeed & commit before emitting `state="retired"`.
async fn retire_own_pending_as_failed(
    db: &DatabaseConnection,
    user_id: i64,
    attempt_id: Uuid,
    cfg: &AvatarsSettings,
) -> Result<RetirePendingOutcome, AppError> {
    let tx = begin_locking_tx(db).await?;
    if users::Model::find_by_id_for_update(&tx, user_id)
        .await?
        .is_none()
    {
        return Err(AppError::Unauthorized);
    }
    let Some(row) =
        user_avatars::Model::find_by_user_and_attempt_for_update(&tx, user_id, attempt_id).await?
    else {
        return Ok(RetirePendingOutcome::Missing);
    };

    match row.status_enum()? {
        AvatarStatus::Pending => {
            let now = Utc::now();
            let purge_after = purge_after_for(now, cfg);
            row.into_active_model()
                .mark_retired(&tx, AvatarRetiredReason::Failed, now, purge_after)
                .await?;
            tx.commit().await?;
            Ok(RetirePendingOutcome::RetiredFailed)
        }
        AvatarStatus::Retired => {
            let reason = row.retired_reason_enum()?;
            tx.commit().await?;
            Ok(RetirePendingOutcome::AlreadyRetired(reason))
        }
        AvatarStatus::Active => {
            tx.commit().await?;
            Ok(RetirePendingOutcome::AlreadyActive)
        }
    }
}

async fn retire_and_return_503(
    db: &DatabaseConnection,
    user_id: i64,
    attempt_id: Uuid,
    cfg: &AvatarsSettings,
    detail: String,
) -> AvatarError {
    match retire_own_pending_as_failed(db, user_id, attempt_id, cfg).await {
        Ok(RetirePendingOutcome::RetiredFailed) => {
            AppError::ServiceUnavailableUploadRetired { attempt_id, detail }.into()
        }
        Ok(RetirePendingOutcome::AlreadyRetired(Some(AvatarRetiredReason::Expired))) => {
            AppError::AvatarUploadExpired {
                attempt_id: Some(attempt_id),
            }
            .into()
        }
        Ok(RetirePendingOutcome::AlreadyRetired(Some(AvatarRetiredReason::Failed))) => {
            AppError::ServiceUnavailableUploadRetired { attempt_id, detail }.into()
        }
        Ok(RetirePendingOutcome::AlreadyRetired(_)) => AppError::AvatarUploadRetired.into(),
        Ok(RetirePendingOutcome::AlreadyActive) => AppError::AvatarAlreadyCommitted.into(),
        Ok(RetirePendingOutcome::Missing) | Err(_) => {
            tracing::error!(
                attempt_id = %attempt_id,
                detail = %detail,
                "failed to commit failed avatar retirement; returning unconfirmed 503"
            );
            AppError::ServiceUnavailable(detail).into()
        }
    }
}

/// Handle `PUT /api/v1/me/avatar` (API-54, design 4.6, 8.13, 8.18).
pub async fn upload_avatar(
    ctx: &AppContext,
    actor: &Actor,
    expected_tv: i32,
    expected_version: i64,
    attempt_id: Uuid,
    req: Request,
) -> Result<UploadedAvatarResult, AvatarError> {
    let started = Instant::now();
    let settings = AppSettings::get(ctx).map_err(|e| AppError::Internal(e.to_string()))?;
    let cfg = &settings.avatars;
    ensure_avatars_enabled(&settings)?;

    let budget = Duration::from_millis(cfg.handler_budget_ms);
    let deadline = started + budget;
    let storage_timeout = Duration::from_secs(cfg.storage_timeout_seconds);

    // 1. Short precheck tx BEFORE reading/decoding multipart (does not hold DB lock across I/O).
    {
        let tx = begin_locking_tx(&ctx.db).await?;
        let user = lock_actor_verified_user(&tx, actor, expected_tv).await?;
        check_upload_preconditions_in_tx(&tx, &user, expected_version, attempt_id, cfg, Utc::now())
            .await?;
        tx.rollback().await?;
    }

    // 2. Read multipart single `file` part within remaining pre-storage budget.
    let read_budget = deadline
        .saturating_duration_since(Instant::now())
        .saturating_sub(storage_timeout);
    if read_budget.is_zero() {
        return Err(
            AppError::ServiceUnavailable("avatar budget exhausted before read".into()).into(),
        );
    }
    let max_size_bytes = usize::try_from(cfg.max_size_bytes)
        .map_err(|_| AppError::Internal("invalid avatars.max_size_bytes".into()))?;
    let payload = tokio::time::timeout(
        read_budget,
        avatar_codec::read_single_avatar_part(req, ctx, max_size_bytes),
    )
    .await
    .map_err(|_| AppError::ServiceUnavailable("avatar request read exceeded budget".into()))??;

    // 3. Bounded decode, EXIF/ICC/resize normalization, lossless WebP encoding (no DB lock held).
    let decode_deadline = deadline.checked_sub(storage_timeout).unwrap_or(started);
    let normalized = avatar_codec::normalize_avatar(payload, cfg, decode_deadline).await?;

    // Check remaining budget before committing pending row (pre-insert failures never insert).
    if deadline.saturating_duration_since(Instant::now()) <= storage_timeout {
        return Err(
            AppError::ServiceUnavailable("avatar budget exhausted before init".into()).into(),
        );
    }

    // 4. Tx1: Re-lock user, recheck invariants, insert `pending` with server-generated key, commit.
    let tx1 = begin_locking_tx(&ctx.db).await?;
    let user = lock_actor_verified_user(&tx1, actor, expected_tv).await?;
    let init_now = Utc::now();
    check_upload_preconditions_in_tx(&tx1, &user, expected_version, attempt_id, cfg, init_now)
        .await?;

    let avatar_pid = Uuid::new_v4();
    let object_key = user_avatars::Model::object_key_for_pids(user.pid, avatar_pid);
    if !object_key.starts_with(&cfg.object_prefix) {
        return Err(AppError::Internal("avatar object key prefix mismatch".into()).into());
    }

    let pending_ttl = i64::try_from(cfg.pending_ttl_seconds).unwrap_or(300);
    let upload_expires_at = init_now + chrono::Duration::seconds(pending_ttl);
    let size_bytes_i64 = i64::try_from(normalized.size_bytes)
        .map_err(|_| AppError::Internal("avatar byte count overflow".into()))?;
    let width_i32 = i32::try_from(normalized.width)
        .map_err(|_| AppError::Internal("avatar width overflow".into()))?;
    let height_i32 = i32::try_from(normalized.height)
        .map_err(|_| AppError::Internal("avatar height overflow".into()))?;

    if let Err(err) = user_avatars::Model::insert_pending_attempt(
        &tx1,
        NewPendingAvatarParams {
            pid: avatar_pid,
            user_id: user.id,
            attempt_id,
            object_key: object_key.clone(),
            base_version: user.avatar_version,
            content_type: normalized.content_type.to_string(),
            size_bytes: size_bytes_i64,
            width: width_i32,
            height: height_i32,
            sha256: normalized.sha256.clone(),
            upload_expires_at,
        },
    )
    .await
    {
        return Err(map_insert_pending_db_err(&tx1, user.id, attempt_id, err).await);
    }
    tx1.commit().await?;

    // Post-insert boundary: any definite failure from here on MUST retire `attempt_id` (`failed`)
    // and commit before returning `503` with `errors.upload.state = "retired"`.
    if deadline.saturating_duration_since(Instant::now()) < storage_timeout {
        return Err(retire_and_return_503(
            &ctx.db,
            actor.id,
            attempt_id,
            cfg,
            "avatar budget exhausted before storage PUT".to_string(),
        )
        .await);
    }

    // 5. Outside-TX Storage PUT with explicit timeout and zero automatic retries.
    let storage = match resolve_avatar_storage(ctx) {
        Ok(s) => s,
        Err(err) => {
            return Err(retire_and_return_503(
                &ctx.db,
                actor.id,
                attempt_id,
                cfg,
                format!("avatar storage driver init failed: {err}"),
            )
            .await);
        }
    };

    match tokio::time::timeout(
        storage_timeout,
        storage.put_webp(&object_key, normalized.bytes),
    )
    .await
    {
        Ok(Ok(())) => {}
        Ok(Err(err)) => {
            let kind = classify_storage_error(&err);
            let detail = format!("avatar storage PUT failed ({kind:?}): {err}");
            if kind == StorageFailureKind::PermissionDenied {
                tracing::error!(
                    attempt_id = %attempt_id,
                    avatar_pid = %avatar_pid,
                    storage_status = 403,
                    "storage_permission_denied during avatar PUT"
                );
            } else {
                tracing::warn!(
                    attempt_id = %attempt_id,
                    avatar_pid = %avatar_pid,
                    kind = ?kind,
                    "avatar storage PUT failed"
                );
            }
            return Err(retire_and_return_503(&ctx.db, actor.id, attempt_id, cfg, detail).await);
        }
        Err(_) => {
            tracing::warn!(
                attempt_id = %attempt_id,
                avatar_pid = %avatar_pid,
                timeout_secs = cfg.storage_timeout_seconds,
                "avatar storage PUT timed out"
            );
            return Err(retire_and_return_503(
                &ctx.db,
                actor.id,
                attempt_id,
                cfg,
                "avatar storage PUT timed out".to_string(),
            )
            .await);
        }
    }

    // 6. Check budget before Tx2 finalize.
    let remaining_before_tx2 = deadline.saturating_duration_since(Instant::now());
    if remaining_before_tx2 < Duration::from_millis(MIN_FINALIZE_BUDGET_MS) {
        return Err(retire_and_return_503(
            &ctx.db,
            actor.id,
            attempt_id,
            cfg,
            "avatar budget exhausted before finalize".to_string(),
        )
        .await);
    }

    // 7. Tx2: Finalize under `users (FOR UPDATE) -> user_avatars (id ASC FOR UPDATE)`.
    finalize_avatar_tx(
        &ctx.db,
        actor,
        expected_tv,
        expected_version,
        attempt_id,
        cfg,
        remaining_before_tx2,
    )
    .await
}

async fn map_insert_pending_db_err(
    tx: &DatabaseTransaction,
    user_id: i64,
    attempt_id: Uuid,
    err: DbErr,
) -> AvatarError {
    if let Some(constraint) = db_constraint(&err).as_deref() {
        match constraint {
            "uq_user_avatars_attempt" => {
                if let Ok(Some(row)) =
                    user_avatars::Model::find_by_user_and_attempt(tx, user_id, attempt_id).await
                {
                    if let Ok(mapped) = map_attempt_row_conflict(&row) {
                        return mapped.into();
                    }
                }
                return AppError::AvatarUploadRetired.into();
            }
            "uq_user_avatars_one_pending" => {
                if let Ok(Some(pending)) =
                    user_avatars::Model::find_pending_for_user_for_update(tx, user_id).await
                {
                    return AppError::AvatarUploadInProgress {
                        attempt_id: pending.attempt_id,
                        upload_expires_at: pending
                            .upload_expires_at
                            .map(rfc3339)
                            .unwrap_or_default(),
                    }
                    .into();
                }
                return AppError::ServiceUnavailable("concurrent pending upload conflict".into())
                    .into();
            }
            _ => {}
        }
    }
    err.into()
}

async fn finalize_avatar_tx(
    db: &DatabaseConnection,
    actor: &Actor,
    expected_tv: i32,
    expected_version: i64,
    attempt_id: Uuid,
    cfg: &AvatarsSettings,
    remaining_budget: Duration,
) -> Result<UploadedAvatarResult, AvatarError> {
    let tx2 = match begin_locking_tx_bounded(db, remaining_budget).await {
        Ok(tx) => tx,
        Err(err) => {
            return Err(
                retire_and_return_503(db, actor.id, attempt_id, cfg, err.to_string()).await,
            );
        }
    };

    let user = match users::Model::find_by_id_for_update(&tx2, actor.id).await {
        Ok(Some(u)) => u,
        Ok(None) => {
            let _ = tx2.rollback().await;
            return Err(AppError::Unauthorized.into());
        }
        Err(err) => {
            let _ = tx2.rollback().await;
            let app_err: AppError = err.into();
            return Err(
                retire_and_return_503(db, actor.id, attempt_id, cfg, app_err.to_string()).await,
            );
        }
    };

    // Auth/tv loss at finalize: retire own pending attempt (`failed`) in the same tx (8.18.3, 8.18.6).
    if let Err(auth_err) = ensure_user_active_verified_matches(&user, actor, expected_tv) {
        if let Ok(Some(row)) =
            user_avatars::Model::find_by_user_and_attempt_for_update(&tx2, user.id, attempt_id)
                .await
        {
            if row.status == AvatarStatus::Pending.as_str() {
                let now = Utc::now();
                let purge_after = purge_after_for(now, cfg);
                if row
                    .into_active_model()
                    .mark_retired(&tx2, AvatarRetiredReason::Failed, now, purge_after)
                    .await
                    .is_ok()
                {
                    let _ = tx2.commit().await;
                    return Err(auth_err.into());
                }
            }
        }
        let _ = tx2.rollback().await;
        return Err(auth_err.into());
    }

    let rows = match user_avatars::Model::lock_non_retired_and_attempt_ordered(
        &tx2,
        user.id,
        Some(attempt_id),
    )
    .await
    {
        Ok(r) => r,
        Err(err) => {
            let _ = tx2.rollback().await;
            let app_err: AppError = err.into();
            return Err(
                retire_and_return_503(db, actor.id, attempt_id, cfg, app_err.to_string()).await,
            );
        }
    };

    let Some(target_pos) = rows.iter().position(|r| r.attempt_id == attempt_id) else {
        let _ = tx2.rollback().await;
        return Err(
            AppError::Internal("pending avatar row vanished before finalize".to_string()).into(),
        );
    };

    let target_status = match rows[target_pos].status_enum() {
        Ok(s) => s,
        Err(e) => return Err(e.into()),
    };

    match target_status {
        AvatarStatus::Retired => {
            let reason = rows[target_pos].retired_reason_enum().ok().flatten();
            let _ = tx2.rollback().await;
            if reason == Some(AvatarRetiredReason::Expired) {
                return Err(AppError::AvatarUploadExpired {
                    attempt_id: Some(attempt_id),
                }
                .into());
            }
            return Err(AppError::AvatarUploadRetired.into());
        }
        AvatarStatus::Active => {
            let _ = tx2.rollback().await;
            return Err(AppError::AvatarAlreadyCommitted.into());
        }
        AvatarStatus::Pending => {}
    }

    let now = Utc::now();
    let purge_after = purge_after_for(now, cfg);
    let target_row = rows[target_pos].clone();

    if target_row
        .upload_expires_at
        .is_none_or(|exp| exp.to_utc() <= now)
    {
        if let Err(err) = target_row
            .into_active_model()
            .mark_retired(&tx2, AvatarRetiredReason::Expired, now, purge_after)
            .await
        {
            let _ = tx2.rollback().await;
            let app_err: AppError = err.into();
            return Err(
                retire_and_return_503(db, actor.id, attempt_id, cfg, app_err.to_string()).await,
            );
        }
        if let Err(err) = tx2.commit().await {
            let app_err: AppError = err.into();
            return Err(AppError::ServiceUnavailable(format!(
                "failed committing expiry: {app_err}"
            ))
            .into());
        }
        return Err(AppError::AvatarUploadExpired {
            attempt_id: Some(attempt_id),
        }
        .into());
    }

    if user.avatar_version != expected_version || target_row.base_version != user.avatar_version {
        let _ = target_row
            .into_active_model()
            .mark_retired(&tx2, AvatarRetiredReason::Failed, now, purge_after)
            .await;
        let _ = tx2.commit().await;
        return Err(AppError::AvatarVersionConflict.into());
    }

    // Retire old active row(s) BEFORE activating the new pending row (respects `uq_user_avatars_one_active`).
    for row in rows {
        if row.id == target_row.id {
            continue;
        }
        if row.status == "active" {
            if let Err(err) = row
                .into_active_model()
                .mark_retired(&tx2, AvatarRetiredReason::Replaced, now, purge_after)
                .await
            {
                let _ = tx2.rollback().await;
                let app_err: AppError = err.into();
                return Err(retire_and_return_503(
                    db,
                    actor.id,
                    attempt_id,
                    cfg,
                    app_err.to_string(),
                )
                .await);
            }
        }
    }

    let target_id = target_row.id;
    let activated = match target_row.into_active_model().mark_active(&tx2, now).await {
        Ok(m) => m,
        Err(err) => {
            if db_constraint(&err).as_deref() == Some("uq_user_avatars_one_active") {
                tracing::error!(
                    user_id = actor.id,
                    attempt_id = %attempt_id,
                    avatar_id = target_id,
                    "CRITICAL invariant violation: uq_user_avatars_one_active during finalize"
                );
                let _ = tx2.rollback().await;
                let _ = retire_own_pending_as_failed(db, actor.id, attempt_id, cfg).await;
                return Err(AppError::Internal(
                    "uq_user_avatars_one_active violated during finalize".to_string(),
                )
                .into());
            }
            let _ = tx2.rollback().await;
            let app_err: AppError = err.into();
            return Err(
                retire_and_return_503(db, actor.id, attempt_id, cfg, app_err.to_string()).await,
            );
        }
    };

    let updated_user = match bump_user_avatar_version(&tx2, user).await {
        Ok(u) => u,
        Err(err) => {
            let _ = tx2.rollback().await;
            return Err(
                retire_and_return_503(db, actor.id, attempt_id, cfg, err.to_string()).await,
            );
        }
    };

    if let Err(err) = tx2.commit().await {
        let app_err: AppError = err.into();
        return Err(
            retire_and_return_503(db, actor.id, attempt_id, cfg, app_err.to_string()).await,
        );
    }

    let etag = avatar_etag(updated_user.avatar_version);
    Ok(UploadedAvatarResult {
        user: updated_user,
        avatar: activated,
        etag,
    })
}

/// Handle `DELETE /api/v1/me/avatar` (API-55, design 8.13, 8.18.1, 8.18.3).
pub async fn remove_avatar(
    ctx: &AppContext,
    actor: &Actor,
    expected_tv: i32,
    expected_version: i64,
) -> Result<RemovedAvatarResult, AppError> {
    let settings = AppSettings::get(ctx).map_err(|e| AppError::Internal(e.to_string()))?;
    ensure_avatars_enabled(&settings)?;
    let cfg = &settings.avatars;

    let tx = begin_locking_tx(&ctx.db).await?;
    let user = lock_actor_verified_user(&tx, actor, expected_tv).await?;

    // Precondition checked BEFORE checking whether an avatar exists (design 8.18.1).
    if user.avatar_version != expected_version {
        return Err(AppError::AvatarVersionConflict);
    }

    let non_retired =
        user_avatars::Model::lock_non_retired_and_attempt_ordered(&tx, user.id, None).await?;
    if non_retired.is_empty() {
        let etag = avatar_etag(user.avatar_version);
        tx.rollback().await?;
        return Ok(RemovedAvatarResult {
            user,
            etag,
            changed: false,
        });
    }

    let now = Utc::now();
    let purge_after = purge_after_for(now, cfg);
    for row in non_retired {
        row.into_active_model()
            .mark_retired(&tx, AvatarRetiredReason::Removed, now, purge_after)
            .await?;
    }

    let updated_user = bump_user_avatar_version(&tx, user).await?;
    tx.commit().await?;

    let etag = avatar_etag(updated_user.avatar_version);
    Ok(RemovedAvatarResult {
        user: updated_user,
        etag,
        changed: true,
    })
}

/// Read and validate stored avatar bytes for an already-authorized owner/avatar pair.
pub(crate) async fn read_stored_avatar_bytes(
    ctx: &AppContext,
    settings: &AppSettings,
    owner: &users::Model,
    avatar: &user_avatars::Model,
) -> Result<AvatarDownload, AppError> {
    let object_key = avatar.object_key.as_deref().ok_or_else(|| {
        AppError::Internal(format!(
            "active avatar row {} has NULL object_key",
            avatar.pid
        ))
    })?;

    let storage = resolve_avatar_storage(ctx)
        .map_err(|e| AppError::ServiceUnavailable(format!("avatar storage init failed: {e}")))?;
    let timeout = Duration::from_secs(settings.avatars.storage_timeout_seconds);

    let bytes = match tokio::time::timeout(timeout, storage.get_bytes(object_key)).await {
        Ok(Ok(data)) => data,
        Ok(Err(err)) => match classify_storage_error(&err) {
            StorageFailureKind::NotFound => {
                tracing::error!(
                    user_pid = %owner.pid,
                    avatar_pid = %avatar.pid,
                    "active avatar object missing from storage; reconciliation required"
                );
                return Err(AppError::AvatarUnavailable);
            }
            StorageFailureKind::PermissionDenied => {
                tracing::error!(
                    user_pid = %owner.pid,
                    avatar_pid = %avatar.pid,
                    storage_status = 403,
                    "storage_permission_denied while fetching avatar"
                );
                return Err(AppError::StoragePermissionDenied(err.to_string()));
            }
            StorageFailureKind::Transient | StorageFailureKind::Other => {
                tracing::warn!(
                    user_pid = %owner.pid,
                    avatar_pid = %avatar.pid,
                    "storage error while fetching avatar"
                );
                return Err(AppError::ServiceUnavailable(format!(
                    "avatar storage GET failed: {err}"
                )));
            }
        },
        Err(_) => {
            tracing::warn!(
                user_pid = %owner.pid,
                avatar_pid = %avatar.pid,
                timeout_secs = settings.avatars.storage_timeout_seconds,
                "avatar storage GET timed out"
            );
            return Err(AppError::ServiceUnavailable(
                "avatar storage GET timed out".to_string(),
            ));
        }
    };

    let max_bytes = usize::try_from(settings.avatars.max_size_bytes).unwrap_or(usize::MAX);
    if bytes.is_empty() || bytes.len() > max_bytes {
        tracing::error!(
            user_pid = %owner.pid,
            avatar_pid = %avatar.pid,
            byte_len = bytes.len(),
            "stored avatar size outside allowed bounds"
        );
        return Err(AppError::Internal(
            "stored avatar byte length out of bounds".to_string(),
        ));
    }

    Ok(AvatarDownload { bytes })
}

/// Handle `GET /api/v1/users/{user_id}/avatar/{avatar_id}` (API-56, design 4.6, 8.13).
pub async fn fetch_avatar_bytes(
    ctx: &AppContext,
    actor: &Actor,
    actor_email_verified: bool,
    target_user_pid_raw: &str,
    avatar_pid_raw: &str,
) -> Result<AvatarDownload, AppError> {
    let settings = AppSettings::get(ctx).map_err(|e| AppError::Internal(e.to_string()))?;
    if actor.status != AccountStatus::Active {
        return Err(AppError::AccountSuspended);
    }
    if !actor_email_verified {
        return Err(AppError::EmailNotVerified);
    }

    let owner_pid = Uuid::parse_str(target_user_pid_raw).map_err(|_| AppError::NotFound)?;
    let avatar_pid = Uuid::parse_str(avatar_pid_raw).map_err(|_| AppError::NotFound)?;

    let owner = users::Model::find_by_pid(&ctx.db, &owner_pid.to_string()).await?;
    if !actor.is_admin() && actor.id != owner.id {
        return Err(AppError::NotFound);
    }

    let avatar = user_avatars::Model::find_by_pid_and_user(&ctx.db, avatar_pid, owner.id)
        .await?
        .ok_or(AppError::NotFound)?;

    if !policies::can_view_avatar(
        actor,
        actor_email_verified,
        owner.id,
        avatar.user_id,
        &avatar.status,
    ) {
        return Err(AppError::NotFound);
    }

    read_stored_avatar_bytes(ctx, &settings, &owner, &avatar).await
}

/// Handle `POST /api/v1/me/avatar/uploads/{attempt_id}/abandon` (API-60, design 8.18.5).
pub async fn abandon_upload(
    ctx: &AppContext,
    actor: &Actor,
    expected_tv: i32,
    expected_version: i64,
    attempt_id_raw: &str,
) -> Result<AvatarUploadSnapshot, AppError> {
    let settings = AppSettings::get(ctx).map_err(|e| AppError::Internal(e.to_string()))?;
    ensure_avatars_enabled(&settings)?;
    let cfg = &settings.avatars;

    let attempt_id = Uuid::parse_str(attempt_id_raw)
        .map_err(|_| AppError::InvalidRequest("invalid attempt_id UUID".to_string()))?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let user = lock_actor_verified_user(&tx, actor, expected_tv).await?;

    if user.avatar_version != expected_version {
        return Err(AppError::AvatarVersionConflict);
    }

    let rows =
        user_avatars::Model::lock_non_retired_and_attempt_ordered(&tx, user.id, Some(attempt_id))
            .await?;
    let active_avatar = rows.iter().find(|r| r.status == "active").cloned();
    let target = rows.into_iter().find(|r| r.attempt_id == attempt_id);

    let now = Utc::now();
    let purge_after = purge_after_for(now, cfg);

    match target {
        Some(row) => match row.status_enum()? {
            AvatarStatus::Active => Err(AppError::AvatarAlreadyCommitted),
            AvatarStatus::Retired => {
                let etag = avatar_etag(user.avatar_version);
                tx.commit().await?;
                Ok(AvatarUploadSnapshot {
                    attempt_row: row,
                    owner: user,
                    active_avatar,
                    etag,
                })
            }
            AvatarStatus::Pending => {
                let retired_row = row
                    .into_active_model()
                    .mark_retired(&tx, AvatarRetiredReason::Abandoned, now, purge_after)
                    .await?;
                let updated_user = bump_user_avatar_version(&tx, user).await?;
                let etag = avatar_etag(updated_user.avatar_version);
                tx.commit().await?;
                Ok(AvatarUploadSnapshot {
                    attempt_row: retired_row,
                    owner: updated_user,
                    active_avatar,
                    etag,
                })
            }
        },
        None => {
            let tombstone = user_avatars::Model::insert_abandoned_tombstone(
                &tx,
                user.id,
                attempt_id,
                user.avatar_version,
                now,
                purge_after,
            )
            .await?;
            let updated_user = bump_user_avatar_version(&tx, user).await?;
            let etag = avatar_etag(updated_user.avatar_version);
            tx.commit().await?;
            Ok(AvatarUploadSnapshot {
                attempt_row: tombstone,
                owner: updated_user,
                active_avatar,
                etag,
            })
        }
    }
}

/// Handle `GET /api/v1/me/avatar/uploads/{attempt_id}` (API-61, design 8.18.5).
pub async fn get_upload_status(
    ctx: &AppContext,
    actor: &Actor,
    expected_tv: i32,
    attempt_id_raw: &str,
) -> Result<AvatarUploadSnapshot, AppError> {
    let attempt_id = Uuid::parse_str(attempt_id_raw).map_err(|_| AppError::NotFound)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let user = lock_actor_verified_user(&tx, actor, expected_tv).await?;
    let attempt_row = user_avatars::Model::find_by_user_and_attempt(&tx, user.id, attempt_id)
        .await?
        .ok_or(AppError::NotFound)?;
    let active_avatar = user_avatars::Model::find_active_for_user(&tx, user.id).await?;
    let etag = avatar_etag(user.avatar_version);
    tx.rollback().await?;

    Ok(AvatarUploadSnapshot {
        attempt_row,
        owner: user,
        active_avatar,
        etag,
    })
}
