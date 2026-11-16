//! User avatar lifecycle, precondition fencing, S3 storage mediation, and cleanup
//! (design 3.10, 4.6, 5.9, 6.15, 8.13, 8.18, 9.11, 10.16, 11.19, 12.6, 13.6).

use std::{
    path::Path,
    time::{Duration, Instant},
};

use axum::{
    body::Bytes,
    extract::Request,
    http::{header, HeaderMap},
};
use chrono::{DateTime, Utc};
use loco_rs::{
    app::AppContext,
    config::StorageConfig,
    model::ModelError,
    storage::{drivers::ListEntry, Storage, StorageResult},
};
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ColumnTrait, Condition, ConnectionTrait,
    DatabaseConnection, DatabaseTransaction, DbBackend, DbErr, EntityTrait, FromQueryResult,
    IntoActiveModel, QueryFilter, QueryOrder, QuerySelect, Statement, TransactionTrait,
};
use uuid::Uuid;

use crate::{
    authz::{policies, AccountStatus, Actor},
    errors::{db_constraint, AppError},
    models::{
        _entities::users,
        user_avatars::{self, AvatarRetiredReason, AvatarStatus},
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
const ORPHAN_QUARANTINE_HOURS: i64 = 24;
const MAX_BACKOFF_MINUTES: u32 = 60;
const OVERDUE_CLEANUP_ALERT_HOURS: i64 = 1;
const MAX_CLEANUP_BATCHES_PER_RUN: usize = 20;

/// Error wrapper for avatar endpoints carrying structured HTTP status/headers that
/// `loco_rs::Error::CustomError` cannot express directly.
#[derive(Debug)]
pub enum AvatarError {
    App(AppError),
    /// 400 `invalid_request` with `errors.if_match[0].code = "invalid_precondition"` (design 8.18.1).
    InvalidIfMatch,
    /// 429 `too_many_requests` with `Retry-After` header (design 8.13, 8.18.4, 11.19).
    RateLimited {
        retry_after_seconds: i64,
    },
}

impl From<AppError> for AvatarError {
    fn from(err: AppError) -> Self {
        Self::App(err)
    }
}

impl From<DbErr> for AvatarError {
    fn from(err: DbErr) -> Self {
        Self::App(err.into())
    }
}

impl From<ModelError> for AvatarError {
    fn from(err: ModelError) -> Self {
        Self::App(err.into())
    }
}

#[derive(Debug, Clone)]
pub struct UploadedAvatarResult {
    pub user: users::Model,
    pub avatar: user_avatars::Model,
    pub etag: String,
}

#[derive(Debug, Clone)]
pub struct RemovedAvatarResult {
    pub user: users::Model,
    pub etag: String,
    pub changed: bool,
}

#[derive(Debug, Clone)]
pub struct AvatarDownload {
    pub bytes: Bytes,
}

#[derive(Debug, Clone)]
pub struct AvatarUploadSnapshot {
    pub attempt_row: user_avatars::Model,
    pub owner: users::Model,
    pub active_avatar: Option<user_avatars::Model>,
    pub etag: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AvatarCleanupSummary {
    pub expired_pending: u64,
    pub purged_objects: u64,
    pub failed_purge_objects: u64,
    pub overdue_failures: u64,
    pub pending_oldest_age_secs: Option<i64>,
    pub retired_unpurged_count: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AvatarInventorySummary {
    pub scanned_objects: u64,
    pub re_deleted_retired: u64,
    pub quarantined_orphans: u64,
    pub skipped_non_avatar_prefix: u64,
    pub delete_failures: u64,
}

#[must_use]
pub fn avatar_etag(version: i64) -> String {
    format!("\"avatar-{version}\"")
}

/// Parse mandatory `If-Match` precondition header for `/me/avatar` mutations (design 8.18.1).
///
/// Requires a single strong ETag strictly matching `"avatar-<N>"` where `<N>` is canonical
/// non-negative decimal integer (`0` or non-zero without leading zeroes) fitting in `i64`.
/// Rejects `*`, weak `W/"..."`, multiple tags, leading zeros, negative values, or overflow.
pub fn parse_if_match_header(headers: &HeaderMap) -> Result<i64, AvatarError> {
    let mut values = headers.get_all(header::IF_MATCH).iter();
    let Some(first) = values.next() else {
        return Err(AppError::PreconditionRequired.into());
    };
    if values.next().is_some() {
        return Err(AvatarError::InvalidIfMatch);
    }
    let raw = first.to_str().map_err(|_| AvatarError::InvalidIfMatch)?;
    let trimmed = raw.trim_matches(|c| matches!(c, ' ' | '\t'));
    let Some(inner) = trimmed.strip_prefix('"').and_then(|s| s.strip_suffix('"')) else {
        return Err(AvatarError::InvalidIfMatch);
    };
    let Some(digits) = inner.strip_prefix("avatar-") else {
        return Err(AvatarError::InvalidIfMatch);
    };
    if digits.is_empty()
        || !digits.bytes().all(|b| b.is_ascii_digit())
        || (digits.len() > 1 && digits.starts_with('0'))
    {
        return Err(AvatarError::InvalidIfMatch);
    }
    digits
        .parse::<i64>()
        .ok()
        .filter(|&v| v >= 0)
        .ok_or(AvatarError::InvalidIfMatch)
}

/// Parse mandatory `Upload-Attempt-ID` header requiring a canonical hyphenated UUID v4 (design 8.18.2).
pub fn parse_upload_attempt_id_header(headers: &HeaderMap) -> Result<Uuid, AppError> {
    let mut values = headers.get_all("upload-attempt-id").iter();
    let Some(first) = values.next() else {
        return Err(AppError::InvalidRequest(
            "missing Upload-Attempt-ID header".to_string(),
        ));
    };
    if values.next().is_some() {
        return Err(AppError::InvalidRequest(
            "duplicate Upload-Attempt-ID header".to_string(),
        ));
    }
    let raw = first
        .to_str()
        .map_err(|_| AppError::InvalidRequest("invalid Upload-Attempt-ID encoding".to_string()))?;
    parse_canonical_uuid_v4(raw.trim_matches(|c| matches!(c, ' ' | '\t'))).ok_or_else(|| {
        AppError::InvalidRequest("Upload-Attempt-ID must be a canonical UUID v4".to_string())
    })
}

fn parse_canonical_uuid_v4(raw: &str) -> Option<Uuid> {
    if raw.len() != 36 {
        return None;
    }
    let id = Uuid::parse_str(raw).ok()?;
    if id.get_version() == Some(uuid::Version::Random) && id.get_variant() == uuid::Variant::RFC4122
    {
        Some(id)
    } else {
        None
    }
}

/// Ensures avatar mutations are currently enabled via `settings.avatars.enabled` (design 14.9).
pub fn ensure_avatars_enabled(settings: &AppSettings) -> Result<(), AppError> {
    if !settings.avatars.enabled {
        return Err(AppError::ServiceUnavailable(
            "avatar mutations are disabled by settings.avatars.enabled".to_string(),
        ));
    }
    Ok(())
}

/// Storage wrapper avoiding Loco's `OpendalAdapter` `RetryLayer` for `Aws` so PUTs are never
/// automatically retried on timeout and error classification stays exact (design 4.6, 8.18.4).
enum AvatarStorage<'a> {
    RawS3(opendal::Operator),
    Loco(&'a Storage),
}

fn build_raw_s3_operator(
    cfg: &loco_rs::config::AwsStorageConfig,
) -> StorageResult<opendal::Operator> {
    let non_empty = |v: &Option<String>| {
        v.as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
    };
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

fn resolve_avatar_storage(ctx: &AppContext) -> StorageResult<AvatarStorage<'_>> {
    match &ctx.config.storage {
        StorageConfig::Aws(cfg) => Ok(AvatarStorage::RawS3(build_raw_s3_operator(cfg)?)),
        _ => Ok(AvatarStorage::Loco(&ctx.storage)),
    }
}

impl AvatarStorage<'_> {
    async fn put_webp(&self, key: &str, bytes: Vec<u8>) -> StorageResult<()> {
        match self {
            Self::RawS3(op) => {
                op.write_with(key, bytes).content_type("image/webp").await?;
                Ok(())
            }
            Self::Loco(storage) => {
                let data = Bytes::from(bytes);
                storage.upload(Path::new(key), &data).await?;
                Ok(())
            }
        }
    }

    async fn get_bytes(&self, key: &str) -> StorageResult<Bytes> {
        match self {
            Self::RawS3(op) => Ok(op.read(key).await?.to_bytes()),
            Self::Loco(storage) => storage
                .download::<Vec<u8>>(Path::new(key))
                .await
                .map(Bytes::from),
        }
    }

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

async fn lock_non_retired_and_attempt_ordered(
    tx: &DatabaseTransaction,
    user_id: i64,
    attempt_id: Option<Uuid>,
) -> Result<Vec<user_avatars::Model>, AppError> {
    let mut filter = Condition::any().add(user_avatars::Column::Status.ne("retired"));
    if let Some(id) = attempt_id {
        filter = filter.add(user_avatars::Column::AttemptId.eq(id));
    }
    Ok(user_avatars::Entity::find()
        .filter(user_avatars::Column::UserId.eq(user_id))
        .filter(filter)
        .order_by_asc(user_avatars::Column::Id)
        .lock_exclusive()
        .all(tx)
        .await?)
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

    let existing_rows = lock_non_retired_and_attempt_ordered(tx, user.id, Some(attempt_id)).await?;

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

fn purge_after_for(now: DateTime<Utc>, cfg: &AvatarsSettings) -> DateTime<Utc> {
    let grace = i64::try_from(cfg.purge_grace_seconds).unwrap_or(3600);
    now + chrono::Duration::seconds(grace)
}

fn build_retire_active_model(
    row: user_avatars::Model,
    reason: AvatarRetiredReason,
    now: DateTime<Utc>,
    purge_after: DateTime<Utc>,
) -> user_avatars::ActiveModel {
    let mut active = row.into_active_model();
    active.status = Set(AvatarStatus::Retired.as_str().to_string());
    active.retired_reason = Set(Some(reason.as_str().to_string()));
    active.retired_at = Set(Some(now.into()));
    active.purge_after = Set(Some(purge_after.into()));
    active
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
            build_retire_active_model(row, AvatarRetiredReason::Failed, now, purge_after)
                .update(&tx)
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

    let pending_insert = user_avatars::ActiveModel {
        pid: Set(avatar_pid),
        user_id: Set(user.id),
        attempt_id: Set(attempt_id),
        object_key: Set(Some(object_key.clone())),
        status: Set(AvatarStatus::Pending.as_str().to_string()),
        retired_reason: Set(None),
        base_version: Set(user.avatar_version),
        content_type: Set(Some(normalized.content_type.to_string())),
        size_bytes: Set(Some(size_bytes_i64)),
        width: Set(Some(width_i32)),
        height: Set(Some(height_i32)),
        sha256: Set(Some(normalized.sha256.clone())),
        upload_expires_at: Set(Some(upload_expires_at.into())),
        activated_at: Set(None),
        retired_at: Set(None),
        purge_after: Set(None),
        object_deleted_at: Set(None),
        next_cleanup_at: Set(None),
        cleanup_attempts: Set(0),
        ..Default::default()
    };

    if let Err(err) = pending_insert.insert(&tx1).await {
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
                if build_retire_active_model(row, AvatarRetiredReason::Failed, now, purge_after)
                    .update(&tx2)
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

    let rows = match lock_non_retired_and_attempt_ordered(&tx2, user.id, Some(attempt_id)).await {
        Ok(r) => r,
        Err(err) => {
            let _ = tx2.rollback().await;
            return Err(
                retire_and_return_503(db, actor.id, attempt_id, cfg, err.to_string()).await,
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
        if let Err(err) =
            build_retire_active_model(target_row, AvatarRetiredReason::Expired, now, purge_after)
                .update(&tx2)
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
        let _ =
            build_retire_active_model(target_row, AvatarRetiredReason::Failed, now, purge_after)
                .update(&tx2)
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
            if let Err(err) =
                build_retire_active_model(row, AvatarRetiredReason::Replaced, now, purge_after)
                    .update(&tx2)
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
    let mut activate_model = target_row.into_active_model();
    activate_model.status = Set(AvatarStatus::Active.as_str().to_string());
    activate_model.activated_at = Set(Some(now.into()));

    let activated = match activate_model.update(&tx2).await {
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

    let non_retired = lock_non_retired_and_attempt_ordered(&tx, user.id, None).await?;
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
        build_retire_active_model(row, AvatarRetiredReason::Removed, now, purge_after)
            .update(&tx)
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

    let rows = lock_non_retired_and_attempt_ordered(&tx, user.id, Some(attempt_id)).await?;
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
                let retired_row = build_retire_active_model(
                    row,
                    AvatarRetiredReason::Abandoned,
                    now,
                    purge_after,
                )
                .update(&tx)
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
            let tombstone = user_avatars::ActiveModel {
                pid: Set(Uuid::new_v4()),
                user_id: Set(user.id),
                attempt_id: Set(attempt_id),
                object_key: Set(None),
                status: Set(AvatarStatus::Retired.as_str().to_string()),
                retired_reason: Set(Some(AvatarRetiredReason::Abandoned.as_str().to_string())),
                base_version: Set(user.avatar_version),
                content_type: Set(None),
                size_bytes: Set(None),
                width: Set(None),
                height: Set(None),
                sha256: Set(None),
                upload_expires_at: Set(None),
                activated_at: Set(None),
                retired_at: Set(Some(now.into())),
                purge_after: Set(Some(purge_after.into())),
                object_deleted_at: Set(None),
                next_cleanup_at: Set(None),
                cleanup_attempts: Set(0),
                ..Default::default()
            }
            .insert(&tx)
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

#[derive(Debug, FromQueryResult)]
struct CleanupUserRow {
    id: i64,
}

#[derive(Debug, FromQueryResult)]
struct CleanupMetricsRow {
    oldest_pending_age_secs: Option<i64>,
    retired_unpurged_count: i64,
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
    let expired_rows = user_avatars::Entity::find()
        .filter(user_avatars::Column::UserId.is_in(user_ids))
        .filter(user_avatars::Column::Status.eq(AvatarStatus::Pending.as_str()))
        .filter(user_avatars::Column::UploadExpiresAt.lt(now))
        .order_by_asc(user_avatars::Column::Id)
        .lock_exclusive()
        .all(&tx)
        .await?;

    let mut count = 0_u64;
    for row in expired_rows {
        build_retire_active_model(row, AvatarRetiredReason::Expired, now, purge_after)
            .update(&tx)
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
    purge_after: Option<chrono::DateTime<chrono::FixedOffset>>,
) -> Result<(), AppError> {
    let tx = begin_locking_tx(db).await?;
    if users::Model::find_by_id_for_update(&tx, user_id)
        .await?
        .is_none()
    {
        tx.rollback().await?;
        return Ok(());
    }
    let Some(row) = user_avatars::Entity::find_by_id(row_id)
        .filter(user_avatars::Column::Status.eq(AvatarStatus::Retired.as_str()))
        .filter(user_avatars::Column::ObjectDeletedAt.is_null())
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
    let mut active = row.into_active_model();
    active.object_deleted_at = Set(Some(deleted_ts.into()));
    active.next_cleanup_at = Set(None);
    active.update(&tx).await?;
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
    let Some(row) = user_avatars::Entity::find_by_id(row_id)
        .filter(user_avatars::Column::Status.eq(AvatarStatus::Retired.as_str()))
        .filter(user_avatars::Column::ObjectDeletedAt.is_null())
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
    let avatar_pid = row.pid;

    let mut active = row.into_active_model();
    active.cleanup_attempts = Set(new_attempts);
    active.next_cleanup_at = Set(Some(next_at.into()));
    active.update(&tx).await?;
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
    let candidates = user_avatars::Entity::find()
        .filter(user_avatars::Column::Status.eq(AvatarStatus::Retired.as_str()))
        .filter(user_avatars::Column::ObjectKey.is_not_null())
        .filter(user_avatars::Column::ObjectDeletedAt.is_null())
        .filter(user_avatars::Column::PurgeAfter.lte(now))
        .filter(
            Condition::any()
                .add(user_avatars::Column::NextCleanupAt.is_null())
                .add(user_avatars::Column::NextCleanupAt.lte(now)),
        )
        .order_by_asc(user_avatars::Column::PurgeAfter)
        .order_by_asc(user_avatars::Column::Id)
        .limit(limit)
        .all(&ctx.db)
        .await?;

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

    if let Some(metrics) =
        CleanupMetricsRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT
                EXTRACT(EPOCH FROM ($1 - min(created_at) FILTER (WHERE status = 'pending')))::bigint AS oldest_pending_age_secs,
                count(*) FILTER (
                    WHERE status = 'retired'
                      AND object_key IS NOT NULL
                      AND object_deleted_at IS NULL
                )::bigint AS retired_unpurged_count
             FROM user_avatars",
            [Utc::now().into()],
        ))
        .one(&ctx.db)
        .await?
    {
        summary.pending_oldest_age_secs = metrics.oldest_pending_age_secs;
        summary.retired_unpurged_count = metrics.retired_unpurged_count;
    }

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

        let row = user_avatars::Entity::find()
            .filter(user_avatars::Column::ObjectKey.eq(key))
            .one(&ctx.db)
            .await?;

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
    use axum::http::{HeaderName, HeaderValue};

    #[test]
    fn if_match_header_strict_parsing() {
        let missing = HeaderMap::new();
        assert!(matches!(
            parse_if_match_header(&missing),
            Err(AvatarError::App(AppError::PreconditionRequired))
        ));

        for valid in [
            ("\"avatar-0\"", 0),
            ("\"avatar-1\"", 1),
            ("  \"avatar-42\" \t", 42),
            ("\"avatar-9223372036854775807\"", i64::MAX),
        ] {
            let mut h = HeaderMap::new();
            h.insert(header::IF_MATCH, HeaderValue::from_static(valid.0));
            assert_eq!(
                parse_if_match_header(&h).unwrap(),
                valid.1,
                "valid: {}",
                valid.0
            );
        }

        for invalid in [
            "*",
            "W/\"avatar-1\"",
            "w/\"avatar-1\"",
            "avatar-1",
            "\"avatar-00\"",
            "\"avatar-01\"",
            "\"avatar--1\"",
            "\"avatar-+1\"",
            "\"avatar-\"",
            "\"avatar-abc\"",
            "\"avatar-9223372036854775808\"",
            "\"avatar-1\", \"avatar-2\"",
            "\"other-1\"",
            "\" avatar-1 \"",
            "",
        ] {
            let mut h = HeaderMap::new();
            h.insert(header::IF_MATCH, HeaderValue::from_static(invalid));
            assert!(
                matches!(parse_if_match_header(&h), Err(AvatarError::InvalidIfMatch)),
                "must reject invalid If-Match {invalid}"
            );
        }

        let mut dup = HeaderMap::new();
        dup.append(header::IF_MATCH, HeaderValue::from_static("\"avatar-1\""));
        dup.append(header::IF_MATCH, HeaderValue::from_static("\"avatar-1\""));
        assert!(matches!(
            parse_if_match_header(&dup),
            Err(AvatarError::InvalidIfMatch)
        ));
    }

    #[test]
    fn upload_attempt_id_requires_single_canonical_uuid_v4() {
        let name = HeaderName::from_static("upload-attempt-id");
        let empty = HeaderMap::new();
        assert!(matches!(
            parse_upload_attempt_id_header(&empty),
            Err(AppError::InvalidRequest(_))
        ));

        let v4 = Uuid::new_v4().to_string();
        let mut ok_headers = HeaderMap::new();
        ok_headers.insert(name.clone(), HeaderValue::from_str(&v4).unwrap());
        assert_eq!(
            parse_upload_attempt_id_header(&ok_headers)
                .unwrap()
                .to_string(),
            v4
        );

        for bad in [
            "00000000-0000-0000-0000-000000000000",
            "550e8400-e29b-11d4-a716-446655440000", // UUID v1
            "550e8400e29b41d4a716446655440000",     // missing hyphens
            "not-a-uuid",
        ] {
            let mut h = HeaderMap::new();
            h.insert(name.clone(), HeaderValue::from_static(bad));
            assert!(
                matches!(
                    parse_upload_attempt_id_header(&h),
                    Err(AppError::InvalidRequest(_))
                ),
                "must reject non-v4 Upload-Attempt-ID {bad}"
            );
        }

        let mut dup = HeaderMap::new();
        dup.append(name.clone(), HeaderValue::from_str(&v4).unwrap());
        dup.append(name, HeaderValue::from_str(&v4).unwrap());
        assert!(matches!(
            parse_upload_attempt_id_header(&dup),
            Err(AppError::InvalidRequest(_))
        ));
    }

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
