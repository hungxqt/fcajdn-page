//! Admin event management endpoints (API-30 to API-36, API-68, API-84 to API-87, design 8.6, 8.24).
//! All endpoints require global admin role via `RequireAdmin` and emit `Cache-Control: no-store`.

use std::str::FromStr;

use axum::{
    extract::{rejection::QueryRejection, Query},
    http::{header, StatusCode},
    response::IntoResponse,
    Extension,
};
use chrono::{DateTime, FixedOffset, Utc};
use loco_rs::{
    controller::middleware::request_id::LocoRequestId,
    prelude::{
        debug_handler, delete, format, get, patch, post, put, AppContext, Path, Response, Result,
        Routes, State,
    },
};
use serde::Deserialize;
use validator::{Validate, ValidationError};

#[derive(Debug, Deserialize, Validate)]
struct FinalizeParams {
    reject_all_pending: bool,
}

use crate::{
    authz::Actor,
    controllers::events::{EventListQuery, TITLE_MAX, TITLE_MIN},
    errors::AppError,
    extractors::{
        current_user::{RequireAdmin, StaffOrAdmin},
        listing::PageParams,
        valid_json::{
            double_option, https_required, multi_line, multi_line_nonempty_opt, multi_line_opt,
            multi_line_present, present, single_line, single_line_nonempty_opt, single_line_opt,
            single_line_present, ValidJson, ValidQuery, NUL_MARKER,
        },
    },
    models::{
        event_banners,
        event_participations::RosterInclude,
        events::{CloneEventInput, LocationType},
    },
    services::{
        events::{self, AgendaItemInput, EventPatch, ListScope, LocationInput, NewEvent},
        registrations::{self, AttendeeFilter, BatchDecision},
    },
    settings::AppSettings,
    views::{
        common::ListResponse,
        event_agenda::AgendaListView,
        events::{AdminEventSummaryView, AdminEventView},
        registrations::{AttendeeView, AttendeesListResponse, BatchReviewRegistrationsView},
        tickets::with_no_store,
    },
};

pub const DESCRIPTION_MAX: u64 = 20_000;
pub const CAPACITY_MIN: i64 = 1;
pub const CAPACITY_MAX: i64 = 100_000;

fn timezone_rule(tz: &str) -> std::result::Result<(), ValidationError> {
    if tz.len() <= 64 && chrono_tz::Tz::from_str(tz).is_ok() {
        Ok(())
    } else {
        let mut e = ValidationError::new("invalid_timezone");
        e.message = Some("The timezone must be a valid IANA name.".into());
        Err(e)
    }
}

#[derive(Debug, Deserialize)]
pub struct LocationParams {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default, deserialize_with = "single_line_nonempty_opt")]
    pub venue_name: Option<String>,
    #[serde(default, deserialize_with = "single_line_nonempty_opt")]
    pub venue_address: Option<String>,
    #[serde(default, deserialize_with = "single_line_nonempty_opt")]
    pub online_url: Option<String>,
}

#[derive(Validate)]
struct ApplicableLocation {
    #[validate(length(max = 200, message = "The venue name must not exceed 200 characters."))]
    venue_name: Option<String>,
    #[validate(length(
        max = 500,
        message = "The venue address must not exceed 500 characters."
    ))]
    venue_address: Option<String>,
    #[validate(
        length(max = 2048, message = "The URL must not exceed 2048 characters."),
        url(message = "The URL is invalid."),
        custom(function = "https_required")
    )]
    online_url: Option<String>,
}

impl Validate for LocationParams {
    fn validate(&self) -> std::result::Result<(), validator::ValidationErrors> {
        let kind = LocationType::from_str(&self.kind).ok();
        let uses_venue = kind != Some(LocationType::Online);
        let uses_url = kind != Some(LocationType::InPerson);
        ApplicableLocation {
            venue_name: self.venue_name.clone().filter(|_| uses_venue),
            venue_address: self.venue_address.clone().filter(|_| uses_venue),
            online_url: self.online_url.clone().filter(|_| uses_url),
        }
        .validate()
    }
}

impl LocationParams {
    fn into_input(self) -> std::result::Result<LocationInput, AppError> {
        let kind = LocationType::from_str(&self.kind).map_err(|_| {
            AppError::validation(
                "type",
                "invalid_location_type",
                "The location type must be in_person, online, or hybrid.",
            )
        })?;
        Ok(LocationInput {
            kind,
            venue_name: self.venue_name,
            venue_address: self.venue_address,
            online_url: self.online_url,
        })
    }
}

