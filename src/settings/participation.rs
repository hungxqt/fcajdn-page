use serde::Deserialize;

use crate::models::{
    attendee_applications::{REASON_MAX_LENGTH, REASON_MIN_LENGTH, REVIEW_NOTE_MAX_LENGTH},
    events::CAPACITY_MAX,
};

pub const MAX_APPLICATIONS_PER_EVENT_LIMIT: u64 = 20;

/// `settings.registration` (design 13.4.4).
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct RegistrationSettings {
    pub reason_min_length: usize,
    pub reason_max_length: usize,
    pub review_note_max_length: usize,
    pub max_applications_per_event: u64,
}

impl Default for RegistrationSettings {
    fn default() -> Self {
        Self {
            reason_min_length: REASON_MIN_LENGTH,
            reason_max_length: REASON_MAX_LENGTH,
            review_note_max_length: REVIEW_NOTE_MAX_LENGTH,
            max_applications_per_event: 5,
        }
    }
}

impl RegistrationSettings {
    /// Validate `settings.registration` ranges (design 13.4.4).
    ///
    /// Configuration may only narrow the database CHECK constraints
    /// (`REASON_MIN_LENGTH..=REASON_MAX_LENGTH`, `1..=REVIEW_NOTE_MAX_LENGTH`),
    /// and `max_applications_per_event` must stay within `1..=20`.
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
}
