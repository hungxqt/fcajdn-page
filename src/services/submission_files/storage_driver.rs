//! Object storage driver mediation, error classification, capability probe, and V26 ETag check.

use std::{error::Error as StdError, io::ErrorKind, path::Path, pin::Pin};

use axum::body::{Body, Bytes, HttpBody as _};
use loco_rs::{
    app::AppContext,
    config::StorageConfig,
    storage::{Storage, StorageError, StorageResult},
};
use uuid::Uuid;

use crate::{
    errors::AppError,
    models::speaker_submission_files::{self, normalize_etag, RejectionReason},
    settings::{AppSettings, SubmissionFilesSettings},
};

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

pub(super) fn log_permission_denied(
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

pub(super) fn map_storage_verify_error(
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
pub(super) enum SubmissionStorage<'a> {
    RawS3(opendal::Operator),
    Loco(&'a Storage),
}

pub(crate) fn build_raw_s3_operator(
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

pub(super) fn resolve_submission_storage(ctx: &AppContext) -> StorageResult<SubmissionStorage<'_>> {
    match &ctx.config.storage {
        StorageConfig::Aws(cfg) => Ok(SubmissionStorage::RawS3(build_raw_s3_operator(cfg)?)),
        _ => Ok(SubmissionStorage::Loco(&ctx.storage)),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ObjectStat {
    pub(super) content_length: Option<u64>,
    pub(super) etag: Option<String>,
}

impl SubmissionStorage<'_> {
    pub(super) async fn stat_object(&self, path: &Path) -> StorageResult<ObjectStat> {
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

    pub(super) async fn read_magic_prefix(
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

    pub(super) async fn upload_bytes(&self, path: &Path, data: &'static [u8]) -> StorageResult<()> {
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

    pub(super) async fn delete_object(&self, path: &Path) -> StorageResult<()> {
        match self {
            Self::RawS3(op) => {
                op.delete(&path.display().to_string()).await?;
                Ok(())
            }
            Self::Loco(storage) => storage.delete(path).await,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ObjectIntegrityCheck {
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

pub(super) async fn verify_object_against_row(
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

#[cfg(test)]
mod tests {
    use std::{collections::HashMap, sync::Mutex, time::Duration};

    use async_trait::async_trait;
    use chrono::Utc;
    use loco_rs::storage::drivers::{
        opendal_adapter::OpendalAdapter, GetResponse, ListEntry, PresignPutOptions,
        PresignedRequest, StoreDriver, UploadResponse,
    };
    use sha2::{Digest, Sha256};

    use super::*;
    use crate::services::submission_files::validation::MAX_MAGIC_BYTES;

    fn default_sf() -> SubmissionFilesSettings {
        SubmissionFilesSettings::default()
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
