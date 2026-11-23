//! Admin event management endpoints (API-30 to API-36, API-68, API-84 to API-87, design 8.6, 8.24).
//! All endpoints require global admin role via `RequireAdmin` and emit `Cache-Control: no-store`.

use std::str::FromStr;

use axum::http::{header, StatusCode};
use axum::response::IntoResponse;
use chrono::{DateTime, FixedOffset, Utc};
use loco_rs::prelude::{
    debug_handler, delete, format, get, patch, post, AppContext, Path, Response, Result, Routes,
    State,
};
use serde::Deserialize;
use validator::{Validate, ValidationError};

use crate::{
    authz::Actor,
    controllers::events::{EventListQuery, TITLE_MAX, TITLE_MIN},
    errors::AppError,
    extractors::{
        current_user::{RequireAdmin, StaffOrAdmin},
        listing::{lenient_u64, PageParams},
        valid_json::{
            double_option, https_required, multi_line, multi_line_nonempty_opt, multi_line_opt,
            multi_line_present, present, single_line, single_line_nonempty_opt, single_line_opt,
            single_line_present, OptionalValidJson, ValidJson, ValidQuery,
        },
    },
    models::{
        event_banners,
        event_participations::RosterInclude,
        events::{CloneEventInput, LocationType},
    },
    services::{
        events::{self, EventPatch, ListScope, LocationInput, NewEvent},
        registrations::{self, AttendeeFilter, BatchDecision},
        waitlist::{self, GrantExtraSlotsInput},
    },
    settings::AppSettings,
    views::{
        common::ListResponse,
        events::{AdminEventCapacityView, AdminEventSummaryView, AdminEventView},
        extra_slots::{ExtraSlotAllocationView, GrantExtraSlotsResponseView},
        registrations::{AttendeeView, AttendeesListResponse, BatchReviewRegistrationsView},
        tickets::with_no_store,
        waitlist::PromoteNextView,
    },
};

pub const DESCRIPTION_MAX: u64 = 20_000;
pub const CAPACITY_MIN: i64 = 1;
pub const CAPACITY_MAX: i64 = 100_000;

const fn default_page() -> u64 {
    1
}

const fn default_extra_slots_page_size() -> u64 {
    20
}

fn timezone_rule(tz: &str) -> std::result::Result<(), ValidationError> {
    if tz.len() <= 64 && chrono_tz::Tz::from_str(tz).is_ok() {
        Ok(())
    } else {
        let mut e = ValidationError::new("invalid_timezone");
        e.message = Some("Múi giờ phải là tên IANA hợp lệ.".into());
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
    #[validate(length(max = 200, message = "Tên địa điểm tối đa 200 ký tự."))]
    venue_name: Option<String>,
    #[validate(length(max = 500, message = "Địa chỉ tối đa 500 ký tự."))]
    venue_address: Option<String>,
    #[validate(
        length(max = 2048, message = "URL tối đa 2048 ký tự."),
        url(message = "URL không hợp lệ."),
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
                "Loại địa điểm phải là in_person, online hoặc hybrid.",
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
        message = "Tiêu đề phải từ 3 đến 200 ký tự."
    ))]
    pub title: String,
    #[serde(deserialize_with = "multi_line")]
    #[validate(length(min = 1, max = DESCRIPTION_MAX, message = "Mô tả phải từ 1 đến 20000 ký tự."))]
    pub description: String,
    pub starts_at: DateTime<FixedOffset>,
    pub ends_at: DateTime<FixedOffset>,
    #[serde(default, deserialize_with = "single_line_nonempty_opt")]
    #[validate(custom(function = "timezone_rule"))]
    pub timezone: Option<String>,
    #[validate(nested)]
    pub location: LocationParams,
    #[validate(range(min = CAPACITY_MIN, max = CAPACITY_MAX, message = "Sức chứa phải từ 1 đến 100000."))]
    pub capacity: i64,
    #[serde(default)]
    pub venue_capacity_limit: Option<i64>,
    #[serde(default)]
    pub registration_closes_at: Option<DateTime<FixedOffset>>,
    #[serde(default)]
    pub cancellation_deadline: Option<DateTime<FixedOffset>>,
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
        message = "Giới hạn số diễn giả phải từ 1 đến 1000."
    ))]
    pub max_speakers: Option<i64>,
}

