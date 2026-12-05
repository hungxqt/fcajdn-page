//! Referral / ambassador code domain model (`referral_codes`, `P2-F05`).

use sea_orm::{
    ColumnTrait, Condition, ConnectionTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect,
};
use uuid::Uuid;

pub use super::_entities::referral_codes::{self, ActiveModel, Column, Entity, Model};
use crate::{
    errors::AppError,
    extractors::valid_json::clean_single_line,
    models::attribution::{
        is_valid_ref_code_slug, ActiveReferralCodeMatch, PartnerCategory, LABEL_MAX_LEN,
        LABEL_MIN_LEN,
    },
};

pub type ReferralCodes = Entity;

impl sea_orm::ActiveModelBehavior for ActiveModel {}

/// Normalize and strictly validate an organizer-supplied referral code slug.
///
/// # Errors
/// Returns `400 validation_failed` if the code contains disallowed characters or does not match
/// `^[a-z0-9][a-z0-9_-]{1,39}$`.
pub fn validate_referral_code_slug(raw: &str) -> Result<String, AppError> {
    let single = clean_single_line(raw).map_err(|_| {
        AppError::validation(
            "code",
            "invalid_characters",
            "Referral code must be a single line without control characters.",
        )
    })?;
    let normalized = single.trim().to_ascii_lowercase();
    if !is_valid_ref_code_slug(&normalized) {
        return Err(AppError::validation(
            "code",
            "invalid_format",
            "Referral code must be 2-40 chars using lowercase letters, digits, '-' or '_', starting with a letter or digit.",
        ));
    }
    Ok(normalized)
}

/// Validate and trim a referral code human-readable label (`2..=120` chars, single line).
///
/// # Errors
/// Returns `400 validation_failed` if the label contains control characters or is outside `2..=120` chars.
pub fn validate_referral_label(raw: &str) -> Result<String, AppError> {
    let single = clean_single_line(raw).map_err(|_| {
        AppError::validation(
            "label",
            "invalid_characters",
            "Label must be a single line without control characters.",
        )
    })?;
    let trimmed = single.trim().to_string();
    let len = trimmed.chars().count();
    if !(LABEL_MIN_LEN..=LABEL_MAX_LEN).contains(&len) {
        return Err(AppError::validation(
            "label",
            "length",
            "Label must be between 2 and 120 characters.",
        ));
    }
    Ok(trimmed)
}

/// Parse and validate a `partner_category` value.
///
/// # Errors
/// Returns `400 validation_failed` when `raw` is not a recognized category.
pub fn validate_partner_category(raw: &str) -> Result<PartnerCategory, AppError> {
    PartnerCategory::parse(raw).ok_or_else(|| {
        AppError::validation(
            "partner_category",
            "invalid_value",
            "Partner category must be one of ambassador, speaker, university, community_partner, sponsor, social_campaign, or other.",
        )
    })
}

impl Model {
    /// Load a referral code by public UUID `pid`.
    ///
    /// # Errors
    /// Returns `404 referral_code_not_found` when absent or `DbErr` on query failure.
    pub async fn find_by_pid_required<C: ConnectionTrait>(
        db: &C,
        pid: Uuid,
    ) -> Result<Self, AppError> {
        Entity::find()
            .filter(Column::Pid.eq(pid))
            .one(db)
            .await?
            .ok_or(AppError::ReferralCodeNotFound)
    }

    /// Lock a referral code row (`FOR UPDATE`) by public UUID `pid`.
    ///
    /// # Errors
    /// Returns `404 referral_code_not_found` when absent or `DbErr` on query failure.
    pub async fn find_by_pid_for_update(
        tx: &sea_orm::DatabaseTransaction,
        pid: Uuid,
    ) -> Result<Self, AppError> {
        Entity::find()
            .filter(Column::Pid.eq(pid))
            .lock_exclusive()
            .one(tx)
            .await?
            .ok_or(AppError::ReferralCodeNotFound)
    }

    /// Resolve an active referral code for an event, preferring an event-scoped match over a
    /// community-wide (`event_id IS NULL`) fallback.
    ///
    /// # Errors
    /// Returns `DbErr` if the database lookup fails.
    pub async fn find_active_match_for_event<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        canonical_code: &str,
    ) -> Result<Option<ActiveReferralCodeMatch>, sea_orm::DbErr> {
        let mut candidates = Entity::find()
            .filter(Column::Code.eq(canonical_code))
            .filter(Column::IsActive.eq(true))
            .filter(
                Condition::any()
                    .add(Column::EventId.eq(event_id))
                    .add(Column::EventId.is_null()),
            )
            .order_by_asc(Column::Id)
            .limit(2)
            .all(db)
            .await?;

        // Deterministic scope precedence: event-scoped row beats community-wide (`event_id IS NULL`).
        if let Some(pos) = candidates.iter().position(|c| c.event_id == Some(event_id)) {
            let matched = candidates.swap_remove(pos);
            return Ok(Some(ActiveReferralCodeMatch {
                id: matched.id,
                code: matched.code,
            }));
        }

        Ok(candidates
            .into_iter()
            .next()
            .map(|c| ActiveReferralCodeMatch {
                id: c.id,
                code: c.code,
            }))
    }
}