// IMPORTANT: Do NOT add `#[serde(deny_unknown_fields)]` to `CreateEventParams` or
// `UpdateEventParams` (`tests/security/events.rs:196-298`, design `8.24`).
#[derive(Debug, Deserialize, Validate)]
pub struct CreateEventParams {
    #[serde(deserialize_with = "single_line")]
    #[validate(length(
        min = TITLE_MIN,
        max = TITLE_MAX,
        message = "The title must be between 3 and 200 characters."
    ))]
    pub title: String,
    #[serde(deserialize_with = "multi_line")]
    #[validate(length(min = 1, max = DESCRIPTION_MAX, message = "The description must be between 1 and 20,000 characters."))]
    pub description: String,
    pub starts_at: DateTime<FixedOffset>,
    pub ends_at: DateTime<FixedOffset>,
    #[serde(default, deserialize_with = "single_line_nonempty_opt")]
    #[validate(custom(function = "timezone_rule"))]
    pub timezone: Option<String>,
    #[validate(nested)]
    pub location: LocationParams,
    #[validate(range(min = CAPACITY_MIN, max = CAPACITY_MAX, message = "Capacity must be between 1 and 100,000."))]
    pub capacity: i64,
    #[serde(default)]
    pub venue_capacity_limit: Option<i64>,
    #[serde(default)]
    pub registration_opens_at: Option<DateTime<FixedOffset>>,
    #[serde(default, deserialize_with = "multi_line_nonempty_opt")]
    #[validate(length(max = 2000))]
    pub selection_criteria_note: Option<String>,
    #[serde(default)]
    pub registration_closes_at: Option<DateTime<FixedOffset>>,
    #[serde(default)]
    pub speaker_applications_enabled: Option<bool>,
    #[serde(default)]
    pub speaker_application_closes_at: Option<DateTime<FixedOffset>>,
    #[serde(default)]
    pub speaker_materials_closes_at: Option<DateTime<FixedOffset>>,
    #[serde(default)]
    #[validate(range(
        min = 1,
        max = 1000,
        message = "The speaker limit must be between 1 and 1,000."
    ))]
    pub max_speakers: Option<i64>,
    #[serde(default)]
    pub series_id: Option<String>,
    #[serde(default)]
    pub topic_tags: Option<Vec<String>>,
    #[serde(default)]
    pub qa_enabled: Option<bool>,
    #[serde(default)]
    pub qa_require_check_in: Option<bool>,
    #[serde(default)]
    pub networking_directory_enabled: Option<bool>,
    #[serde(default)]
    pub live_engagement_enabled: Option<bool>,
    #[serde(default)]
    pub rsvp_reconfirmation_enabled: Option<bool>,
    #[serde(default)]
    pub rsvp_reconfirmation_lead_hours: Option<i32>,
    #[serde(default)]
    pub rsvp_reconfirmation_auto_release_enabled: Option<bool>,
    #[serde(default)]
    pub rsvp_reconfirmation_deadline_hours: Option<i32>,
}

#[derive(Debug, Default, Deserialize, Validate)]
pub struct UpdateEventParams {
    #[serde(default, deserialize_with = "single_line_present")]
    #[validate(length(
        min = TITLE_MIN,
        max = TITLE_MAX,
        message = "The title must be between 3 and 200 characters."
    ))]
    pub title: Option<String>,
    #[serde(default, deserialize_with = "multi_line_present")]
    #[validate(length(min = 1, max = DESCRIPTION_MAX, message = "The description must be between 1 and 20,000 characters."))]
    pub description: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub starts_at: Option<DateTime<FixedOffset>>,
    #[serde(default, deserialize_with = "present")]
    pub ends_at: Option<DateTime<FixedOffset>>,
    #[serde(default, deserialize_with = "single_line_present")]
    #[validate(custom(function = "timezone_rule"))]
    pub timezone: Option<String>,
    #[serde(default, deserialize_with = "present")]
    #[validate(nested)]
    pub location: Option<LocationParams>,
    #[serde(default, deserialize_with = "present")]
    #[validate(range(min = CAPACITY_MIN, max = CAPACITY_MAX, message = "Capacity must be between 1 and 100,000."))]
    pub capacity: Option<i64>,
    #[serde(default, deserialize_with = "double_option")]
    pub venue_capacity_limit: Option<Option<i64>>,
    #[serde(default, deserialize_with = "double_option")]
    pub registration_opens_at: Option<Option<DateTime<FixedOffset>>>,
    #[serde(default, deserialize_with = "double_option")]
    pub selection_criteria_note: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    pub registration_closes_at: Option<Option<DateTime<FixedOffset>>>,
    #[serde(default)]
    pub speaker_applications_enabled: Option<bool>,
    #[serde(default, deserialize_with = "double_option")]
    pub speaker_application_closes_at: Option<Option<DateTime<FixedOffset>>>,
    #[serde(default, deserialize_with = "double_option")]
    pub speaker_materials_closes_at: Option<Option<DateTime<FixedOffset>>>,
    #[serde(default, deserialize_with = "double_option")]
    pub max_speakers: Option<Option<i64>>,
    #[serde(default, deserialize_with = "double_option")]
    pub series_id: Option<Option<String>>,
    #[serde(default)]
    pub topic_tags: Option<Vec<String>>,
    #[serde(default)]
    pub qa_enabled: Option<bool>,
    #[serde(default)]
    pub qa_require_check_in: Option<bool>,
    #[serde(default)]
    pub networking_directory_enabled: Option<bool>,
    #[serde(default)]
    pub live_engagement_enabled: Option<bool>,
    #[serde(default)]
    pub rsvp_reconfirmation_enabled: Option<bool>,
    #[serde(default)]
    pub rsvp_reconfirmation_lead_hours: Option<i32>,
    #[serde(default)]
    pub rsvp_reconfirmation_auto_release_enabled: Option<bool>,
    #[serde(default, deserialize_with = "double_option")]
    pub rsvp_reconfirmation_deadline_hours: Option<Option<i32>>,
}

