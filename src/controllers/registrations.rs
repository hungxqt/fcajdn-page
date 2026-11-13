//! Registrations: reads #14, #15, #31 and writes #32 `POST /events/{event_id}/registrations`,
//! #16 `POST /me/registrations/{registration_id}/cancel` (design 8.6.8, 8.7). The POSTs read no
//! body. The `/events/{id}/registrations` path differs from every route in the `events`
//! controller, so there is no conflict.

use loco_rs::prelude::{
    debug_handler, format, get, post, AppContext, Path, Response, Result, Routes, State,
};
use serde::Deserialize;
use validator::Validate;

use crate::{
    authz::policies,
    extractors::{current_user::CurrentUser, listing::PageParams, valid_json::ValidQuery},
    services::registrations::{self, AttendeeFilter, MyRegistrationFilter},
    views::{
        common::ListResponse,
        registrations::{AttendeeView, RegistrationView},
    },
};

/// Values stay strings here; `MyRegistrationFilter::parse` reports each bad one on its field.
#[derive(Debug, Deserialize, Validate)]
pub struct MyRegistrationsQuery {
    pub status: Option<String>,
    pub time: Option<String>,
    pub sort: Option<String>,
    #[serde(flatten)]
    #[validate(nested)]
    pub page: PageParams,
}

#[derive(Debug, Deserialize, Validate)]
pub struct AttendeesQuery {
    pub status: Option<String>,
    pub sort: Option<String>,
    #[serde(flatten)]
    #[validate(nested)]
    pub page: PageParams,
}

/// `GET /api/v1/me/registrations` (#14).
#[debug_handler]
async fn index(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    ValidQuery(query): ValidQuery<MyRegistrationsQuery>,
) -> Result<Response> {
    let filter = MyRegistrationFilter::parse(
        query.status.as_deref(),
        query.time.as_deref(),
        query.sort.as_deref(),
    )?;
    let page = registrations::list_mine(&ctx, &current.actor, filter, &query.page).await?;
    let meta = page.meta;
    let data = page
        .page
        .iter()
        .map(|(reg, event)| RegistrationView::new(reg, event))
        .collect::<std::result::Result<Vec<_>, _>>()?;
    format::json(ListResponse { data, meta })
}

/// `GET /api/v1/me/registrations/{registration_id}` (#15).
#[debug_handler]
async fn show(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(registration_id): Path<String>,
) -> Result<Response> {
    let (registration, event) =
        registrations::get_mine(&ctx, &current.actor, &registration_id).await?;
    format::json(RegistrationView::new(&registration, &event)?)
}

/// `GET /api/v1/events/{event_id}/registrations` (#31). Owner or admin; `email` for admins only.
#[debug_handler]
async fn attendees(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(event_id): Path<String>,
    ValidQuery(query): ValidQuery<AttendeesQuery>,
) -> Result<Response> {
    let filter = AttendeeFilter::parse(query.status.as_deref(), query.sort.as_deref())?;
    let page =
        registrations::list_attendees(&ctx, &current.actor, &event_id, filter, &query.page).await?;
    let show_email = policies::can_view_attendee_email(current.actor.role);
    format::json(ListResponse::from_page(page, |(reg, user)| {
        AttendeeView::new(&reg, &user, show_email)
    }))
}

/// `POST /api/v1/events/{event_id}/registrations` (#32). 201 + `Location`.
#[debug_handler]
async fn register(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(event_id): Path<String>,
) -> Result<Response> {
    let (registration, event) = registrations::register(&ctx, &current.actor, &event_id).await?;
    let view = RegistrationView::new(&registration, &event)?;
    format::render()
        .status(201)
        .header(
            "Location",
            format!("/api/v1/me/registrations/{}", registration.pid),
        )
        .json(view)
}

/// `POST /api/v1/me/registrations/{registration_id}/cancel` (#16).
#[debug_handler]
async fn cancel(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(registration_id): Path<String>,
) -> Result<Response> {
    let (registration, event) =
        registrations::cancel(&ctx, &current.actor, &registration_id).await?;
    format::json(RegistrationView::new(&registration, &event)?)
}

pub fn event_routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/events")
        .add("/{event_id}/registrations", get(attendees))
        .add("/{event_id}/registrations", post(register))
}

pub fn me_routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/me/registrations")
        .add("", get(index))
        .add("/{registration_id}", get(show))
        .add("/{registration_id}/cancel", post(cancel))
}
