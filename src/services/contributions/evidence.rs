//! Evidence files of contribution operations (ADR-057; design 4.7 "Upload", 4.9, 5.2, 5.3;
//! plan R3-2 and R3-5).
//!
//! - **Upload** (`POST /api/v1/admin/contributions/evidence`, capability `manage`, no step-up):
//!   one multipart part named `file`; a PDF is kept as uploaded after its `%PDF-` magic check,
//!   a PNG, JPEG or WebP is decoded with the event-photo limits and re-encoded to one WebP whose
//!   longest side is at most 1,920 px. R3-2 order: normalize in memory, insert and commit the
//!   `pending` row, then put the object outside any transaction. A failed put marks the row
//!   `expired` (best effort) and answers 503, so an object never exists without a row from a
//!   failed upload.
//! - **Download** (`GET /evidence/{evidence_id}`, capability `view`): the bytes as an attachment
//!   with `nosniff` and `private, no-store`.
//! - **Cleanup** (`contribution_evidence_cleanup`): the default mode claims expired `pending` rows
//!   in one short statement (`FOR UPDATE SKIP LOCKED`, R3-5) and deletes their objects after the
//!   commit; `mode:inventory` lists `contribution-evidence/`, deletes the objects of `expired`
//!   rows and only logs rowless objects (quarantined for restore reconciliation, R3-2).

use std::{
    collections::HashMap,
    path::Path,
    time::{Duration, Instant},
};

use axum::{body::Bytes, extract::Request};
use chrono::Utc;
use loco_rs::{
    app::AppContext,
    config::StorageConfig,
    storage::{drivers::ListEntry, Storage, StorageError, StorageResult},
};
use sea_orm::{ConnectionTrait, DbBackend, Statement, Value};
use sha2::{Digest, Sha256};
use tokio::time::timeout;
use uuid::Uuid;

use crate::{
    errors::AppError,
    models::{_entities::users, speaker_submission_files::FileKind},
    services::{
        avatar_codec::{
            normalize_image, parse_declared_mime, read_single_upload_part, ImageDecodeSpec,
            MultipartAvatarPayload,
        },
        contributions::access::{self, Capability},
        submission_files::{
            build_raw_s3_operator, classify_storage_error, clean_filename_segment,
            has_valid_magic_bytes, StorageFailureKind,
        },
    },
    settings::{AppSettings, CONTRIBUTION_EVIDENCE_OBJECT_PREFIX},
    views::{common::rfc3339, contributions::AdminContributionEvidenceUploadView},
};

/// Route body limit of the upload: `evidence_max_bytes` (10 MiB) plus 64 KiB of multipart
/// overhead, in Loco and nginx alike.
pub const EVIDENCE_MAX_BODY_BYTES: usize = 10_551_296;
/// Longest side of a re-encoded evidence image.
pub const EVIDENCE_IMAGE_MAX_DIMENSION: u32 = 1_920;
const PDF: &str = "application/pdf";
const WEBP: &str = "image/webp";
const ACCEPTED_TYPES: [&str; 4] = [PDF, "image/png", "image/jpeg", WEBP];
/// Rows claimed per pending-sweep statement (R3-5).
const CLAIM_BATCH: i64 = 200;
/// Unindexed objects at least this old are reported as eligible for manual removal.
const ORPHAN_QUARANTINE_HOURS: i64 = 24;
const MAX_FILENAME_CHARS: usize = 255;

/// The object key of an evidence pid: `contribution-evidence/{pid}`.
#[must_use]
pub fn object_key(pid: Uuid) -> String {
    format!("{CONTRIBUTION_EVIDENCE_OBJECT_PREFIX}{pid}")
}

// ---------------------------------------------------------------------------------------------
// Storage
// ---------------------------------------------------------------------------------------------

/// The raw S3 operator for `Aws` (no automatic retry of a PUT, exact error kinds, the pattern of
/// the avatar and photo stores), otherwise the Loco storage.
enum EvidenceStorage<'a> {
    RawS3(opendal::Operator),
    Loco(&'a Storage),
}

impl<'a> EvidenceStorage<'a> {
    fn resolve(ctx: &'a AppContext) -> Result<Self, AppError> {
        match &ctx.config.storage {
            StorageConfig::Aws(cfg) => build_raw_s3_operator(cfg)
                .map(Self::RawS3)
                .map_err(|e| AppError::ServiceUnavailable(format!("storage init failed: {e}"))),
            _ => Ok(Self::Loco(&ctx.storage)),
        }
    }

