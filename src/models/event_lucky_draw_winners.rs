//! Lucky Draw winner records (`event_lucky_draw_winners`, `P1-F03`).

use std::str::FromStr;

use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseTransaction, EntityTrait, QueryFilter, QueryOrder,
    QuerySelect,
};
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;

pub use super::_entities::event_lucky_draw_winners::{self, ActiveModel, Column, Entity, Model};
use crate::{errors::AppError, extractors::valid_json::clean_single_line};

pub type EventLuckyDrawWinners = Entity;

pub const FORFEIT_REASON_MAX_LEN: usize = 200;
pub const MAX_DRAW_BATCH_SIZE: u32 = 10;

impl sea_orm::ActiveModelBehavior for ActiveModel {}

/// Lifecycle state of a drawn prize winner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum LuckyDrawWinnerStatus {
    Won,
    Claimed,
    ForfeitedAbsent,
}

impl LuckyDrawWinnerStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Won => "won",
            Self::Claimed => "claimed",
            Self::ForfeitedAbsent => "forfeited_absent",
        }
    }

    /// True while this row counts against a prize's open quantity (`won` or `claimed`).
    #[must_use]
    pub const fn counts_toward_prize_quota(self) -> bool {
        matches!(self, Self::Won | Self::Claimed)
    }
}

impl FromStr for LuckyDrawWinnerStatus {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "won" => Ok(Self::Won),
            "claimed" => Ok(Self::Claimed),
            "forfeited_absent" => Ok(Self::ForfeitedAbsent),
            other => Err(AppError::Internal(format!(
                "unknown event_lucky_draw_winners.status: {other}"
            ))),
        }
    }
}

/// Validate and normalize an optional forfeit reason (`1..=200` chars if provided, single line).
///
/// # Errors
/// Returns `400 validation_failed` if control chars or > 200 chars.
pub fn validate_forfeit_reason(raw: Option<&str>) -> Result<Option<String>, AppError> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    let normalized = clean_single_line(raw).map_err(|_| {
        AppError::validation(
            "reason",
            "invalid_characters",
            "Forfeit reason must be a single line without control characters.",
        )
    })?;
    let trimmed = normalized.trim().to_string();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().count() > FORFEIT_REASON_MAX_LEN {
        return Err(AppError::validation(
            "reason",
            "length",
            "Forfeit reason must not exceed 200 characters.",
        ));
    }
    Ok(Some(trimmed))
}

impl Model {
    /// Parse the winner status enum safely.
    ///
    /// # Errors
    /// Returns `500` if the database value is corrupted.
    pub fn status_enum(&self) -> Result<LuckyDrawWinnerStatus, AppError> {
        LuckyDrawWinnerStatus::from_str(&self.status)
    }

    /// List all winner rows for an event ordered chronologically (`drawn_at DESC, id DESC`).
    ///
    /// # Errors
    /// A database error.
    pub async fn list_for_event<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
    ) -> Result<Vec<Self>, AppError> {
        Ok(Entity::find()
            .filter(Column::EventId.eq(event_id))
            .order_by_desc(Column::DrawnAt)
            .order_by_desc(Column::Id)
            .all(db)
            .await?)
    }

    /// Lock a single winner row scoped to `event_id` with `FOR UPDATE`.
    ///
    /// # Errors
    /// A database error, including `55P03` on lock timeout.
    pub async fn find_by_event_and_pid_for_update(
        tx: &DatabaseTransaction,
        event_id: i64,
        winner_pid: Uuid,
    ) -> Result<Option<Self>, AppError> {
        Ok(Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::Pid.eq(winner_pid))
            .lock_exclusive()
            .one(tx)
            .await?)
    }

    /// Load previously committed rows for an idempotent `draw_request_id` ordered by `slot_index ASC`.
    ///
    /// # Errors
    /// A database error.
    pub async fn find_by_request_id(
        tx: &DatabaseTransaction,
        event_id: i64,
        prize_id: i64,
        draw_request_id: Uuid,
    ) -> Result<Vec<Self>, AppError> {
        Ok(Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::PrizeId.eq(prize_id))
            .filter(Column::DrawRequestId.eq(draw_request_id))
            .order_by_asc(Column::SlotIndex)
            .all(tx)
            .await?)
    }
}
