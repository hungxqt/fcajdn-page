//! User avatar lifecycle, precondition fencing, S3 storage mediation, and cleanup
//! (design 3.10, 4.6, 5.9, 6.15, 8.13, 8.18, 9.11, 10.16, 11.19, 12.6, 13.6).

mod cleanup;
mod headers;
mod storage;
mod upload;

use axum::body::Bytes;
use chrono::{DateTime, Utc};
use loco_rs::model::ModelError;
use sea_orm::DbErr;

pub use cleanup::{run_cleanup, run_inventory_sweep};
pub use headers::{
    avatar_etag, ensure_avatars_enabled, parse_if_match_header, parse_upload_attempt_id_header,
};
pub(crate) use upload::read_stored_avatar_bytes;
pub use upload::{
    abandon_upload, fetch_avatar_bytes, get_upload_status, remove_avatar, upload_avatar,
};

use crate::{
    errors::AppError,
    models::{_entities::users, user_avatars},
    settings::AvatarsSettings,
};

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

pub(super) fn purge_after_for(now: DateTime<Utc>, cfg: &AvatarsSettings) -> DateTime<Utc> {
    let grace = i64::try_from(cfg.purge_grace_seconds).unwrap_or(3600);
    now + chrono::Duration::seconds(grace)
}