#[derive(Debug, Default, Deserialize, Validate)]
pub struct UpdateEventParams {
    #[serde(default, deserialize_with = "single_line_present")]
    #[validate(length(
        min = TITLE_MIN,
        max = TITLE_MAX,
        message = "Tiêu đề phải từ 3 đến 200 ký tự."
    ))]
    pub title: Option<String>,
    #[serde(default, deserialize_with = "multi_line_present")]
    #[validate(length(min = 1, max = DESCRIPTION_MAX, message = "Mô tả phải từ 1 đến 20000 ký tự."))]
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
    #[validate(range(min = CAPACITY_MIN, max = CAPACITY_MAX, message = "Sức chứa phải từ 1 đến 100000."))]
    pub capacity: Option<i64>,
    #[serde(default, deserialize_with = "double_option")]
    pub venue_capacity_limit: Option<Option<i64>>,
    #[serde(default, deserialize_with = "multi_line_nonempty_opt")]
    pub capacity_change_reason: Option<String>,
    #[serde(default, deserialize_with = "double_option")]
    pub registration_closes_at: Option<Option<DateTime<FixedOffset>>>,
    #[serde(default, deserialize_with = "double_option")]
    pub cancellation_deadline: Option<Option<DateTime<FixedOffset>>>,
    #[serde(default)]
    pub speaker_applications_enabled: Option<bool>,
    #[serde(default, deserialize_with = "double_option")]
    pub speaker_application_closes_at: Option<Option<DateTime<FixedOffset>>>,
    #[serde(default, deserialize_with = "double_option")]
    pub speaker_materials_closes_at: Option<Option<DateTime<FixedOffset>>>,
    #[serde(default, deserialize_with = "double_option")]
    pub max_speakers: Option<Option<i64>>,
}

#[derive(Debug, Deserialize, Validate)]
pub struct CancelParams {
    #[serde(deserialize_with = "single_line")]
    #[validate(length(min = 1, max = 1000, message = "Lý do phải từ 1 đến 1000 ký tự."))]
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
    #[validate(length(min = 2, max = 100, message = "q phải từ 2 đến 100 ký tự."))]
    pub q: Option<String>,
    #[validate(range(min = 1, max = 720, message = "stale_hours phải từ 1 đến 720."))]
    pub stale_hours: Option<u32>,
    pub sort: Option<String>,
    #[serde(flatten)]
    #[validate(nested)]
    pub page: PageParams,
}

#[derive(Debug, Deserialize, Validate)]
pub struct RosterExportQuery {
    pub include: Option<String>,
    #[serde(rename = "type")]
    pub participation_type: Option<String>,
}

#[derive(Debug, Deserialize, Validate)]
pub struct CloneEventParams {
    #[serde(default, deserialize_with = "single_line_nonempty_opt")]
    #[validate(length(
        min = TITLE_MIN,
        max = TITLE_MAX,
        message = "Tiêu đề phải từ 3 đến 200 ký tự."
    ))]
    pub title: Option<String>,
    pub starts_at: DateTime<FixedOffset>,
    #[serde(default)]
    pub ends_at: Option<DateTime<FixedOffset>>,
}

/// Body of `PATCH /api/v1/admin/events/{event_id}/capacity` (`API-84`, design `8.24.2`).
#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct AdjustEventCapacityParams {
    pub capacity: i64,
    #[serde(default, deserialize_with = "double_option")]
    pub venue_capacity_limit: Option<Option<i64>>,
    #[serde(deserialize_with = "multi_line")]
    pub reason: String,
}

