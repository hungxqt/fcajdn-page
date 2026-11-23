use serde::Deserialize;

use crate::models::{
    attendee_applications::{REASON_MAX_LENGTH, REASON_MIN_LENGTH, REVIEW_NOTE_MAX_LENGTH},
    events::CAPACITY_MAX,
};

pub const MAX_APPLICATIONS_PER_EVENT_LIMIT: u64 = 20;
pub const REGISTRATION_MAX_BATCH_REVIEW_LIMIT: usize = 50;
pub const STALE_PENDING_HOURS_MIN: u32 = 1;
pub const STALE_PENDING_HOURS_MAX: u32 = 720;

/// `settings.registration` (design 13.4.4).
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct RegistrationSettings {
    pub reason_min_length: usize,
    pub reason_max_length: usize,
    pub review_note_max_length: usize,
    pub max_applications_per_event: u64,
    pub max_batch_review: usize,
    pub default_stale_pending_hours: u32,
}

impl Default for RegistrationSettings {
    fn default() -> Self {
        Self {
            reason_min_length: REASON_MIN_LENGTH,
            reason_max_length: REASON_MAX_LENGTH,
            review_note_max_length: REVIEW_NOTE_MAX_LENGTH,
            max_applications_per_event: 5,
            max_batch_review: REGISTRATION_MAX_BATCH_REVIEW_LIMIT,
            default_stale_pending_hours: 48,
        }
    }
}

impl RegistrationSettings {
    /// Validate `settings.registration` ranges (design 13.4.4).
    ///
    /// Configuration may only narrow the database CHECK constraints
    /// (`REASON_MIN_LENGTH..=REASON_MAX_LENGTH`, `1..=REVIEW_NOTE_MAX_LENGTH`),
    /// `max_applications_per_event` must stay within `1..=20`,
    /// `max_batch_review` within `1..=50`, and `default_stale_pending_hours` within `1..=720`.
    ///
    /// # Errors
    /// A message containing `settings.registration.<key>` for the offending field.
    pub fn validate(&self) -> std::result::Result<(), String> {
        if self.reason_min_length < REASON_MIN_LENGTH {
            return Err(format!(
                "settings.registration.reason_min_length must be at least {REASON_MIN_LENGTH}"
            ));
        }
        if self.reason_max_length > REASON_MAX_LENGTH {
            return Err(format!(
                "settings.registration.reason_max_length must be at most {REASON_MAX_LENGTH}"
            ));
        }
        if self.reason_min_length > self.reason_max_length {
            return Err(
                "settings.registration.reason_min_length must not exceed settings.registration.reason_max_length"
                    .to_string(),
            );
        }
        if !(1..=REVIEW_NOTE_MAX_LENGTH).contains(&self.review_note_max_length) {
            return Err(format!(
                "settings.registration.review_note_max_length must be between 1 and {REVIEW_NOTE_MAX_LENGTH}"
            ));
        }
        if !(1..=MAX_APPLICATIONS_PER_EVENT_LIMIT).contains(&self.max_applications_per_event) {
            return Err(format!(
                "settings.registration.max_applications_per_event must be between 1 and {MAX_APPLICATIONS_PER_EVENT_LIMIT}"
            ));
        }
        if !(1..=REGISTRATION_MAX_BATCH_REVIEW_LIMIT).contains(&self.max_batch_review) {
            return Err(format!(
                "settings.registration.max_batch_review must be between 1 and {REGISTRATION_MAX_BATCH_REVIEW_LIMIT}"
            ));
        }
        if !(STALE_PENDING_HOURS_MIN..=STALE_PENDING_HOURS_MAX)
            .contains(&self.default_stale_pending_hours)
        {
            return Err(format!(
                "settings.registration.default_stale_pending_hours must be between {STALE_PENDING_HOURS_MIN} and {STALE_PENDING_HOURS_MAX}"
            ));
        }
        Ok(())
    }
}

/// Curated participation limits and stalled-review settings (`settings.participation`).
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct ParticipationSettings {
    /// Age threshold in hours before a `pending` application is flagged `is_stalled` (`1..=720`).
    pub pending_review_threshold_hours: i64,
    /// Global hard ceiling on physical venue capacity (`1..=100_000`).
    pub max_venue_capacity: i32,
}

impl Default for ParticipationSettings {
    fn default() -> Self {
        Self {
            pending_review_threshold_hours: 48,
            max_venue_capacity: CAPACITY_MAX,
        }
    }
}

impl ParticipationSettings {
    /// Effective physical venue ceiling: `min(global_max, coalesce(event_venue_limit, global_max))`.
    #[must_use]
    pub fn effective_venue_limit(&self, event_venue_limit: Option<i32>) -> i32 {
        event_venue_limit.map_or(self.max_venue_capacity, |limit| {
            limit.min(self.max_venue_capacity)
        })
    }

    /// Pending review threshold expressed in seconds (`pending_review_threshold_hours * 3600`).
    #[must_use]
    pub fn pending_review_threshold_seconds(&self) -> i64 {
        self.pending_review_threshold_hours
            .max(1)
            .saturating_mul(3600)
    }

    /// Validate `settings.participation` ranges.
    ///
    /// # Errors
    /// A message containing `settings.participation.<key>` for the offending field.
    pub fn validate(&self) -> std::result::Result<(), String> {
        if !(1..=720).contains(&self.pending_review_threshold_hours) {
            return Err(
                "settings.participation.pending_review_threshold_hours must be between 1 and 720"
                    .to_string(),
            );
        }
        if !(1..=CAPACITY_MAX).contains(&self.max_venue_capacity) {
            return Err(format!(
                "settings.participation.max_venue_capacity must be between 1 and {CAPACITY_MAX}"
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn participation_settings_validation_and_helpers() {
        let def = ParticipationSettings::default();
        assert!(def.validate().is_ok());
        assert_eq!(def.effective_venue_limit(None), 100_000);
        assert_eq!(def.effective_venue_limit(Some(500)), 500);
        assert_eq!(def.effective_venue_limit(Some(200_000)), 100_000);
        assert_eq!(def.pending_review_threshold_seconds(), 48 * 3600);

        let reject = |edit: fn(&mut ParticipationSettings), key: &str| {
            let mut s = ParticipationSettings::default();
            edit(&mut s);
            let err = s.validate().expect_err("expected validation failure");
            assert!(err.contains(key), "missing {key} in: {err}");
        };
        reject(
            |s| s.pending_review_threshold_hours = 0,
            "pending_review_threshold_hours",
        );
        reject(|s| s.max_venue_capacity = 0, "max_venue_capacity");
    }

    #[test]
    fn registration_settings_validation_and_defaults() {
        let def = RegistrationSettings::default();
        assert!(def.validate().is_ok());
        assert_eq!(def.max_batch_review, 50);
        assert_eq!(def.default_stale_pending_hours, 48);

        let reject = |edit: fn(&mut RegistrationSettings), key: &str| {
            let mut r = RegistrationSettings::default();
            edit(&mut r);
            let err = r.validate().expect_err("expected validation failure");
            assert!(err.contains(key), "missing {key} in: {err}");
        };
        reject(|r| r.max_batch_review = 0, "max_batch_review");
        reject(|r| r.max_batch_review = 51, "max_batch_review");
        reject(
            |r| r.default_stale_pending_hours = 0,
            "default_stale_pending_hours",
        );
        reject(
            |r| r.default_stale_pending_hours = 721,
            "default_stale_pending_hours",
        );
    }
}
