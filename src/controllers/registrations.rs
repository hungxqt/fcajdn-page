//! Registration writes: #32 `POST /events/{event_id}/registrations` and #16
//! `POST /me/registrations/{registration_id}/cancel` (design 8.7.1, 8.7.2). Neither reads a body.
//! #32 lives under the `/events` prefix here; its path differs from every route in the `events`
//! controller, so there is no conflict.

use loco_rs::prelude::{
    debug_handler, format, post, AppContext, Path, Response, Result, Routes, State,
};

use crate::{
    extractors::current_user::CurrentUser, services::registrations,
    views::registrations::RegistrationView,
};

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
        .add("/{event_id}/registrations", post(register))
}

pub fn me_routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/me/registrations")
        .add("/{registration_id}/cancel", post(cancel))
}