/// Body of `POST /api/v1/admin/events/{event_id}/registrations/batch-review` (`API-116`).
#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct BatchReviewRegistrationsParams {
    pub decision: String,
    pub registration_ids: Vec<String>,
    #[serde(default, deserialize_with = "multi_line_opt")]
    pub review_note: Option<String>,
}

/// Body of `POST /api/v1/admin/events/{event_id}/extra-slots` (`API-86`, design `8.24.4`).
#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct GrantExtraSlotsParams {
    pub registration_ids: Vec<String>,
    #[serde(deserialize_with = "multi_line")]
    pub grant_reason: String,
    #[serde(default)]
    pub override_fifo: bool,
    #[serde(default, deserialize_with = "multi_line_opt")]
    pub fifo_override_reason: Option<String>,
}

/// Query of `GET /api/v1/admin/events/{event_id}/extra-slots` (`API-87`, design `8.24.4`).
#[derive(Debug, Deserialize, Validate)]
pub struct ExtraSlotsQuery {
    pub status: Option<String>,
    #[serde(default = "default_page", deserialize_with = "lenient_u64")]
    #[validate(range(
        min = 1,
        max = 1_000_000,
        message = "page must be between 1 and 1000000."
    ))]
    pub page: u64,
    #[serde(
        default = "default_extra_slots_page_size",
        deserialize_with = "lenient_u64"
    )]
    #[validate(range(min = 1, max = 100, message = "page_size must be between 1 and 100."))]
    pub page_size: u64,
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
            "Trần sức chứa địa điểm phải từ 1 trở lên.",
        ));
    }
    let global_max = AppSettings::get(ctx)
        .map(|s| s.waitlist.max_venue_capacity)
        .unwrap_or(100_000);
    i32::try_from(raw).map_err(|_| AppError::CapacityExceedsVenueLimit {
        requested_capacity,
        active_extra_capacity: None,
        effective_capacity: requested_capacity,
        venue_capacity_limit: None,
        global_max_venue_capacity: Some(global_max),
    })
}

fn parse_adjust_capacity_i32(ctx: &AppContext, raw: i64) -> std::result::Result<i32, AppError> {
    if raw < 1 {
        return Err(AppError::validation(
            "capacity",
            "range",
            "Sức chứa phải từ 1 trở lên.",
        ));
    }
    let global_max = AppSettings::get(ctx)
        .map(|s| s.waitlist.max_venue_capacity)
        .unwrap_or(100_000);
    i32::try_from(raw).map_err(|_| AppError::CapacityExceedsVenueLimit {
        requested_capacity: None,
        active_extra_capacity: None,
        effective_capacity: None,
        venue_capacity_limit: Some(global_max),
        global_max_venue_capacity: Some(global_max),
    })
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
    Ok(AdminEventView::from_counts(event, counts)
        .with_banner(banner.as_ref())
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
    let banners = event_banners::Model::find_active_for_events(&ctx.db, &event_ids).await?;
    format::json(ListResponse::from_page(rows, |row| {
        AdminEventSummaryView::from_row(&row).with_banner(banners.get(&row.event.id))
    }))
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
            "Mốc đóng nhận đề xuất không được sau thời gian bắt đầu.",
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
            "Mốc đóng nộp tài liệu không được sau thời gian bắt đầu.",
        )
        .into());
    }

    let cap_i32 = capacity_i32(params.capacity)?;
    let venue_capacity_limit = params
        .venue_capacity_limit
        .map(|v| parse_venue_limit_i32(&ctx, v, Some(cap_i32)))
        .transpose()?;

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
            registration_closes_at: params.registration_closes_at.map(utc),
            cancellation_deadline: params.cancellation_deadline.map(utc),
            speaker_id: None,
        },
    )
    .await?;

    let event = if params.speaker_applications_enabled.is_some()
        || params.speaker_application_closes_at.is_some()
        || params.speaker_materials_closes_at.is_some()
        || params.max_speakers.is_some()
    {
        events::update(
            &ctx,
            &admin.actor,
            &event.pid.to_string(),
            EventPatch {
                speaker_applications_enabled: params.speaker_applications_enabled,
                speaker_application_closes_at: params
                    .speaker_application_closes_at
                    .map(|d| Some(utc(d))),
                speaker_materials_closes_at: params
                    .speaker_materials_closes_at
                    .map(|d| Some(utc(d))),
                max_speakers: params.max_speakers.map(capacity_i32).transpose()?.map(Some),
                ..Default::default()
            },
        )
        .await?
    } else {
        event
    };

    let view = AdminEventView::from_counts(&event, events::AdminEventCounts::default());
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
                    "Giới hạn số diễn giả phải từ 1 đến 1000.",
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
        capacity_change_reason: params.capacity_change_reason,
        registration_closes_at: params.registration_closes_at.map(|o| o.map(utc)),
        cancellation_deadline: params.cancellation_deadline.map(|o| o.map(utc)),
        speaker_applications_enabled: params.speaker_applications_enabled,
        speaker_application_closes_at: params.speaker_application_closes_at.map(|o| o.map(utc)),
        speaker_materials_closes_at: params.speaker_materials_closes_at.map(|o| o.map(utc)),
        max_speakers,
        speaker_id: None,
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
    };
    let cloned = events::clone_event(&ctx, &admin.actor, &event_id, input).await?;
    let view = admin_event_view(&ctx, &admin.actor, &cloned).await?;
    format::render()
        .status(201)
        .header("Location", format!("/api/v1/admin/events/{}", cloned.pid))
        .json(view)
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

