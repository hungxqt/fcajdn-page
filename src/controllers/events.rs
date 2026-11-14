//! Event endpoints #24 to #30 (design 8.6.1 to 8.6.7). The owner and admin lists (#17, #42) live
//! in `me_events` and `admin_events` and share [`EventListQuery`] and [`summary_list`].
//!
//! No `loco_rs::prelude::*` here: the DTOs use `#[validate(nested)]`, which makes `.validate()`
//! ambiguous with the prelude.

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
    controllers::speaker_applications::https_required,
    errors::AppError,
    extractors::{
        current_user::{CurrentUser, OptionalUser},
        listing::PageParams,
        valid_json::{
            double_option, multi_line, multi_line_present, present, single_line,
            single_line_double_option, single_line_nonempty_opt, single_line_opt,
            single_line_present, ValidJson, ValidQuery,
        },
    },
    models::_entities::events as event_entity,
    models::events::LocationType,
    services::events::{
        self, EventFilter, EventPatch, EventSummaryRow, ListScope, LocationInput, NewEvent,
        RawEventFilter,
    },
    views::{
        common::ListResponse,
        events::{EventSummaryView, EventView, SpeakerBrief},
    },
};

pub const TITLE_MIN: u64 = 3;
pub const TITLE_MAX: u64 = 200;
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

/// `location` of a create body, and the whole replacement `location` of a PATCH body.
///
/// Validation is by hand: a field that does not apply to the `type` is ignored, not validated
/// (design 8.6.3), so `online_url` of an `in_person` event may be anything.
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

/// The rules of the fields that apply to the location type (see [`LocationParams`]).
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
        // An unknown type is reported by `into_input`; here every field counts.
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
    /// Only call after `validate()`. An unknown type is `validation_failed` under `type`, the
    /// name the client sent.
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

/// `POST /api/v1/events` body. Unknown keys (`status`, `registered_count`, `created_by`, ...) are
/// ignored by serde, so they cannot be mass-assigned.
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
    #[serde(default, deserialize_with = "single_line_nonempty_opt")]
    pub speaker_id: Option<String>,
}

/// `PATCH /api/v1/events/{event_id}` body: absent = unchanged, `null` only where the field is
/// nullable; `null` on any other field is `invalid_request`.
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
    #[serde(default, deserialize_with = "single_line_double_option")]
    pub speaker_id: Option<Option<String>>,
}

#[derive(Debug, Deserialize, Validate)]
pub struct CancelParams {
    #[serde(deserialize_with = "single_line")]
    #[validate(length(min = 1, max = 1000, message = "Lý do phải từ 1 đến 1000 ký tự."))]
    pub reason: String,
}

fn utc(t: DateTime<FixedOffset>) -> DateTime<Utc> {
    t.to_utc()
}

/// Capacity was range-checked by the validator, so the conversion cannot fail.
fn capacity_i32(value: i64) -> Result<i32> {
    i32::try_from(value).map_err(|_| loco_rs::Error::BadRequest("capacity out of range".into()))
}

/// Query of the three event lists (#24, #17, #42). Values stay strings here and are parsed by
/// [`EventFilter::parse`], so every bad value is a `validation_failed` on its own field.
#[derive(Debug, Deserialize, Validate)]
pub struct EventListQuery {
    pub status: Option<String>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub location_type: Option<String>,
    pub speaker_id: Option<String>,
    #[serde(default, deserialize_with = "single_line_opt")]
    #[validate(length(min = 2, max = 100, message = "q phải từ 2 đến 100 ký tự."))]
    pub q: Option<String>,
    pub sort: Option<String>,
    #[serde(flatten)]
    #[validate(nested)]
    pub page: PageParams,
}

impl EventListQuery {
    /// Split into the parsed filter and the page parameters.
    ///
    /// # Errors
    /// `validation_failed` for a bad filter value.
    pub fn into_filter(
        self,
        scope: ListScope,
    ) -> std::result::Result<(EventFilter, PageParams), AppError> {
        let filter = EventFilter::parse(
            scope,
            RawEventFilter {
                status: self.status,
                from: self.from,
                to: self.to,
                location_type: self.location_type,
                speaker_id: self.speaker_id,
                q: self.q,
                sort: self.sort,
            },
        )?;
        Ok((filter, self.page))
    }
}

