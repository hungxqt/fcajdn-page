//! Event payload types, field validation, and capacity adjustment guards (`API-26`, `API-32`, `API-84`).

use chrono::{DateTime, Utc};
use serde_json::{json, Map, Value};

use crate::{
    errors::AppError,
    models::events::{EventStatus, LocationType, Model, CAPACITY_MIN},
    settings::AppSettings,
};

/// `location` of a request after validation. Fields that do not apply to `kind` are dropped by
/// [`LocationInput::normalized`] (design 8.6.3).
#[derive(Debug, Clone)]
pub struct LocationInput {
    pub kind: LocationType,
    pub venue_name: Option<String>,
    pub venue_address: Option<String>,
    pub online_url: Option<String>,
}

impl LocationInput {
    #[must_use]
    pub fn normalized(mut self) -> Self {
        match self.kind {
            LocationType::InPerson => self.online_url = None,
            LocationType::Online => {
                self.venue_name = None;
                self.venue_address = None;
            }
            LocationType::Hybrid => {}
        }
        self
    }
}

/// Validated, trimmed content of a new event.
#[derive(Debug)]
pub struct NewEvent {
    pub title: String,
    pub description: String,
    pub starts_at: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
    /// `None` means the default, `UTC`.
    pub timezone: Option<String>,
    pub location: LocationInput,
    pub capacity: i32,
    pub venue_capacity_limit: Option<i32>,
    pub registration_opens_at: Option<DateTime<Utc>>,
    pub registration_closes_at: Option<DateTime<Utc>>,
    pub selection_criteria_note: Option<String>,
    pub speaker_id: Option<String>,
    pub rsvp_reconfirmation_enabled: Option<bool>,
    pub rsvp_reconfirmation_lead_hours: Option<i32>,
    pub rsvp_reconfirmation_auto_release_enabled: Option<bool>,
    pub rsvp_reconfirmation_deadline_hours: Option<i32>,
}

/// A PATCH body. `None` = key absent (unchanged); for the double options `Some(None)` = explicit
/// `null` (clear).
#[derive(Debug, Default)]
pub struct EventPatch {
    pub title: Option<String>,
    pub description: Option<String>,
    pub starts_at: Option<DateTime<Utc>>,
    pub ends_at: Option<DateTime<Utc>>,
    pub timezone: Option<String>,
    pub location: Option<LocationInput>,
    pub capacity: Option<i32>,
    pub venue_capacity_limit: Option<Option<i32>>,
    pub registration_opens_at: Option<Option<DateTime<Utc>>>,
    pub registration_closes_at: Option<Option<DateTime<Utc>>>,
    pub selection_criteria_note: Option<Option<String>>,
    pub speaker_applications_enabled: Option<bool>,
    pub speaker_application_closes_at: Option<Option<DateTime<Utc>>>,
    pub speaker_materials_closes_at: Option<Option<DateTime<Utc>>>,
    pub max_speakers: Option<Option<i32>>,
    pub speaker_id: Option<Option<String>>,
    pub series_id: Option<Option<String>>,
    pub topic_tags: Option<Vec<String>>,
    pub qa_enabled: Option<bool>,
    pub qa_require_check_in: Option<bool>,
    pub networking_directory_enabled: Option<bool>,
    pub live_engagement_enabled: Option<bool>,
    pub rsvp_reconfirmation_enabled: Option<bool>,
    pub rsvp_reconfirmation_lead_hours: Option<i32>,
    pub rsvp_reconfirmation_auto_release_enabled: Option<bool>,
    pub rsvp_reconfirmation_deadline_hours: Option<Option<i32>>,
}

/// Collects field errors so one response can report several broken rules.
#[derive(Default)]
pub(super) struct FieldErrors(Map<String, Value>);

impl FieldErrors {
    pub(super) fn push(&mut self, field: &str, code: &str, message: &str) {
        let entry = self
            .0
            .entry(field.to_string())
            .or_insert_with(|| Value::Array(Vec::new()));
        if let Value::Array(items) = entry {
            items.push(json!({ "code": code, "message": message }));
        }
    }

    pub(super) fn finish(self) -> Result<(), AppError> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(AppError::ValidationFailed(Value::Object(self.0)))
        }
    }
}

pub(super) fn transition(from: EventStatus, to: &str) -> AppError {
    AppError::InvalidStateTransition {
        from: from.as_str().to_string(),
        to: to.to_string(),
    }
}

pub(super) fn check_times(
    errs: &mut FieldErrors,
    starts_at: DateTime<Utc>,
    ends_at: DateTime<Utc>,
    registration_closes_at: Option<DateTime<Utc>>,
) {
    if ends_at <= starts_at {
        errs.push(
            "ends_at",
            "after_starts_at",
            "The end time must be after the start time.",
        );
    }
    if registration_closes_at.is_some_and(|d| d > starts_at) {
        errs.push(
            "registration_closes_at",
            "deadline_after_start",
            "The registration closing time must not be after the event start time.",
        );
    }
}

pub(super) fn check_location(errs: &mut FieldErrors, location: &LocationInput) {
    let needs_venue = matches!(location.kind, LocationType::InPerson | LocationType::Hybrid);
    let needs_url = matches!(location.kind, LocationType::Online | LocationType::Hybrid);
    if needs_venue && location.venue_name.is_none() {
        errs.push(
            "venue_name",
            "required_for_location_type",
            "A venue name is required for this location type.",
        );
    }
    if needs_url && location.online_url.is_none() {
        errs.push(
            "online_url",
            "required_for_location_type",
            "An online URL is required for this location type.",
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn validate_capacity_adjustment_guards(
    event: &Model,
    status: EventStatus,
    settings: &AppSettings,
    new_capacity: i32,
    new_venue_limit: Option<i32>,
    effective_starts_at: DateTime<Utc>,
    enforce_started_gate: bool,
) -> Result<(), AppError> {
    if !matches!(status, EventStatus::Draft | EventStatus::Published) {
        return Err(transition(status, status.as_str()));
    }
    if enforce_started_gate && status == EventStatus::Published && effective_starts_at <= Utc::now()
    {
        return Err(AppError::EventNotOpenForRegistration { reason: "started" });
    }
    let mut errs = FieldErrors::default();
    if new_capacity < CAPACITY_MIN {
        errs.push("capacity", "range", "Capacity must be at least 1.");
    }
    if new_venue_limit.is_some_and(|v| v < 1) {
        errs.push(
            "venue_capacity_limit",
            "range",
            "The venue capacity limit must be at least 1.",
        );
    }
    errs.finish()?;

    let global_max = settings.participation.max_venue_capacity;
    if let Some(v) = new_venue_limit {
        if v > global_max {
            return Err(AppError::CapacityExceedsVenueLimit {
                requested_capacity: Some(new_capacity),
                venue_capacity_limit: Some(v),
                global_max_venue_capacity: Some(global_max),
            });
        }
    }
    let effective_venue_limit = settings
        .participation
        .effective_venue_limit(new_venue_limit);
    if new_capacity > effective_venue_limit {
        return Err(AppError::CapacityExceedsVenueLimit {
            requested_capacity: Some(new_capacity),
            venue_capacity_limit: Some(effective_venue_limit),
            global_max_venue_capacity: Some(global_max),
        });
    }
    if new_capacity < event.registered_count {
        return Err(AppError::CapacityBelowRegistrationsDetail {
            requested_capacity: new_capacity,
            registered_count: event.registered_count,
        });
    }
    Ok(())
}
