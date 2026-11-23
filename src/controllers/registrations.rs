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
        valid_json::{multi_line, ValidJson, ValidQuery},
    },
    services::{
        registrations::{self, MyRegistrationFilter},
        waitlist,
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
}

/// Body of `POST /events/{event_id}/waitlist` (API-65): the same `reason` as API-17.
#[derive(Debug, Deserialize, Validate)]
pub struct JoinWaitlistParams {
    #[serde(deserialize_with = "multi_line")]
    pub reason: String,
    #[serde(default)]
    pub answers: Vec<crate::models::attendee_application_answers::IntakeAnswerInput>,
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
    let (registration, application, event) = registrations::apply_with_answers(
        &ctx,
        &current.actor,
        &event_id,
        &params.reason,
        &params.answers,
    )
    .await?;
    let answers = crate::models::attendee_application_answers::Model::find_views_by_application_ids(
        &ctx.db,
        &[application.id],
    )
    .await?
    .remove(&application.id)
    .unwrap_or_default();
    // A direct application is `pending`: no waiting-list position, no source submission, not checked in.
    let view =
        RegistrationView::new(&registration, Some(&application), &event, None, None, None)?
            .with_answers(answers);
    format::render()
        .status(201)
        .header(
            "Location",
            format!("/api/v1/me/registrations/{}", registration.pid),
        )
        .json(view)
}

/// `POST /api/v1/events/{event_id}/waitlist` (API-65). 201 + `Location` like API-17.
#[debug_handler]
async fn join_waitlist(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(event_id): Path<String>,
    ValidJson(params): ValidJson<JoinWaitlistParams>,
) -> Result<Response> {
    let (registration, _application, _event) = waitlist::join_with_answers(
        &ctx,
        &current.actor,
        &event_id,
        &params.reason,
        &params.answers,
    )
    .await?;
    // Re-read for `waitlist_position` (FIFO among eligible rows) and the source fields.
    let registration_pid = registration.pid;
    let row = registrations::get_mine_with_application(
        &ctx,
        &current.actor,
        &registration_pid.to_string(),
    )
    .await?;
    format::render()
        .status(201)
        .header(
            "Location",
            format!("/api/v1/me/registrations/{registration_pid}"),
        )
        .json(RegistrationView::from_row(&row)?)
}

/// `POST /api/v1/me/registrations/{registration_id}/cancel` (API-20).
#[debug_handler]
async fn cancel(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(registration_id): Path<String>,
) -> Result<Response> {
    let (registration, application, event) =
        registrations::cancel_with_application(&ctx, &current.actor, &registration_id).await?;
    // A cancelled row has no waiting-list position; the source submission pid still applies.
    let (source_submission_pid, _promoted_by) =
        registrations::audit_extras(&ctx.db, application.as_ref()).await?;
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
        RegistrationView::new(
            &registration,
            application.as_ref(),
            &event,
            source_submission_pid,
            None,
            checked_in_at,
        )?
        .with_answers(answers),
    )
}

pub fn event_routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/events")
        .add("/{event_id}/registrations", post(register))
        .add("/{event_id}/waitlist", post(join_waitlist))
}

pub fn me_routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/me/registrations")
        .add("", get(index))
        .add("/{registration_id}", get(show))
        .add("/{registration_id}/cancel", post(cancel))
}