    async fn put(&self, key: &str, bytes: Vec<u8>, content_type: &str) -> StorageResult<()> {
        match self {
            Self::RawS3(op) => {
                op.write_with(key, bytes).content_type(content_type).await?;
                Ok(())
            }
            Self::Loco(storage) => storage.upload(Path::new(key), &Bytes::from(bytes)).await,
        }
    }

    async fn get(&self, key: &str) -> StorageResult<Bytes> {
        match self {
            Self::RawS3(op) => Ok(op.read(key).await?.to_bytes()),
            Self::Loco(storage) => storage
                .download::<Vec<u8>>(Path::new(key))
                .await
                .map(Bytes::from),
        }
    }

    async fn exists(&self, key: &str) -> StorageResult<bool> {
        match self {
            Self::RawS3(op) => match op.stat(key).await {
                Ok(_) => Ok(true),
                Err(err) if err.kind() == opendal::ErrorKind::NotFound => Ok(false),
                Err(err) => Err(err.into()),
            },
            Self::Loco(storage) => storage.exists(Path::new(key)).await,
        }
    }

    /// Delete one object; a missing object counts as deleted.
    async fn delete(&self, key: &str) -> StorageResult<()> {
        let result = match self {
            Self::RawS3(op) => op.delete(key).await.map_err(StorageError::from),
            Self::Loco(storage) => storage.delete(Path::new(key)).await,
        };
        match result {
            Err(err) if classify_storage_error(&err) == StorageFailureKind::NotFound => Ok(()),
            other => other,
        }
    }

    async fn list(&self) -> StorageResult<Vec<ListEntry>> {
        match self {
            Self::RawS3(op) => {
                let entries = op
                    .list_with(CONTRIBUTION_EVIDENCE_OBJECT_PREFIX)
                    .recursive(true)
                    .await?;
                Ok(entries
                    .into_iter()
                    .map(|entry| {
                        let (path, meta) = entry.into_parts();
                        ListEntry::new(
                            path,
                            meta.is_dir(),
                            Some(meta.content_length()),
                            meta.last_modified().map(|ts| {
                                chrono::DateTime::<Utc>::from(std::time::SystemTime::from(ts))
                            }),
                            meta.etag().map(ToOwned::to_owned),
                        )
                    })
                    .collect())
            }
            Self::Loco(storage) => {
                storage
                    .list(Path::new(CONTRIBUTION_EVIDENCE_OBJECT_PREFIX), true)
                    .await
            }
        }
    }
}

fn storage_timeout(settings: &AppSettings) -> Duration {
    Duration::from_secs(settings.event_photos.storage_timeout_seconds)
}

async fn timed<T>(
    dur: Duration,
    fut: impl std::future::Future<Output = StorageResult<T>>,
) -> StorageResult<T> {
    timeout(dur, fut).await.unwrap_or_else(|_| {
        Err(StorageError::Io(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            "storage operation timed out",
        )))
    })
}

fn storage_error_kind(err: &StorageError) -> &'static str {
    match classify_storage_error(err) {
        StorageFailureKind::NotFound => "not_found",
        StorageFailureKind::PermissionDenied => "permission_denied",
        StorageFailureKind::Transient => "transient",
        StorageFailureKind::Other => "other",
    }
}

// ---------------------------------------------------------------------------------------------
// Upload
// ---------------------------------------------------------------------------------------------

/// A file validated and normalized in memory, ready to be stored.
struct PreparedFile {
    bytes: Vec<u8>,
    content_type: &'static str,
    sha256: String,
    original_filename: Option<String>,
}

fn invalid_content(message: &str) -> AppError {
    AppError::validation("file", "invalid_content", message)
}

/// The stored display name: sanitized, the extension of an image rewritten to `.webp`, at most
/// 255 characters. A name that sanitizes to nothing is dropped.
fn display_filename(raw: Option<&str>, is_image: bool) -> Option<String> {
    let cleaned = clean_filename_segment(raw?).ok()?;
    let name = if is_image {
        let stem = cleaned
            .rsplit_once('.')
            .map_or(cleaned.as_str(), |(stem, _)| stem);
        let stem = if stem.is_empty() { "evidence" } else { stem };
        let stem: String = stem.chars().take(MAX_FILENAME_CHARS - 5).collect();
        format!("{stem}.webp")
    } else {
        cleaned.chars().take(MAX_FILENAME_CHARS).collect()
    };
    Some(name)
}

