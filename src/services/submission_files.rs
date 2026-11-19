//! Presentation file upload, validation, presigned download, and storage cleanup
//! (design 4.5, 8.8.6–8.8.9, 8.9, 9.8, 11.18).
//!
//! Global lock order:
//! `events` -> `event_participations` -> `speaker_submissions` -> `speaker_submission_files` -> `users`.
//! Storage I/O (`presign_put`, `presign_get`, `stat`, `download_stream`, `delete`) NEVER runs
//! inside a database transaction.

use std::{
    collections::BTreeMap, error::Error as StdError, io::ErrorKind, path::Path, pin::Pin,
    time::Duration,
};

use axum::body::{Body, Bytes, HttpBody as _};
use chrono::{DateTime, Utc};
use loco_rs::{
    app::AppContext,
    config::StorageConfig,
    storage::{drivers::PresignPutOptions, Storage, StorageError, StorageResult},
};
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ColumnTrait, EntityTrait, IntoActiveModel, QueryFilter,
    QuerySelect,
};
use serde_json::json;
#[cfg(test)]
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{
    authz::{
        policies::{
            can_download_submission_file, can_manage_own_submission_files,
            can_view_own_participation,
        },
        AccountStatus, Actor, Role,
    },
    errors::AppError,
    extractors::valid_json::NUL_MARKER,
    models::{
        _entities::{event_participations, events, speaker_submissions},
        events::EventStatus,
        speaker_submission_files::{
            self, normalize_etag, FileKind, FileStatus, RejectionReason, MAX_DECLARED_SIZE_BYTES,
        },
    },
    services::begin_locking_tx,
    settings::{AppSettings, SubmissionFilesSettings},
};

const MAX_FILENAME_CHARS: usize = 255;
const MAX_MAGIC_BYTES: usize = 5;
const PDF_MAGIC: &[u8] = b"%PDF-";
const PPTX_MAGIC: &[u8] = b"PK\x03\x04";

/// Upload initiation input (API-26).
#[derive(Debug, Clone)]
pub struct InitUploadInput {
    pub filename: String,
    pub content_type: String,
    pub size_bytes: i64,
}

/// Sanitized & validated upload metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedUploadMetadata {
    pub original_filename: String,
    pub file_kind: FileKind,
    pub content_type: String,
    pub declared_size_bytes: i64,
}

/// Result returned by `init_upload` (API-26).
#[derive(Debug, Clone)]
pub struct InitUploadResult {
    pub file: speaker_submission_files::Model,
    pub method: String,
    pub url: String,
    pub headers: BTreeMap<String, String>,
    pub expires_at: DateTime<Utc>,
}

/// Result returned by `presign_download_*` (API-29, API-42).
#[derive(Debug, Clone)]
pub struct DownloadUrlResult {
    pub url: String,
    pub expires_at: DateTime<Utc>,
}

/// Storage error category for API-27, cleanup, and startup/task probes (design 4.5.9).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageFailureKind {
    NotFound,
    PermissionDenied,
    Transient,
    Other,
}

/// Outcome of the periodic storage capability probe (design 4.5.9).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeOutcome {
    Ok,
    Unavailable,
    Failed(&'static str),
}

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

fn parse_pid(raw: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(raw).map_err(|_| AppError::NotFound)
}

fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// Clean display filename: reject NUL, extract last path segment (`/` and `\`),
/// strip control & bidi override characters, collapse whitespace, trim (design 11.18.4).
pub fn clean_filename_segment(raw: &str) -> Result<String, AppError> {
    if raw.contains('\0') {
        return Err(AppError::validation(
            "filename",
            NUL_MARKER,
            "Tên tệp không được chứa ký tự NUL.",
        ));
    }

    let basename = raw.rsplit(['/', '\\']).next().unwrap_or(raw);
    let stripped: String = basename
        .chars()
        .filter(|&c| !c.is_control() && !is_bidi_control(c))
        .collect();
    let collapsed = stripped.split_whitespace().collect::<Vec<_>>().join(" ");

    if collapsed.is_empty() {
        return Err(AppError::validation(
            "filename",
            "length",
            "Tên tệp không được để trống.",
        ));
    }

    Ok(collapsed)
}

fn truncate_filename_preserving_ext(cleaned: &str, ext: &str) -> String {
    if cleaned.chars().count() <= MAX_FILENAME_CHARS {
        return cleaned.to_string();
    }
    let ext_with_dot_len = 1 + ext.chars().count();
    let max_stem = MAX_FILENAME_CHARS.saturating_sub(ext_with_dot_len);
    let stem = cleaned
        .rsplit_once('.')
        .map_or("", |(s, _)| s)
        .chars()
        .take(max_stem)
        .collect::<String>();
    format!("{stem}.{ext}")
}

/// Validate filename extension, MIME type, and size bounds against `SubmissionFilesSettings`.
pub fn validate_and_sanitize_metadata(
    input: &InitUploadInput,
    settings: &SubmissionFilesSettings,
) -> Result<ValidatedUploadMetadata, AppError> {
    let cleaned = clean_filename_segment(&input.filename)?;

    let (stem, ext) = cleaned.rsplit_once('.').ok_or_else(|| {
        AppError::validation(
            "filename",
            "extension_not_allowed",
            "Chỉ chấp nhận tệp .pdf hoặc .pptx.",
        )
    })?;

    if stem.trim().is_empty() {
        return Err(AppError::validation(
            "filename",
            "extension_not_allowed",
            "Chỉ chấp nhận tệp .pdf hoặc .pptx.",
        ));
    }

    let file_kind = match ext.to_ascii_lowercase().as_str() {
        "pdf" => FileKind::Pdf,
        "pptx" => FileKind::Pptx,
        _ => {
            return Err(AppError::validation(
                "filename",
                "extension_not_allowed",
                "Chỉ chấp nhận tệp .pdf hoặc .pptx.",
            ));
        }
    };

    if !settings
        .allowed_kinds
        .iter()
        .any(|k| k.eq_ignore_ascii_case(file_kind.as_str()))
    {
        return Err(AppError::validation(
            "filename",
            "extension_not_allowed",
            "Loại tệp này hiện không được phép tải lên.",
        ));
    }

    let original_filename = truncate_filename_preserving_ext(&cleaned, ext);

    let expected_ct = file_kind.expected_content_type();
    let trimmed_ct = input.content_type.trim();
    if trimmed_ct != expected_ct {
        return Err(AppError::validation(
            "content_type",
            "content_type_mismatch",
            "Định dạng MIME không khớp với phần mở rộng tệp.",
        ));
    }

    let max_size = settings.max_size_bytes.min(MAX_DECLARED_SIZE_BYTES);
    if input.size_bytes < 1 || input.size_bytes > max_size {
        return Err(AppError::validation_with_params(
            "size_bytes",
            "range",
            "Dung lượng tệp vượt quá giới hạn cho phép.",
            json!({ "min": 1, "max": max_size }),
        ));
    }

    Ok(ValidatedUploadMetadata {
        original_filename,
        file_kind,
        content_type: expected_ct.to_string(),
        declared_size_bytes: input.size_bytes,
    })
}

/// Verify file magic prefix matches PDF (`%PDF-`) or PPTX (`PK\x03\x04`).
#[must_use]
pub fn has_valid_magic_bytes(kind: FileKind, prefix: &[u8]) -> bool {
    match kind {
        FileKind::Pdf => prefix.starts_with(PDF_MAGIC),
        FileKind::Pptx => prefix.starts_with(PPTX_MAGIC),
    }
}

fn materials_deadline(event: &events::Model) -> DateTime<Utc> {
    event
        .speaker_materials_closes_at
        .unwrap_or(event.starts_at)
        .to_utc()
}

fn ensure_materials_editable(
    event: &events::Model,
    part: &event_participations::Model,
    now: DateTime<Utc>,
) -> Result<(), AppError> {
    if !matches!(
        part.status.as_str(),
        "pending" | "revision_requested" | "approved"
    ) {
        return Err(AppError::SubmissionNotPending {
            status: Some(part.status.clone()),
        });
    }
    match event.status_enum()? {
        EventStatus::Draft => return Err(AppError::NotFound),
        EventStatus::Cancelled => {
            return Err(AppError::EventNotOpenForSpeakerApplications {
                reason: "cancelled",
            });
        }
        EventStatus::Completed => {
            return Err(AppError::EventNotOpenForSpeakerApplications {
                reason: "completed",
            });
        }
        EventStatus::Published => {}
    }
    if now >= materials_deadline(event) {
        return Err(AppError::MaterialsWindowClosed);
    }
    Ok(())
}

