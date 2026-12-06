//! Global sponsor & community partner catalog domain model (`P3-F01`).

use std::{cmp::Ordering, str::FromStr};

use reqwest::Url;
use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect};
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;

pub use super::_entities::sponsors::{self, ActiveModel, Column, Entity, Model, Relation};
use crate::{errors::AppError, extractors::listing::fold_vn_search};

pub const SPONSOR_NAME_MIN: usize = 2;
pub const SPONSOR_NAME_MAX: usize = 120;
pub const SPONSOR_DESCRIPTION_MAX: usize = 600;
pub const SPONSOR_URL_MAX: usize = 500;
pub const SPONSOR_PROMO_LABEL_MIN: usize = 2;
pub const SPONSOR_PROMO_LABEL_MAX: usize = 60;
pub const SPONSOR_CUSTOM_NOTE_MAX: usize = 240;
pub const SPONSOR_DISPLAY_ORDER_MAX: i32 = 10_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum SponsorStatus {
    Active,
    Archived,
}

impl SponsorStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Archived => "archived",
        }
    }
}

impl std::fmt::Display for SponsorStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for SponsorStatus {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "active" => Ok(Self::Active),
            "archived" => Ok(Self::Archived),
            other => Err(AppError::Internal(format!(
                "unknown sponsors status: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum CommunityPartnerTier {
    Principal,
    Community,
    Venue,
    Media,
    Ecosystem,
}

impl CommunityPartnerTier {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Principal => "principal",
            Self::Community => "community",
            Self::Venue => "venue",
            Self::Media => "media",
            Self::Ecosystem => "ecosystem",
        }
    }

    #[must_use]
    pub const fn rank(self) -> i32 {
        match self {
            Self::Principal => 0,
            Self::Community => 1,
            Self::Venue => 2,
            Self::Media => 3,
            Self::Ecosystem => 4,
        }
    }
}

impl std::fmt::Display for CommunityPartnerTier {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for CommunityPartnerTier {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "principal" => Ok(Self::Principal),
            "community" => Ok(Self::Community),
            "venue" => Ok(Self::Venue),
            "media" => Ok(Self::Media),
            "ecosystem" => Ok(Self::Ecosystem),
            _ => Err(AppError::validation(
                "community_partner_tier",
                "invalid_value",
                "Community partner tier must be principal, community, venue, media, or ecosystem.",
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum EventSponsorTier {
    Platinum,
    Gold,
    Silver,
    Venue,
    Community,
    Swag,
    Media,
}

impl EventSponsorTier {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Platinum => "platinum",
            Self::Gold => "gold",
            Self::Silver => "silver",
            Self::Venue => "venue",
            Self::Community => "community",
            Self::Swag => "swag",
            Self::Media => "media",
        }
    }

    #[must_use]
    pub const fn rank(self) -> i32 {
        match self {
            Self::Platinum => 0,
            Self::Gold => 1,
            Self::Silver => 2,
            Self::Venue => 3,
            Self::Community => 4,
            Self::Swag => 5,
            Self::Media => 6,
        }
    }

    #[must_use]
    pub const fn display_label(self) -> &'static str {
        match self {
            Self::Platinum => "Platinum",
            Self::Gold => "Gold",
            Self::Silver => "Silver",
            Self::Venue => "Venue",
            Self::Community => "Community",
            Self::Swag => "Swag",
            Self::Media => "Media",
        }
    }
}

impl std::fmt::Display for EventSponsorTier {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for EventSponsorTier {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "platinum" => Ok(Self::Platinum),
            "gold" => Ok(Self::Gold),
            "silver" => Ok(Self::Silver),
            "venue" => Ok(Self::Venue),
            "community" => Ok(Self::Community),
            "swag" => Ok(Self::Swag),
            "media" => Ok(Self::Media),
            _ => Err(AppError::validation(
                "tier",
                "invalid_value",
                "Sponsor tier must be platinum, gold, silver, venue, community, swag, or media.",
            )),
        }
    }
}

/// Fold a trimmed sponsor display name for Vietnamese/Latin diacritic-insensitive trigram search.
#[must_use]
pub fn fold_sponsor_name(name: &str) -> String {
    let trimmed = name.trim();
    let folded = fold_vn_search(trimmed);
    let collapsed = folded.trim();
    let base = if collapsed.is_empty() {
        trimmed.to_lowercase()
    } else {
        collapsed.to_string()
    };
    base.chars().take(240).collect()
}

/// Validate a required single-line sponsor name (`2..=120` chars).
///
/// # Errors
/// Returns `400 validation_failed` on field `"name"`.
pub fn normalize_sponsor_name(raw: &str) -> Result<String, AppError> {
    let trimmed = raw.trim();
    if trimmed.chars().any(char::is_control) {
        return Err(AppError::validation(
            "name",
            "invalid_characters",
            "Sponsor name cannot contain line breaks or control characters.",
        ));
    }
    let count = trimmed.chars().count();
    if !(SPONSOR_NAME_MIN..=SPONSOR_NAME_MAX).contains(&count) {
        return Err(AppError::validation(
            "name",
            "length",
            "Sponsor name must be between 2 and 120 characters.",
        ));
    }
    Ok(trimmed.to_string())
}

/// Normalize an optional plain-text description (`<= 600` chars).
///
/// # Errors
/// Returns `400 validation_failed` on field `"description"`.
pub fn normalize_description(raw: Option<String>) -> Result<Option<String>, AppError> {
    let Some(val) = raw else {
        return Ok(None);
    };
    let trimmed = val.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    {
        return Err(AppError::validation(
            "description",
            "invalid_characters",
            "Description contains unsupported control characters.",
        ));
    }
    if trimmed.chars().count() > SPONSOR_DESCRIPTION_MAX {
        return Err(AppError::validation(
            "description",
            "length",
            "Description must not exceed 600 characters.",
        ));
    }
    Ok(Some(trimmed.to_string()))
}

/// Normalize a PATCH description (`None` = unchanged, `Some(None)` / blank = clear).
///
/// # Errors
/// Returns `400 validation_failed` on field `"description"`.
pub fn normalize_description_patch(
    raw: Option<Option<String>>,
) -> Result<Option<Option<String>>, AppError> {
    match raw {
        None => Ok(None),
        Some(None) => Ok(Some(None)),
        Some(Some(val)) => normalize_description(Some(val)).map(Some),
    }
}

/// Normalize a single-line optional CTA label (`2..=60` chars).
///
/// # Errors
/// Returns `400 validation_failed` on `field`.
pub fn normalize_promo_label(
    field: &'static str,
    raw: Option<String>,
) -> Result<Option<String>, AppError> {
    let Some(val) = raw else {
        return Ok(None);
    };
    let trimmed = val.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().any(char::is_control) {
        return Err(AppError::validation(
            field,
            "invalid_characters",
            "Promo label cannot contain line breaks or control characters.",
        ));
    }
    let count = trimmed.chars().count();
    if !(SPONSOR_PROMO_LABEL_MIN..=SPONSOR_PROMO_LABEL_MAX).contains(&count) {
        return Err(AppError::validation(
            field,
            "length",
            "Promo label must be between 2 and 60 characters.",
        ));
    }
    Ok(Some(trimmed.to_string()))
}

/// Normalize a PATCH promo label (`None` = unchanged, `Some(None)` / blank = clear).
///
/// # Errors
/// Returns `400 validation_failed` on `field`.
pub fn normalize_promo_label_patch(
    field: &'static str,
    raw: Option<Option<String>>,
) -> Result<Option<Option<String>>, AppError> {
    match raw {
        None => Ok(None),
        Some(None) => Ok(Some(None)),
        Some(Some(val)) => normalize_promo_label(field, Some(val)).map(Some),
    }
}

/// Normalize a single-line optional custom note for an event sponsor (`1..=240` chars).
///
/// # Errors
/// Returns `400 validation_failed` on `"custom_note"`.
pub fn normalize_custom_note(raw: Option<String>) -> Result<Option<String>, AppError> {
    let Some(val) = raw else {
        return Ok(None);
    };
    let trimmed = val.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().any(char::is_control) {
        return Err(AppError::validation(
            "custom_note",
            "invalid_characters",
            "Custom note cannot contain line breaks or control characters.",
        ));
    }
    if trimmed.chars().count() > SPONSOR_CUSTOM_NOTE_MAX {
        return Err(AppError::validation(
            "custom_note",
            "length",
            "Custom note must not exceed 240 characters.",
        ));
    }
    Ok(Some(trimmed.to_string()))
}

/// Normalize a PATCH custom note (`None` = unchanged, `Some(None)` / blank = clear).
///
/// # Errors
/// Returns `400 validation_failed` on `"custom_note"`.
pub fn normalize_custom_note_patch(
    raw: Option<Option<String>>,
) -> Result<Option<Option<String>>, AppError> {
    match raw {
        None => Ok(None),
        Some(None) => Ok(Some(None)),
        Some(Some(val)) => normalize_custom_note(Some(val)).map(Some),
    }
}

fn is_disallowed_public_host(host: &str) -> bool {
    let lower = host.to_ascii_lowercase();
    if lower.is_empty()
        || lower.starts_with('[')
        || lower.parse::<std::net::IpAddr>().is_ok()
        || lower == "localhost"
        || lower.ends_with(".localhost")
        || lower.ends_with(".local")
        || lower.ends_with(".internal")
        || !lower.contains('.')
    {
        return true;
    }
    false
}

/// Validate an optional external URL strictly (`https://` scheme via `Url::parse`, non-empty
/// public domain host, no embedded credentials, no control/whitespace characters, `<= max_len` chars).
///
/// # Errors
/// Returns `400 validation_failed` on `field`.
pub fn normalize_public_https_url_with_limit(
    field: &'static str,
    raw: Option<String>,
    max_len: usize,
) -> Result<Option<String>, AppError> {
    let Some(val) = raw else {
        return Ok(None);
    };
    let trimmed = val.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().count() > max_len {
        return Err(AppError::validation(
            field,
            "length",
            format!("The URL must not exceed {max_len} characters.").as_str(),
        ));
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(AppError::validation(
            field,
            "invalid_url",
            "The URL must not contain spaces or control characters.",
        ));
    }
    let parsed = Url::parse(trimmed)
        .map_err(|_| AppError::validation(field, "invalid_url", "The URL is malformed."))?;
    if parsed.scheme() != "https" {
        return Err(AppError::validation(
            field,
            "https_required",
            "The URL must use https://.",
        ));
    }
    let raw_authority = trimmed[8..].split(['/', '?', '#']).next().unwrap_or("");
    if !parsed.username().is_empty() || parsed.password().is_some() || raw_authority.contains('@') {
        return Err(AppError::validation(
            field,
            "invalid_url",
            "URLs with embedded credentials are not allowed.",
        ));
    }
    let Some(host) = parsed.host_str() else {
        return Err(AppError::validation(
            field,
            "invalid_url",
            "The URL must include a public HTTPS host.",
        ));
    };
    if is_disallowed_public_host(host) {
        return Err(AppError::validation(
            field,
            "invalid_url",
            "The URL must target a public HTTPS domain.",
        ));
    }
    let canonical = if trimmed.starts_with("https://") {
        trimmed.to_string()
    } else {
        format!("https://{}", &trimmed[8..])
    };
    Ok(Some(canonical))
}

/// Validate an optional external URL strictly (`https://` scheme via `Url::parse`, non-empty
/// public domain host, no embedded credentials, no control/whitespace characters, `<= 500` chars).
///
/// # Errors
/// Returns `400 validation_failed` on `field`.
pub fn normalize_public_https_url(
    field: &'static str,
    raw: Option<String>,
) -> Result<Option<String>, AppError> {
    normalize_public_https_url_with_limit(field, raw, SPONSOR_URL_MAX)
}

/// Normalize a PATCH URL (`None` = unchanged, `Some(None)` / blank = clear).
///
/// # Errors
/// Returns `400 validation_failed` on `field`.
pub fn normalize_public_https_url_patch(
    field: &'static str,
    raw: Option<Option<String>>,
) -> Result<Option<Option<String>>, AppError> {
    match raw {
        None => Ok(None),
        Some(None) => Ok(Some(None)),
        Some(Some(val)) => normalize_public_https_url(field, Some(val)).map(Some),
    }
}

/// Ensure a CTA label is only stored alongside a corresponding CTA URL.
///
/// # Errors
/// Returns `400 validation_failed` on `label_field` (`code = "promo_url_required"`).
pub fn validate_promo_pair(
    promo_url: Option<&str>,
    promo_label: Option<&str>,
    label_field: &'static str,
) -> Result<(), AppError> {
    if promo_label.is_some() && promo_url.is_none() {
        return Err(AppError::validation(
            label_field,
            "promo_url_required",
            "A promo URL is required when setting a promo label.",
        ));
    }
    Ok(())
}

/// Validate `0..=10000` display ordering values.
///
/// # Errors
/// Returns `400 validation_failed` on `field` (`code = "range"`).
pub fn validate_display_order(field: &'static str, order: i32) -> Result<i32, AppError> {
    if !(0..=SPONSOR_DISPLAY_ORDER_MAX).contains(&order) {
        return Err(AppError::validation(
            field,
            "range",
            "Display order must be between 0 and 10000.",
        ));
    }
    Ok(order)
}

/// Canonical comparator for two community partner records (tier rank, display_order, lowercase name, id).
#[must_use]
pub fn cmp_community_partner(a: &Model, b: &Model) -> Ordering {
    let rank_a = a
        .community_partner_tier
        .as_deref()
        .and_then(|s| s.parse::<CommunityPartnerTier>().ok())
        .map_or(99, CommunityPartnerTier::rank);
    let rank_b = b
        .community_partner_tier
        .as_deref()
        .and_then(|s| s.parse::<CommunityPartnerTier>().ok())
        .map_or(99, CommunityPartnerTier::rank);

    rank_a
        .cmp(&rank_b)
        .then_with(|| a.community_display_order.cmp(&b.community_display_order))
        .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        .then_with(|| a.id.cmp(&b.id))
}

/// Find a sponsor by its public UUID.
///
/// # Errors
/// Returns `DbErr` on database failures.
pub async fn find_by_pid<C: ConnectionTrait>(db: &C, pid: Uuid) -> Result<Option<Model>, AppError> {
    Ok(Entity::find().filter(Column::Pid.eq(pid)).one(db).await?)
}

/// Lock and fetch a single sponsor row `FOR UPDATE` by public UUID.
///
/// # Errors
/// Returns `SponsorNotFound` (`404`) when no row exists, or a database error.
pub async fn lock_by_pid<C: ConnectionTrait>(db: &C, pid: Uuid) -> Result<Model, AppError> {
    Entity::find()
        .filter(Column::Pid.eq(pid))
        .lock_exclusive()
        .one(db)
        .await?
        .ok_or(AppError::SponsorNotFound)
}

/// Lock multiple sponsor rows `FOR SHARE` in deterministic ascending `id` order.
///
/// # Errors
/// Returns a database error if locking fails.
pub async fn lock_many_shared_by_ids<C: ConnectionTrait>(
    db: &C,
    mut ids: Vec<i64>,
) -> Result<Vec<Model>, AppError> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    ids.sort_unstable();
    ids.dedup();
    Ok(Entity::find()
        .filter(Column::Id.is_in(ids))
        .order_by_asc(Column::Id)
        .lock_shared()
        .all(db)
        .await?)
}