/// Body of `POST /admin/events/{event_id}/waitlist/promote-next` (API-68, design 8.24.3); `{}` is allowed.
#[derive(Debug, Default, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct PromoteNextParams {
    #[serde(default)]
    pub count: Option<i64>,
    #[serde(default)]
    pub confirm_over_capacity: bool,
}

/// `POST /api/v1/admin/events/{event_id}/waitlist/promote-next` (API-68). Promotes waiting-list
/// entries to `pending` (awaiting review, not a seat).
#[debug_handler]
async fn promote_next(
    State(ctx): State<AppContext>,
    StaffOrAdmin(admin): StaffOrAdmin,
    Path(event_id): Path<String>,
    OptionalValidJson(params): OptionalValidJson<PromoteNextParams>,
) -> Result<Response> {
    let outcome = waitlist::promote_next(
        &ctx,
        &admin.actor,
        &event_id,
        params.count,
        params.confirm_over_capacity,
    )
    .await?;
    format::json(PromoteNextView::from_outcome(&outcome))
}

/// `PATCH /api/v1/admin/events/{event_id}/capacity` (`API-84`).
#[debug_handler]
async fn adjust_capacity(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(event_id): Path<String>,
    ValidJson(params): ValidJson<AdjustEventCapacityParams>,
) -> Result<Response> {
    let capacity = parse_adjust_capacity_i32(&ctx, params.capacity)?;
    let venue_capacity_limit = match params.venue_capacity_limit {
        Some(Some(v)) => Some(Some(parse_venue_limit_i32(&ctx, v, Some(capacity))?)),
        Some(None) => Some(None),
        None => None,
    };
    let breakdown = events::adjust_capacity(
        &ctx,
        &admin.actor,
        &event_id,
        capacity,
        venue_capacity_limit,
        &params.reason,
    )
    .await?;
    format::json(AdminEventCapacityView::from_breakdown(&breakdown))
}

/// `GET /api/v1/admin/events/{event_id}/capacity` (`API-85`).
#[debug_handler]
async fn show_capacity(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(event_id): Path<String>,
) -> Result<Response> {
    let breakdown = events::get_capacity_breakdown(&ctx, &admin.actor, &event_id).await?;
    format::json(AdminEventCapacityView::from_breakdown(&breakdown))
}