#[derive(Debug, Deserialize, Validate)]
pub struct CancelParams {
    #[serde(deserialize_with = "single_line")]
    #[validate(length(
        min = 1,
        max = 1000,
        message = "The reason must be between 1 and 1,000 characters."
    ))]
    pub reason: String,
}

#[derive(Debug, Default, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct EventRecapParams {
    #[serde(
        default,
        deserialize_with = "crate::extractors::valid_json::multi_line_nonempty_double_option"
    )]
    pub recap_markdown: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "crate::extractors::valid_json::single_line_nonempty_double_option"
    )]
    pub recording_url: Option<Option<String>>,
}

#[derive(Debug, Deserialize, Validate)]
pub struct AttendeesQuery {
    pub status: Option<String>,
    #[serde(default, deserialize_with = "single_line_opt")]
    #[validate(length(
        min = 2,
        max = 100,
        message = "The search query must be between 2 and 100 characters."
    ))]
    pub q: Option<String>,
    #[validate(range(min = 1, max = 720, message = "stale_hours phải từ 1 đến 720."))]
    pub stale_hours: Option<u32>,
    pub reconfirmation_status: Option<String>,
    pub sort: Option<String>,
    #[serde(flatten)]
    #[validate(nested)]
    pub page: PageParams,
}

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
struct RegistrationExportQuery {
    pub status: Option<String>,
    #[serde(default, deserialize_with = "single_line_opt")]
    #[validate(length(
        min = 2,
        max = 100,
        message = "The search query must be between 2 and 100 characters."
    ))]
    pub q: Option<String>,
    #[validate(range(min = 1, max = 720, message = "stale_hours phải từ 1 đến 720."))]
    pub stale_hours: Option<u32>,
    pub reconfirmation_status: Option<String>,
    pub sort: Option<String>,
    pub expected_count: u64,
}

#[derive(Debug, Deserialize, Validate)]
pub struct RosterExportQuery {
    pub include: Option<String>,
    #[serde(rename = "type")]
    pub participation_type: Option<String>,
}

const fn default_true() -> bool {
    true
}

#[derive(Debug, Deserialize, Validate)]
pub struct CloneEventParams {
    #[serde(default, deserialize_with = "single_line_nonempty_opt")]
    #[validate(length(
        min = TITLE_MIN,
        max = TITLE_MAX,
        message = "The title must be between 3 and 200 characters."
    ))]
    pub title: Option<String>,
    pub starts_at: DateTime<FixedOffset>,
    #[serde(default)]
    pub ends_at: Option<DateTime<FixedOffset>>,
    #[serde(default = "default_true")]
    pub include_prep_checklist: bool,
    #[serde(default)]
    pub include_sponsors: bool,
    #[serde(default = "default_true")]
    pub include_volunteer_roles: bool,
}

/// Body of `POST /api/v1/admin/events/{event_id}/registrations/batch-review` (`API-116`).
#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct BatchReviewRegistrationsParams {
    pub decision: String,
    pub registration_ids: Vec<String>,
    #[serde(default, deserialize_with = "multi_line_opt")]
    pub review_note: Option<String>,
    #[serde(default)]
    pub confirm_over_limit: bool,
}

fn utc(t: DateTime<FixedOffset>) -> DateTime<Utc> {
    t.to_utc()
}

fn capacity_i32(value: i64) -> Result<i32> {
    i32::try_from(value).map_err(|_| loco_rs::Error::BadRequest("capacity out of range".into()))
}

fn parse_venue_limit_i32(
    ctx: &AppContext,
    raw: i64,
    requested_capacity: Option<i32>,
) -> std::result::Result<i32, AppError> {
    if raw < 1 {
        return Err(AppError::validation(
            "venue_capacity_limit",
            "range",
            "The venue capacity limit must be at least 1.",
        ));
    }
    let global_max = AppSettings::get(ctx)
        .map(|s| s.participation.max_venue_capacity)
        .unwrap_or(100_000);
    i32::try_from(raw).map_err(|_| AppError::CapacityExceedsVenueLimit {
        requested_capacity,
        venue_capacity_limit: None,
        global_max_venue_capacity: Some(global_max),
    })
}

/// One row of `PUT /api/v1/admin/events/{event_id}/agenda`. Lengths and the event window are
/// checked in the service so errors carry `items.{index}.{field}` keys.
#[derive(Debug, Deserialize)]
pub struct AgendaItemParams {
    pub starts_at: DateTime<FixedOffset>,
    pub ends_at: DateTime<FixedOffset>,
    #[serde(deserialize_with = "single_line")]
    pub title: String,
    #[serde(default, deserialize_with = "multi_line_nonempty_opt")]
    pub description: Option<String>,
    #[serde(default, deserialize_with = "single_line_opt")]
    pub speaker_name: Option<String>,
    #[serde(default, deserialize_with = "single_line_opt")]
    pub room: Option<String>,
}

