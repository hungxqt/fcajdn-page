//! Event payload types, field validation, and capacity adjustment guards (`API-26`, `API-32`, `API-84`).

use chrono::{DateTime, Utc};
use serde_json::{json, Map, Value};

use crate::{
    errors::AppError,
    extractors::valid_json::clean_multi_line,
    models::{
        event_capacity_audits,
        events::{EventStatus, LocationType, Model, CAPACITY_MIN},
    },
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
    pub cancellation_deadline: Option<DateTime<Utc>>,
    pub speaker_id: Option<String>,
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
    pub capacity_change_reason: Option<String>,
    pub registration_opens_at: Option<Option<DateTime<Utc>>>,
    pub registration_closes_at: Option<Option<DateTime<Utc>>>,
    pub selection_criteria_note: Option<Option<String>>,
    pub cancellation_deadline: Option<Option<DateTime<Utc>>>,
    pub speaker_applications_enabled: Option<bool>,
    pub speaker_application_closes_at: Option<Option<DateTime<Utc>>>,
    pub speaker_materials_closes_at: Option<Option<DateTime<Utc>>>,
    pub max_speakers: Option<Option<i32>>,
    pub speaker_id: Option<Option<String>>,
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
    cancellation_deadline: Option<DateTime<Utc>>,
) {
    if ends_at <= starts_at {
        errs.push(
            "ends_at",
            "after_starts_at",
            "Thời gian kết thúc phải sau thời gian bắt đầu.",
        );
    }
    if registration_closes_at.is_some_and(|d| d > starts_at) {
        errs.push(
            "registration_closes_at",
            "deadline_after_start",
            "Mốc đóng đăng ký không được sau thời gian bắt đầu.",
        );
    }
    if cancellation_deadline.is_some_and(|d| d > starts_at) {
        errs.push(
            "cancellation_deadline",
            "deadline_after_start",
            "Hạn hủy đăng ký không được sau thời gian bắt đầu.",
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
            "Địa điểm này cần có tên địa điểm.",
        );
    }
    if needs_url && location.online_url.is_none() {
        errs.push(
            "online_url",
            "required_for_location_type",
            "Địa điểm này cần có đường dẫn trực tuyến.",
        );
    }
}

pub(super) fn normalize_capacity_reason(field: &str, raw: &str) -> Result<String, AppError> {
    let cleaned = clean_multi_line(raw).map_err(|_| {
        AppError::validation(field, "contains_nul", "Giá trị không được chứa ký tự NUL.")
    })?;
    let len = cleaned.chars().count();
    let params = json!({
        "min": event_capacity_audits::REASON_MIN_LENGTH,
        "max": event_capacity_audits::REASON_MAX_LENGTH,
    });
    if len == 0 {
        return Err(AppError::validation_with_params(
            field,
            "required",
            "Vui lòng nhập lý do điều chỉnh sức chứa (1 đến 500 ký tự).",
            params,
        ));
    }
    if len > event_capacity_audits::REASON_MAX_LENGTH {
        return Err(AppError::validation_with_params(
            field,
            "length",
            "Lý do điều chỉnh sức chứa phải từ 1 đến 500 ký tự.",
            params,
        ));
    }
    Ok(cleaned)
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
        errs.push("capacity", "range", "Sức chứa phải từ 1 trở lên.");
    }
    if new_venue_limit.is_some_and(|v| v < 1) {
        errs.push(
            "venue_capacity_limit",
            "range",
            "Trần sức chứa địa điểm phải từ 1 trở lên.",
        );
    }
    errs.finish()?;

    let global_max = settings.waitlist.max_venue_capacity;
    let active_extra = event
        .allocated_extra_count
        .saturating_add(event.extra_registered_count);
    let effective_cap = new_capacity.saturating_add(active_extra);
    if let Some(v) = new_venue_limit {
        if v > global_max {
            return Err(AppError::CapacityExceedsVenueLimit {
                requested_capacity: Some(new_capacity),
                active_extra_capacity: Some(active_extra),
                effective_capacity: Some(effective_cap),
                venue_capacity_limit: Some(v),
                global_max_venue_capacity: Some(global_max),
            });
        }
    }
    let effective_venue_limit = settings.waitlist.effective_venue_limit(new_venue_limit);
    if effective_cap > effective_venue_limit {
        return Err(AppError::CapacityExceedsVenueLimit {
            requested_capacity: Some(new_capacity),
            active_extra_capacity: Some(active_extra),
            effective_capacity: Some(effective_cap),
            venue_capacity_limit: Some(effective_venue_limit),
            global_max_venue_capacity: Some(global_max),
        });
    }
    if new_capacity < event.general_registered_count {
        return Err(AppError::CapacityBelowRegistrationsDetail {
            requested_capacity: new_capacity,
            general_registered_count: event.general_registered_count,
            total_registered_count: event.registered_count,
        });
    }
    Ok(())
}
