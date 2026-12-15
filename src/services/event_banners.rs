//! Event cover banner lifecycle, precondition fencing, S3 storage mediation, and retrieval
//! (`API-89`, `API-90`, `API-91`; Finding 7, design `2026-11-17-event-banners-and-safe-markdown.md`).
//!
//! Global lock order (§3.3 / SYSTEM_DESIGN §5.6):
//! 1. `events FOR UPDATE`
//! 2. `users FOR SHARE` (Admin actor verification)
//! 3. `event_banners FOR UPDATE` (ascending `id`)

use std::{
    fmt,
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
    storage::{Storage, StorageResult},
};
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ColumnTrait, ConnectionTrait, DatabaseConnection,
    DatabaseTransaction, DbErr, EntityTrait, IntoActiveModel, QueryFilter, QuerySelect,
    TransactionTrait,
};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{
    authz::{AccountStatus, Actor, EventStaffRole, Role},
    errors::{db_constraint, AppError},
    models::{
        event_banners::{self, BannerRetiredReason, BannerStatus},
        events::{self, EventStatus},
    },
    services::{
        avatar_codec, begin_locking_tx,
        realtime::{self, EventAudience, RealtimeModule},
        submission_files::{classify_storage_error, StorageFailureKind},
    },
    settings::{AppSettings, EventBannersSettings},
    views::common::rfc3339,
};

const HANDLER_BUDGET_MS: u64 = 15_000;
const STORAGE_TIMEOUT_SECS: u64 = 10;
const PENDING_TTL_SECS: i64 = 300;
const MAX_LOCK_TIMEOUT_MS: u64 = 3_000;
const MIN_FINALIZE_BUDGET_MS: u64 = 150;
const BANNER_OBJECT_PREFIX: &str = "event-banners/";

/// Error wrapper for event banner endpoints carrying structured HTTP status/headers.
#[derive(Debug)]
pub enum EventBannerError {
    /// 400 `invalid_request` with `errors.if_match[0].code = "invalid_precondition"`.
    InvalidIfMatch,
    /// 412 `precondition_failed` when `If-Match` does not match `events.banner_version`.
    PreconditionFailed { current_version: i64 },
    /// 409 `concurrent_upload_in_progress` when another `pending` upload holds the event slot.
    ConcurrentUploadInProgress {
        attempt_id: Uuid,
        upload_expires_at: String,
    },
    /// 409 `banner_upload_expired`.
    UploadExpired { attempt_id: Option<Uuid> },
    /// 409 `banner_upload_retired`.
    UploadRetired,
    /// 404 `banner_unavailable` when DB row is `active` but object is missing in storage.
    BannerUnavailable,
    /// 429 `too_many_requests` with `Retry-After`.
    RateLimited { retry_after_seconds: u64 },
    /// Standard application error.
    App(AppError),
}

impl fmt::Display for EventBannerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidIfMatch => write!(f, "invalid_if_match"),
            Self::PreconditionFailed { current_version } => {
                write!(f, "precondition_failed (current={current_version})")
            }
            Self::ConcurrentUploadInProgress { attempt_id, .. } => {
                write!(f, "concurrent_upload_in_progress ({attempt_id})")
            }
            Self::UploadExpired { .. } => write!(f, "banner_upload_expired"),
            Self::UploadRetired => write!(f, "banner_upload_retired"),
            Self::BannerUnavailable => write!(f, "banner_unavailable"),
            Self::RateLimited { .. } => write!(f, "rate_limited"),
            Self::App(err) => err.fmt(f),
        }
    }
}

impl std::error::Error for EventBannerError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::App(err) => Some(err),
            _ => None,
        }
    }
}

impl From<AppError> for EventBannerError {
    fn from(err: AppError) -> Self {
        Self::App(err)
    }
}

impl From<DbErr> for EventBannerError {
    fn from(err: DbErr) -> Self {
        Self::App(err.into())
    }
}

impl From<ModelError> for EventBannerError {
    fn from(err: ModelError) -> Self {
        Self::App(err.into())
    }
}

#[must_use]
pub fn banner_etag(version: i64) -> String {
    format!("\"banner-{version}\"")
}