#[derive(Debug, Deserialize, Validate)]
pub struct ReplaceAgendaParams {
    pub items: Vec<AgendaItemParams>,
}

async fn admin_event_view(
    ctx: &AppContext,
    actor: &Actor,
    event: &crate::models::events::Model,
) -> Result<AdminEventView> {
    let counts = events::load_admin_event_counts(ctx, actor, event).await?;
    let banner = event_banners::Model::find_active_for_event(&ctx.db, event.id).await?;
    let intake_questions =
        crate::models::event_intake_questions::Model::find_active_for_event(&ctx.db, event.id)
            .await?
            .iter()
            .map(crate::views::intake_questions::IntakeQuestionView::from)
            .collect();
    let series = match event.series_id {
        Some(sid) => crate::models::event_series::Model::find_map_by_ids(&ctx.db, &[sid])
            .await?
            .get(&sid)
            .map(crate::views::event_series::EventSeriesSummaryView::from_model),
        None => None,
    };
    Ok(AdminEventView::from_counts(event, counts)
        .with_banner(banner.as_ref())
        .with_series(series)
        .with_intake_questions(intake_questions))
}

/// `GET /api/v1/admin/events` (API-30): every event, drafts included.
#[debug_handler]
async fn index(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    ValidQuery(query): ValidQuery<EventListQuery>,
) -> Result<Response> {
    let (filter, page) = query.into_filter(ListScope::Own)?;
    let rows = events::list_admin_with_pending_counts(&ctx, &admin.actor, filter, &page).await?;
    let event_ids: Vec<i64> = rows.page.iter().map(|r| r.event.id).collect();
    let series_ids: Vec<i64> = rows.page.iter().filter_map(|r| r.event.series_id).collect();
    let banners = event_banners::Model::find_active_for_events(&ctx.db, &event_ids).await?;
    let series_map =
        crate::models::event_series::Model::find_map_by_ids(&ctx.db, &series_ids).await?;
    format::json(ListResponse::from_page(rows, |row| {
        let series = row
            .event
            .series_id
            .and_then(|sid| series_map.get(&sid))
            .map(crate::views::event_series::EventSeriesSummaryView::from_model);
        AdminEventSummaryView::from_row(&row)
            .with_banner(banners.get(&row.event.id))
            .with_series(series)
    }))
}

/// `GET /api/v1/admin/events/{event_id}`: one event with the real admin numbers, drafts included.
#[debug_handler]
async fn show(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(event_id): Path<String>,
) -> Result<Response> {
    let pid = uuid::Uuid::parse_str(&event_id).map_err(|_| AppError::NotFound)?;
    let event = crate::models::events::Model::find_by_pid(&ctx.db, pid)
        .await?
        .ok_or(AppError::NotFound)?;
    format::json(admin_event_view(&ctx, &admin.actor, &event).await?)
}

