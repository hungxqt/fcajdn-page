//! Member broken-link / outdated / metadata reports for federated library items (`P4-F02`).

use std::{fmt, str::FromStr};

use sea_orm::{
    prelude::DateTimeWithTimeZone, ActiveModelBehavior, ActiveModelTrait, ActiveValue::Set,
    ColumnTrait, ConnectionTrait, DbBackend, EntityTrait, QueryFilter, QuerySelect, Statement,
};
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;

pub use super::_entities::community_resource_reports::{self, ActiveModel, Column, Entity, Model};
use super::community_resources::ResourceSourceKind;
use crate::errors::AppError;

pub type CommunityResourceReports = Entity;

impl ActiveModelBehavior for ActiveModel {}

pub const MAX_REPORT_TEXT_CHARS: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ResourceReportReason {
    BrokenLink,
    Outdated,
    WrongMetadata,
    Inappropriate,
}

impl ResourceReportReason {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::BrokenLink => "broken_link",
            Self::Outdated => "outdated",
            Self::WrongMetadata => "wrong_metadata",
            Self::Inappropriate => "inappropriate",
        }
    }
}

impl fmt::Display for ResourceReportReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ResourceReportReason {
    type Err = AppError;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        match raw.trim() {
            "broken_link" => Ok(Self::BrokenLink),
            "outdated" => Ok(Self::Outdated),
            "wrong_metadata" => Ok(Self::WrongMetadata),
            "inappropriate" => Ok(Self::Inappropriate),
            _ => Err(AppError::validation(
                "reason",
                "invalid_value",
                "Reason must be broken_link, outdated, wrong_metadata, or inappropriate.",
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ResourceReportStatus {
    Open,
    Resolved,
    Dismissed,
}

impl ResourceReportStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Resolved => "resolved",
            Self::Dismissed => "dismissed",
        }
    }
}

impl fmt::Display for ResourceReportStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ResourceReportStatus {
    type Err = AppError;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        match raw.trim() {
            "open" => Ok(Self::Open),
            "resolved" => Ok(Self::Resolved),
            "dismissed" => Ok(Self::Dismissed),
            _ => Err(AppError::validation(
                "status",
                "invalid_value",
                "Report status must be open, resolved, or dismissed.",
            )),
        }
    }
}

/// Normalize optional `details` or `resolution_note` (`<= 500` chars).
///
/// # Errors
/// Returns `400 validation_failed` on `field`.
pub fn normalize_optional_report_text(
    field: &'static str,
    raw: Option<String>,
) -> Result<Option<String>, AppError> {
    let Some(val) = raw else {
        return Ok(None);
    };
    if val
        .chars()
        .any(|c| c == '\0' || (c.is_control() && c != '\n' && c != '\r' && c != '\t'))
    {
        return Err(AppError::validation(
            field,
            "invalid_characters",
            "Text contains disallowed control characters.",
        ));
    }
    let trimmed = val.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().count() > MAX_REPORT_TEXT_CHARS {
        return Err(AppError::validation(
            field,
            "length",
            "Text must not exceed 500 characters.",
        ));
    }
    Ok(Some(trimmed.to_string()))
}

impl Model {
    /// Lock and fetch a report `FOR UPDATE` by public UUID.
    ///
    /// # Errors
    /// Returns `AppError::ResourceNotFound` when missing.
    pub async fn lock_by_pid<C: ConnectionTrait>(db: &C, pid: Uuid) -> Result<Self, AppError> {
        Entity::find()
            .filter(Column::Pid.eq(pid))
            .lock_exclusive()
            .one(db)
            .await?
            .ok_or(AppError::ResourceNotFound)
    }

    /// Insert a new `open` report. Unique partial index `uq_resource_reports_open_per_user`
    /// translates concurrent duplicates into `AppError::DuplicateOpenReport`.
    ///
    /// # Errors
    /// Returns `AppError::DuplicateOpenReport` or DB errors.
    pub async fn insert_open<C: ConnectionTrait>(
        db: &C,
        source_kind: ResourceSourceKind,
        target_pid: Uuid,
        reporter_user_id: i64,
        reason: ResourceReportReason,
        details: Option<String>,
        now: DateTimeWithTimeZone,
    ) -> Result<Self, AppError> {
        let model = ActiveModel {
            pid: Set(Uuid::new_v4()),
            source_kind: Set(source_kind.as_str().to_string()),
            target_pid: Set(target_pid),
            reporter_user_id: Set(reporter_user_id),
            reason: Set(reason.as_str().to_string()),
            details: Set(details),
            status: Set(ResourceReportStatus::Open.as_str().to_string()),
            resolved_by: Set(None),
            resolved_at: Set(None),
            resolution_note: Set(None),
            created_at: Set(now),
            updated_at: Set(now),
            ..Default::default()
        };
        model.insert(db).await.map_err(Into::into)
    }

    /// Check whether an open `broken_link` report remains on `(source_kind, target_pid)`.
    ///
    /// # Errors
    /// Propagates database errors.
    pub async fn has_open_broken_link_for_target<C: ConnectionTrait>(
        db: &C,
        source_kind: ResourceSourceKind,
        target_pid: Uuid,
    ) -> Result<bool, AppError> {
        let row = db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT EXISTS( \
                   SELECT 1 FROM community_resource_reports \
                   WHERE source_kind = $1 AND target_pid = $2 \
                     AND status = 'open' AND reason = 'broken_link' \
                 ) AS has_open",
                [source_kind.as_str().into(), target_pid.into()],
            ))
            .await?;
        Ok(row.is_some_and(|r| r.try_get::<bool>("", "has_open").unwrap_or(false)))
    }
}

impl ActiveModel {
    /// Transition an open report to `resolved` or `dismissed`.
    ///
    /// # Errors
    /// Propagates database errors.
    pub async fn resolve<C: ConnectionTrait>(
        mut self,
        db: &C,
        status: ResourceReportStatus,
        resolved_by: i64,
        resolution_note: Option<String>,
        now: DateTimeWithTimeZone,
    ) -> Result<Model, AppError> {
        self.status = Set(status.as_str().to_string());
        self.resolved_by = Set(Some(resolved_by));
        self.resolved_at = Set(Some(now));
        self.resolution_note = Set(resolution_note);
        self.updated_at = Set(now);
        self.update(db).await.map_err(Into::into)
    }
}
