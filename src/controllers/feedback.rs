//! Attendee feedback & anonymized speaker summary endpoints (`API-78..81`, Plan 5):
//! - `GET /api/v1/events/{event_id}/my-feedback` (`API-78`)
//! - `PUT /api/v1/events/{event_id}/my-feedback` (`API-79`)
//! - `PUT /api/v1/events/{event_id}/program/{submission_id}/my-feedback` (`API-80`)
//! - `GET /api/v1/me/speaker-submissions/{id}/feedback-summary` (`API-81`, `BL-06` owner-only)

use axum::{
    http::{header, HeaderValue, StatusCode},
    response::IntoResponse,
};
use loco_rs::prelude::{
    debug_handler, format, get, put, AppContext, Path, Response, Result, Routes, State,
};
use serde::Deserialize;
use validator::Validate;

use crate::{
    extractors::{current_user::CurrentUser, valid_json::ValidJson},
    services::{
        feedback,
        feedback_digest::{self, markdown},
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

/// `GET /api/v1/me/speaker-submissions/{id}/feedback-summary` (`API-81`, `BL-06` owner +
/// accepted co-speaker only).
#[debug_handler]
async fn speaker_feedback_summary(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(id): Path<String>,
) -> Result<Response> {
    let summary = feedback::get_speaker_own_feedback_summary(&ctx, &current.actor, &id).await?;
    format::json(SpeakerOwnFeedbackSummaryView::from(summary))
}

async fn with_private_no_store(mut resp: Response) -> Response {
    resp.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    resp.headers_mut().insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    resp
}

/// `GET /api/v1/me/speaker-submissions/{id}/feedback-digest.md` (`P2-F04`).
#[debug_handler]
async fn speaker_feedback_digest_markdown(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(id): Path<String>,
) -> Result<Response> {
    if let Some(resp) = http_rate_limit::check_user_scope(
        &ctx,
        current.actor.id,
        RateLimitScope::FeedbackDigestExport,
    )
    .await?
    {
        return Ok(resp);
    }
    let digest =
        feedback_digest::assemble_speaker_digest(&ctx, &current.actor, &id, true).await?;
    let filename = markdown::build_digest_filename(&digest, "md");
    let body = markdown::render_markdown(&digest);
    Ok((
        StatusCode::OK,
        [
            (
                header::CONTENT_TYPE,
                "text/markdown; charset=utf-8".to_string(),
            ),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{filename}\""),
            ),
            (header::CACHE_CONTROL, "private, no-store".to_string()),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
        ],
        body,
    )
        .into_response())
}

/// `GET /api/v1/me/speaker-submissions/{id}/feedback-digest.pdf` (`P2-F04`).
#[debug_handler]
async fn speaker_feedback_digest_pdf(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(id): Path<String>,
) -> Result<Response> {
    if let Some(resp) = http_rate_limit::check_user_scope(
        &ctx,
        current.actor.id,
        RateLimitScope::FeedbackDigestExport,
    )
    .await?
    {
        return Ok(resp);
    }
    let digest =
        feedback_digest::assemble_speaker_digest(&ctx, &current.actor, &id, true).await?;
    let filename = markdown::build_digest_filename(&digest, "pdf");
    let bytes = feedback_digest::render_pdf_blocking(digest).await?;
    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "application/pdf".to_string()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{filename}\""),
            ),
            (header::CACHE_CONTROL, "private, no-store".to_string()),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
        ],
        bytes,
    )
        .into_response())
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
    Routes::new()
        .prefix("/api/v1/me/speaker-submissions")
        .add(
            "/{id}/feedback-summary",
            get(speaker_feedback_summary).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{id}/feedback-digest.md",
            get(speaker_feedback_digest_markdown)
                .layer(axum::middleware::map_response(with_private_no_store)),
        )
        .add(
            "/{id}/feedback-digest.pdf",
            get(speaker_feedback_digest_pdf)
                .layer(axum::middleware::map_response(with_private_no_store)),
        )
}