async fn prepare(
    settings: &AppSettings,
    req: Request,
    ctx: &AppContext,
) -> Result<PreparedFile, AppError> {
    let max_bytes =
        usize::try_from(settings.contributions.evidence_max_bytes).unwrap_or(usize::MAX);
    let part = read_single_upload_part(req, ctx, max_bytes, &ACCEPTED_TYPES)
        .await
        .map_err(|err| match err {
            AppError::PayloadTooLarge => AppError::ContributionEvidencePayloadTooLarge,
            other => other,
        })?;
    if part.bytes.is_empty() {
        return Err(invalid_content("The file is empty."));
    }

    if part.content_type == PDF {
        if !has_valid_magic_bytes(FileKind::Pdf, &part.bytes) {
            tracing::info!("contribution evidence upload rejected: not a PDF");
            return Err(invalid_content("The file is not a valid PDF document."));
        }
        let sha256 = hex::encode(Sha256::digest(&part.bytes));
        return Ok(PreparedFile {
            original_filename: display_filename(part.filename.as_deref(), false),
            bytes: part.bytes,
            content_type: PDF,
            sha256,
        });
    }

    let declared_mime = parse_declared_mime(Some(part.content_type))?;
    let photos = &settings.event_photos;
    let mut spec = ImageDecodeSpec::from_event_photos(photos);
    spec.output_max_width = EVIDENCE_IMAGE_MAX_DIMENSION;
    spec.output_max_height = EVIDENCE_IMAGE_MAX_DIMENSION;
    spec.max_output_bytes = max_bytes;
    let deadline = Instant::now() + Duration::from_millis(photos.handler_budget_ms);
    let original_filename = display_filename(part.filename.as_deref(), true);
    let normalized = normalize_image(
        MultipartAvatarPayload {
            declared_mime,
            bytes: part.bytes,
        },
        &spec,
        photos.decode_concurrency,
        deadline,
    )
    .await
    .inspect_err(|err| {
        if !matches!(err, AppError::ServiceUnavailable(_)) {
            tracing::info!(error = %err, "contribution evidence image rejected");
        }
    })?;
    Ok(PreparedFile {
        bytes: normalized.bytes,
        content_type: WEBP,
        sha256: normalized.sha256,
        original_filename,
    })
}

/// `POST /api/v1/admin/contributions/evidence`: store one pending evidence file of `actor`.
///
/// # Errors
/// `403 contribution_capability_required` without `manage`; `413
/// contribution_evidence_payload_too_large`; `415`; `400 file invalid_content` (or the image
/// decoder's field errors); `503` on decode saturation or a failed put (the row is then
/// `expired`).
pub async fn upload(
    ctx: &AppContext,
    actor: &users::Model,
    req: Request,
) -> Result<AdminContributionEvidenceUploadView, AppError> {
    access::require_capability(&ctx.db, actor.id, Capability::Manage).await?;
    let settings = AppSettings::get(ctx).map_err(|e| AppError::Internal(e.to_string()))?;
    let file = prepare(&settings, req, ctx).await?;

    let pid = Uuid::new_v4();
    let key = object_key(pid);
    let size_bytes = i64::try_from(file.bytes.len()).unwrap_or(i64::MAX);
    // R3-2: the row is committed before the object exists.
    let row = ctx
        .db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "INSERT INTO contribution_evidence (pid, uploaded_by, evidence_type, object_key,
                 original_filename, content_type, size_bytes, sha256, status, expires_at)
             VALUES ($1, $2, 'file', $3, $4, $5, $6, $7, 'pending',
                     now() + make_interval(mins => $8::int))
             RETURNING id, created_at, expires_at",
            [
                pid.into(),
                actor.id.into(),
                key.clone().into(),
                file.original_filename.clone().into(),
                file.content_type.into(),
                size_bytes.into(),
                file.sha256.clone().into(),
                Value::from(
                    i32::try_from(settings.contributions.evidence_pending_minutes)
                        .unwrap_or(i32::MAX),
                ),
            ],
        ))
        .await?
        .ok_or_else(|| AppError::Internal("evidence insert returned no row".into()))?;
    let id: i64 = row.try_get("", "id")?;
    let created_at: chrono::DateTime<chrono::FixedOffset> = row.try_get("", "created_at")?;
    let expires_at: chrono::DateTime<chrono::FixedOffset> = row.try_get("", "expires_at")?;

    let storage = EvidenceStorage::resolve(ctx)?;
    if let Err(err) = timed(
        storage_timeout(&settings),
        storage.put(&key, file.bytes, file.content_type),
    )
    .await
    {
        tracing::error!(
            evidence_pid = %pid,
            storage_error_kind = storage_error_kind(&err),
            error = %err,
            "contribution evidence put failed"
        );
        if let Err(db_err) = ctx
            .db
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "UPDATE contribution_evidence SET status = 'expired'
                  WHERE id = $1 AND status = 'pending'",
                [id.into()],
            ))
            .await
        {
            tracing::warn!(evidence_pid = %pid, error = %db_err, "could not expire the evidence row of a failed put");
        }
        return Err(AppError::ServiceUnavailable(
            "evidence storage is unavailable".into(),
        ));
    }

    tracing::info!(evidence_pid = %pid, actor_pid = %actor.pid, size_bytes, "contribution evidence uploaded");
    Ok(AdminContributionEvidenceUploadView {
        id: pid,
        evidence_type: "file".to_string(),
        original_filename: file.original_filename,
        content_type: file.content_type.to_string(),
        size_bytes,
        sha256: file.sha256,
        status: "pending".to_string(),
        expires_at: rfc3339(expires_at),
        created_at: rfc3339(created_at),
    })
}