fn classify_io_kind(kind: ErrorKind) -> StorageFailureKind {
    match kind {
        ErrorKind::NotFound => StorageFailureKind::NotFound,
        ErrorKind::PermissionDenied => StorageFailureKind::PermissionDenied,
        ErrorKind::TimedOut
        | ErrorKind::ConnectionRefused
        | ErrorKind::ConnectionReset
        | ErrorKind::ConnectionAborted
        | ErrorKind::NotConnected
        | ErrorKind::BrokenPipe
        | ErrorKind::Interrupted
        | ErrorKind::WouldBlock
        | ErrorKind::UnexpectedEof => StorageFailureKind::Transient,
        _ => StorageFailureKind::Other,
    }
}

fn classify_opendal_error(err: &opendal::Error) -> StorageFailureKind {
    match err.kind() {
        opendal::ErrorKind::NotFound => StorageFailureKind::NotFound,
        opendal::ErrorKind::PermissionDenied => StorageFailureKind::PermissionDenied,
        opendal::ErrorKind::RateLimited => StorageFailureKind::Transient,
        // Do NOT treat `err.is_persistent()` as `Transient`: OpenDAL's `RetryLayer`
        // (applied unconditionally by Loco's `OpendalAdapter::new`) calls `.set_persistent()`
        // on EVERY failed operation—including permanent `ConfigInvalid` (`NoSuchBucket`),
        // `ConditionNotMatch` (304/412), and HTTP 400 `Unexpected` failures.
        _ if err.is_temporary() => StorageFailureKind::Transient,
        _ => StorageFailureKind::Other,
    }
}