/// `POST /api/v1/admin/events` (API-31).
#[debug_handler]
async fn create(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    ValidJson(params): ValidJson<CreateEventParams>,
) -> Result<Response> {
    let starts_at_utc = utc(params.starts_at);
    if params
        .speaker_application_closes_at
        .is_some_and(|d| utc(d) > starts_at_utc)
    {
        return Err(AppError::validation(
            "speaker_application_closes_at",
            "deadline_after_start",
            "The proposal closing time must not be after the event start time.",
        )
        .into());
    }
    if params
        .speaker_materials_closes_at
        .is_some_and(|d| utc(d) > starts_at_utc)
    {
        return Err(AppError::validation(
            "speaker_materials_closes_at",
            "deadline_after_start",
            "The materials deadline must not be after the event start time.",
        )
        .into());
    }

    // The speaker settings are applied by a second write after the draft is inserted. Validate
    // everything that write checks first, so a refused request never leaves a draft behind.
    if params
        .max_speakers
        .is_some_and(|max| !(1..=1000).contains(&max))
    {
        return Err(AppError::validation(
            "max_speakers",
            "out_of_range",
            "The speaker limit must be between 1 and 1,000.",
        )
        .into());
    }
    crate::models::events::validate_schedule(&crate::models::events::EventSchedule {
        registration_opens_at: params.registration_opens_at.map(utc),
        registration_closes_at: params.registration_closes_at.map(utc),
        starts_at: starts_at_utc,
        speaker_applications_enabled: params.speaker_applications_enabled.unwrap_or(true),
        speaker_application_closes_at: params.speaker_application_closes_at.map(utc),
    })?;

    let cap_i32 = capacity_i32(params.capacity)?;
    let venue_capacity_limit = params
        .venue_capacity_limit
        .map(|v| parse_venue_limit_i32(&ctx, v, Some(cap_i32)))
        .transpose()?;
    if let Some(ref tags) = params.topic_tags {
        let _ = crate::models::events::sanitize_event_topic_tags(tags.clone())?;
    }
    if let Some(ref raw_series) = params.series_id {
        let s_pid =
            uuid::Uuid::parse_str(raw_series.trim()).map_err(|_| AppError::EventSeriesNotFound)?;
        let found = crate::models::event_series::Model::find_by_pid(&ctx.db, s_pid).await?;
        if found.is_none() {
            return Err(AppError::EventSeriesNotFound.into());
        }
    }

    let event = events::create(
        &ctx,
        &admin.actor,
        NewEvent {
            title: params.title,
            description: params.description,
            starts_at: starts_at_utc,
            ends_at: utc(params.ends_at),
            timezone: params.timezone,
            location: params.location.into_input()?,
            capacity: cap_i32,
            venue_capacity_limit,
            registration_opens_at: params.registration_opens_at.map(utc),
            registration_closes_at: params.registration_closes_at.map(utc),
            selection_criteria_note: params.selection_criteria_note,
            speaker_id: None,
            rsvp_reconfirmation_enabled: params.rsvp_reconfirmation_enabled,
            rsvp_reconfirmation_lead_hours: params.rsvp_reconfirmation_lead_hours,
            rsvp_reconfirmation_auto_release_enabled: params
                .rsvp_reconfirmation_auto_release_enabled,
            rsvp_reconfirmation_deadline_hours: params.rsvp_reconfirmation_deadline_hours,
        },
    )
    .await?;

    let event = if params.speaker_applications_enabled.is_some()
        || params.registration_opens_at.is_some()
        || params.speaker_application_closes_at.is_some()
        || params.speaker_materials_closes_at.is_some()
        || params.max_speakers.is_some()
        || params.series_id.is_some()
        || params.topic_tags.is_some()
        || params.qa_enabled.is_some()
        || params.qa_require_check_in.is_some()
        || params.networking_directory_enabled.is_some()
        || params.live_engagement_enabled.is_some()
    {
        events::update(
            &ctx,
            &admin.actor,
            &event.pid.to_string(),
            EventPatch {
                speaker_applications_enabled: params.speaker_applications_enabled,
                registration_opens_at: params.registration_opens_at.map(|d| Some(utc(d))),
                speaker_application_closes_at: params
                    .speaker_application_closes_at
                    .map(|d| Some(utc(d))),
                speaker_materials_closes_at: params
                    .speaker_materials_closes_at
                    .map(|d| Some(utc(d))),
                max_speakers: params.max_speakers.map(capacity_i32).transpose()?.map(Some),
                series_id: params.series_id.map(Some),
                topic_tags: params.topic_tags,
                qa_enabled: params.qa_enabled,
                qa_require_check_in: params.qa_require_check_in,
                networking_directory_enabled: params.networking_directory_enabled,
                live_engagement_enabled: params.live_engagement_enabled,
                ..Default::default()
            },
        )
        .await?
    } else {
        event
    };

    let series = match event.series_id {
        Some(sid) => crate::models::event_series::Model::find_map_by_ids(&ctx.db, &[sid])
            .await?
            .get(&sid)
            .map(crate::views::event_series::EventSeriesSummaryView::from_model),
        None => None,
    };
    let view = AdminEventView::from_counts(&event, events::AdminEventCounts::default())
        .with_series(series);
    format::render()
        .status(201)
        .header("Location", format!("/api/v1/admin/events/{}", event.pid))
        .json(view)
}

/// `PATCH /api/v1/admin/events/{event_id}` (API-32).
#[debug_handler]
async fn update(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(event_id): Path<String>,
    ValidJson(params): ValidJson<UpdateEventParams>,
) -> Result<Response> {
    let max_speakers = match params.max_speakers {
        Some(Some(m)) => {
            if !(1..=1000).contains(&m) {
                return Err(AppError::validation(
                    "max_speakers",
                    "out_of_range",
                    "The speaker limit must be between 1 and 1,000.",
                )
                .into());
            }
            Some(Some(capacity_i32(m)?))
        }
        Some(None) => Some(None),
        None => None,
    };

    let capacity = params.capacity.map(capacity_i32).transpose()?;
    let venue_capacity_limit = match params.venue_capacity_limit {
        Some(Some(v)) => Some(Some(parse_venue_limit_i32(&ctx, v, capacity)?)),
        Some(None) => Some(None),
        None => None,
    };

    let patch = EventPatch {
        title: params.title,
        description: params.description,
        starts_at: params.starts_at.map(utc),
        ends_at: params.ends_at.map(utc),
        timezone: params.timezone,
        location: params
            .location
            .map(LocationParams::into_input)
            .transpose()?,
        capacity,
        venue_capacity_limit,
        registration_opens_at: params.registration_opens_at.map(|o| o.map(utc)),
        selection_criteria_note: params.selection_criteria_note,
        registration_closes_at: params.registration_closes_at.map(|o| o.map(utc)),
        speaker_applications_enabled: params.speaker_applications_enabled,
        speaker_application_closes_at: params.speaker_application_closes_at.map(|o| o.map(utc)),
        speaker_materials_closes_at: params.speaker_materials_closes_at.map(|o| o.map(utc)),
        max_speakers,
        speaker_id: None,
        series_id: params.series_id,
        topic_tags: params.topic_tags,
        qa_enabled: params.qa_enabled,
        qa_require_check_in: params.qa_require_check_in,
        networking_directory_enabled: params.networking_directory_enabled,
        live_engagement_enabled: params.live_engagement_enabled,
        rsvp_reconfirmation_enabled: params.rsvp_reconfirmation_enabled,
        rsvp_reconfirmation_lead_hours: params.rsvp_reconfirmation_lead_hours,
        rsvp_reconfirmation_auto_release_enabled: params.rsvp_reconfirmation_auto_release_enabled,
        rsvp_reconfirmation_deadline_hours: params.rsvp_reconfirmation_deadline_hours,
    };
    let event = events::update(&ctx, &admin.actor, &event_id, patch).await?;
    format::json(admin_event_view(&ctx, &admin.actor, &event).await?)
}