/// Parse mandatory `If-Match` precondition header for event banner mutations (`API-89`, `API-90`).
///
/// Requires a single strong ETag strictly matching `"banner-<N>"` where `<N>` is a canonical
/// non-negative decimal integer (`0` or non-zero without leading zeroes) fitting in `i64`.
/// Missing header returns `428 precondition_required`; malformed header returns `400 invalid_request`.
pub fn parse_if_match_header(headers: &HeaderMap) -> Result<i64, EventBannerError> {
    let mut values = headers.get_all(header::IF_MATCH).iter();
    let Some(first) = values.next() else {
        return Err(AppError::PreconditionRequired.into());
    };
    if values.next().is_some() {
        return Err(EventBannerError::InvalidIfMatch);
    }
    let raw = first
        .to_str()
        .map_err(|_| EventBannerError::InvalidIfMatch)?;
    let trimmed = raw.trim_matches(|c| matches!(c, ' ' | '\t'));
    let Some(inner) = trimmed.strip_prefix('"').and_then(|s| s.strip_suffix('"')) else {
        return Err(EventBannerError::InvalidIfMatch);
    };
    let Some(digits) = inner.strip_prefix("banner-") else {
        return Err(EventBannerError::InvalidIfMatch);
    };
    if digits.is_empty()
        || !digits.bytes().all(|b| b.is_ascii_digit())
        || (digits.len() > 1 && digits.starts_with('0'))
    {
        return Err(EventBannerError::InvalidIfMatch);
    }
    digits
        .parse::<i64>()
        .ok()
        .filter(|&v| v >= 0)
        .ok_or(EventBannerError::InvalidIfMatch)
}