/// R3-5 pre-transaction check: every pending file named by an operation has its object. A
/// missing object answers `404 evidence_not_found` and writes nothing.
///
/// # Errors
/// `404 evidence_not_found` when an object is missing; `503` on a storage error.
pub async fn ensure_objects_exist(ctx: &AppContext, pids: &[Uuid]) -> Result<(), AppError> {
    if pids.is_empty() {
        return Ok(());
    }
    let rows = ctx
        .db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT pid, object_key FROM contribution_evidence
              WHERE pid = ANY($1::uuid[]) AND object_key IS NOT NULL ORDER BY id",
            [Value::from(pids.to_vec())],
        ))
        .await?;
    let settings = AppSettings::get(ctx).map_err(|e| AppError::Internal(e.to_string()))?;
    let storage = EvidenceStorage::resolve(ctx)?;
    for row in rows {
        let pid: Uuid = row.try_get("", "pid")?;
        let key: String = row.try_get("", "object_key")?;
        match timed(storage_timeout(&settings), storage.exists(&key)).await {
            Ok(true) => {}
            Ok(false) => {
                tracing::warn!(evidence_pid = %pid, "contribution evidence object missing while attaching");
                return Err(AppError::EvidenceNotFound);
            }
            Err(err) => {
                tracing::warn!(
                    evidence_pid = %pid,
                    storage_error_kind = storage_error_kind(&err),
                    error = %err,
                    "contribution evidence stat failed"
                );
                return Err(AppError::ServiceUnavailable(
                    "evidence storage is unavailable".into(),
                ));
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Download
// ---------------------------------------------------------------------------------------------

/// One evidence file read for download.
#[derive(Debug)]
pub struct EvidenceDownload {
    pub pid: Uuid,
    pub bytes: Bytes,
    pub content_type: String,
    pub original_filename: Option<String>,
}

impl EvidenceDownload {
    /// `attachment` with an ASCII `filename` (`evidence-{pid}.{ext}`) and, when a display name
    /// is stored, its RFC 5987 `filename*` form.
    #[must_use]
    pub fn content_disposition(&self) -> String {
        let ext = if self.content_type == PDF {
            "pdf"
        } else {
            "webp"
        };
        let mut value = format!("attachment; filename=\"evidence-{}.{ext}\"", self.pid);
        if let Some(name) = &self.original_filename {
            value.push_str("; filename*=UTF-8''");
            value.push_str(&rfc5987_encode(name));
        }
        value
    }
}

fn rfc5987_encode(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for byte in raw.bytes() {
        if byte.is_ascii_alphanumeric() || b"!#$&+-.^_`|~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// `GET /api/v1/admin/contributions/evidence/{evidence_id}` (capability `view`). Attached files
/// are readable by every view holder; a pending file only by its uploader; expired files and
/// URL evidence are not found.
///
/// # Errors
/// `403 contribution_capability_required`; `404 evidence_not_found`; `503` on a storage error.
pub async fn download(
    ctx: &AppContext,
    actor: &users::Model,
    evidence_id: &str,
) -> Result<EvidenceDownload, AppError> {
    access::require_capability(&ctx.db, actor.id, Capability::View).await?;
    let pid = Uuid::parse_str(evidence_id).map_err(|_| AppError::EvidenceNotFound)?;
    let row = ctx
        .db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT object_key, content_type, original_filename FROM contribution_evidence
              WHERE pid = $1 AND evidence_type = 'file'
                AND (status = 'attached' OR (status = 'pending' AND uploaded_by = $2))",
            [pid.into(), actor.id.into()],
        ))
        .await?
        .ok_or(AppError::EvidenceNotFound)?;
    let key: String = row.try_get("", "object_key")?;
    let content_type: String = row.try_get("", "content_type")?;
    let original_filename: Option<String> = row.try_get("", "original_filename")?;

    let settings = AppSettings::get(ctx).map_err(|e| AppError::Internal(e.to_string()))?;
    let storage = EvidenceStorage::resolve(ctx)?;
    let bytes = timed(storage_timeout(&settings), storage.get(&key))
        .await
        .map_err(|err| {
            tracing::error!(
                evidence_pid = %pid,
                storage_error_kind = storage_error_kind(&err),
                error = %err,
                "contribution evidence download failed"
            );
            if classify_storage_error(&err) == StorageFailureKind::NotFound {
                AppError::EvidenceNotFound
            } else {
                AppError::ServiceUnavailable("evidence storage is unavailable".into())
            }
        })?;
    Ok(EvidenceDownload {
        pid,
        bytes,
        content_type,
        original_filename,
    })
}

// ---------------------------------------------------------------------------------------------
// Cleanup (`contribution_evidence_cleanup`)
// ---------------------------------------------------------------------------------------------

/// Counts of the default (pending) mode.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct PendingCleanupSummary {
    pub expired_rows: u64,
    pub deleted_objects: u64,
}

/// R3-5: claim expired pending rows (`expired`, `FOR UPDATE SKIP LOCKED`, 200 per statement),
/// then delete their objects after the claim committed. A missing object counts as deleted. A
/// storage error stops the run; the inventory sweep deletes the objects of `expired` rows later.
///
/// # Errors
/// Database errors, and `503` when a storage delete fails.
pub async fn run_pending_cleanup(ctx: &AppContext) -> Result<PendingCleanupSummary, AppError> {
    let settings = AppSettings::get(ctx).map_err(|e| AppError::Internal(e.to_string()))?;
    let storage = EvidenceStorage::resolve(ctx)?;
    let mut summary = PendingCleanupSummary::default();
    loop {
        let rows = ctx
            .db
            .query_all_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "UPDATE contribution_evidence SET status = 'expired'
                  WHERE id IN (SELECT id FROM contribution_evidence
                                WHERE status = 'pending' AND expires_at < now()
                                ORDER BY expires_at, id
                                FOR UPDATE SKIP LOCKED LIMIT $1)
                 RETURNING pid, object_key",
                [CLAIM_BATCH.into()],
            ))
            .await?;
        let claimed = rows.len();
        summary.expired_rows += claimed as u64;
        for row in rows {
            let pid: Uuid = row.try_get("", "pid")?;
            let Some(key) = row.try_get::<Option<String>>("", "object_key")? else {
                continue;
            };
            delete_object(&storage, &settings, pid, &key).await?;
            summary.deleted_objects += 1;
        }
        if i64::try_from(claimed).unwrap_or(i64::MAX) < CLAIM_BATCH {
            break;
        }
    }
    tracing::info!(
        expired_rows = summary.expired_rows,
        deleted_objects = summary.deleted_objects,
        "contribution_evidence_cleanup finished"
    );
    Ok(summary)
}

