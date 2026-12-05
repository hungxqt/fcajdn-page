//! Attendee registrations & applications: API-17..20 (`POST /events/{event_id}/registrations`,
//! `GET /me/registrations`, `GET /me/registrations/{registration_id}`,
//! `POST /me/registrations/{registration_id}/cancel`, design 8.7).
//! The `/events/{id}/registrations` path differs from every route in the `events` controller, so
//! there is no conflict.

use loco_rs::prelude::{
    debug_handler, format, get, post, AppContext, Path, Response, Result, Routes, State,
};
use serde::Deserialize;
use validator::Validate;

use crate::{
    extractors::{
        current_user::CurrentUser,
        listing::PageParams,
        valid_json::{multi_line, multi_line_nonempty_opt, ValidJson, ValidQuery},
    },
    services::{
        http_rate_limit::{self, RateLimitScope},
        registrations::{self, MyRegistrationFilter},
    },
    views::{common::ListResponse, registrations::RegistrationView},
};

/// Values stay strings here; `MyRegistrationFilter::parse_v14` reports each bad one on its field.
#[derive(Debug, Deserialize, Validate)]
pub struct MyRegistrationsQuery {
    pub status: Option<String>,
    pub time: Option<String>,
    pub event_id: Option<String>,
    pub sort: Option<String>,
    #[serde(flatten)]
    #[validate(nested)]
    pub page: PageParams,
}

#[derive(Debug, Deserialize, Validate)]
pub struct ApplyRegistrationParams {
    #[serde(deserialize_with = "multi_line")]
    pub reason: String,
    #[serde(default)]
    pub answers: Vec<crate::models::attendee_application_answers::IntakeAnswerInput>,
    #[serde(default)]
    #[validate(nested)]
    pub attribution: Option<crate::views::attribution::RegistrationAttributionInput>,
}

/// Optional body of `POST /me/registrations/{registration_id}/cancel` (API-20).
#[derive(Debug, Default, Deserialize, Validate)]
pub struct CancelRegistrationParams {
    #[serde(default, deserialize_with = "multi_line_nonempty_opt")]
    pub reason: Option<String>,
}

/// `GET /api/v1/me/registrations` (API-18).
#[debug_handler]
async fn index(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    ValidQuery(query): ValidQuery<MyRegistrationsQuery>,
) -> Result<Response> {
    let filter = MyRegistrationFilter::parse_v14(
        query.status.as_deref(),
        query.time.as_deref(),
        query.event_id.as_deref(),
        query.sort.as_deref(),
    )?;
    let page =
        registrations::list_mine_with_applications(&ctx, &current.actor, filter, &query.page)
            .await?;
    let meta = page.meta;
    let data = page
        .page
        .iter()
        .map(RegistrationView::from_row)
        .collect::<std::result::Result<Vec<_>, _>>()?;
    format::json(ListResponse { data, meta })
}

/// `GET /api/v1/me/registrations/{registration_id}` (API-19).
#[debug_handler]
async fn show(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(registration_id): Path<String>,
) -> Result<Response> {
    let row =
        registrations::get_mine_with_application(&ctx, &current.actor, &registration_id).await?;
    format::json(RegistrationView::from_row(&row)?)
}

/// `POST /api/v1/events/{event_id}/registrations` (API-17). 201 + `Location`.
#[debug_handler]
async fn register(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(event_id): Path<String>,
    ValidJson(params): ValidJson<ApplyRegistrationParams>,
) -> Result<Response> {
    if let Some(resp) = http_rate_limit::check_user_scope(
        &ctx,
        current.actor.id,
        RateLimitScope::RegistrationsAndSubmissions,
    )
    .await?
    {
        return Ok(resp);
    }
    let (registration, application, event) = registrations::apply_with_answers_and_attribution(
        &ctx,
        &current.actor,
        &event_id,
        &params.reason,
        &params.answers,
        params.attribution.as_ref(),
    )
    .await?;
    let answers =
        crate::models::attendee_application_answers::Model::find_views_by_application_ids(
            &ctx.db,
            &[application.id],
        )
        .await?
        .remove(&application.id)
        .unwrap_or_default();
    let view = RegistrationView::new(&registration, Some(&application), &event, None)?
        .with_answers(answers);
    format::render()
        .status(201)
        .header(
            "Location",
            format!("/api/v1/me/registrations/{}", registration.pid),
        )
        .json(view)
}

/// `POST /api/v1/me/registrations/{registration_id}/cancel` (API-20).
#[debug_handler]
async fn cancel(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(registration_id): Path<String>,
    body: axum::body::Bytes,
) -> Result<Response> {
    if let Some(resp) = http_rate_limit::check_user_scope(
        &ctx,
        current.actor.id,
        RateLimitScope::RegistrationsAndSubmissions,
    )
    .await?
    {
        return Ok(resp);
    }
    // The body is optional and lenient: anything that is not a JSON object with a `reason` is ignored.
    let params: CancelRegistrationParams = serde_json::from_slice(&body).unwrap_or_default();
    let (registration, application, event) = registrations::cancel_with_reason(
        &ctx,
        &current.actor,
        &registration_id,
        params.reason.as_deref(),
    )
    .await?;
    let checked_in_at = crate::models::event_check_ins::Model::find_checked_in_map_for_user(
        &ctx.db,
        current.actor.id,
        &[event.id],
    )
    .await?
    .get(&event.id)
    .copied();
    let answers = match application.as_ref() {
        Some(app) => {
            crate::models::attendee_application_answers::Model::find_views_by_application_ids(
                &ctx.db,
                &[app.id],
            )
            .await?
            .remove(&app.id)
            .unwrap_or_default()
        }
        None => Vec::new(),
    };
    format::json(
        RegistrationView::new(&registration, application.as_ref(), &event, checked_in_at)?
            .with_answers(answers),
    )
}

pub fn event_routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/events")
        .add("/{event_id}/registrations", post(register))
}

pub fn me_routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/me/registrations")
        .add("", get(index))
        .add("/{registration_id}", get(show))
        .add("/{registration_id}/cancel", post(cancel))
}