/// List all active community partners ordered by canonical tier precedence and display order.
///
/// # Errors
/// Returns a database error if querying fails.
pub async fn list_active_community_partners<C: ConnectionTrait>(
    db: &C,
) -> Result<Vec<Model>, AppError> {
    let mut rows = Entity::find()
        .filter(Column::Status.eq(SponsorStatus::Active.as_str()))
        .filter(Column::IsCommunityPartner.eq(true))
        .order_by_asc(Column::CommunityDisplayOrder)
        .order_by_asc(Column::Id)
        .all(db)
        .await?;
    rows.sort_by(cmp_community_partner);
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enum_round_trips_and_tier_ranks() {
        for (raw, status) in [
            ("active", SponsorStatus::Active),
            ("archived", SponsorStatus::Archived),
        ] {
            assert_eq!(SponsorStatus::from_str(raw).unwrap(), status);
            assert_eq!(status.as_str(), raw);
        }
        assert!(SponsorStatus::from_str("deleted").is_err());

        let cp_order = ["principal", "community", "venue", "media", "ecosystem"];
        for (idx, raw) in cp_order.iter().enumerate() {
            let tier = CommunityPartnerTier::from_str(raw).unwrap();
            assert_eq!(tier.as_str(), *raw);
            assert_eq!(tier.rank(), i32::try_from(idx).unwrap());
        }
        assert!(CommunityPartnerTier::from_str("platinum").is_err());

        let ev_order = [
            "platinum",
            "gold",
            "silver",
            "venue",
            "community",
            "swag",
            "media",
        ];
        for (idx, raw) in ev_order.iter().enumerate() {
            let tier = EventSponsorTier::from_str(raw).unwrap();
            assert_eq!(tier.as_str(), *raw);
            assert_eq!(tier.rank(), i32::try_from(idx).unwrap());
        }
        assert!(EventSponsorTier::from_str("unknown").is_err());
    }

    #[test]
    fn url_validator_accepts_public_https_and_rejects_unsafe_inputs() {
        assert_eq!(
            normalize_public_https_url(
                "website_url",
                Some("  HTTPS://aws.amazon.com/events?ref=fcaj  ".to_string())
            )
            .unwrap()
            .as_deref(),
            Some("https://aws.amazon.com/events?ref=fcaj")
        );
        assert_eq!(
            normalize_public_https_url("website_url", Some("   ".to_string())).unwrap(),
            None
        );

        for bad in [
            "http://aws.amazon.com",
            "javascript:alert(1)",
            "data:text/html,<script>",
            "https://user:pass@aws.amazon.com",
            "https://@aws.amazon.com",
            "https://localhost/admin",
            "https://sponsor.local/path",
            "https://127.0.0.1/path",
            "https://[::1]/path",
            "https://intranet/path",
            "https://aws.amazon.com/\nfoo",
            "https://aws.amazon.com/foo bar",
        ] {
            assert!(
                normalize_public_https_url("website_url", Some(bad.to_string())).is_err(),
                "must reject {bad}"
            );
        }
    }

    #[test]
    fn promo_pair_and_vn_fold_validation() {
        assert!(validate_promo_pair(None, Some("We're hiring"), "promo_label").is_err());
        assert!(validate_promo_pair(Some("https://example.com"), None, "promo_label").is_ok());
        assert!(
            validate_promo_pair(Some("https://example.com"), Some("Hiring"), "promo_label").is_ok()
        );
        assert_eq!(
            fold_sponsor_name("  Công Ty Điện Toán Đám Mây  "),
            "cong ty dien toan dam may"
        );
    }
}