async fn delete_object(
    storage: &EvidenceStorage<'_>,
    settings: &AppSettings,
    pid: Uuid,
    key: &str,
) -> Result<(), AppError> {
    timed(storage_timeout(settings), storage.delete(key))
        .await
        .map_err(|err| {
            tracing::error!(
                evidence_pid = %pid,
                storage_error_kind = storage_error_kind(&err),
                error = %err,
                "contribution evidence delete failed"
            );
            AppError::ServiceUnavailable(format!("evidence delete failed: {err}"))
        })
}

/// Counts of `mode:inventory`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct InventorySummary {
    pub scanned_objects: u64,
    pub deleted_expired: u64,
    pub kept_live: u64,
    pub quarantined_orphans: u64,
}

/// R3-2 inventory of `contribution-evidence/`: deletes the objects of `expired` rows, keeps the
/// objects of `pending` and `attached` rows, and only logs objects without a row (any age; a
/// restore can leave legitimate objects behind), never deleting them.
///
/// # Errors
/// Database errors, and `503` when the listing or a delete fails.
pub async fn run_inventory(ctx: &AppContext) -> Result<InventorySummary, AppError> {
    let settings = AppSettings::get(ctx).map_err(|e| AppError::Internal(e.to_string()))?;
    let storage = EvidenceStorage::resolve(ctx)?;
    let entries = storage.list().await.map_err(|err| {
        tracing::error!(
            storage_error_kind = storage_error_kind(&err),
            error = %err,
            "contribution evidence inventory list failed"
        );
        AppError::ServiceUnavailable(format!("evidence inventory list failed: {err}"))
    })?;

    let objects: Vec<(String, Option<chrono::DateTime<Utc>>)> = entries
        .into_iter()
        .filter(|e| !e.is_dir && !e.path.ends_with('/'))
        .map(|e| (e.path.trim_start_matches('/').to_string(), e.last_modified))
        .filter(|(key, _)| key.starts_with(CONTRIBUTION_EVIDENCE_OBJECT_PREFIX))
        .collect();

    let mut statuses: HashMap<String, (Uuid, String)> = HashMap::new();
    for chunk in objects.chunks(500) {
        let keys: Vec<String> = chunk.iter().map(|(k, _)| k.clone()).collect();
        let rows = ctx
            .db
            .query_all_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT pid, object_key, status FROM contribution_evidence
                  WHERE object_key = ANY($1::text[])",
                [Value::from(keys)],
            ))
            .await?;
        for row in rows {
            statuses.insert(
                row.try_get("", "object_key")?,
                (row.try_get("", "pid")?, row.try_get("", "status")?),
            );
        }
    }

    let now = Utc::now();
    let mut summary = InventorySummary::default();
    for (key, last_modified) in objects {
        summary.scanned_objects += 1;
        match statuses.get(&key) {
            Some((pid, status)) if status == "expired" => {
                delete_object(&storage, &settings, *pid, &key).await?;
                summary.deleted_expired += 1;
            }
            Some(_) => summary.kept_live += 1,
            None => {
                summary.quarantined_orphans += 1;
                let age_hours = last_modified.map(|ts| (now - ts).num_hours());
                let eligible_after_quarantine =
                    age_hours.is_some_and(|h| h >= ORPHAN_QUARANTINE_HOURS);
                tracing::warn!(
                    object_key = %key,
                    age_hours = ?age_hours,
                    eligible_after_quarantine,
                    "unindexed object under contribution-evidence/ quarantined for restore reconciliation"
                );
            }
        }
    }
    tracing::info!(
        scanned_objects = summary.scanned_objects,
        deleted_expired = summary.deleted_expired,
        kept_live = summary.kept_live,
        quarantined_orphans = summary.quarantined_orphans,
        "contribution_evidence_inventory_sweep finished"
    );
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn object_keys_live_under_the_evidence_prefix() {
        let pid = Uuid::from_u128(7);
        assert_eq!(
            object_key(pid),
            "contribution-evidence/00000000-0000-0000-0000-000000000007"
        );
    }

    #[test]
    fn image_names_take_the_webp_extension_and_are_bounded() {
        assert_eq!(
            display_filename(Some("C:\\x\\receipt.PNG"), true).as_deref(),
            Some("receipt.webp")
        );
        assert_eq!(
            display_filename(Some("minutes.pdf"), false).as_deref(),
            Some("minutes.pdf")
        );
        assert_eq!(display_filename(Some("\u{0}"), false), None);
        assert_eq!(display_filename(None, true), None);
        let long = format!("{}.png", "a".repeat(400));
        assert_eq!(
            display_filename(Some(&long), true).unwrap().chars().count(),
            255
        );
    }

    #[test]
    fn disposition_is_ascii_with_an_encoded_display_name() {
        let download = EvidenceDownload {
            pid: Uuid::from_u128(1),
            bytes: Bytes::new(),
            content_type: PDF.to_string(),
            original_filename: Some("biên bản \"1\".pdf".to_string()),
        };
        let value = download.content_disposition();
        assert!(value.is_ascii());
        assert!(value.starts_with(
            "attachment; filename=\"evidence-00000000-0000-0000-0000-000000000001.pdf\""
        ));
        assert!(value.contains("filename*=UTF-8''bi%C3%AAn%20b%E1%BA%A3n%20%221%22.pdf"));
    }
}