/// Parse mandatory `Upload-Attempt-ID` header requiring a canonical hyphenated UUID v4 (`API-89`).
pub fn parse_upload_attempt_id_header(headers: &HeaderMap) -> Result<Uuid, EventBannerError> {
    let mut values = headers.get_all("upload-attempt-id").iter();
    let Some(first) = values.next() else {
        return Err(
            AppError::InvalidRequest("missing Upload-Attempt-ID header".to_string()).into(),
        );
    };
    if values.next().is_some() {
        return Err(
            AppError::InvalidRequest("duplicate Upload-Attempt-ID header".to_string()).into(),
        );
    }
    let raw = first
        .to_str()
        .map_err(|_| AppError::InvalidRequest("invalid Upload-Attempt-ID encoding".to_string()))?;
    parse_canonical_uuid_v4(raw.trim_matches(|c| matches!(c, ' ' | '\t'))).ok_or_else(|| {
        AppError::InvalidRequest("Upload-Attempt-ID must be a canonical UUID v4".to_string()).into()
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

/// Ensures event banner mutations are enabled via `settings.event_banners.enabled`.
pub fn ensure_event_banners_enabled(settings: &AppSettings) -> Result<(), EventBannerError> {
    if !settings.event_banners.enabled {
        return Err(AppError::ServiceUnavailable(
            "event banner mutations are disabled by settings.event_banners.enabled".to_string(),
        )
        .into());
    }
    Ok(())
}

enum BannerStorage<'a> {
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

fn resolve_banner_storage(ctx: &AppContext) -> StorageResult<BannerStorage<'_>> {
    match &ctx.config.storage {
        StorageConfig::Aws(cfg) => Ok(BannerStorage::RawS3(build_raw_s3_operator(cfg)?)),
        _ => Ok(BannerStorage::Loco(&ctx.storage)),
    }
}

impl BannerStorage<'_> {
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

fn purge_after_for(now: DateTime<Utc>, cfg: &EventBannersSettings) -> DateTime<Utc> {
    let grace = i64::try_from(cfg.retired_grace_seconds).unwrap_or(3600);
    now + chrono::Duration::seconds(grace)
}

fn build_retire_active_model(
    row: event_banners::Model,
    reason: BannerRetiredReason,
    now: DateTime<Utc>,
    purge_after: DateTime<Utc>,
) -> event_banners::ActiveModel {
    let mut active = row.into_active_model();
    active.status = Set(BannerStatus::Retired.as_str().to_string());
    active.retired_reason = Set(Some(reason.as_str().to_string()));
    active.retired_at = Set(Some(now.into()));
    active.purge_after = Set(Some(purge_after.into()));
    active.next_cleanup_at = Set(Some(purge_after.into()));
    active.updated_at = Set(now.into());
    active
}

async fn bump_event_banner_version(
    tx: &DatabaseTransaction,
    event: events::Model,
    now: DateTime<Utc>,
) -> Result<events::Model, AppError> {
    let new_version = event
        .banner_version
        .checked_add(1)
        .ok_or_else(|| AppError::ServiceUnavailable("banner_version overflow".to_string()))?;
    let mut active = event.into_active_model();
    active.banner_version = Set(new_version);
    active.updated_at = Set(now.into());
    Ok(active.update(tx).await?)
}

fn ensure_editable_banner_state(event: &events::Model) -> Result<(), AppError> {
    let status = event.status_enum()?;
    match status {
        EventStatus::Draft | EventStatus::Published => Ok(()),
        EventStatus::Completed | EventStatus::Cancelled => Err(AppError::InvalidStateTransition {
            from: status.as_str().to_string(),
            to: "banner_updated".to_string(),
        }),
    }
}

async fn lock_event_and_verify_admin(
    tx: &DatabaseTransaction,
    event_pid: Uuid,
    actor: &Actor,
    expected_tv: i32,
) -> Result<events::Model, AppError> {
    if !actor.is_admin() {
        return Err(AppError::Forbidden);
    }
    // 1. Lock `events FOR UPDATE`
    let event = events::Model::find_by_pid_for_update(tx, event_pid)
        .await?
        .ok_or(AppError::NotFound)?;

    // 2. Lock `users FOR SHARE` (Admin actor verification)
    let admin_row = crate::models::users::Model::find_by_ids_for_share(tx, &[actor.id])
        .await?
        .into_iter()
        .next()
        .ok_or(AppError::Unauthorized)?;
    if admin_row.token_version != expected_tv {
        return Err(AppError::Unauthorized);
    }
    match admin_row.account_status()? {
        AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
        AccountStatus::Suspended => return Err(AppError::AccountSuspended),
        AccountStatus::Active => {}
    }
    if admin_row.role()? != Role::Admin {
        return Err(AppError::Forbidden);
    }
    Ok(event)
}

enum PrecheckOutcome {
    Proceed {
        expired_stale: bool,
    },
    IdempotentReplay {
        active_banner: Box<event_banners::Model>,
    },
}

async fn check_upload_preconditions_in_tx(
    tx: &DatabaseTransaction,
    event: &events::Model,
    expected_version: i64,
    attempt_id: Uuid,
    cfg: &EventBannersSettings,
    now: DateTime<Utc>,
) -> Result<PrecheckOutcome, EventBannerError> {
    ensure_editable_banner_state(event)?;

    // 3. Lock `event_banners FOR UPDATE` in ascending `id` order
    let existing_rows = event_banners::Model::lock_non_retired_and_attempt_ordered(
        tx,
        event.id,
        event.pid,
        Some(attempt_id),
    )
    .await?;

    let mut expired_stale = false;
    let purge_after = purge_after_for(now, cfg);
    let mut live_rows = Vec::with_capacity(existing_rows.len());

    for row in existing_rows {
        if row.status == BannerStatus::Pending.as_str() && row.upload_expires_at.to_utc() <= now {
            let retired =
                build_retire_active_model(row, BannerRetiredReason::Expired, now, purge_after)
                    .update(tx)
                    .await?;
            expired_stale = true;
            if retired.attempt_id == attempt_id {
                return Err(EventBannerError::UploadExpired {
                    attempt_id: Some(attempt_id),
                });
            }
            continue;
        }
        live_rows.push(row);
    }

    if let Some(same_attempt) = live_rows.iter().find(|r| r.attempt_id == attempt_id) {
        match same_attempt.status_enum()? {
            BannerStatus::Active => {
                return Ok(PrecheckOutcome::IdempotentReplay {
                    active_banner: Box::new(same_attempt.clone()),
                });
            }
            BannerStatus::Pending => {
                return Err(EventBannerError::ConcurrentUploadInProgress {
                    attempt_id: same_attempt.attempt_id,
                    upload_expires_at: rfc3339(same_attempt.upload_expires_at),
                });
            }
            BannerStatus::Retired => {
                if same_attempt.retired_reason_enum()? == Some(BannerRetiredReason::Expired) {
                    return Err(EventBannerError::UploadExpired {
                        attempt_id: Some(attempt_id),
                    });
                }
                return Err(EventBannerError::UploadRetired);
            }
        }
    }

    if event.banner_version != expected_version {
        return Err(EventBannerError::PreconditionFailed {
            current_version: event.banner_version,
        });
    }

    if let Some(other_pending) = live_rows
        .iter()
        .find(|r| r.status == BannerStatus::Pending.as_str())
    {
        return Err(EventBannerError::ConcurrentUploadInProgress {
            attempt_id: other_pending.attempt_id,
            upload_expires_at: rfc3339(other_pending.upload_expires_at),
        });
    }

    Ok(PrecheckOutcome::Proceed { expired_stale })
}

async fn retire_pending_attempt_as_failed(
    db: &DatabaseConnection,
    event_id: i64,
    event_pid: Uuid,
    attempt_id: Uuid,
    cfg: &EventBannersSettings,
) -> Result<(), AppError> {
    let tx = begin_locking_tx(db).await?;
    let _ = events::Entity::find_by_id(event_id)
        .lock_exclusive()
        .one(&tx)
        .await?;
    let Some(row) =
        event_banners::Model::find_by_event_pid_and_attempt_for_update(&tx, event_pid, attempt_id)
            .await?
    else {
        tx.rollback().await?;
        return Ok(());
    };
    if row.status == BannerStatus::Pending.as_str() {
        let now = Utc::now();
        let purge_after = purge_after_for(now, cfg);
        build_retire_active_model(row, BannerRetiredReason::Failed, now, purge_after)
            .update(&tx)
            .await?;
        tx.commit().await?;
    } else {
        tx.rollback().await?;
    }
    Ok(())
}

async fn retire_and_return_503(
    db: &DatabaseConnection,
    event_id: i64,
    event_pid: Uuid,
    attempt_id: Uuid,
    cfg: &EventBannersSettings,
    detail: String,
) -> EventBannerError {
    if let Err(err) =
        retire_pending_attempt_as_failed(db, event_id, event_pid, attempt_id, cfg).await
    {
        tracing::error!(
            event_pid = %event_pid,
            attempt_id = %attempt_id,
            error = %err,
            detail = %detail,
            "failed to retire pending event banner after storage/finalize error"
        );
    }
    AppError::ServiceUnavailable(detail).into()
}

pub struct UploadResult {
    pub event: events::Model,
    pub banner: event_banners::Model,
    pub etag: String,
}

/// Handle `PUT /api/v1/admin/events/{event_id}/banner` (`API-89`, Finding 7 §3.2 & §3.3).
pub async fn upload_banner(
    ctx: &AppContext,
    actor: &Actor,
    expected_tv: i32,
    event_id_raw: &str,
    expected_version: i64,
    attempt_id: Uuid,
    req: Request,
) -> Result<UploadResult, EventBannerError> {
    let started = Instant::now();
    let settings = AppSettings::get(ctx).map_err(|e| AppError::Internal(e.to_string()))?;
    ensure_event_banners_enabled(&settings)?;
    let cfg = &settings.event_banners;

    let event_pid = Uuid::parse_str(event_id_raw).map_err(|_| AppError::NotFound)?;
    let budget = Duration::from_millis(HANDLER_BUDGET_MS);
    let deadline = started + budget;
    let storage_timeout = Duration::from_secs(STORAGE_TIMEOUT_SECS);

    // 1. Short precheck TX before reading/decoding multipart body.
    {
        let tx = begin_locking_tx(&ctx.db).await?;
        let event = lock_event_and_verify_admin(&tx, event_pid, actor, expected_tv).await?;
        match check_upload_preconditions_in_tx(
            &tx,
            &event,
            expected_version,
            attempt_id,
            cfg,
            Utc::now(),
        )
        .await
        {
            Ok(PrecheckOutcome::IdempotentReplay { active_banner }) => {
                tx.commit().await?;
                let etag = banner_etag(event.banner_version);
                return Ok(UploadResult {
                    event,
                    banner: *active_banner,
                    etag,
                });
            }
            Ok(PrecheckOutcome::Proceed { expired_stale }) => {
                if expired_stale {
                    tx.commit().await?;
                } else {
                    tx.rollback().await?;
                }
            }
            Err(err) => {
                if matches!(err, EventBannerError::UploadExpired { .. }) {
                    let _ = tx.commit().await;
                } else {
                    let _ = tx.rollback().await;
                }
                return Err(err);
            }
        }
    }

    // 2. Read single `file` multipart field within budget (no DB lock held).
    let read_budget = deadline
        .saturating_duration_since(Instant::now())
        .saturating_sub(storage_timeout);
    if read_budget.is_zero() {
        return Err(AppError::ServiceUnavailable(
            "event banner budget exhausted before read".into(),
        )
        .into());
    }
    let max_size_bytes = usize::try_from(cfg.max_size_bytes)
        .map_err(|_| AppError::Internal("invalid event_banners.max_size_bytes".into()))?;
    let payload = tokio::time::timeout(
        read_budget,
        avatar_codec::read_single_avatar_part(req, ctx, max_size_bytes),
    )
    .await
    .map_err(|_| {
        AppError::ServiceUnavailable("event banner request read exceeded budget".into())
    })??;

    // 3. Orientation-safe rectangular normalization to <= 1280x720 lossless sRGB WebP.
    let decode_deadline = deadline.checked_sub(storage_timeout).unwrap_or(started);
    let normalized = avatar_codec::normalize_banner(payload, cfg, decode_deadline).await?;

    if deadline.saturating_duration_since(Instant::now()) <= storage_timeout {
        return Err(AppError::ServiceUnavailable(
            "event banner budget exhausted before init".into(),
        )
        .into());
    }

    // 4. Tx1: Lock event + admin, recheck preconditions, insert `pending` row.
    let tx1 = begin_locking_tx(&ctx.db).await?;
    let event = lock_event_and_verify_admin(&tx1, event_pid, actor, expected_tv).await?;
    let init_now = Utc::now();
    match check_upload_preconditions_in_tx(
        &tx1,
        &event,
        expected_version,
        attempt_id,
        cfg,
        init_now,
    )
    .await
    {
        Ok(PrecheckOutcome::IdempotentReplay { active_banner }) => {
            tx1.commit().await?;
            let etag = banner_etag(event.banner_version);
            return Ok(UploadResult {
                event,
                banner: *active_banner,
                etag,
            });
        }
        Ok(PrecheckOutcome::Proceed { .. }) => {}
        Err(err) => {
            if matches!(err, EventBannerError::UploadExpired { .. }) {
                let _ = tx1.commit().await;
            } else {
                let _ = tx1.rollback().await;
            }
            return Err(err);
        }
    }

    let banner_pid = Uuid::new_v4();
    let object_key = event_banners::Model::object_key_for_pids(event.pid, banner_pid);
    if !object_key.starts_with(BANNER_OBJECT_PREFIX) {
        return Err(AppError::Internal("event banner object key prefix mismatch".into()).into());
    }

    let upload_expires_at = init_now + chrono::Duration::seconds(PENDING_TTL_SECS);
    let size_bytes_i64 = i64::try_from(normalized.size_bytes)
        .map_err(|_| AppError::Internal("event banner byte count overflow".into()))?;
    let width_i32 = i32::try_from(normalized.width)
        .map_err(|_| AppError::Internal("event banner width overflow".into()))?;
    let height_i32 = i32::try_from(normalized.height)
        .map_err(|_| AppError::Internal("event banner height overflow".into()))?;

    let pending_insert = event_banners::ActiveModel {
        pid: Set(banner_pid),
        event_id: Set(Some(event.id)),
        event_pid: Set(event.pid),
        uploaded_by: Set(actor.id),
        attempt_id: Set(attempt_id),
        object_key: Set(object_key.clone()),
        status: Set(BannerStatus::Pending.as_str().to_string()),
        retired_reason: Set(None),
        base_version: Set(event.banner_version),
        content_type: Set(normalized.content_type.to_string()),
        size_bytes: Set(size_bytes_i64),
        width: Set(width_i32),
        height: Set(height_i32),
        sha256: Set(normalized.sha256.clone()),
        upload_expires_at: Set(upload_expires_at.into()),
        activated_at: Set(None),
        retired_at: Set(None),
        purge_after: Set(None),
        object_deleted_at: Set(None),
        next_cleanup_at: Set(None),
        cleanup_attempts: Set(0),
        ..Default::default()
    };

    if let Err(err) = pending_insert.insert(&tx1).await {
        return Err(map_insert_pending_db_err(&tx1, event.id, event.pid, attempt_id, err).await);
    }
    let event_id_num = event.id;
    tx1.commit().await?;

    // 5. Outside-TX Storage PUT.
    let storage = match resolve_banner_storage(ctx) {
        Ok(s) => s,
        Err(err) => {
            return Err(retire_and_return_503(
                &ctx.db,
                event_id_num,
                event_pid,
                attempt_id,
                cfg,
                format!("event banner storage driver init failed: {err}"),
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
            let detail = format!("event banner storage PUT failed ({kind:?}): {err}");
            tracing::warn!(
                event_pid = %event_pid,
                attempt_id = %attempt_id,
                banner_pid = %banner_pid,
                kind = ?kind,
                "event banner storage PUT failed"
            );
            return Err(retire_and_return_503(
                &ctx.db,
                event_id_num,
                event_pid,
                attempt_id,
                cfg,
                detail,
            )
            .await);
        }
        Err(_) => {
            return Err(retire_and_return_503(
                &ctx.db,
                event_id_num,
                event_pid,
                attempt_id,
                cfg,
                "event banner storage PUT timed out".to_string(),
            )
            .await);
        }
    }

    let remaining_before_tx2 = deadline.saturating_duration_since(Instant::now());
    if remaining_before_tx2 < Duration::from_millis(MIN_FINALIZE_BUDGET_MS) {
        return Err(retire_and_return_503(
            &ctx.db,
            event_id_num,
            event_pid,
            attempt_id,
            cfg,
            "event banner budget exhausted before finalize".to_string(),
        )
        .await);
    }

    // 6. Tx2: Finalize under `events FOR UPDATE -> users FOR SHARE -> event_banners FOR UPDATE`.
    let result = finalize_banner_tx(
        &ctx.db,
        actor,
        expected_tv,
        event_id_num,
        event_pid,
        expected_version,
        attempt_id,
        cfg,
        remaining_before_tx2,
    )
    .await?;

    let is_draft = result.event.status == EventStatus::Draft.as_str();
    let audience = if is_draft {
        EventAudience::EventStaff {
            event_pid: result.event.pid,
            min_role: EventStaffRole::CoOrganizer,
        }
    } else {
        EventAudience::Public
    };
    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::EventDetails,
        result.event.pid,
        format!("event:{}:detail", result.event.pid),
        audience,
    );
    if !is_draft {
        realtime::publish(
            ctx,
            RealtimeModule::PublicEvents,
            "public:events",
            EventAudience::Public,
        );
    }
    Ok(result)
}

async fn map_insert_pending_db_err(
    tx: &DatabaseTransaction,
    event_id: i64,
    event_pid: Uuid,
    attempt_id: Uuid,
    err: DbErr,
) -> EventBannerError {
    if let Some(constraint) = db_constraint(&err).as_deref() {
        match constraint {
            "uq_event_banners_attempt" => {
                if let Ok(Some(row)) =
                    event_banners::Model::find_by_event_pid_and_attempt(tx, event_pid, attempt_id)
                        .await
                {
                    if row.status == BannerStatus::Pending.as_str() {
                        return EventBannerError::ConcurrentUploadInProgress {
                            attempt_id: row.attempt_id,
                            upload_expires_at: rfc3339(row.upload_expires_at),
                        };
                    }
                }
                return EventBannerError::UploadRetired;
            }
            "uq_event_banners_one_pending" => {
                if let Ok(Some(pending)) =
                    event_banners::Model::find_pending_for_event_for_update(tx, event_id).await
                {
                    return EventBannerError::ConcurrentUploadInProgress {
                        attempt_id: pending.attempt_id,
                        upload_expires_at: rfc3339(pending.upload_expires_at),
                    };
                }
                return AppError::ServiceUnavailable("concurrent pending banner conflict".into())
                    .into();
            }
            _ => {}
        }
    }
    err.into()
}

#[allow(clippy::too_many_arguments)]
async fn finalize_banner_tx(
    db: &DatabaseConnection,
    actor: &Actor,
    expected_tv: i32,
    event_id_num: i64,
    event_pid: Uuid,
    expected_version: i64,
    attempt_id: Uuid,
    cfg: &EventBannersSettings,
    remaining_budget: Duration,
) -> Result<UploadResult, EventBannerError> {
    let tx2 = match begin_locking_tx_bounded(db, remaining_budget).await {
        Ok(tx) => tx,
        Err(err) => {
            return Err(retire_and_return_503(
                db,
                event_id_num,
                event_pid,
                attempt_id,
                cfg,
                err.to_string(),
            )
            .await);
        }
    };

    let event = match lock_event_and_verify_admin(&tx2, event_pid, actor, expected_tv).await {
        Ok(ev) => ev,
        Err(auth_err) => {
            if let Ok(Some(row)) = event_banners::Model::find_by_event_pid_and_attempt_for_update(
                &tx2, event_pid, attempt_id,
            )
            .await
            {
                if row.status == BannerStatus::Pending.as_str() {
                    let now = Utc::now();
                    let purge_after = purge_after_for(now, cfg);
                    if build_retire_active_model(row, BannerRetiredReason::Failed, now, purge_after)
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
    };

    let rows = match event_banners::Model::lock_non_retired_and_attempt_ordered(
        &tx2,
        event.id,
        event.pid,
        Some(attempt_id),
    )
    .await
    {
        Ok(r) => r,
        Err(err) => {
            let _ = tx2.rollback().await;
            return Err(retire_and_return_503(
                db,
                event.id,
                event_pid,
                attempt_id,
                cfg,
                err.to_string(),
            )
            .await);
        }
    };

    let Some(target_pos) = rows.iter().position(|r| r.attempt_id == attempt_id) else {
        let _ = tx2.rollback().await;
        return Err(
            AppError::Internal("pending event banner row vanished before finalize".into()).into(),
        );
    };

    let target_status = rows[target_pos].status_enum()?;
    match target_status {
        BannerStatus::Active => {
            let active_banner = rows[target_pos].clone();
            let _ = tx2.rollback().await;
            let etag = banner_etag(event.banner_version);
            return Ok(UploadResult {
                event,
                banner: active_banner,
                etag,
            });
        }
        BannerStatus::Retired => {
            let reason = rows[target_pos].retired_reason_enum().ok().flatten();
            let _ = tx2.rollback().await;
            if reason == Some(BannerRetiredReason::Expired) {
                return Err(EventBannerError::UploadExpired {
                    attempt_id: Some(attempt_id),
                });
            }
            return Err(EventBannerError::UploadRetired);
        }
        BannerStatus::Pending => {}
    }

    let now = Utc::now();
    let purge_after = purge_after_for(now, cfg);
    let target_row = rows[target_pos].clone();

    if let Err(state_err) = ensure_editable_banner_state(&event) {
        let _ =
            build_retire_active_model(target_row, BannerRetiredReason::Failed, now, purge_after)
                .update(&tx2)
                .await;
        let _ = tx2.commit().await;
        return Err(state_err.into());
    }

    if target_row.upload_expires_at.to_utc() <= now {
        let _ =
            build_retire_active_model(target_row, BannerRetiredReason::Expired, now, purge_after)
                .update(&tx2)
                .await;
        let _ = tx2.commit().await;
        return Err(EventBannerError::UploadExpired {
            attempt_id: Some(attempt_id),
        });
    }

    if event.banner_version != expected_version || target_row.base_version != event.banner_version {
        let _ =
            build_retire_active_model(target_row, BannerRetiredReason::Failed, now, purge_after)
                .update(&tx2)
                .await;
        let _ = tx2.commit().await;
        return Err(EventBannerError::PreconditionFailed {
            current_version: event.banner_version,
        });
    }

    // Retire previous active row(s) before activating the new pending row (`uq_event_banners_one_active`).
    for row in rows {
        if row.id == target_row.id {
            continue;
        }
        if row.status == BannerStatus::Active.as_str() {
            if let Err(err) =
                build_retire_active_model(row, BannerRetiredReason::Replaced, now, purge_after)
                    .update(&tx2)
                    .await
            {
                let _ = tx2.rollback().await;
                return Err(retire_and_return_503(
                    db,
                    event.id,
                    event_pid,
                    attempt_id,
                    cfg,
                    err.to_string(),
                )
                .await);
            }
        }
    }

    let mut activate_model = target_row.into_active_model();
    activate_model.status = Set(BannerStatus::Active.as_str().to_string());
    activate_model.activated_at = Set(Some(now.into()));
    activate_model.updated_at = Set(now.into());

    let activated = match activate_model.update(&tx2).await {
        Ok(m) => m,
        Err(err) => {
            let _ = tx2.rollback().await;
            return Err(retire_and_return_503(
                db,
                event.id,
                event_pid,
                attempt_id,
                cfg,
                err.to_string(),
            )
            .await);
        }
    };

    let updated_event = match bump_event_banner_version(&tx2, event, now).await {
        Ok(ev) => ev,
        Err(err) => {
            let _ = tx2.rollback().await;
            return Err(retire_and_return_503(
                db,
                event_id_num,
                event_pid,
                attempt_id,
                cfg,
                err.to_string(),
            )
            .await);
        }
    };

    if let Err(err) = tx2.commit().await {
        return Err(retire_and_return_503(
            db,
            event_id_num,
            event_pid,
            attempt_id,
            cfg,
            err.to_string(),
        )
        .await);
    }

    let etag = banner_etag(updated_event.banner_version);
    Ok(UploadResult {
        event: updated_event,
        banner: activated,
        etag,
    })
}

pub struct RemoveResult {
    pub event: events::Model,
    pub etag: String,
    pub changed: bool,
}

/// Handle `DELETE /api/v1/admin/events/{event_id}/banner` (`API-90`, Finding 7 §3.2 & §3.3).
pub async fn remove_banner(
    ctx: &AppContext,
    actor: &Actor,
    expected_tv: i32,
    event_id_raw: &str,
    expected_version: i64,
) -> Result<RemoveResult, EventBannerError> {
    let settings = AppSettings::get(ctx).map_err(|e| AppError::Internal(e.to_string()))?;
    ensure_event_banners_enabled(&settings)?;
    let cfg = &settings.event_banners;

    let event_pid = Uuid::parse_str(event_id_raw).map_err(|_| AppError::NotFound)?;
    let tx = begin_locking_tx(&ctx.db).await?;
    let event = lock_event_and_verify_admin(&tx, event_pid, actor, expected_tv).await?;
    ensure_editable_banner_state(&event)?;

    if event.banner_version != expected_version {
        return Err(EventBannerError::PreconditionFailed {
            current_version: event.banner_version,
        });
    }

    let non_retired =
        event_banners::Model::lock_non_retired_and_attempt_ordered(&tx, event.id, event.pid, None)
            .await?;

    let now = Utc::now();
    let purge_after = purge_after_for(now, cfg);
    let mut had_active = false;
    let mut modified_rows = false;

    for row in non_retired {
        if row.status == BannerStatus::Active.as_str() {
            had_active = true;
            modified_rows = true;
            build_retire_active_model(row, BannerRetiredReason::Removed, now, purge_after)
                .update(&tx)
                .await?;
        } else if row.status == BannerStatus::Pending.as_str() {
            modified_rows = true;
            let reason = if row.upload_expires_at.to_utc() <= now {
                BannerRetiredReason::Expired
            } else {
                BannerRetiredReason::Removed
            };
            build_retire_active_model(row, reason, now, purge_after)
                .update(&tx)
                .await?;
        }
    }

    if !had_active {
        if modified_rows {
            tx.commit().await?;
        } else {
            tx.rollback().await?;
        }
        let etag = banner_etag(event.banner_version);
        return Ok(RemoveResult {
            event,
            etag,
            changed: false,
        });
    }

    let updated_event = bump_event_banner_version(&tx, event, now).await?;
    tx.commit().await?;

    let is_draft = updated_event.status == EventStatus::Draft.as_str();
    let audience = if is_draft {
        EventAudience::EventStaff {
            event_pid: updated_event.pid,
            min_role: EventStaffRole::CoOrganizer,
        }
    } else {
        EventAudience::Public
    };
    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::EventDetails,
        updated_event.pid,
        format!("event:{}:detail", updated_event.pid),
        audience,
    );
    if !is_draft {
        realtime::publish(
            ctx,
            RealtimeModule::PublicEvents,
            "public:events",
            EventAudience::Public,
        );
    }

    let etag = banner_etag(updated_event.banner_version);
    Ok(RemoveResult {
        event: updated_event,
        etag,
        changed: true,
    })
}

pub struct DownloadResult {
    pub bytes: Option<Bytes>,
    pub is_public: bool,
    pub etag: String,
}

/// Handle `GET /api/v1/events/{event_id}/banner/{banner_id}` (`API-91`, Finding 7 §3.2).
///
/// - For `published`, `completed`, and `cancelled` events: public access allowed (`is_public = true`,
///   `Cache-Control: public, max-age=86400, immutable`).
/// - For `draft` events: requires an active Admin (`is_public = false`,
///   `Cache-Control: private, no-store`, `Vary: Cookie`), returning `404` to guests and non-admins.
pub async fn fetch_banner_bytes(
    ctx: &AppContext,
    viewer: Option<&Actor>,
    event_id_raw: &str,
    banner_id_raw: &str,
    request_headers: &axum::http::HeaderMap,
) -> Result<DownloadResult, EventBannerError> {
    let settings = AppSettings::get(ctx).map_err(|e| AppError::Internal(e.to_string()))?;
    let event_pid = Uuid::parse_str(event_id_raw).map_err(|_| AppError::NotFound)?;
    let banner_pid = Uuid::parse_str(banner_id_raw).map_err(|_| AppError::NotFound)?;

    let event = events::Entity::find()
        .filter(events::Column::Pid.eq(event_pid))
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;

    let status = event.status_enum()?;
    let is_public = match status {
        EventStatus::Draft => {
            let is_active_admin =
                viewer.is_some_and(|a| a.is_admin() && a.status == AccountStatus::Active);
            if !is_active_admin {
                return Err(AppError::NotFound.into());
            }
            false
        }
        EventStatus::Published | EventStatus::Completed | EventStatus::Cancelled => true,
    };

    let banner = event_banners::Model::find_by_pid_and_event(&ctx.db, banner_pid, event.id)
        .await?
        .ok_or(AppError::NotFound)?;

    if banner.status != BannerStatus::Active.as_str() {
        return Err(AppError::NotFound.into());
    }

    let etag = format!("\"{}\"", banner.sha256);
    let not_modified = request_headers
        .get_all(axum::http::header::IF_NONE_MATCH)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(',').map(str::trim))
        .any(|tag| tag == "*" || tag.strip_prefix("W/").unwrap_or(tag) == etag);
    if not_modified {
        return Ok(DownloadResult {
            bytes: None,
            is_public,
            etag,
        });
    }

    let storage = resolve_banner_storage(ctx)
        .map_err(|e| AppError::ServiceUnavailable(format!("banner storage init failed: {e}")))?;
    let timeout = Duration::from_secs(STORAGE_TIMEOUT_SECS);

    let bytes = match tokio::time::timeout(timeout, storage.get_bytes(&banner.object_key)).await {
        Ok(Ok(data)) => data,
        Ok(Err(err)) => match classify_storage_error(&err) {
            StorageFailureKind::NotFound => {
                tracing::error!(
                    event_pid = %event.pid,
                    banner_pid = %banner.pid,
                    "active event banner object missing from storage; reconciliation required"
                );
                return Err(EventBannerError::BannerUnavailable);
            }
            StorageFailureKind::PermissionDenied => {
                tracing::error!(
                    event_pid = %event.pid,
                    banner_pid = %banner.pid,
                    storage_status = 403,
                    "storage_permission_denied while fetching event banner"
                );
                return Err(AppError::StoragePermissionDenied(err.to_string()).into());
            }
            StorageFailureKind::Transient | StorageFailureKind::Other => {
                return Err(AppError::ServiceUnavailable(format!(
                    "banner storage GET failed: {err}"
                ))
                .into());
            }
        },
        Err(_) => {
            return Err(
                AppError::ServiceUnavailable("banner storage GET timed out".to_string()).into(),
            );
        }
    };

    let max_bytes = usize::try_from(settings.event_banners.max_size_bytes).unwrap_or(usize::MAX);
    if bytes.is_empty() || bytes.len() > max_bytes {
        return Err(AppError::Internal(
            "stored event banner byte length out of bounds".to_string(),
        )
        .into());
    }

    let actual_sha256 = format!("{:x}", Sha256::digest(&bytes));
    if !actual_sha256.eq_ignore_ascii_case(&banner.sha256) {
        tracing::error!(
            event_pid = %event.pid,
            banner_pid = %banner.pid,
            expected_sha256 = %banner.sha256,
            actual_sha256 = %actual_sha256,
            "event banner SHA-256 mismatch on download"
        );
        return Err(AppError::FileIntegrityMismatch.into());
    }

    Ok(DownloadResult {
        bytes: Some(bytes),
        is_public,
        etag,
    })
}
