use serde::Deserialize;

use crate::models::{
    attendee_applications::{
        PROMOTION_OVERRIDE_REASON_MAX_LENGTH, REASON_MAX_LENGTH, REASON_MIN_LENGTH,
        REVIEW_NOTE_MAX_LENGTH,
    },
    events::CAPACITY_MAX,
};

pub const MAX_APPLICATIONS_PER_EVENT_LIMIT: u64 = 20;
pub const REGISTRATION_MAX_BATCH_REVIEW_LIMIT: usize = 50;
pub const STALE_PENDING_HOURS_MIN: u32 = 1;
pub const STALE_PENDING_HOURS_MAX: u32 = 720;

/// Upper bound of `settings.waitlist.max_batch_promote` (design 13.4.4, v1.7).
pub const WAITLIST_MAX_BATCH_PROMOTE_LIMIT: u64 = 100;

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

/// `settings.waitlist` (design 13.4.4, 13.4.6, v1.7 + v1.10).
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct WaitlistSettings {
    /// Upper bound of `count` of API-68 (`1..=100`).
    pub max_batch_promote: u64,
    /// Upper bound of `override_reason` of API-67 (`1..=500`).
    pub override_reason_max_length: usize,
    /// Maximum general `pending` entries allowed beyond `open_general_review_slots` (`0..=500`).
    pub max_over_capacity_pending_per_event: i64,
    /// Hard ceiling on total `eligible_general_pending_count` when manually promoting (`1..=2000`).
    pub max_outstanding_pending_per_event: i64,
    /// Age threshold in hours before a `pending` application is flagged `is_stalled` (`1..=720`).
    pub pending_review_threshold_hours: i64,
    /// Cooldown window in hours between `admin.stalled_pending_alert` outbox rows (`1..=168`).
    pub stalled_alert_cooldown_hours: i64,
    /// Global hard ceiling on physical venue capacity (`1..=100_000`).
    pub max_venue_capacity: i32,
    /// Maximum `registration_ids` per batch extra-slot grant (`API-86`, `1..=100`).
    pub max_batch_extra_slots: usize,
    /// Maximum events reconciled per `reconcile_waitlist` tick (`1..=500`).
    pub reconcile_batch_size: i64,
}

impl Default for WaitlistSettings {
    fn default() -> Self {
        Self {
            max_batch_promote: 50,
            override_reason_max_length: PROMOTION_OVERRIDE_REASON_MAX_LENGTH,
            max_over_capacity_pending_per_event: 50,
            max_outstanding_pending_per_event: 200,
            pending_review_threshold_hours: 48,
            stalled_alert_cooldown_hours: 24,
            max_venue_capacity: CAPACITY_MAX,
            max_batch_extra_slots: 50,
            reconcile_batch_size: 100,
        }
    }
}

impl WaitlistSettings {
    /// Effective physical venue ceiling: `min(global_max, coalesce(event_venue_limit, global_max))`.
    #[must_use]
    pub fn effective_venue_limit(&self, event_venue_limit: Option<i32>) -> i32 {
        event_venue_limit.map_or(self.max_venue_capacity, |limit| {
            limit.min(self.max_venue_capacity)
        })
    }

    /// Effective backlog cap for manual promotion (`API-67`/`API-68`).
    #[must_use]
    pub fn effective_pending_cap(&self, open_general_review_slots: i64) -> i64 {
        open_general_review_slots
            .max(0)
            .saturating_add(self.max_over_capacity_pending_per_event)
            .min(self.max_outstanding_pending_per_event)
    }

    /// Pending review threshold expressed in seconds (`pending_review_threshold_hours * 3600`).
    #[must_use]
    pub fn pending_review_threshold_seconds(&self) -> i64 {
        self.pending_review_threshold_hours
            .max(1)
            .saturating_mul(3600)
    }

