//! Event volunteer role domain model, validation, and clone helpers (`P4-F04`).

use std::str::FromStr;

use chrono::{DateTime, Utc};
use loco_rs::prelude::*;
use sea_orm::{
    ActiveModelBehavior, ColumnTrait, DatabaseTransaction, EntityTrait, QueryFilter, QueryOrder,
};
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;

use crate::{errors::AppError, models::events};

pub use super::_entities::event_volunteer_roles::{
    self, ActiveModel, Column, Entity, Model, Relation,
};

impl ActiveModelBehavior for ActiveModel {}

pub const MAX_ROLES_PER_EVENT: usize = 30;
pub const TITLE_MIN_LEN: usize = 1;
pub const TITLE_MAX_LEN: usize = 120;
pub const DESCRIPTION_MAX_LEN: usize = 2000;
pub const MIN_CAPACITY: i32 = 1;
pub const MAX_CAPACITY: i32 = 500;
pub const MAX_DISPLAY_ORDER: i32 = 10_000;

/// Lifecycle status of an `event_volunteer_roles` row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum VolunteerRoleStatus {
    Open,
    Closed,
    Archived,
}

impl VolunteerRoleStatus {
    pub const ALL: [&'static str; 3] = ["open", "closed", "archived"];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Closed => "closed",
            Self::Archived => "archived",
        }
    }

    /// Parse a user-supplied role status (`open` or `closed` for edits; `archived` when explicit).
    ///
    /// # Errors
    /// Returns `400 validation_failed` on field `"status"`.
    pub fn parse_input(raw: &str) -> Result<Self, AppError> {
        match raw.trim() {
            "open" => Ok(Self::Open),
            "closed" => Ok(Self::Closed),
            "archived" => Ok(Self::Archived),
            _ => Err(AppError::validation(
                "status",
                "invalid_status",
                "Volunteer role status must be 'open', 'closed', or 'archived'.",
            )),
        }
    }
}

impl FromStr for VolunteerRoleStatus {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "open" => Ok(Self::Open),
            "closed" => Ok(Self::Closed),
            "archived" => Ok(Self::Archived),
            other => Err(AppError::Internal(format!(
                "unknown volunteer role status in database: {other}"
            ))),
        }
    }
}

/// Normalize and validate volunteer role title (single-line, 1..=120 chars).
///
/// # Errors
/// Returns `400 validation_failed` on field `"title"`.
pub fn normalize_title(raw: &str) -> Result<String, AppError> {
    let trimmed = raw.trim();
    if trimmed.contains(['\r', '\n']) {
        return Err(AppError::validation(
            "title",
            "single_line",
            "Role title must be a single line.",
        ));
    }
    let len = trimmed.chars().count();
    if !(TITLE_MIN_LEN..=TITLE_MAX_LEN).contains(&len) {
        return Err(AppError::validation(
            "title",
            "length",
            "Role title must be between 1 and 120 characters.",
        ));
    }
    Ok(trimmed.to_string())
}

/// Normalize and validate volunteer role description (`<= 2000` chars).
///
/// # Errors
/// Returns `400 validation_failed` on field `"description"`.
pub fn normalize_description(raw: &str) -> Result<String, AppError> {
    let trimmed = raw.trim();
    if trimmed.chars().count() > DESCRIPTION_MAX_LEN {
        return Err(AppError::validation(
            "description",
            "length",
            "Role description must not exceed 2000 characters.",
        ));
    }
    Ok(trimmed.to_string())
}

/// Validate role capacity (`1..=500`).
///
/// # Errors
/// Returns `400 validation_failed` on field `"capacity"`.
pub fn validate_capacity(capacity: i32) -> Result<i32, AppError> {
    if !(MIN_CAPACITY..=MAX_CAPACITY).contains(&capacity) {
        return Err(AppError::validation(
            "capacity",
            "range",
            "Volunteer role capacity must be between 1 and 500.",
        ));
    }
    Ok(capacity)
}

/// Validate display order (`0..=10000`).
///
/// # Errors
/// Returns `400 validation_failed` on field `"display_order"`.
pub fn validate_display_order(order: i32) -> Result<i32, AppError> {
    if !(0..=MAX_DISPLAY_ORDER).contains(&order) {
        return Err(AppError::validation(
            "display_order",
            "range",
            "Display order must be between 0 and 10000.",
        ));
    }
    Ok(order)
}

impl Model {
    #[must_use]
    pub fn status_enum(&self) -> VolunteerRoleStatus {
        VolunteerRoleStatus::from_str(&self.status).unwrap_or(VolunteerRoleStatus::Closed)
    }

    #[must_use]
    pub fn remaining_slots(&self) -> i32 {
        self.capacity.saturating_sub(self.approved_count).max(0)
    }
}

/// Clone all non-archived volunteer roles from `source_event` into `target_event` inside `tx`.
/// Cloned roles start with `status = 'open'` and `approved_count = 0`.
pub async fn clone_for_event(
    tx: &DatabaseTransaction,
    source_event: &events::Model,
    target_event: &events::Model,
    actor_user_id: i64,
    now: DateTime<Utc>,
) -> ModelResult<usize> {
    let source_roles = Entity::find()
        .filter(Column::EventId.eq(source_event.id))
        .filter(Column::Status.ne(VolunteerRoleStatus::Archived.as_str()))
        .order_by_asc(Column::DisplayOrder)
        .order_by_asc(Column::Id)
        .all(tx)
        .await?;

    let count = source_roles.len();
    if count == 0 {
        return Ok(0);
    }

    let now_fixed = now.fixed_offset();
    for src in source_roles {
        ActiveModel {
            pid: Set(Uuid::new_v4()),
            event_id: Set(target_event.id),
            title: Set(src.title),
            description: Set(src.description),
            capacity: Set(src.capacity),
            approved_count: Set(0),
            status: Set(VolunteerRoleStatus::Open.as_str().to_string()),
            display_order: Set(src.display_order),
            created_by: Set(actor_user_id),
            created_at: Set(now_fixed),
            updated_at: Set(now_fixed),
            ..Default::default()
        }
        .insert(tx)
        .await?;
    }

    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn role_status_round_trips() {
        for raw in VolunteerRoleStatus::ALL {
            let parsed = raw.parse::<VolunteerRoleStatus>().unwrap();
            assert_eq!(parsed.as_str(), raw);
        }
        assert!(VolunteerRoleStatus::parse_input("open").is_ok());
        assert!(VolunteerRoleStatus::parse_input("invalid").is_err());
    }

    #[test]
    fn validation_bounds_reject_invalid_values() {
        assert!(normalize_title("  Check-in Desk  ").is_ok());
        assert!(normalize_title("").is_err());
        assert!(normalize_title("Line1\nLine2").is_err());
        assert!(validate_capacity(0).is_err());
        assert!(validate_capacity(501).is_err());
        assert!(validate_capacity(10).is_ok());
        assert!(validate_display_order(-1).is_err());
        assert!(validate_display_order(10_001).is_err());
    }
}
