//! Presentation file upload, validation, presigned download, and storage cleanup
//! (design 4.5, 8.8.6–8.8.9, 8.9, 9.8, 11.18).
//!
//! Global lock order:
//! `events` -> `event_participations` -> `speaker_submissions` -> `speaker_submission_files` -> `users`.
//! Storage I/O (`presign_put`, `presign_get`, `stat`, `download_stream`, `delete`) NEVER runs
//! inside a database transaction.

use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::{
    errors::AppError,
    models::{
        _entities::{event_participations, events},
        events::EventStatus,
    },
};

mod cleanup;
mod download;
mod storage_driver;
mod upload;
mod validation;

pub use cleanup::{
    purge_deleted_event_objects, run_active_integrity_audit, run_cleanup, CleanupSummary,
};
pub use download::{
    presign_download_for_admin, presign_download_for_author, presign_public_library_slide,
    presign_shared_program_slide, verify_active_file_object_integrity, DownloadUrlResult,
};
pub(crate) use storage_driver::build_raw_s3_operator;
pub use storage_driver::{classify_storage_error, probe_storage, ProbeOutcome, StorageFailureKind};
pub use upload::{complete_upload, delete_file, init_upload, InitUploadResult};
pub use validation::{
    clean_filename_segment, has_valid_magic_bytes, validate_and_sanitize_metadata, InitUploadInput,
    ValidatedUploadMetadata,
};

pub(super) fn parse_pid(raw: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(raw).map_err(|_| AppError::NotFound)
}

pub(super) fn materials_deadline(event: &events::Model) -> DateTime<Utc> {
    event
        .speaker_materials_closes_at
        .unwrap_or(event.starts_at)
        .to_utc()
}

pub(super) fn ensure_materials_editable(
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