    /// Validate `settings.waitlist` ranges.
    ///
    /// # Errors
    /// A message containing `settings.waitlist.<key>` for the offending field.
    pub fn validate(&self) -> std::result::Result<(), String> {
        if !(1..=WAITLIST_MAX_BATCH_PROMOTE_LIMIT).contains(&self.max_batch_promote) {
            return Err(format!(
                "settings.waitlist.max_batch_promote must be between 1 and {WAITLIST_MAX_BATCH_PROMOTE_LIMIT}"
            ));
        }
        if !(1..=PROMOTION_OVERRIDE_REASON_MAX_LENGTH).contains(&self.override_reason_max_length) {
            return Err(format!(
                "settings.waitlist.override_reason_max_length must be between 1 and {PROMOTION_OVERRIDE_REASON_MAX_LENGTH}"
            ));
        }
        if !(0..=500).contains(&self.max_over_capacity_pending_per_event) {
            return Err(
                "settings.waitlist.max_over_capacity_pending_per_event must be between 0 and 500"
                    .to_string(),
            );
        }
        if !(1..=2000).contains(&self.max_outstanding_pending_per_event)
            || self.max_outstanding_pending_per_event < self.max_over_capacity_pending_per_event
        {
            return Err(
                "settings.waitlist.max_outstanding_pending_per_event must be between 1 and 2000 \
                 and >= max_over_capacity_pending_per_event"
                    .to_string(),
            );
        }
        if !(1..=720).contains(&self.pending_review_threshold_hours) {
            return Err(
                "settings.waitlist.pending_review_threshold_hours must be between 1 and 720"
                    .to_string(),
            );
        }
        if !(1..=168).contains(&self.stalled_alert_cooldown_hours) {
            return Err(
                "settings.waitlist.stalled_alert_cooldown_hours must be between 1 and 168"
                    .to_string(),
            );
        }
        if !(1..=CAPACITY_MAX).contains(&self.max_venue_capacity) {
            return Err(format!(
                "settings.waitlist.max_venue_capacity must be between 1 and {CAPACITY_MAX}"
            ));
        }
        if !(1..=100).contains(&self.max_batch_extra_slots) {
            return Err(
                "settings.waitlist.max_batch_extra_slots must be between 1 and 100".to_string(),
            );
        }
        if !(1..=500).contains(&self.reconcile_batch_size) {
            return Err(
                "settings.waitlist.reconcile_batch_size must be between 1 and 500".to_string(),
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waitlist_settings_validation_and_helpers() {
        let def = WaitlistSettings::default();
        assert!(def.validate().is_ok());
        assert_eq!(def.effective_venue_limit(None), 100_000);
        assert_eq!(def.effective_venue_limit(Some(500)), 500);
        assert_eq!(def.effective_venue_limit(Some(200_000)), 100_000);
        assert_eq!(def.effective_pending_cap(0), 50);
        assert_eq!(def.effective_pending_cap(180), 200);
        assert_eq!(def.pending_review_threshold_seconds(), 48 * 3600);

        let reject = |edit: fn(&mut WaitlistSettings), key: &str| {
            let mut w = WaitlistSettings::default();
            edit(&mut w);
            let err = w.validate().expect_err("expected validation failure");
            assert!(err.contains(key), "missing {key} in: {err}");
        };
        reject(|w| w.max_batch_promote = 0, "max_batch_promote");
        reject(|w| w.max_batch_promote = 101, "max_batch_promote");
        reject(
            |w| w.override_reason_max_length = 0,
            "override_reason_max_length",
        );
        reject(
            |w| w.override_reason_max_length = 501,
            "override_reason_max_length",
        );
        reject(
            |w| w.max_over_capacity_pending_per_event = 501,
            "max_over_capacity_pending_per_event",
        );
        reject(
            |w| w.max_outstanding_pending_per_event = 10,
            "max_outstanding_pending_per_event",
        );
        reject(
            |w| w.pending_review_threshold_hours = 0,
            "pending_review_threshold_hours",
        );
        reject(
            |w| w.stalled_alert_cooldown_hours = 169,
            "stalled_alert_cooldown_hours",
        );
        reject(|w| w.max_venue_capacity = 0, "max_venue_capacity");
        reject(|w| w.max_batch_extra_slots = 101, "max_batch_extra_slots");
        reject(|w| w.reconcile_batch_size = 501, "reconcile_batch_size");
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