/// Permanently remove an event in any status (`DELETE /api/v1/admin/events/{event_id}`, API-33).
#[debug_handler]
async fn remove(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(event_id): Path<String>,
) -> Result<Response> {
    events::delete(&ctx, &admin.actor, &event_id).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// `POST /api/v1/admin/events/{event_id}/clone` (API-96).
#[debug_handler]
async fn clone_event(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(event_id): Path<String>,
    ValidJson(params): ValidJson<CloneEventParams>,
) -> Result<Response> {
    let input = CloneEventInput {
        title: params.title,
        starts_at: params.starts_at.to_utc(),
        ends_at: params.ends_at.map(|d| d.to_utc()),
        include_prep_checklist: params.include_prep_checklist,
        include_sponsors: params.include_sponsors,
        include_volunteer_roles: params.include_volunteer_roles,
    };
    let cloned = events::clone_event(&ctx, &admin.actor, &event_id, input).await?;
    let view = admin_event_view(&ctx, &admin.actor, &cloned).await?;
    format::render()
        .status(201)
        .header("Location", format!("/api/v1/admin/events/{}", cloned.pid))
        .json(view)
}

/// `GET /api/v1/admin/events/{event_id}/finalize-preview` (API-213).
#[debug_handler]
async fn finalize_preview(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(event_id): Path<String>,
) -> Result<Response> {
    format::json(
        crate::services::registrations::finalize_preview(&ctx, &admin.actor, &event_id).await?,
    )
}

/// `POST /api/v1/admin/events/{event_id}/finalize` (API-214).
#[debug_handler]
async fn finalize(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(event_id): Path<String>,
    ValidJson(params): ValidJson<FinalizeParams>,
) -> Result<Response> {
    format::json(
        crate::services::registrations::finalize(
            &ctx,
            &admin.actor,
            &event_id,
            params.reject_all_pending,
        )
        .await?,
    )
}

/// `POST /api/v1/admin/events/{event_id}/publish` (API-34).
#[debug_handler]
async fn publish(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(event_id): Path<String>,
) -> Result<Response> {
    let event = events::publish(&ctx, &admin.actor, &event_id).await?;
    format::json(admin_event_view(&ctx, &admin.actor, &event).await?)
}

/// `POST /api/v1/admin/events/{event_id}/cancel` (API-35).
#[debug_handler]
async fn cancel(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(event_id): Path<String>,
    ValidJson(params): ValidJson<CancelParams>,
) -> Result<Response> {
    let event = events::cancel(&ctx, &admin.actor, &event_id, params.reason).await?;
    format::json(admin_event_view(&ctx, &admin.actor, &event).await?)
}

/// `PATCH /api/v1/admin/events/{event_id}/recap` (`API-128`, `StaffOrAdmin`: global Admin or
/// event `co_organizer`).
#[debug_handler]
async fn update_recap(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path(event_id): Path<String>,
    ValidJson(params): ValidJson<EventRecapParams>,
) -> Result<Response> {
    let event = events::update_recap(
        &ctx,
        &staff.actor,
        &event_id,
        events::EventRecapPatch {
            recap_markdown: params.recap_markdown,
            recording_url: params.recording_url,
        },
    )
    .await?;
    let counts = events::compute_admin_event_counts(&ctx, &event).await?;
    let banner = event_banners::Model::find_active_for_event(&ctx.db, event.id).await?;
    let intake_questions =
        crate::models::event_intake_questions::Model::find_active_for_event(&ctx.db, event.id)
            .await?
            .iter()
            .map(crate::views::intake_questions::IntakeQuestionView::from)
            .collect();
    format::json(
        AdminEventView::from_counts(&event, counts)
            .with_banner(banner.as_ref())
            .with_intake_questions(intake_questions),
    )
}

/// `POST /api/v1/admin/events/{event_id}/registrations/batch-review` (`API-116`).
#[debug_handler]
async fn batch_review_registrations(
    State(ctx): State<AppContext>,
    StaffOrAdmin(admin): StaffOrAdmin,
    maybe_req_id: Option<Extension<LocoRequestId>>,
    Path(event_id): Path<String>,
    ValidJson(params): ValidJson<BatchReviewRegistrationsParams>,
) -> Result<Response> {
    let event_pid = uuid::Uuid::parse_str(event_id.trim()).map_err(|_| AppError::NotFound)?;
    let decision = BatchDecision::parse(&params.decision)?;
    let mut parsed_ids = Vec::with_capacity(params.registration_ids.len());
    for raw_id in &params.registration_ids {
        let parsed = uuid::Uuid::parse_str(raw_id.trim()).map_err(|_| {
            AppError::validation(
                "registration_ids",
                "invalid_uuid",
                "Mỗi registration_id phải là UUID hợp lệ.",
            )
        })?;
        parsed_ids.push(parsed);
    }
    let request_id = crate::services::moderation::extract_request_id(maybe_req_id);
    let outcome = crate::services::participation::batch_review_with_request_id(
        &ctx,
        &admin.actor,
        event_pid,
        decision,
        &parsed_ids,
        params.review_note,
        params.confirm_over_limit,
        request_id,
    )
    .await?;
    Ok((
        StatusCode::OK,
        axum::Json(BatchReviewRegistrationsView::from_outcome(outcome)),
    )
        .into_response())
}
/// `GET /api/v1/admin/events/{event_id}/registrations` (API-36).
#[debug_handler]
async fn attendees(
    State(ctx): State<AppContext>,
    StaffOrAdmin(admin): StaffOrAdmin,
    Path(event_id): Path<String>,
    ValidQuery(query): ValidQuery<AttendeesQuery>,
) -> Result<Response> {
    let filter = AttendeeFilter::parse_full_with_reconfirmation(
        query.status.as_deref(),
        query.q.as_deref(),
        query.stale_hours,
        query.reconfirmation_status.as_deref(),
        query.sort.as_deref(),
    )?;
    let (page, summary, event) = registrations::list_attendees_v14_with_event(
        &ctx,
        &admin.actor,
        &event_id,
        filter,
        &query.page,
    )
    .await?;
    let data = page
        .page
        .into_iter()
        .map(|row| AttendeeView::new(row, &event))
        .collect::<std::result::Result<Vec<_>, _>>()?;
    format::json(AttendeesListResponse {
        data,
        meta: page.meta,
        summary: summary.into(),
    })
}

/// `GET /api/v1/admin/events/{event_id}/registrations.csv`.
#[debug_handler]
async fn registrations_csv(
    State(ctx): State<AppContext>,
    _: RequireAdmin,
    Path(event_id): Path<String>,
    query: std::result::Result<Query<RegistrationExportQuery>, QueryRejection>,
) -> Result<Response> {
    let Query(query) = query.map_err(|rejection| {
        if rejection.body_text().contains(NUL_MARKER) {
            return AppError::validation(
                "q",
                "contains_nul",
                "The value must not contain a NUL character.",
            );
        }
        AppError::validation(
            "query",
            "invalid_query",
            "Provide a nonnegative integer expected_count and only supported filters.",
        )
    })?;
    query
        .validate()
        .map_err(|e| AppError::from_validation_errors(&e))?;
    let filter = AttendeeFilter::parse_full_with_reconfirmation(
        query.status.as_deref(),
        query.q.as_deref(),
        query.stale_hours,
        query.reconfirmation_status.as_deref(),
        query.sort.as_deref(),
    )?;
    let (event_pid, csv) =
        registrations::export_registrations_csv(&ctx, &event_id, &filter, query.expected_count)
            .await?;
    Ok(csv_attachment(
        csv,
        format!("event-{event_pid}-registrations.csv"),
    ))
}

/// `GET /api/v1/admin/events/{event_id}/roster.csv` (API-97).
#[debug_handler]
async fn roster_csv(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(event_id): Path<String>,
    ValidQuery(query): ValidQuery<RosterExportQuery>,
) -> Result<Response> {
    let include = match query
        .include
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        None | Some("confirmed") => RosterInclude::Confirmed,
        Some("all") => RosterInclude::All,
        Some(_) => {
            return Err(AppError::validation(
                "include",
                "invalid_include",
                "The include value is invalid.",
            )
            .into());
        }
    };
    let participation_type = match query
        .participation_type
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        None => None,
        Some("attendee") => Some("attendee"),
        Some("speaker") => Some("speaker"),
        Some(_) => {
            return Err(
                AppError::validation("type", "invalid_type", "The type value is invalid.").into(),
            );
        }
    };

    let event = events::get_for_viewer(&ctx, Some(&admin.actor), &event_id)
        .await?
        .event;
    let event_status = event.status_enum()?;
    let rows = crate::models::event_participations::Model::find_roster_for_event(
        &ctx.db,
        event.id,
        include,
        participation_type,
    )
    .await?;
    let active_questions =
        crate::models::event_intake_questions::Model::find_active_for_event(&ctx.db, event.id)
            .await?;
    let answers_by_application = if active_questions.is_empty() {
        std::collections::HashMap::new()
    } else {
        let app_ids: Vec<i64> = rows.iter().filter_map(|r| r.application_id).collect();
        crate::models::attendee_application_answers::Model::find_views_by_application_ids(
            &ctx.db, &app_ids,
        )
        .await?
    };
    let csv = crate::views::roster_csv::render_roster_csv_with_intake(
        &rows,
        event_status,
        event.starts_at,
        Utc::now(),
        &active_questions,
        &answers_by_application,
    );
    Ok(csv_attachment(
        csv,
        format!("event-{}-roster.csv", event.pid),
    ))
}

