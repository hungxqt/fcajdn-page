//! Lucky Draw prize category domain model (`event_lucky_draw_prizes`, `P1-F03`).

use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseTransaction, EntityTrait, QueryFilter, QueryOrder,
    QuerySelect,
};

pub use super::_entities::event_lucky_draw_prizes::{self, ActiveModel, Column, Entity, Model};
use crate::{errors::AppError, extractors::valid_json::clean_single_line};

pub type EventLuckyDrawPrizes = Entity;

pub const PRIZE_TITLE_MIN_LEN: usize = 1;
pub const PRIZE_TITLE_MAX_LEN: usize = 120;
pub const PRIZE_DESCRIPTION_MAX_LEN: usize = 300;
pub const PRIZE_MIN_QUANTITY: i32 = 1;
pub const PRIZE_MAX_QUANTITY: i32 = 100;
pub const PRIZE_MAX_DISPLAY_ORDER: i32 = 10_000;

impl sea_orm::ActiveModelBehavior for ActiveModel {}

/// Validate and normalize a prize title (`1..=120` chars, single line).
///
/// # Errors
/// Returns `400 validation_failed` if empty, multi-line/control-char, or over 120 chars.
pub fn validate_prize_title(raw: &str) -> Result<String, AppError> {
    let normalized = clean_single_line(raw).map_err(|_| {
        AppError::validation(
            "title",
            "invalid_characters",
            "Prize title must be a single line without control characters.",
        )
    })?;
    let trimmed = normalized.trim().to_string();
    let len = trimmed.chars().count();
    if !(PRIZE_TITLE_MIN_LEN..=PRIZE_TITLE_MAX_LEN).contains(&len) {
        return Err(AppError::validation(
            "title",
            "length",
            "Prize title must be between 1 and 120 characters.",
        ));
    }
    Ok(trimmed)
}

/// Validate and normalize an optional prize description (`<= 300` chars, single line).
///
/// # Errors
/// Returns `400 validation_failed` if containing control chars/newlines or exceeding 300 chars.
pub fn validate_prize_description(raw: Option<&str>) -> Result<Option<String>, AppError> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    let normalized = clean_single_line(raw).map_err(|_| {
        AppError::validation(
            "description",
            "invalid_characters",
            "Prize description must be a single line without control characters.",
        )
    })?;
    let trimmed = normalized.trim().to_string();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().count() > PRIZE_DESCRIPTION_MAX_LEN {
        return Err(AppError::validation(
            "description",
            "length",
            "Prize description must not exceed 300 characters.",
        ));
    }
    Ok(Some(trimmed))
}

/// Validate prize quantity (`1..=100`).
///
/// # Errors
/// Returns `400 validation_failed` if outside `1..=100`.
pub fn validate_prize_quantity(quantity: i32) -> Result<i32, AppError> {
    if !(PRIZE_MIN_QUANTITY..=PRIZE_MAX_QUANTITY).contains(&quantity) {
        return Err(AppError::validation(
            "quantity",
            "range",
            "Prize quantity must be between 1 and 100.",
        ));
    }
    Ok(quantity)
}

/// Validate prize display order (`0..=10_000`).
///
/// # Errors
/// Returns `400 validation_failed` if outside `0..=10_000`.
pub fn validate_prize_display_order(display_order: i32) -> Result<i32, AppError> {
    if !(0..=PRIZE_MAX_DISPLAY_ORDER).contains(&display_order) {
        return Err(AppError::validation(
            "display_order",
            "range",
            "Display order must be between 0 and 10,000.",
        ));
    }
    Ok(display_order)
}

impl Model {
    /// List active (non-archived) prizes for an event ordered by `display_order ASC, id ASC`.
    ///
    /// # Errors
    /// A database error.
    pub async fn list_active_for_event<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
    ) -> Result<Vec<Self>, AppError> {
        Ok(Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::ArchivedAt.is_null())
            .order_by_asc(Column::DisplayOrder)
            .order_by_asc(Column::Id)
            .all(db)
            .await?)
    }

    /// List all prizes for an event (including archived prizes that may still hold historical winners).
    ///
    /// # Errors
    /// A database error.
    pub async fn list_all_for_event<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
    ) -> Result<Vec<Self>, AppError> {
        Ok(Entity::find()
            .filter(Column::EventId.eq(event_id))
            .order_by_asc(Column::DisplayOrder)
            .order_by_asc(Column::Id)
            .all(db)
            .await?)
    }

    /// Lock one active (non-archived) prize belonging to `event_id` with `FOR UPDATE`.
    ///
    /// # Errors
    /// A database error, including `55P03` on lock timeout.
    pub async fn find_active_by_event_and_pid_for_update(
        tx: &DatabaseTransaction,
        event_id: i64,
        prize_pid: uuid::Uuid,
    ) -> Result<Option<Self>, AppError> {
        Ok(Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::Pid.eq(prize_pid))
            .filter(Column::ArchivedAt.is_null())
            .lock_exclusive()
            .one(tx)
            .await?)
    }
}
