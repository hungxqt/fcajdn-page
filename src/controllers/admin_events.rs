//! Admin event management endpoints (API-30 to API-36, design 8.6).
//! All endpoints require global admin role via `RequireAdmin`.

use std::str::FromStr;

use axum::http::StatusCode;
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
        current_user::RequireAdmin,
        listing::PageParams,
        valid_json::{
            double_option, https_required, multi_line, multi_line_present, present, single_line,
            single_line_nonempty_opt, single_line_present, OptionalValidJson, ValidJson,
            ValidQuery,
        },
    },
    models::events::LocationType,
    services::{
        events::{self, EventPatch, ListScope, LocationInput, NewEvent},
        registrations::{self, AttendeeFilter},
        waitlist,
    },
    views::{
        common::ListResponse,
        events::{AdminEventSummaryView, AdminEventView},
        registrations::{AttendeeView, AttendeesListResponse},
        waitlist::PromoteNextView,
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

#[derive(Debug, Deserialize, Validate)]
pub struct AttendeesQuery {
    pub status: Option<String>,
    pub sort: Option<String>,
    #[serde(flatten)]
    #[validate(nested)]
    pub page: PageParams,
}

fn utc(t: DateTime<FixedOffset>) -> DateTime<Utc> {
    t.to_utc()
}

fn capacity_i32(value: i64) -> Result<i32> {
    i32::try_from(value).map_err(|_| loco_rs::Error::BadRequest("capacity out of range".into()))
}

async fn admin_event_view(
    ctx: &AppContext,
    actor: &Actor,
    event: &crate::models::events::Model,
) -> Result<AdminEventView> {
    let pending = events::pending_application_count_for_admin(ctx, actor, event.id).await?;
    let (waitlisted, available) = events::waitlist_figures_for_admin(ctx, actor, event).await?;
    Ok(AdminEventView::new(event, pending, waitlisted, available))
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
    format::json(ListResponse::from_page(rows, |row| {
        AdminEventSummaryView::new(
            &row.event,
            row.pending_application_count,
            row.waitlisted_count,
            row.waitlist_available,
        )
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
            capacity: capacity_i32(params.capacity)?,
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

    let view = AdminEventView::new(&event, 0, 0, false);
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
        capacity: params.capacity.map(capacity_i32).transpose()?,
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

/// `DELETE /api/v1/admin/events/{event_id}` (API-33).
#[debug_handler]
async fn remove(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(event_id): Path<String>,
) -> Result<Response> {
    events::delete(&ctx, &admin.actor, &event_id).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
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

/// Body of `POST /admin/events/{event_id}/waitlist/promote-next` (API-68); `{}` is allowed.
#[derive(Debug, Default, Deserialize, Validate)]
pub struct PromoteNextParams {
    #[serde(default)]
    pub count: Option<i64>,
}

/// `POST /api/v1/admin/events/{event_id}/waitlist/promote-next` (API-68). Promotes waiting-list
/// entries to `pending` (awaiting review, not a seat).
#[debug_handler]
async fn promote_next(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(event_id): Path<String>,
    OptionalValidJson(params): OptionalValidJson<PromoteNextParams>,
) -> Result<Response> {
    let outcome = waitlist::promote_next(&ctx, &admin.actor, &event_id, params.count).await?;
    format::json(PromoteNextView::from_outcome(&outcome))
}

/// `GET /api/v1/admin/events/{event_id}/registrations` (API-36).
#[debug_handler]
async fn attendees(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(event_id): Path<String>,
    ValidQuery(query): ValidQuery<AttendeesQuery>,
) -> Result<Response> {
    let filter = AttendeeFilter::parse(query.status.as_deref(), query.sort.as_deref())?;
    let (page, summary) =
        registrations::list_attendees_v14(&ctx, &admin.actor, &event_id, filter, &query.page)
            .await?;
    let event = events::get_for_viewer(&ctx, Some(&admin.actor), &event_id)
        .await?
        .event;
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

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/admin/events")
        .add("", get(index))
        .add("", post(create))
        .add("/{event_id}", patch(update))
        .add("/{event_id}", delete(remove))
        .add("/{event_id}/publish", post(publish))
        .add("/{event_id}/cancel", post(cancel))
        .add("/{event_id}/registrations", get(attendees))
        .add("/{event_id}/waitlist/promote-next", post(promote_next))
}