/// A page of rows as `{data: [EventSummaryView], meta}`.
#[must_use]
pub fn summary_list(
    page: loco_rs::model::query::PageResponse<EventSummaryRow>,
) -> ListResponse<EventSummaryView> {
    ListResponse::from_page(page, |row| {
        let speaker = row
            .speaker
            .as_ref()
            .map(|(user, profile)| SpeakerBrief::new(user, profile.as_ref()));
        EventSummaryView::new(&row.event, speaker)
    })
}

/// `GET /api/v1/events` (#24), public.
#[debug_handler]
async fn index(
    State(ctx): State<AppContext>,
    ValidQuery(query): ValidQuery<EventListQuery>,
) -> Result<Response> {
    let (filter, page) = query.into_filter(ListScope::Public)?;
    let rows = events::list_public(&ctx, filter, &page).await?;
    format::json(summary_list(rows))
}

/// `GET /api/v1/events/{event_id}` (#25). Guests and signed-in users alike; a draft is only
/// visible to whoever manages it.
#[debug_handler]
async fn show(
    State(ctx): State<AppContext>,
    OptionalUser(viewer): OptionalUser,
    Path(event_id): Path<String>,
) -> Result<Response> {
    let found = events::get_for_viewer(&ctx, viewer.as_ref().map(|c| &c.actor), &event_id).await?;
    let speaker = found
        .speaker
        .as_ref()
        .map(|(user, profile)| SpeakerBrief::new(user, profile.as_ref()));
    format::json(EventView::new(
        &found.event,
        speaker,
        found.viewer_can_manage,
        found.viewer_registration.as_ref(),
    ))
}

/// The write response: the event as its manager sees it (`viewer.can_manage = true`, the online
/// URL included). The write succeeded, so the actor is a manager.
async fn manager_view(ctx: &AppContext, event: &event_entity::Model) -> Result<EventView> {
    let speaker = events::speaker_of(&ctx.db, event)
        .await?
        .map(|(user, profile)| SpeakerBrief::new(&user, profile.as_ref()));
    Ok(EventView::new(event, speaker, Some(true), None))
}

/// `POST /api/v1/events` (#26).
#[debug_handler]
async fn create(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    ValidJson(params): ValidJson<CreateEventParams>,
) -> Result<Response> {
    let event = events::create(
        &ctx,
        &current.actor,
        NewEvent {
            title: params.title,
            description: params.description,
            starts_at: utc(params.starts_at),
            ends_at: utc(params.ends_at),
            timezone: params.timezone,
            location: params.location.into_input()?,
            capacity: capacity_i32(params.capacity)?,
            registration_closes_at: params.registration_closes_at.map(utc),
            cancellation_deadline: params.cancellation_deadline.map(utc),
            speaker_id: params.speaker_id,
        },
    )
    .await?;
    let view = manager_view(&ctx, &event).await?;
    format::render()
        .status(201)
        .header("Location", format!("/api/v1/events/{}", event.pid))
        .json(view)
}

/// `PATCH /api/v1/events/{event_id}` (#27).
#[debug_handler]
async fn update(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(event_id): Path<String>,
    ValidJson(params): ValidJson<UpdateEventParams>,
) -> Result<Response> {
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
        speaker_id: params.speaker_id,
    };
    let event = events::update(&ctx, &current.actor, &event_id, patch).await?;
    format::json(manager_view(&ctx, &event).await?)
}

/// `DELETE /api/v1/events/{event_id}` (#28).
#[debug_handler]
async fn remove(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(event_id): Path<String>,
) -> Result<Response> {
    events::delete(&ctx, &current.actor, &event_id).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// `POST /api/v1/events/{event_id}/publish` (#29). No body.
#[debug_handler]
async fn publish(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(event_id): Path<String>,
) -> Result<Response> {
    let event = events::publish(&ctx, &current.actor, &event_id).await?;
    format::json(manager_view(&ctx, &event).await?)
}

/// `POST /api/v1/events/{event_id}/cancel` (#30).
#[debug_handler]
async fn cancel(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(event_id): Path<String>,
    ValidJson(params): ValidJson<CancelParams>,
) -> Result<Response> {
    let event = events::cancel(&ctx, &current.actor, &event_id, params.reason).await?;
    format::json(manager_view(&ctx, &event).await?)
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/events")
        .add("", get(index))
        .add("", post(create))
        .add("/{event_id}", get(show))
        .add("/{event_id}", patch(update))
        .add("/{event_id}", delete(remove))
        .add("/{event_id}/publish", post(publish))
        .add("/{event_id}/cancel", post(cancel))
}
