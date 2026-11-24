//! Attendee feedback & anonymized speaker summary endpoints (`API-78..81`, Plan 5):
//! - `GET /api/v1/events/{event_id}/my-feedback` (`API-78`)
//! - `PUT /api/v1/events/{event_id}/my-feedback` (`API-79`)
//! - `PUT /api/v1/events/{event_id}/program/{submission_id}/my-feedback` (`API-80`)
//! - `GET /api/v1/me/speaker-submissions/{id}/feedback-summary` (`API-81`, `BL-06` owner-only)

use loco_rs::prelude::{
    debug_handler, format, get, put, AppContext, Path, Response, Result, Routes, State,
};
use serde::Deserialize;
use validator::Validate;

use crate::{
    extractors::{current_user::CurrentUser, valid_json::ValidJson},
    services::{
        feedback,
        http_rate_limit::{self, RateLimitScope},
    },
    views::{
        feedback::{
            MyEventFeedbackStateView, OwnEventFeedbackView, OwnSessionFeedbackView,
            SpeakerOwnFeedbackSummaryView,
        },
        tickets::with_no_store,
    },
};

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct UpsertEventFeedbackParams {
    pub overall_rating: i64,
    #[serde(default)]
    pub comment: Option<String>,
}

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct UpsertSessionFeedbackParams {
    pub rating: i64,
    #[serde(default)]
    pub comment: Option<String>,
}

/// `GET /api/v1/events/{event_id}/my-feedback` (`API-78`).
#[debug_handler]
async fn get_my_feedback(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(event_id): Path<String>,
) -> Result<Response> {
    let state = feedback::get_my_event_feedback_state(&ctx, &current.actor, &event_id).await?;
    format::json(MyEventFeedbackStateView::from_state(state))
}

/// `PUT /api/v1/events/{event_id}/my-feedback` (`API-79`).
#[debug_handler]
async fn put_event_feedback(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(event_id): Path<String>,
    ValidJson(params): ValidJson<UpsertEventFeedbackParams>,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_user_scope(&ctx, current.actor.id, RateLimitScope::Feedback).await?
    {
        return Ok(resp);
    }
    let (saved, inserted) = feedback::upsert_event_feedback(
        &ctx,
        &current.actor,
        &event_id,
        params.overall_rating,
        params.comment.as_deref(),
    )
    .await?;
    let status = if inserted { 201 } else { 200 };
    format::render()
        .status(status)
        .json(OwnEventFeedbackView::from_model(&saved))
}

/// `PUT /api/v1/events/{event_id}/program/{submission_id}/my-feedback` (`API-80`).
#[debug_handler]
async fn put_session_feedback(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path((event_id, submission_id)): Path<(String, String)>,
    ValidJson(params): ValidJson<UpsertSessionFeedbackParams>,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_user_scope(&ctx, current.actor.id, RateLimitScope::Feedback).await?
    {
        return Ok(resp);
    }
    let (saved, sub_pid, inserted) = feedback::upsert_session_feedback(
        &ctx,
        &current.actor,
        &event_id,
        &submission_id,
        params.rating,
        params.comment.as_deref(),
    )
    .await?;
    let status = if inserted { 201 } else { 200 };
    format::render()
        .status(status)
        .json(OwnSessionFeedbackView::from_model(&saved, sub_pid))
}

/// `GET /api/v1/me/speaker-submissions/{id}/feedback-summary` (`API-81`, `BL-06` owner-only).
#[debug_handler]
async fn speaker_feedback_summary(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(id): Path<String>,
) -> Result<Response> {
    let summary = feedback::get_speaker_own_feedback_summary(&ctx, &current.actor, &id).await?;
    format::json(SpeakerOwnFeedbackSummaryView::from(summary))
}

pub fn event_routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/events")
        .add(
            "/{event_id}/my-feedback",
            get(get_my_feedback)
                .put(put_event_feedback)
                .layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/program/{submission_id}/my-feedback",
            put(put_session_feedback).layer(axum::middleware::map_response(with_no_store)),
        )
}

pub fn me_routes() -> Routes {
    Routes::new().prefix("/api/v1/me/speaker-submissions").add(
        "/{id}/feedback-summary",
        get(speaker_feedback_summary).layer(axum::middleware::map_response(with_no_store)),
    )
}