fn csv_attachment(csv: String, filename: String) -> Response {
    let disposition = format!(r#"attachment; filename="{filename}""#);
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8".to_string()),
            (header::CONTENT_DISPOSITION, disposition),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
            (header::CACHE_CONTROL, "no-store".to_string()),
        ],
        csv,
    )
        .into_response()
}

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct PutIntakeQuestionsParams {
    pub questions: Vec<crate::models::event_intake_questions::UpsertIntakeQuestionInput>,
}

fn render_intake_questions_response(
    event_id: uuid::Uuid,
    active: &[crate::models::event_intake_questions::AdminIntakeQuestionRow],
    archived: &[crate::models::event_intake_questions::AdminIntakeQuestionRow],
) -> crate::views::intake_questions::AdminIntakeQuestionsResponse {
    use crate::views::intake_questions::{
        AdminIntakeQuestionView, AdminIntakeQuestionsResponse, MAX_ACTIVE_INTAKE_QUESTIONS,
    };
    AdminIntakeQuestionsResponse {
        event_id,
        max_active_questions: MAX_ACTIVE_INTAKE_QUESTIONS,
        active: active
            .iter()
            .map(|r| {
                AdminIntakeQuestionView::from_model(&r.question, r.answer_count, r.can_change_type)
            })
            .collect(),
        archived: archived
            .iter()
            .map(|r| {
                AdminIntakeQuestionView::from_model(&r.question, r.answer_count, r.can_change_type)
            })
            .collect(),
    }
}