/// `POST /api/v1/admin/events/{event_id}/registrations/batch-review` (`API-116`).
#[debug_handler]
async fn batch_review_registrations(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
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
    let outcome = registrations::batch_review(
        &ctx,
        &admin.actor,
        event_pid,
        decision,
        &parsed_ids,
        params.review_note,
    )
    .await?;
    Ok((
        StatusCode::OK,
        axum::Json(BatchReviewRegistrationsView::from_outcome(outcome)),
    )
        .into_response())
}

/// `POST /api/v1/admin/events/{event_id}/extra-slots` (`API-86`).
#[debug_handler]
async fn grant_extra_slots(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(event_id): Path<String>,
    ValidJson(params): ValidJson<GrantExtraSlotsParams>,
) -> Result<Response> {
    let outcome = waitlist::grant_extra_slots(
        &ctx,
        &admin.actor,
        &event_id,
        GrantExtraSlotsInput {
            registration_ids: &params.registration_ids,
            grant_reason: &params.grant_reason,
            override_fifo: params.override_fifo,
            fifo_override_reason: params.fifo_override_reason.as_deref(),
        },
    )
    .await?;
    format::render()
        .status(201)
        .json(GrantExtraSlotsResponseView::from_outcome(&outcome))
}

/// `GET /api/v1/admin/events/{event_id}/extra-slots` (`API-87`).
#[debug_handler]
async fn list_extra_slots(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(event_id): Path<String>,
    ValidQuery(query): ValidQuery<ExtraSlotsQuery>,
) -> Result<Response> {
    let page = PageParams {
        page: query.page,
        page_size: query.page_size,
    };
    let rows = waitlist::list_extra_slots(
        &ctx,
        &admin.actor,
        &event_id,
        query.status.as_deref(),
        &page,
    )
    .await?;
    format::json(ListResponse::from_page(rows, |row| {
        ExtraSlotAllocationView::from_record(&row)
    }))
}

/// `GET /api/v1/admin/events/{event_id}/registrations` (API-36).
#[debug_handler]
async fn attendees(
    State(ctx): State<AppContext>,
    StaffOrAdmin(admin): StaffOrAdmin,
    Path(event_id): Path<String>,
    ValidQuery(query): ValidQuery<AttendeesQuery>,
) -> Result<Response> {
    let filter = AttendeeFilter::parse_full(
        query.status.as_deref(),
        query.q.as_deref(),
        query.stale_hours,
        query.sort.as_deref(),
    )?;
    let (page, summary, event) =
        registrations::list_attendees_v14_with_event(&ctx, &admin.actor, &event_id, filter, &query.page)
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
                "Giá trị include không hợp lệ.",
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
                AppError::validation("type", "invalid_type", "Giá trị type không hợp lệ.").into(),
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
    let disposition = format!(r#"attachment; filename="event-{}-roster.csv""#, event.pid);

    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8".to_string()),
            (header::CONTENT_DISPOSITION, disposition),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
            (header::CACHE_CONTROL, "no-store".to_string()),
        ],
        csv,
    )
        .into_response())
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
            .map(|r| AdminIntakeQuestionView::from_model(&r.question, r.answer_count, r.can_change_type))
            .collect(),
        archived: archived
            .iter()
            .map(|r| AdminIntakeQuestionView::from_model(&r.question, r.answer_count, r.can_change_type))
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
    format::json(render_intake_questions_response(event_pid, &active, &archived))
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
    format::json(render_intake_questions_response(event_pid, &active, &archived))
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
            "/{event_id}/cancel",
            post(cancel).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/clone",
            post(clone_event).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/capacity",
            get(show_capacity).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/capacity",
            patch(adjust_capacity).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/extra-slots",
            get(list_extra_slots).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/extra-slots",
            post(grant_extra_slots).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/registrations",
            get(attendees).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/registrations/batch-review",
            post(batch_review_registrations).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/roster.csv",
            get(roster_csv).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/waitlist/promote-next",
            post(promote_next).layer(axum::middleware::map_response(with_no_store)),
        )
}
