//! Per-event Kiosk mode configuration domain logic (`P3-F02`).

use std::str::FromStr;

use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, QuerySelect};
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;

use crate::{errors::AppError, models::_entities::events};

pub use super::_entities::event_kiosk_configs::{ActiveModel, Column, Entity, Model};
pub type EventKioskConfigs = Entity;

pub const AUTO_RESET_MIN_SECONDS: i16 = 2;
pub const AUTO_RESET_MAX_SECONDS: i16 = 15;
pub const AUTO_RESET_DEFAULT_SECONDS: i16 = 4;
pub const KIOSK_PIN_MIN_LEN: usize = 6;
pub const KIOSK_PIN_MAX_LEN: usize = 8;
pub const KIOSK_UNLOCK_MAX_FAILED_ATTEMPTS: i16 = 5;
pub const KIOSK_UNLOCK_COOLDOWN_SECONDS: i64 = 300;

/// Supported badge print sheet & thermal layouts (`P3-F02`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, Default)]
pub enum BadgeLayout {
    #[default]
    #[serde(rename = "a4_8up")]
    A48up,
    #[serde(rename = "a4_4up")]
    A44up,
    #[serde(rename = "letter_8up")]
    Letter8up,
    #[serde(rename = "letter_4up")]
    Letter4up,
    #[serde(rename = "thermal_100x62")]
    Thermal100x62,
    #[serde(rename = "thermal_4x3")]
    Thermal4x3,
}

impl BadgeLayout {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::A48up => "a4_8up",
            Self::A44up => "a4_4up",
            Self::Letter8up => "letter_8up",
            Self::Letter4up => "letter_4up",
            Self::Thermal100x62 => "thermal_100x62",
            Self::Thermal4x3 => "thermal_4x3",
        }
    }
}

impl FromStr for BadgeLayout {
    type Err = AppError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim() {
            "a4_8up" => Ok(Self::A48up),
            "a4_4up" => Ok(Self::A44up),
            "letter_8up" => Ok(Self::Letter8up),
            "letter_4up" => Ok(Self::Letter4up),
            "thermal_100x62" => Ok(Self::Thermal100x62),
            "thermal_4x3" => Ok(Self::Thermal4x3),
            _ => Err(AppError::validation(
                "default_badge_layout",
                "invalid_badge_layout",
                "Badge layout must be a4_8up, a4_4up, letter_8up, letter_4up, thermal_100x62, or thermal_4x3.",
            )),
        }
    }
}

/// Validate a numeric 6-8 digit kiosk exit PIN.
///
/// # Errors
/// Returns `AppError::ValidationFailed` if the PIN is not 6 to 8 ASCII digits.
pub fn validate_exit_pin(raw: &str) -> Result<String, AppError> {
    if !(KIOSK_PIN_MIN_LEN..=KIOSK_PIN_MAX_LEN).contains(&raw.len())
        || !raw.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(AppError::validation(
            "exit_pin",
            "invalid_kiosk_pin_format",
            "Exit PIN must be 6 to 8 numeric digits.",
        ));
    }
    Ok(raw.to_string())
}

/// Validate auto-reset screen dwell seconds (`2..=15`).
///
/// # Errors
/// Returns `AppError::ValidationFailed` when outside `[2, 15]`.
pub fn validate_auto_reset_seconds(seconds: i16) -> Result<i16, AppError> {
    if !(AUTO_RESET_MIN_SECONDS..=AUTO_RESET_MAX_SECONDS).contains(&seconds) {
        return Err(AppError::validation(
            "auto_reset_seconds",
            "range",
            "Auto-reset dwell time must be between 2 and 15 seconds.",
        ));
    }
    Ok(seconds)
}

impl Model {
    /// Fetch kiosk configuration by internal `event_id`.
    ///
    /// # Errors
    /// Propagates database errors.
    pub async fn find_by_event_id<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
    ) -> Result<Option<Self>, AppError> {
        Ok(Entity::find()
            .filter(Column::EventId.eq(event_id))
            .one(db)
            .await?)
    }

    /// Enforce `allow_manual_lookup` when the current session is kiosk-locked.
    ///
    /// # Errors
    /// Returns `KioskManualLookupDisabled` if kiosk-locked and manual lookup is turned off.
    pub async fn ensure_manual_lookup_allowed_when_locked<C: ConnectionTrait>(
        db: &C,
        event_pid: Uuid,
        locked_event_id: Option<i64>,
    ) -> Result<(), AppError> {
        let Some(locked_id) = locked_event_id else {
            return Ok(());
        };
        let event_id: Option<i64> = events::Entity::find()
            .filter(events::Column::Pid.eq(event_pid))
            .select_only()
            .column(events::Column::Id)
            .into_tuple()
            .one(db)
            .await?;
        if event_id != Some(locked_id) {
            return Err(AppError::KioskSessionLocked);
        }
        if let Some(cfg) = Self::find_by_event_id(db, locked_id).await? {
            if !cfg.allow_manual_lookup {
                return Err(AppError::KioskManualLookupDisabled);
            }
        }
        Ok(())
    }

    /// Parse stored `default_badge_layout`, falling back safely on unexpected values.
    #[must_use]
    pub fn badge_layout(&self) -> BadgeLayout {
        BadgeLayout::from_str(&self.default_badge_layout).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_pin_validation_requires_6_to_8_ascii_digits() {
        assert_eq!(validate_exit_pin("123456").unwrap(), "123456");
        assert_eq!(validate_exit_pin("00429912").unwrap(), "00429912");
        assert!(validate_exit_pin("12345").is_err());
        assert!(validate_exit_pin("123456789").is_err());
        assert!(validate_exit_pin("12345a").is_err());
        assert!(validate_exit_pin(" 123456").is_err());
    }

    #[test]
    fn auto_reset_bounds_enforced() {
        assert_eq!(validate_auto_reset_seconds(2).unwrap(), 2);
        assert_eq!(validate_auto_reset_seconds(15).unwrap(), 15);
        assert!(validate_auto_reset_seconds(1).is_err());
        assert!(validate_auto_reset_seconds(16).is_err());
    }

    #[test]
    fn badge_layout_round_trips_all_variants() {
        for raw in [
            "a4_8up",
            "a4_4up",
            "letter_8up",
            "letter_4up",
            "thermal_100x62",
            "thermal_4x3",
        ] {
            assert_eq!(BadgeLayout::from_str(raw).unwrap().as_str(), raw);
        }
        assert!(BadgeLayout::from_str("a3_16up").is_err());
    }
}