fn classify_error_chain(err: &(dyn StdError + 'static)) -> StorageFailureKind {
    let mut cur: Option<&(dyn StdError + 'static)> = Some(err);
    while let Some(e) = cur {
        if let Some(opendal_err) = e.downcast_ref::<opendal::Error>() {
            let opendal_kind = classify_opendal_error(opendal_err);
            if opendal_kind != StorageFailureKind::Other {
                return opendal_kind;
            }
        }
        if let Some(io_err) = e.downcast_ref::<std::io::Error>() {
            let io_kind = classify_io_kind(io_err.kind());
            if io_kind != StorageFailureKind::Other {
                return io_kind;
            }
            // `std::io::Error::source()` skips `Custom::error` and forwards directly to its
            // inner source, so inspect `get_ref()` explicitly to catch `io::Error::other(...)`.
            if let Some(inner) = io_err.get_ref() {
                let inner_kind = classify_error_chain(inner);
                if inner_kind != StorageFailureKind::Other {
                    return inner_kind;
                }
            }
        }
        cur = e.source();
    }
    StorageFailureKind::Other
}

/// Classify a `loco_rs::storage::StorageError` according to design 4.5.9.
#[must_use]
pub fn classify_storage_error(err: &StorageError) -> StorageFailureKind {
    match err {
        StorageError::Io(io_err) => classify_error_chain(io_err),
        StorageError::Store(opendal_err) => classify_error_chain(opendal_err.as_ref()),
        StorageError::Any(boxed) => classify_error_chain(boxed.as_ref()),
        StorageError::StoreNotFound(_)
        | StorageError::UnableToReadBytes { .. }
        | StorageError::Multi(_) => StorageFailureKind::Other,
        _ => err
            .source()
            .map_or(StorageFailureKind::Other, classify_error_chain),
    }
}

fn log_permission_denied(
    operation: &'static str,
    file_pid: Uuid,
    missing_object_reported_as_not_found: bool,
    detail: &str,
) {
    if operation == "stat" && !missing_object_reported_as_not_found {
        tracing::warn!(
            operation,
            file_pid = %file_pid,
            storage_status = 403,
            missing_object_reported_as_not_found,
            detail = %detail,
            "storage_permission_denied"
        );
    } else {
        tracing::error!(
            operation,
            file_pid = %file_pid,
            storage_status = 403,
            missing_object_reported_as_not_found,
            detail = %detail,
            "storage_permission_denied"
        );
    }
}

fn map_storage_verify_error(
    kind: StorageFailureKind,
    operation: &'static str,
    file_pid: Uuid,
    settings: &SubmissionFilesSettings,
    detail: String,
) -> Result<RejectionReason, AppError> {
    match kind {
        StorageFailureKind::NotFound => Ok(RejectionReason::FileMissing),
        StorageFailureKind::PermissionDenied => {
            log_permission_denied(
                operation,
                file_pid,
                settings.missing_object_reported_as_not_found,
                &detail,
            );
            Err(AppError::StoragePermissionDenied(detail))
        }
        StorageFailureKind::Transient => {
            tracing::warn!(
                operation,
                file_pid = %file_pid,
                error = %detail,
                "storage transient error during verification"
            );
            Err(AppError::ServiceUnavailable(format!(
                "storage {operation} temporarily unavailable: {detail}"
            )))
        }
        StorageFailureKind::Other => Err(AppError::Internal(format!(
            "storage {operation} failed for file_pid={file_pid}: {detail}"
        ))),
    }
}

async fn read_magic_prefix(
    stream: loco_rs::storage::stream::BytesStream,
    needed: usize,
) -> StorageResult<Vec<u8>> {
    let mut body = Body::from_stream(stream);
    let mut prefix = Vec::with_capacity(needed);

    while prefix.len() < needed {
        let frame = std::future::poll_fn(|cx| Pin::new(&mut body).poll_frame(cx)).await;
        match frame {
            Some(Ok(frame)) => {
                if let Ok(data) = frame.into_data() {
                    let take = (needed - prefix.len()).min(data.len());
                    prefix.extend_from_slice(&data[..take]);
                }
            }
            Some(Err(err)) => return Err(StorageError::Any(Box::new(err))),
            None => break,
        }
    }

    Ok(prefix)
}

/// Storage backend view used for HTTP/S3 object operations (`stat`, `read`, `write`, `delete`).
///
/// For `StorageConfig::Aws`, builds a raw OpenDAL `S3` `Operator` without Loco's
/// `OpendalAdapter` `RetryLayer`, preserving pre-retry `Error::is_temporary()` so transient S3
/// responses (`500`/`502`/`503`/`504`/`409`) remain distinguishable from permanent `ConfigInvalid`
/// (`NoSuchBucket`), `ConditionNotMatch` (`304`/`412`), and HTTP `400` errors.
enum SubmissionStorage<'a> {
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

fn resolve_submission_storage(ctx: &AppContext) -> StorageResult<SubmissionStorage<'_>> {
    match &ctx.config.storage {
        StorageConfig::Aws(cfg) => Ok(SubmissionStorage::RawS3(build_raw_s3_operator(cfg)?)),
        _ => Ok(SubmissionStorage::Loco(&ctx.storage)),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ObjectStat {
    content_length: Option<u64>,
    etag: Option<String>,
}

impl SubmissionStorage<'_> {
    async fn stat_object(&self, path: &Path) -> StorageResult<ObjectStat> {
        match self {
            Self::RawS3(op) => {
                let meta = op.stat(&path.display().to_string()).await?;
                Ok(ObjectStat {
                    content_length: Some(meta.content_length()),
                    etag: meta.etag().and_then(normalize_etag),
                })
            }
            Self::Loco(storage) => {
                let entry = storage.stat(path).await?;
                Ok(ObjectStat {
                    content_length: entry.content_length,
                    etag: entry.etag.as_deref().and_then(normalize_etag),
                })
            }
        }
    }

    async fn read_magic_prefix(
        &self,
        path: &Path,
        actual_size_u64: u64,
        needed: usize,
    ) -> StorageResult<Vec<u8>> {
        match self {
            Self::RawS3(op) => {
                let key = path.display().to_string();
                let prefix_len = actual_size_u64.min(u64::try_from(needed).unwrap_or(u64::MAX));
                let buf = if prefix_len > 0 {
                    op.read_with(&key).range(0..prefix_len).await?
                } else {
                    op.read(&key).await?
                };
                Ok(buf.to_vec())
            }
            Self::Loco(storage) => {
                let stream = storage.download_stream(path).await?;
                read_magic_prefix(stream, needed).await
            }
        }
    }

    async fn upload_bytes(&self, path: &Path, data: &'static [u8]) -> StorageResult<()> {
        match self {
            Self::RawS3(op) => {
                op.write(&path.display().to_string(), Bytes::from_static(data))
                    .await?;
                Ok(())
            }
            Self::Loco(storage) => {
                storage.upload(path, &Bytes::from_static(data)).await?;
                Ok(())
            }
        }
    }

    async fn delete_object(&self, path: &Path) -> StorageResult<()> {
        match self {
            Self::RawS3(op) => {
                op.delete(&path.display().to_string()).await?;
                Ok(())
            }
            Self::Loco(storage) => storage.delete(path).await,
        }
    }
}

fn rejection_validation_error(reason: RejectionReason) -> AppError {
    let (code, message) = match reason {
        RejectionReason::FileTooLarge => (
            "file_too_large",
            "Dung lượng tệp thực tế vượt quá giới hạn cho phép.",
        ),
        RejectionReason::FileSizeMismatch => (
            "file_size_mismatch",
            "Dung lượng tệp thực tế không khớp với khai báo.",
        ),
        RejectionReason::FileSignatureMismatch => (
            "file_signature_mismatch",
            "Nội dung tệp không khớp với định dạng đã khai báo.",
        ),
        RejectionReason::FileMissing => ("file_missing", "Không tìm thấy tệp trên kho lưu trữ."),
        RejectionReason::FileIntegrityMismatch => (
            "file_integrity_mismatch",
            "Tệp tài liệu trên kho lưu trữ không còn khớp chữ ký toàn vẹn ban đầu.",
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
    let mut am = locked.into_active_model();
    am.status = Set(FileStatus::Rejected.as_str().to_string());
    am.rejection_reason = Set(Some(reason.as_str().to_string()));
    if let Some(sz) = actual_size {
        am.size_bytes = Set(Some(sz));
    }
    am.ended_at = Set(Some(now));
    am.updated_at = Set(now);
    am.update(&tx).await?;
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
    let object_key = speaker_submission_files::Model::object_key_for_pid(file_pid);
    let ttl_secs = settings.submission_files.upload_url_ttl_seconds;
    let ttl_i64 = i64::try_from(ttl_secs).unwrap_or(600);
    let expires_at_utc = now_utc + chrono::Duration::seconds(ttl_i64);
    let expires_at_fixed = expires_at_utc.fixed_offset();

    let new_file = speaker_submission_files::ActiveModel {
        pid: Set(file_pid),
        submission_id: Set(sub.id),
        uploaded_by: Set(actor.id),
        object_key: Set(object_key.clone()),
        original_filename: Set(validated.original_filename),
        file_kind: Set(validated.file_kind.as_str().to_string()),
        content_type: Set(validated.content_type.clone()),
        declared_size_bytes: Set(validated.declared_size_bytes),
        size_bytes: Set(None),
        status: Set(FileStatus::Pending.as_str().to_string()),
        upload_expires_at: Set(expires_at_fixed),
        completed_at: Set(None),
        ended_at: Set(None),
        rejection_reason: Set(None),
        object_deleted_at: Set(None),
        ..Default::default()
    };
    let file = new_file.insert(&tx).await?;
    tx.commit().await?;

    // URL second (outside DB tx; never network-blocking, local SigV4 failure is 500).
    // Sign only with remaining lifetime (`>= 1s`) so `X-Amz-Expires` never outlives DB `upload_expires_at`.
    let remaining_ttl = compute_remaining_upload_presign_ttl(expires_at_utc, Utc::now());
    let mut opts = PresignPutOptions::default();
    opts.content_type = Some(validated.content_type.clone());
    let presigned = ctx
        .storage
        .presign_put(Path::new(&object_key), remaining_ttl, opts)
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
            StorageFailureKind::NotFound => {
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
        let mut prev_am = prev_active.into_active_model();
        prev_am.status = Set(FileStatus::Superseded.as_str().to_string());
        prev_am.ended_at = Set(Some(now_fixed));
        prev_am.updated_at = Set(now_fixed);
        prev_am.update(&tx).await?;
    }

    let mut am = locked_file.into_active_model();
    am.status = Set(FileStatus::Active.as_str().to_string());
    am.size_bytes = Set(Some(verified_size_i64));
    am.etag = Set(Some(etag_before.clone()));
    am.completed_at = Set(Some(now_fixed));
    am.updated_at = Set(now_fixed);
    let promoted = am.update(&tx).await?;

    let mut sub_am = sub.into_active_model();
    // ADR-022 bait-and-switch defense: promoting a new file resets prior Admin slide-share approval.
    sub_am.admin_share_slides_approved = Set(false);
    sub_am.updated_at = Set(now_fixed);
    let updated_sub = sub_am.update(&tx).await?;

    tx.commit().await?;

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
    let mut am = locked_file.into_active_model();
    am.status = Set(FileStatus::Deleted.as_str().to_string());
    am.ended_at = Set(Some(now_fixed));
    am.updated_at = Set(now_fixed);
    am.update(&tx).await?;

    let mut sub_am = sub.into_active_model();
    if was_active {
        sub_am.admin_share_slides_approved = Set(false);
    }
    sub_am.updated_at = Set(now_fixed);
    let updated_sub = sub_am.update(&tx).await?;

    tx.commit().await?;

    tracing::info!(
        file_pid = %f_pid,
        submission_pid = %updated_sub.pid,
        user_pid = %actor.pid,
        "submission file deleted"
    );

    Ok(())
}

async fn presign_download_inner(
    ctx: &AppContext,
    actor: &Actor,
    submission_pid: &str,
    file_pid: &str,
    admin_route: bool,
) -> Result<DownloadUrlResult, AppError> {
    if actor.status != AccountStatus::Active {
        return Err(AppError::Forbidden);
    }
    if admin_route && actor.role != Role::Admin {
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

    if !admin_route && !can_view_own_participation(actor.id, part.user_id) {
        return Err(AppError::NotFound);
    }

    let file = speaker_submission_files::Model::find_by_pid_and_submission(&ctx.db, f_pid, sub.id)
        .await?
        .ok_or(AppError::NotFound)?;

    if !can_download_submission_file(
        actor,
        part.user_id,
        sub.id,
        file.submission_id,
        &file.status,
    ) {
        return Err(AppError::NotFound);
    }

    let settings = AppSettings::get(ctx)?;
    let ttl_secs = settings.submission_files.download_url_ttl_seconds;

    verify_active_file_object_integrity(ctx, &file).await?;

    let presigned = ctx
        .storage
        .presign_get(Path::new(&file.object_key), Duration::from_secs(ttl_secs))
        .await
        .map_err(|e| {
            AppError::Internal(format!(
                "storage presign_get failed for file_pid={}: {e}",
                file.pid
            ))
        })?;

    let ttl_i64 = i64::try_from(ttl_secs).unwrap_or(300);
    let expires_at = Utc::now() + chrono::Duration::seconds(ttl_i64);

    tracing::info!(
        file_pid = %file.pid,
        submission_pid = %sub.pid,
        user_pid = %actor.pid,
        admin_route,
        "submission file download url issued"
    );

    Ok(DownloadUrlResult {
        url: presigned.url(),
        expires_at,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ObjectIntegrityCheck {
    Match {
        etag: Option<String>,
    },
    Mismatch {
        reason: &'static str,
        expected_etag: Option<String>,
        actual_etag: Option<String>,
        actual_size: Option<u64>,
    },
}

async fn verify_object_against_row(
    storage: &SubmissionStorage<'_>,
    file: &speaker_submission_files::Model,
    sf_settings: &SubmissionFilesSettings,
    operation: &'static str,
) -> Result<ObjectIntegrityCheck, AppError> {
    let stat = match storage.stat_object(Path::new(&file.object_key)).await {
        Ok(stat) => stat,
        Err(err) => match classify_storage_error(&err) {
            StorageFailureKind::NotFound => {
                return Ok(ObjectIntegrityCheck::Mismatch {
                    reason: "object_missing",
                    expected_etag: file.etag.clone(),
                    actual_etag: None,
                    actual_size: None,
                });
            }
            StorageFailureKind::PermissionDenied => {
                let detail = err.to_string();
                log_permission_denied(
                    operation,
                    file.pid,
                    sf_settings.missing_object_reported_as_not_found,
                    &detail,
                );
                return Err(AppError::StoragePermissionDenied(detail));
            }
            StorageFailureKind::Transient => {
                return Err(AppError::ServiceUnavailable(format!(
                    "storage {operation} temporarily unavailable: {err}"
                )));
            }
            StorageFailureKind::Other => {
                return Err(AppError::Internal(format!(
                    "storage {operation} failed for file_pid={}: {err}",
                    file.pid
                )));
            }
        },
    };

    let actual_size_i64 = stat.content_length.and_then(|n| i64::try_from(n).ok());
    if actual_size_i64 != file.size_bytes {
        return Ok(ObjectIntegrityCheck::Mismatch {
            reason: "size_mismatch",
            expected_etag: file.etag.clone(),
            actual_etag: stat.etag,
            actual_size: stat.content_length,
        });
    }

    if let Some(expected_etag) = &file.etag {
        if stat.etag.as_deref() != Some(expected_etag.as_str()) {
            return Ok(ObjectIntegrityCheck::Mismatch {
                reason: "etag_mismatch",
                expected_etag: Some(expected_etag.clone()),
                actual_etag: stat.etag,
                actual_size: stat.content_length,
            });
        }
    }

    Ok(ObjectIntegrityCheck::Match { etag: stat.etag })
}

/// Verify an `active` file's storage object size and pinned `ETag` BEFORE minting a presigned GET
/// URL (`V26` gate for `API-29`, `API-42`, and `API-75`). Must run outside any DB transaction.
pub async fn verify_active_file_object_integrity(
    ctx: &AppContext,
    file: &speaker_submission_files::Model,
) -> Result<(), AppError> {
    let settings = AppSettings::get(ctx)?;
    let storage = resolve_submission_storage(ctx).map_err(|err| {
        if classify_storage_error(&err) == StorageFailureKind::Transient {
            AppError::ServiceUnavailable(format!("storage initialization failed: {err}"))
        } else {
            AppError::Internal(format!("storage initialization failed: {err}"))
        }
    })?;

    match verify_object_against_row(&storage, file, &settings.submission_files, "stat_download")
        .await?
    {
        ObjectIntegrityCheck::Match { etag } => {
            if file.etag.is_none() && Utc::now() > file.upload_expires_at.to_utc() {
                if let Some(actual) = etag {
                    if let Err(err) = speaker_submission_files::Model::backfill_etag_if_null(
                        &ctx.db, file.id, &actual,
                    )
                    .await
                    {
                        tracing::warn!(
                            file_pid = %file.pid,
                            error = %err,
                            "opportunistic submission file etag backfill failed"
                        );
                    }
                }
            }
            Ok(())
        }
        ObjectIntegrityCheck::Mismatch {
            reason,
            expected_etag,
            actual_etag,
            actual_size,
        } => {
            tracing::error!(
                security_alert = "submission_file_integrity_mismatch",
                reason,
                file_pid = %file.pid,
                submission_id = file.submission_id,
                expected_size = ?file.size_bytes,
                actual_size = ?actual_size,
                expected_etag = ?expected_etag,
                actual_etag = ?actual_etag,
                "active submission file failed pre-download integrity check"
            );
            Err(AppError::FileIntegrityMismatch)
        }
    }
}

/// Issue a short-lived presigned GET URL for the submission owner (API-29).
pub async fn presign_download_for_author(
    ctx: &AppContext,
    actor: &Actor,
    submission_pid: &str,
    file_pid: &str,
) -> Result<DownloadUrlResult, AppError> {
    presign_download_inner(ctx, actor, submission_pid, file_pid, false).await
}

/// Issue a short-lived presigned GET URL for an admin reviewer (API-42).
pub async fn presign_download_for_admin(
    ctx: &AppContext,
    actor: &Actor,
    submission_pid: &str,
    file_pid: &str,
) -> Result<DownloadUrlResult, AppError> {
    presign_download_inner(ctx, actor, submission_pid, file_pid, true).await
}

/// Issue a short-lived presigned GET URL for a confirmed event participant (`attendee/registered`,
/// `speaker/approved` on the same event, or active `Admin`) once `now >= event.starts_at` and both
/// `speaker_share_slides` and `admin_share_slides_approved` are `true` (`API-75`).
pub async fn presign_shared_program_slide(
    ctx: &AppContext,
    actor: &Actor,
    event_pid: &str,
    submission_pid: &str,
) -> Result<DownloadUrlResult, AppError> {
    if actor.status != AccountStatus::Active {
        return Err(AppError::Forbidden);
    }

    let ev_pid = parse_pid(event_pid)?;
    let sub_pid = parse_pid(submission_pid)?;

    let event = events::Entity::find()
        .filter(events::Column::Pid.eq(ev_pid))
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;

    let event_status = event.status_enum()?;
    if event_status == EventStatus::Draft {
        return Err(AppError::NotFound);
    }

    let sub = speaker_submissions::Model::find_by_pid(&ctx.db, sub_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let part = event_participations::Entity::find_by_id(sub.participation_id)
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;

    // Never reveal unapproved or cross-event submissions on the public program route.
    if part.event_id != event.id
        || part.participation_type != "speaker"
        || part.status != "approved"
    {
        return Err(AppError::NotFound);
    }

    if event_status == EventStatus::Cancelled {
        return Err(AppError::SlidesNotAvailable {
            reason: "event_cancelled",
        });
    }
    let now = Utc::now();
    let event_starts_utc = event.starts_at.to_utc();
    if now < event_starts_utc {
        return Err(AppError::SlidesNotAvailable {
            reason: "event_not_started",
        });
    }

    let active_file =
        speaker_submission_files::Model::find_active_for_submission(&ctx.db, sub.id).await?;
    let Some(file) = active_file else {
        return Err(AppError::SlidesNotAvailable {
            reason: "not_shared",
        });
    };
    if !sub.speaker_share_slides || !sub.admin_share_slides_approved {
        return Err(AppError::SlidesNotAvailable {
            reason: "not_shared",
        });
    }

    let viewer_part = if actor.role == Role::Admin {
        None
    } else {
        event_participations::Entity::find()
            .filter(event_participations::Column::EventId.eq(event.id))
            .filter(event_participations::Column::UserId.eq(actor.id))
            .filter(
                event_participations::Column::Status
                    .is_in(crate::models::event_participations::ACTIVE_STATUSES),
            )
            .one(&ctx.db)
            .await?
    };
    let viewer_part_pair = viewer_part
        .as_ref()
        .map(|p| (p.participation_type.as_str(), p.status.as_str()));

    if !crate::authz::policies::can_download_shared_program_slide(
        actor,
        event_status,
        now,
        event_starts_utc,
        viewer_part_pair,
        &part.status,
        sub.speaker_share_slides,
        sub.admin_share_slides_approved,
        Some(file.status.as_str()),
    ) {
        return Err(AppError::Forbidden);
    }

    let settings = AppSettings::get(ctx)?;
    let ttl_secs = settings.submission_files.download_url_ttl_seconds;

    verify_active_file_object_integrity(ctx, &file).await?;

    let presigned = ctx
        .storage
        .presign_get(Path::new(&file.object_key), Duration::from_secs(ttl_secs))
        .await
        .map_err(|e| {
            AppError::Internal(format!(
                "storage presign_get failed for shared program file_pid={}: {e}",
                file.pid
            ))
        })?;

    let ttl_i64 = i64::try_from(ttl_secs).unwrap_or(300);
    let expires_at = Utc::now() + chrono::Duration::seconds(ttl_i64);

    tracing::info!(
        file_pid = %file.pid,
        submission_pid = %sub.pid,
        event_pid = %event.pid,
        user_pid = %actor.pid,
        "shared program slide download url issued"
    );

    Ok(DownloadUrlResult {
        url: presigned.url(),
        expires_at,
    })
}

/// Probe bucket read/write and `404` vs `403` semantics (design 4.5.9).
pub async fn probe_storage(ctx: &AppContext) -> ProbeOutcome {
    let Ok(settings) = AppSettings::get(ctx) else {
        tracing::error!(check = "settings", "storage_probe_failed");
        return ProbeOutcome::Failed("settings");
    };
    let storage = match resolve_submission_storage(ctx) {
        Ok(s) => s,
        Err(err) => {
            if classify_storage_error(&err) == StorageFailureKind::Transient {
                tracing::warn!(error = %err, "storage_probe_unavailable");
                return ProbeOutcome::Unavailable;
            }
            tracing::error!(check = "read_write", error = %err, "storage_probe_failed");
            return ProbeOutcome::Failed("read_write");
        }
    };
    probe_storage_with(&storage, &settings.submission_files).await
}

async fn probe_storage_with(
    storage: &SubmissionStorage<'_>,
    sf: &SubmissionFilesSettings,
) -> ProbeOutcome {
    let sentinel = Path::new("submission-files/_probe/sentinel");
    match storage.stat_object(sentinel).await {
        Ok(_) => {}
        Err(err) => {
            if classify_storage_error(&err) == StorageFailureKind::Transient {
                tracing::warn!(error = %err, "storage_probe_unavailable");
                return ProbeOutcome::Unavailable;
            }
            if let Err(up_err) = storage.upload_bytes(sentinel, b"ok").await {
                if classify_storage_error(&up_err) == StorageFailureKind::Transient {
                    tracing::warn!(error = %up_err, "storage_probe_unavailable");
                    return ProbeOutcome::Unavailable;
                }
                tracing::error!(check = "read_write", error = %up_err, "storage_probe_failed");
                return ProbeOutcome::Failed("read_write");
            }
            if let Err(st_err) = storage.stat_object(sentinel).await {
                if classify_storage_error(&st_err) == StorageFailureKind::Transient {
                    tracing::warn!(error = %st_err, "storage_probe_unavailable");
                    return ProbeOutcome::Unavailable;
                }
                tracing::error!(check = "read_write", error = %st_err, "storage_probe_failed");
                return ProbeOutcome::Failed("read_write");
            }
        }
    }

    if sf.missing_object_reported_as_not_found {
        let absent_key = format!("submission-files/_probe/absent-{}", Uuid::new_v4());
        match storage.stat_object(Path::new(&absent_key)).await {
            Err(err) => match classify_storage_error(&err) {
                StorageFailureKind::NotFound => {}
                StorageFailureKind::Transient => {
                    tracing::warn!(error = %err, "storage_probe_unavailable");
                    return ProbeOutcome::Unavailable;
                }
                StorageFailureKind::PermissionDenied | StorageFailureKind::Other => {
                    tracing::error!(
                        check = "not_found_semantics",
                        error = %err,
                        "storage_probe_failed"
                    );
                    return ProbeOutcome::Failed("not_found_semantics");
                }
            },
            Ok(_) => {
                tracing::error!(check = "not_found_semantics", "storage_probe_failed");
                return ProbeOutcome::Failed("not_found_semantics");
            }
        }
    }

    ProbeOutcome::Ok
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;

    use async_trait::async_trait;
    use loco_rs::storage::drivers::{
        opendal_adapter::OpendalAdapter, GetResponse, ListEntry, PresignedRequest, StoreDriver,
        UploadResponse,
    };

    fn default_sf() -> SubmissionFilesSettings {
        SubmissionFilesSettings::default()
    }

    #[test]
    fn clean_filename_strips_paths_controls_bidi_and_collapses_spaces() {
        assert_eq!(
            clean_filename_segment("C:\\fakepath\\  my\u{202E}  slides\t\n.pdf  ").unwrap(),
            "my slides.pdf"
        );
        assert_eq!(
            clean_filename_segment("/tmp/dir/talk.v2.pptx").unwrap(),
            "talk.v2.pptx"
        );
        assert!(clean_filename_segment("foo\0bar.pdf").is_err());
        assert!(clean_filename_segment("dir/").is_err());
        assert!(clean_filename_segment("\u{202E}   \t").is_err());
    }

    #[test]
    fn metadata_validation_accepts_pdf_and_pptx() {
        let sf = default_sf();
        let pdf = validate_and_sanitize_metadata(
            &InitUploadInput {
                filename: "Rust  Prod.PDF".into(),
                content_type: "application/pdf".into(),
                size_bytes: 1024,
            },
            &sf,
        )
        .unwrap();
        assert_eq!(pdf.file_kind, FileKind::Pdf);
        assert_eq!(pdf.original_filename, "Rust Prod.PDF");
        assert_eq!(pdf.content_type, "application/pdf");

        let pptx = validate_and_sanitize_metadata(
            &InitUploadInput {
                filename: "slides.v1.pptx".into(),
                content_type: FileKind::Pptx.expected_content_type().into(),
                size_bytes: sf.max_size_bytes,
            },
            &sf,
        )
        .unwrap();
        assert_eq!(pptx.file_kind, FileKind::Pptx);
    }

    #[test]
    fn metadata_validation_truncates_long_filename_preserving_ext() {
        let sf = default_sf();
        let long_stem = "a".repeat(260);
        let res = validate_and_sanitize_metadata(
            &InitUploadInput {
                filename: format!("{long_stem}.pdf"),
                content_type: "application/pdf".into(),
                size_bytes: 100,
            },
            &sf,
        )
        .unwrap();
        assert_eq!(res.original_filename.chars().count(), 255);
        assert!(res.original_filename.ends_with(".pdf"));
    }

    #[test]
    fn metadata_validation_rejects_bad_extensions_mimes_and_sizes() {
        let sf = default_sf();
        for bad_name in ["deck.ppt", "deck.pptm", "deck.pdf.exe", ".pdf", "noext"] {
            let err = validate_and_sanitize_metadata(
                &InitUploadInput {
                    filename: bad_name.into(),
                    content_type: "application/pdf".into(),
                    size_bytes: 100,
                },
                &sf,
            )
            .unwrap_err();
            assert!(matches!(err, AppError::ValidationFailed(_)), "{bad_name}");
        }

        let err_ct = validate_and_sanitize_metadata(
            &InitUploadInput {
                filename: "deck.pdf".into(),
                content_type: FileKind::Pptx.expected_content_type().into(),
                size_bytes: 100,
            },
            &sf,
        )
        .unwrap_err();
        assert!(
            matches!(err_ct, AppError::ValidationFailed(v) if v["content_type"][0]["code"] == "content_type_mismatch")
        );

        for bad_size in [0, -1, sf.max_size_bytes + 1] {
            let err_sz = validate_and_sanitize_metadata(
                &InitUploadInput {
                    filename: "deck.pdf".into(),
                    content_type: "application/pdf".into(),
                    size_bytes: bad_size,
                },
                &sf,
            )
            .unwrap_err();
            assert!(
                matches!(err_sz, AppError::ValidationFailed(v) if v["size_bytes"][0]["code"] == "range"),
                "size={bad_size}"
            );
        }
    }

    #[test]
    fn magic_bytes_check_matches_pdf_and_pptx_only() {
        assert!(has_valid_magic_bytes(FileKind::Pdf, b"%PDF-1.7\n"));
        assert!(!has_valid_magic_bytes(FileKind::Pdf, b"%PDF"));
        assert!(!has_valid_magic_bytes(FileKind::Pdf, b"PK\x03\x04"));
        assert!(has_valid_magic_bytes(FileKind::Pptx, b"PK\x03\x04\x14\x00"));
        assert!(!has_valid_magic_bytes(FileKind::Pptx, b"PK\x03"));
        assert!(!has_valid_magic_bytes(FileKind::Pptx, b"%PDF-1.7"));
    }

    #[test]
    fn classify_storage_errors_per_design_4_5_9() {
        let nf = StorageError::Io(std::io::Error::from(ErrorKind::NotFound));
        assert_eq!(classify_storage_error(&nf), StorageFailureKind::NotFound);

        let pd = StorageError::Io(std::io::Error::from(ErrorKind::PermissionDenied));
        assert_eq!(
            classify_storage_error(&pd),
            StorageFailureKind::PermissionDenied
        );

        let to = StorageError::Io(std::io::Error::from(ErrorKind::TimedOut));
        assert_eq!(classify_storage_error(&to), StorageFailureKind::Transient);

        let opendal_nf = StorageError::Store(Box::new(opendal::Error::new(
            opendal::ErrorKind::NotFound,
            "missing key",
        )));
        assert_eq!(
            classify_storage_error(&opendal_nf),
            StorageFailureKind::NotFound
        );

        let opendal_pd = StorageError::Store(Box::new(opendal::Error::new(
            opendal::ErrorKind::PermissionDenied,
            "access denied",
        )));
        assert_eq!(
            classify_storage_error(&opendal_pd),
            StorageFailureKind::PermissionDenied
        );

        let opendal_rl = StorageError::Store(Box::new(opendal::Error::new(
            opendal::ErrorKind::RateLimited,
            "slow down",
        )));
        assert_eq!(
            classify_storage_error(&opendal_rl),
            StorageFailureKind::Transient
        );

        let opendal_temp = StorageError::Store(Box::new(
            opendal::Error::new(opendal::ErrorKind::Unexpected, "503 slow down").set_temporary(),
        ));
        assert_eq!(
            classify_storage_error(&opendal_temp),
            StorageFailureKind::Transient
        );

        // Bare `.set_persistent()` without `RateLimited` or a transient `source()` must NOT map
        // to `Transient`: OpenDAL's `RetryLayer` calls `.set_persistent()` on permanent HTTP 400
        // and `ConfigInvalid` (`NoSuchBucket`) failures too.
        let opendal_persistent_unexpected = StorageError::Store(Box::new(
            opendal::Error::new(opendal::ErrorKind::Unexpected, "400 or exhausted")
                .set_persistent(),
        ));
        assert_eq!(
            classify_storage_error(&opendal_persistent_unexpected),
            StorageFailureKind::Other
        );

        let opendal_persistent_rl = StorageError::Store(Box::new(
            opendal::Error::new(opendal::ErrorKind::RateLimited, "429 persisted").set_persistent(),
        ));
        assert_eq!(
            classify_storage_error(&opendal_persistent_rl),
            StorageFailureKind::Transient
        );

        let opendal_persistent_io_temp = StorageError::Store(Box::new(
            opendal::Error::new(opendal::ErrorKind::Unexpected, "connect failed")
                .set_source(std::io::Error::new(ErrorKind::ConnectionRefused, "refused"))
                .set_persistent(),
        ));
        assert_eq!(
            classify_storage_error(&opendal_persistent_io_temp),
            StorageFailureKind::Transient
        );

        let opendal_perm_unexpected = StorageError::Store(Box::new(opendal::Error::new(
            opendal::ErrorKind::Unexpected,
            "permanent malformed response",
        )));
        assert_eq!(
            classify_storage_error(&opendal_perm_unexpected),
            StorageFailureKind::Other
        );

        let opendal_cfg_invalid = StorageError::Store(Box::new(
            opendal::Error::new(opendal::ErrorKind::ConfigInvalid, "NoSuchBucket").set_persistent(),
        ));
        assert_eq!(
            classify_storage_error(&opendal_cfg_invalid),
            StorageFailureKind::Other
        );

        let opendal_cond_not_match = StorageError::Store(Box::new(
            opendal::Error::new(opendal::ErrorKind::ConditionNotMatch, "412 precond")
                .set_persistent(),
        ));
        assert_eq!(
            classify_storage_error(&opendal_cond_not_match),
            StorageFailureKind::Other
        );

        let stream_wrapped_pd: StorageError = std::io::Error::other(opendal::Error::new(
            opendal::ErrorKind::PermissionDenied,
            "wrapped in io::Error",
        ))
        .into();
        assert_eq!(
            classify_storage_error(&stream_wrapped_pd),
            StorageFailureKind::PermissionDenied
        );

        let double_wrapped_rate_limited: StorageError =
            std::io::Error::other(std::io::Error::other(opendal::Error::new(
                opendal::ErrorKind::RateLimited,
                "doubly wrapped in io::Error",
            )))
            .into();
        assert_eq!(
            classify_storage_error(&double_wrapped_rate_limited),
            StorageFailureKind::Transient
        );

        let any_wrapped_temp = StorageError::Any(Box::new(
            opendal::Error::new(opendal::ErrorKind::Unexpected, "transient").set_temporary(),
        ));
        assert_eq!(
            classify_storage_error(&any_wrapped_temp),
            StorageFailureKind::Transient
        );
    }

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

    struct MockDriver {
        objects: Mutex<HashMap<String, Bytes>>,
    }

    #[async_trait]
    impl StoreDriver for MockDriver {
        async fn upload(
            &self,
            path: &Path,
            content: &Bytes,
        ) -> loco_rs::storage::StorageResult<UploadResponse> {
            self.objects
                .lock()
                .unwrap()
                .insert(path.to_string_lossy().replace('\\', "/"), content.clone());
            Ok(UploadResponse::new(None, None))
        }

        async fn get(&self, path: &Path) -> loco_rs::storage::StorageResult<GetResponse> {
            let key = path.to_string_lossy().replace('\\', "/");
            let data = self
                .objects
                .lock()
                .unwrap()
                .get(&key)
                .cloned()
                .ok_or_else(|| StorageError::Io(std::io::Error::from(ErrorKind::NotFound)))?;
            Ok(GetResponse::from_bytes(data))
        }

        async fn delete(&self, path: &Path) -> loco_rs::storage::StorageResult<()> {
            let key = path.to_string_lossy().replace('\\', "/");
            self.objects.lock().unwrap().remove(&key);
            Ok(())
        }

        async fn rename(&self, _from: &Path, _to: &Path) -> loco_rs::storage::StorageResult<()> {
            unreachable!()
        }

        async fn copy(&self, _from: &Path, _to: &Path) -> loco_rs::storage::StorageResult<()> {
            unreachable!()
        }

        async fn exists(&self, path: &Path) -> loco_rs::storage::StorageResult<bool> {
            let key = path.to_string_lossy().replace('\\', "/");
            Ok(self.objects.lock().unwrap().contains_key(&key))
        }

        async fn list(
            &self,
            _path: &Path,
            _recursive: bool,
        ) -> loco_rs::storage::StorageResult<Vec<ListEntry>> {
            Ok(Vec::new())
        }

        async fn stat(&self, path: &Path) -> loco_rs::storage::StorageResult<ListEntry> {
            let key = path.to_string_lossy().replace('\\', "/");
            let bytes = self
                .objects
                .lock()
                .unwrap()
                .get(&key)
                .cloned()
                .ok_or_else(|| StorageError::Io(std::io::Error::from(ErrorKind::NotFound)))?;
            let len = bytes.len() as u64;
            let etag = hex::encode(Sha256::digest(&bytes));
            Ok(ListEntry::new(key, false, Some(len), None, Some(etag)))
        }

        async fn presign_get(
            &self,
            path: &Path,
            _expire: Duration,
        ) -> loco_rs::storage::StorageResult<PresignedRequest> {
            let key = path.to_string_lossy().replace('\\', "/");
            let uri: axum::http::Uri = format!("https://storage.example.test/{key}")
                .parse()
                .unwrap();
            Ok(PresignedRequest::new(
                axum::http::Method::GET,
                uri,
                axum::http::HeaderMap::new(),
            ))
        }

        async fn presign_put(
            &self,
            path: &Path,
            _expire: Duration,
            opts: PresignPutOptions,
        ) -> loco_rs::storage::StorageResult<PresignedRequest> {
            let key = path.to_string_lossy().replace('\\', "/");
            let uri: axum::http::Uri = format!("https://storage.example.test/{key}")
                .parse()
                .unwrap();
            let mut headers = axum::http::HeaderMap::new();
            if let Some(ct) = &opts.content_type {
                headers.insert(
                    axum::http::header::CONTENT_TYPE,
                    axum::http::HeaderValue::from_str(ct).unwrap(),
                );
            }
            Ok(PresignedRequest::new(axum::http::Method::PUT, uri, headers))
        }
    }

    #[tokio::test]
    async fn read_magic_prefix_reads_only_first_bytes_from_stream() {
        let driver = MockDriver {
            objects: Mutex::new(HashMap::from([(
                "submission-files/test".to_string(),
                Bytes::from_static(b"%PDF-1.7-rest-of-payload"),
            )])),
        };
        let storage = Storage::single(Box::new(driver));
        let stream = storage
            .download_stream(Path::new("submission-files/test"))
            .await
            .unwrap();
        let prefix = read_magic_prefix(stream, MAX_MAGIC_BYTES).await.unwrap();
        assert_eq!(prefix, b"%PDF-");
    }

    async fn spawn_mock_s3_server() -> (String, tokio::task::JoinHandle<()>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock s3");
        let endpoint = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());

        let handle = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                tokio::spawn(async move {
                    let mut buf = Vec::with_capacity(4096);
                    let mut chunk = [0_u8; 1024];
                    let header_end = loop {
                        let Ok(n) = stream.read(&mut chunk).await else {
                            return;
                        };
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            break pos + 4;
                        }
                        if buf.len() > 32 * 1024 {
                            return;
                        }
                    };
                    let (method, path, content_length) = {
                        let head = String::from_utf8_lossy(&buf[..header_end]);
                        let mut lines = head.lines();
                        let req_line = lines.next().unwrap_or("");
                        let mut parts = req_line.split_whitespace();
                        let method = parts.next().unwrap_or("GET").to_string();
                        let path = parts.next().unwrap_or("/").to_string();
                        let content_length: usize = lines
                            .find_map(|line| {
                                let (k, v) = line.split_once(':')?;
                                k.trim()
                                    .eq_ignore_ascii_case("content-length")
                                    .then(|| v.trim().parse().ok())
                                    .flatten()
                            })
                            .unwrap_or(0);
                        (method, path, content_length)
                    };
                    while buf.len() < header_end + content_length {
                        let Ok(n) = stream.read(&mut chunk).await else {
                            return;
                        };
                        if n == 0 {
                            break;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                    }

                    let (status, extra_headers, body): (&str, &str, &[u8]) = if path
                        .contains("nosuchbucket")
                    {
                        (
                            "404 Not Found",
                            "Content-Type: application/xml\r\n",
                            br#"<?xml version="1.0" encoding="UTF-8"?><Error><Code>NoSuchBucket</Code><Message>bucket missing</Message></Error>"#,
                        )
                    } else if path.contains("bad400") {
                        (
                            "400 Bad Request",
                            "Content-Type: application/xml\r\n",
                            br#"<?xml version="1.0" encoding="UTF-8"?><Error><Code>InvalidArgument</Code><Message>bad arg</Message></Error>"#,
                        )
                    } else if path.contains("precond412") {
                        ("412 Precondition Failed", "", b"")
                    } else if path.contains("missing404") {
                        (
                            "404 Not Found",
                            "Content-Type: application/xml\r\n",
                            br#"<?xml version="1.0" encoding="UTF-8"?><Error><Code>NoSuchKey</Code><Message>missing</Message></Error>"#,
                        )
                    } else if path.contains("denied403") {
                        (
                            "403 Forbidden",
                            "Content-Type: application/xml\r\n",
                            br#"<?xml version="1.0" encoding="UTF-8"?><Error><Code>AccessDenied</Code><Message>denied</Message></Error>"#,
                        )
                    } else if path.contains("ratelimit429") {
                        (
                            "429 Too Many Requests",
                            "Content-Type: application/xml\r\n",
                            br#"<?xml version="1.0" encoding="UTF-8"?><Error><Code>TooManyRequests</Code><Message>slow down</Message></Error>"#,
                        )
                    } else if path.contains("unavail503") {
                        (
                            "503 Service Unavailable",
                            "Content-Type: application/xml\r\n",
                            br#"<?xml version="1.0" encoding="UTF-8"?><Error><Code>ServiceUnavailable</Code><Message>busy</Message></Error>"#,
                        )
                    } else if path.contains("okpdf") {
                        if method == "HEAD" {
                            (
                                "200 OK",
                                "Content-Length: 9\r\nETag: \"0123456789abcdef0123456789abcdef\"\r\n",
                                b"",
                            )
                        } else {
                            (
                                "206 Partial Content",
                                "Content-Range: bytes 0-4/9\r\n",
                                b"%PDF-",
                            )
                        }
                    } else if path.contains("sentinel") && path.contains("bucket-missing") {
                        (
                            "404 Not Found",
                            "Content-Type: application/xml\r\n",
                            br#"<?xml version="1.0" encoding="UTF-8"?><Error><Code>NoSuchBucket</Code><Message>bucket missing</Message></Error>"#,
                        )
                    } else if path.contains("sentinel") && path.contains("bucket-bad400") {
                        ("400 Bad Request", "", b"")
                    } else if path.contains("sentinel") && path.contains("bucket-503") {
                        (
                            "503 Service Unavailable",
                            "Content-Type: application/xml\r\n",
                            br#"<?xml version="1.0" encoding="UTF-8"?><Error><Code>ServiceUnavailable</Code><Message>busy</Message></Error>"#,
                        )
                    } else if path.contains("sentinel") && path.contains("bucket-429") {
                        (
                            "429 Too Many Requests",
                            "Content-Type: application/xml\r\n",
                            br#"<?xml version="1.0" encoding="UTF-8"?><Error><Code>TooManyRequests</Code><Message>slow</Message></Error>"#,
                        )
                    } else {
                        ("404 Not Found", "", b"")
                    };

                    let header = if method == "HEAD" {
                        if extra_headers.contains("Content-Length:") {
                            format!("HTTP/1.1 {status}\r\n{extra_headers}Connection: close\r\n\r\n")
                        } else {
                            format!(
                                "HTTP/1.1 {status}\r\n{extra_headers}Content-Length: 0\r\nConnection: close\r\n\r\n"
                            )
                        }
                    } else {
                        format!(
                            "HTTP/1.1 {status}\r\n{extra_headers}Content-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        )
                    };
                    let _ = stream.write_all(header.as_bytes()).await;
                    if method != "HEAD" && !body.is_empty() {
                        let _ = stream.write_all(body).await;
                    }
                    let _ = stream.flush().await;
                });
            }
        });

        (endpoint, handle)
    }

    fn mock_s3_config(bucket: &str, endpoint: &str) -> loco_rs::config::AwsStorageConfig {
        loco_rs::config::AwsStorageConfig {
            bucket: bucket.to_string(),
            region: "us-east-1".to_string(),
            endpoint: Some(endpoint.to_string()),
            access_key_id: Some("test-ak".to_string()),
            secret_access_key: Some("test-sk".to_string()),
            session_token: None,
        }
    }

    #[tokio::test]
    async fn retry_layer_wrapped_opendal_adapter_and_raw_s3_classification() {
        let (endpoint, server_handle) = spawn_mock_s3_server().await;

        let closed_listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind ephemeral closed port");
        let closed_endpoint = format!(
            "http://127.0.0.1:{}",
            closed_listener.local_addr().unwrap().port()
        );
        drop(closed_listener);

        let adapter_cfg = mock_s3_config("bucket-ok", &endpoint);
        let adapter = Storage::single(Box::new(OpendalAdapter::new(
            build_raw_s3_operator(&adapter_cfg).expect("build s3 operator for adapter"),
        )));

        // Non-retryable errors through Loco's `OpendalAdapter` (`RetryLayer` calls `.set_persistent()`
        // even on `ConfigInvalid` / `400` / `412`) must remain `StorageFailureKind::Other` (0 retries).
        // `download_stream` is lazy in `OpendalAdapter`, so pull from the stream to trigger the GET.
        let nosuchbucket_err = match adapter.download_stream(Path::new("nosuchbucket")).await {
            Err(err) => err,
            Ok(stream) => read_magic_prefix(stream, 8)
                .await
                .expect_err("NoSuchBucket error when reading stream"),
        };
        assert_eq!(
            classify_storage_error(&nosuchbucket_err),
            StorageFailureKind::Other,
            "NoSuchBucket/ConfigInvalid under RetryLayer must stay Other: {nosuchbucket_err}"
        );

        let bad400_err = adapter
            .stat(Path::new("bad400"))
            .await
            .expect_err("400 error");
        assert_eq!(
            classify_storage_error(&bad400_err),
            StorageFailureKind::Other,
            "HTTP 400 under RetryLayer must stay Other: {bad400_err}"
        );

        let precond_err = adapter
            .stat(Path::new("precond412"))
            .await
            .expect_err("412 error");
        assert_eq!(
            classify_storage_error(&precond_err),
            StorageFailureKind::Other,
            "ConditionNotMatch under RetryLayer must stay Other: {precond_err}"
        );

        let nf_err = adapter
            .stat(Path::new("missing404"))
            .await
            .expect_err("404 error");
        assert_eq!(
            classify_storage_error(&nf_err),
            StorageFailureKind::NotFound
        );

        let pd_err = adapter
            .stat(Path::new("denied403"))
            .await
            .expect_err("403 error");
        assert_eq!(
            classify_storage_error(&pd_err),
            StorageFailureKind::PermissionDenied
        );

        // RateLimited + TCP connect-refused transient errors through `OpendalAdapter` (`RetryLayer`)
        // run concurrently so backoff retries do not serialize test time.
        let closed_cfg = mock_s3_config("bucket-ok", &closed_endpoint);
        let closed_adapter = Storage::single(Box::new(OpendalAdapter::new(
            build_raw_s3_operator(&closed_cfg).expect("build closed s3 operator"),
        )));
        let (rl_res, conn_res) = tokio::join!(
            adapter.stat(Path::new("ratelimit429")),
            closed_adapter.stat(Path::new("any"))
        );
        let rl_err = rl_res.expect_err("429 RateLimited error");
        assert_eq!(
            classify_storage_error(&rl_err),
            StorageFailureKind::Transient,
            "RateLimited under RetryLayer must map to Transient: {rl_err}"
        );
        let conn_err = conn_res.expect_err("connection refused error");
        assert_eq!(
            classify_storage_error(&conn_err),
            StorageFailureKind::Transient,
            "TCP connection refused under RetryLayer must map to Transient: {conn_err}"
        );

        // Raw S3 `Operator` (`SubmissionStorage::RawS3`) preserves `is_temporary()` for HTTP 503
        // as well as 429 while keeping `NoSuchBucket` and HTTP 400 as `Failed("read_write")`.
        let sf = default_sf();
        let raw_ok = SubmissionStorage::RawS3(build_raw_s3_operator(&adapter_cfg).unwrap());
        let unavail_err = raw_ok
            .stat_object(Path::new("unavail503"))
            .await
            .unwrap_err();
        assert_eq!(
            classify_storage_error(&unavail_err),
            StorageFailureKind::Transient
        );
        assert_eq!(
            raw_ok.stat_object(Path::new("okpdf")).await.unwrap(),
            ObjectStat {
                content_length: Some(9),
                etag: Some("0123456789abcdef0123456789abcdef".to_string()),
            }
        );
        assert_eq!(
            raw_ok
                .read_magic_prefix(Path::new("okpdf"), 9, MAX_MAGIC_BYTES)
                .await
                .unwrap(),
            b"%PDF-"
        );

        let raw_503 = SubmissionStorage::RawS3(
            build_raw_s3_operator(&mock_s3_config("bucket-503", &endpoint)).unwrap(),
        );
        assert_eq!(
            probe_storage_with(&raw_503, &sf).await,
            ProbeOutcome::Unavailable
        );

        let raw_429 = SubmissionStorage::RawS3(
            build_raw_s3_operator(&mock_s3_config("bucket-429", &endpoint)).unwrap(),
        );
        assert_eq!(
            probe_storage_with(&raw_429, &sf).await,
            ProbeOutcome::Unavailable
        );

        let raw_missing_bucket = SubmissionStorage::RawS3(
            build_raw_s3_operator(&mock_s3_config("bucket-missing", &endpoint)).unwrap(),
        );
        assert_eq!(
            probe_storage_with(&raw_missing_bucket, &sf).await,
            ProbeOutcome::Failed("read_write")
        );

        let raw_bad400 = SubmissionStorage::RawS3(
            build_raw_s3_operator(&mock_s3_config("bucket-bad400", &endpoint)).unwrap(),
        );
        assert_eq!(
            probe_storage_with(&raw_bad400, &sf).await,
            ProbeOutcome::Failed("read_write")
        );

        server_handle.abort();
    }

    #[tokio::test]
    async fn v26_integrity_check_detects_tampering_and_accepts_matching_and_legacy() {
        let driver = MockDriver {
            objects: Mutex::new(HashMap::new()),
        };
        let payload = Bytes::from_static(b"%PDF-1.7\ncontents");
        let expected_etag = hex::encode(Sha256::digest(&payload));
        let key = "submission-files/00000000-0000-4000-8000-000000000001".to_string();
        driver
            .objects
            .lock()
            .unwrap()
            .insert(key.clone(), payload.clone());

        let storage = Storage::single(Box::new(driver));
        let sub_storage = SubmissionStorage::Loco(&storage);
        let sf = default_sf();
        let now_fixed = Utc::now().fixed_offset();

        let make_row =
            |size_bytes: Option<i64>, etag: Option<String>| speaker_submission_files::Model {
                id: 1,
                pid: Uuid::new_v4(),
                submission_id: 10,
                uploaded_by: 20,
                object_key: key.clone(),
                original_filename: "slides.pdf".to_string(),
                file_kind: "pdf".to_string(),
                content_type: "application/pdf".to_string(),
                declared_size_bytes: payload.len() as i64,
                size_bytes,
                etag,
                status: "active".to_string(),
                upload_expires_at: now_fixed,
                completed_at: Some(now_fixed),
                ended_at: None,
                rejection_reason: None,
                object_deleted_at: None,
                created_at: now_fixed,
                updated_at: now_fixed,
            };

        // Matching size and pinned ETag passes cleanly
        let row_ok = make_row(Some(payload.len() as i64), Some(expected_etag.clone()));
        assert_eq!(
            verify_object_against_row(&sub_storage, &row_ok, &sf, "stat_download")
                .await
                .unwrap(),
            ObjectIntegrityCheck::Match {
                etag: Some(expected_etag.clone()),
            }
        );

        // Legacy active row without ETag passes size check and yields observed ETag for backfill
        let row_legacy = make_row(Some(payload.len() as i64), None);
        assert_eq!(
            verify_object_against_row(&sub_storage, &row_legacy, &sf, "stat_download")
                .await
                .unwrap(),
            ObjectIntegrityCheck::Match {
                etag: Some(expected_etag.clone()),
            }
        );

        // ETag mismatch with identical byte length is rejected
        let row_bad_etag = make_row(
            Some(payload.len() as i64),
            Some("deadbeefdeadbeefdeadbeefdeadbeef".to_string()),
        );
        assert!(matches!(
            verify_object_against_row(&sub_storage, &row_bad_etag, &sf, "stat_download")
                .await
                .unwrap(),
            ObjectIntegrityCheck::Mismatch {
                reason: "etag_mismatch",
                ..
            }
        ));

        // Size mismatch is rejected
        let row_bad_size = make_row(Some((payload.len() + 5) as i64), Some(expected_etag));
        assert!(matches!(
            verify_object_against_row(&sub_storage, &row_bad_size, &sf, "stat_download")
                .await
                .unwrap(),
            ObjectIntegrityCheck::Mismatch {
                reason: "size_mismatch",
                ..
            }
        ));

        // Missing object is rejected
        let mut row_missing = make_row(Some(payload.len() as i64), None);
        row_missing.object_key = "submission-files/does-not-exist".to_string();
        assert!(matches!(
            verify_object_against_row(&sub_storage, &row_missing, &sf, "stat_download")
                .await
                .unwrap(),
            ObjectIntegrityCheck::Mismatch {
                reason: "object_missing",
                ..
            }
        ));
    }
}
