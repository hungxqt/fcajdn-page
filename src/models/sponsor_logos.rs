//! Sponsor logo metadata and two-phase storage lifecycle helpers (`P3-F01`).

use std::{collections::HashMap, str::FromStr};

use chrono::Utc;
use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub use super::_entities::sponsor_logos::{self, ActiveModel, Column, Entity, Model, Relation};
use crate::errors::AppError;

pub const SPONSOR_LOGO_CONTENT_TYPE: &str = "image/webp";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SponsorLogoStatus {
    Pending,
    Active,
    Retired,
}

impl SponsorLogoStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Active => "active",
            Self::Retired => "retired",
        }
    }
}

impl FromStr for SponsorLogoStatus {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "pending" => Ok(Self::Pending),
            "active" => Ok(Self::Active),
            "retired" => Ok(Self::Retired),
            other => Err(AppError::Internal(format!(
                "unknown sponsor_logos status: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SponsorLogoRetiredReason {
    Replaced,
    Removed,
    UploadFailed,
    Expired,
}

impl SponsorLogoRetiredReason {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Replaced => "replaced",
            Self::Removed => "removed",
            Self::UploadFailed => "upload_failed",
            Self::Expired => "expired",
        }
    }
}

impl FromStr for SponsorLogoRetiredReason {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "replaced" => Ok(Self::Replaced),
            "removed" => Ok(Self::Removed),
            "upload_failed" => Ok(Self::UploadFailed),
            "expired" => Ok(Self::Expired),
            other => Err(AppError::Internal(format!(
                "unknown sponsor_logos retired_reason: {other}"
            ))),
        }
    }
}

/// Build an isolated S3/MinIO object key (`sponsor-logos/<sponsor_pid>/<logo_pid>.webp`).
#[must_use]
pub fn build_object_key(prefix: &str, sponsor_pid: Uuid, logo_pid: Uuid) -> String {
    let clean_prefix = prefix.trim_matches('/');
    format!("{clean_prefix}/{sponsor_pid}/{logo_pid}.webp")
}

/// Build the public versioned download URL for a logo.
#[must_use]
pub fn public_logo_url(sponsor_pid: Uuid, logo_pid: Uuid) -> String {
    format!("/api/v1/sponsors/{sponsor_pid}/logo/{logo_pid}")
}

/// Parse an optimistic concurrency `If-Match` header matching `"v<logo_version>"` (e.g. `"v0"`).
/// Accepts an unquoted `v<N>` or weak `W/"v<N>"`? No, strong ETag `"v<N>"` is required; accepts `"v<N>"`.
///
/// # Errors
/// Returns `428 precondition_required` when header is missing and `400 invalid_request` when malformed.
pub fn parse_if_match_logo_version(raw: Option<&str>) -> Result<i64, AppError> {
    let header_val = raw
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or(AppError::PreconditionRequired)?;

    let inner = header_val
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .ok_or_else(|| {
            AppError::InvalidRequest(
                "If-Match header must use quoted \"v<version>\" format.".into(),
            )
        })?;

    let digits = inner.strip_prefix('v').ok_or_else(|| {
        AppError::InvalidRequest("If-Match header must use quoted \"v<version>\" format.".into())
    })?;

    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(AppError::InvalidRequest(
            "If-Match header logo version must be a non-negative integer.".into(),
        ));
    }

    digits.parse::<i64>().map_err(|_| {
        AppError::InvalidRequest("If-Match header logo version is out of range.".into())
    })
}

/// Format the optimistic concurrency `ETag` value for a sponsor (`"v<logo_version>"`).
#[must_use]
pub fn format_logo_version_etag(version: i64) -> String {
    format!("\"v{version}\"")
}

/// Format a strong content-addressed `ETag` for binary logo responses (`"<sha256>"`).
#[must_use]
pub fn format_binary_etag(sha256: &str) -> String {
    format!("\"{}\"", sha256.trim())
}

/// Find the current active logo for a single sponsor.
///
/// # Errors
/// Returns a database error if querying fails.
pub async fn find_active_for_sponsor<C: ConnectionTrait>(
    db: &C,
    sponsor_id: i64,
) -> Result<Option<Model>, AppError> {
    Ok(Entity::find()
        .filter(Column::SponsorId.eq(sponsor_id))
        .filter(Column::Status.eq(SponsorLogoStatus::Active.as_str()))
        .one(db)
        .await?)
}

/// Lock all non-retired or all `sponsor_logos` rows for a sponsor in deterministic ascending `id` order.
///
/// # Errors
/// Returns a database error if locking fails.
pub async fn lock_for_sponsor<C: ConnectionTrait>(
    db: &C,
    sponsor_id: i64,
) -> Result<Vec<Model>, AppError> {
    Ok(Entity::find()
        .filter(Column::SponsorId.eq(sponsor_id))
        .filter(Column::PurgedAt.is_null())
        .order_by_asc(Column::Id)
        .lock_exclusive()
        .all(db)
        .await?)
}

/// Batch load active `sponsor_logos` indexed by `sponsor_id`.
///
/// # Errors
/// Returns a database error if querying fails.
pub async fn find_active_map_for_sponsors<C: ConnectionTrait>(
    db: &C,
    sponsor_ids: &[i64],
) -> Result<HashMap<i64, Model>, AppError> {
    if sponsor_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows = Entity::find()
        .filter(Column::SponsorId.is_in(sponsor_ids.iter().copied()))
        .filter(Column::Status.eq(SponsorLogoStatus::Active.as_str()))
        .all(db)
        .await?;
    Ok(rows.into_iter().map(|r| (r.sponsor_id, r)).collect())
}

/// List expired `pending` logo rows whose upload deadline has passed (`purged_at IS NULL`).
///
/// # Errors
/// Returns a database error if querying fails.
pub async fn list_expired_pending<C: ConnectionTrait>(
    db: &C,
    limit: u64,
) -> Result<Vec<Model>, AppError> {
    Ok(Entity::find()
        .filter(Column::Status.eq(SponsorLogoStatus::Pending.as_str()))
        .filter(Column::PurgedAt.is_null())
        .filter(Column::UploadExpiresAt.lt(Utc::now()))
        .order_by_asc(Column::Id)
        .limit(limit)
        .all(db)
        .await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn if_match_parser_handles_valid_missing_and_malformed() {
        assert_eq!(parse_if_match_logo_version(Some("\"v0\"")).unwrap(), 0);
        assert_eq!(
            parse_if_match_logo_version(Some("  \"v42\"  ")).unwrap(),
            42
        );

        assert!(matches!(
            parse_if_match_logo_version(None),
            Err(AppError::PreconditionRequired)
        ));
        assert!(matches!(
            parse_if_match_logo_version(Some("   ")),
            Err(AppError::PreconditionRequired)
        ));
        for bad in ["v0", "\"0\"", "\"v-1\"", "\"v\"", "W/\"v1\"", "*"] {
            assert!(
                matches!(
                    parse_if_match_logo_version(Some(bad)),
                    Err(AppError::InvalidRequest(_))
                ),
                "must reject {bad}"
            );
        }
    }

    #[test]
    fn build_object_key_uses_sponsor_logos_prefix() {
        let sponsor_pid = Uuid::nil();
        let logo_pid = Uuid::from_u128(1);
        assert_eq!(
            build_object_key("sponsor-logos/", sponsor_pid, logo_pid),
            format!("sponsor-logos/{sponsor_pid}/{logo_pid}.webp")
        );
    }
}