/// `GET /api/v1/admin/events/{event_id}/intake-questions` (`API-132`, `StaffOrAdmin`: global
/// `Admin` or email-verified event `co_organizer`).
#[debug_handler]
async fn get_intake_questions(
    State(ctx): State<AppContext>,
    StaffOrAdmin(admin): StaffOrAdmin,
    Path(event_id): Path<String>,
) -> Result<Response> {
    let (event_pid, active, archived) =
        events::get_intake_questions(&ctx, &admin.actor, &event_id).await?;
    format::json(render_intake_questions_response(
        event_pid, &active, &archived,
    ))
}

/// `PUT /api/v1/admin/events/{event_id}/intake-questions` (`API-133`, `RequireAdmin`).
#[debug_handler]
async fn put_intake_questions(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(event_id): Path<String>,
    ValidJson(params): ValidJson<PutIntakeQuestionsParams>,
) -> Result<Response> {
    let (event_pid, active, archived) =
        events::put_intake_questions(&ctx, &admin.actor, &event_id, &params.questions).await?;
    format::json(render_intake_questions_response(
        event_pid, &active, &archived,
    ))
}

/// `GET /api/v1/admin/events/{event_id}/agenda`: admin-entered agenda items, drafts included.
#[debug_handler]
async fn show_agenda(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(event_id): Path<String>,
) -> Result<Response> {
    let items = events::admin_agenda(&ctx, &admin.actor, &event_id).await?;
    format::json(AgendaListView::from_models(items))
}

/// `PUT /api/v1/admin/events/{event_id}/agenda`: replace the whole agenda of the event.
#[debug_handler]
async fn replace_agenda(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(event_id): Path<String>,
    ValidJson(params): ValidJson<ReplaceAgendaParams>,
) -> Result<Response> {
    let items = params
        .items
        .into_iter()
        .map(|p| AgendaItemInput {
            starts_at: p.starts_at.to_utc(),
            ends_at: p.ends_at.to_utc(),
            title: p.title,
            description: p.description,
            speaker_name: p.speaker_name,
            room: p.room,
        })
        .collect();
    let saved = events::replace_agenda(&ctx, &admin.actor, &event_id, items).await?;
    format::json(AgendaListView::from_models(saved))
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/admin/events")
        .add(
            "",
            get(index).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "",
            post(create).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}",
            get(show).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}",
            patch(update).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/recap",
            patch(update_recap).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/intake-questions",
            get(get_intake_questions)
                .put(put_intake_questions)
                .layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}",
            delete(remove).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/publish",
            post(publish).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/finalize-preview",
            get(finalize_preview).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/finalize",
            post(finalize).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/cancel",
            post(cancel).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/clone",
            post(clone_event).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/agenda",
            get(show_agenda).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/agenda",
            put(replace_agenda).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/registrations",
            get(attendees).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/registrations.csv",
            get(registrations_csv).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/registrations/batch-review",
            post(batch_review_registrations).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/roster.csv",
            get(roster_csv).layer(axum::middleware::map_response(with_no_store)),
        )
}
