//! Live event & session Q&A HTTP endpoints (`Finding 32`).

use axum::http::{header::CACHE_CONTROL, HeaderValue, StatusCode};
use loco_rs::prelude::{
    debug_handler, format, get, patch, post, AppContext, Path, Response, Result, Routes, State,
};
use serde::Deserialize;
use uuid::Uuid;
use validator::Validate;

use crate::{
    extractors::{
        current_user::{CurrentUser, OptionalUser, RequireAdmin},
        valid_json::{multi_line, ValidJson, ValidQuery},
    },
    services::event_qa::{self, CreateQuestionInput, ModerateQuestionInput},
    views::event_qa::EventQuestionListResponse,
};

#[derive(Debug, Default, Deserialize, Validate)]
pub struct QuestionListQuery {
    pub session_id: Option<Uuid>,
    #[serde(default)]
    pub include_hidden: Option<bool>,
}

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct CreateQuestionParams {
    #[serde(deserialize_with = "multi_line")]
    pub body: String,
    #[serde(default)]
    pub is_anonymous: Option<bool>,
    #[serde(default)]
    pub submission_id: Option<Uuid>,
}

#[derive(Debug, Default, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct ModerateQuestionParams {
    #[serde(default)]
    pub is_pinned: Option<bool>,
    #[serde(default)]
    pub status: Option<String>,
}

async fn with_no_store(mut resp: Response) -> Response {
    resp.headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    resp
}

/// `GET /api/v1/events/{event_id}/questions`.
#[debug_handler]
async fn index(
    State(ctx): State<AppContext>,
    OptionalUser(viewer): OptionalUser,
    Path(event_id): Path<String>,
    ValidQuery(query): ValidQuery<QuestionListQuery>,
) -> Result<Response> {
    let (event, data) = event_qa::list_for_event(
        &ctx,
        viewer.as_ref().map(|c| &c.actor),
        &event_id,
        query.session_id,
        query.include_hidden.unwrap_or(false),
    )
    .await?;

    format::json(EventQuestionListResponse {
        data,
        qa_enabled: event.qa_enabled,
        qa_require_check_in: event.qa_require_check_in,
    })
}

/// `POST /api/v1/events/{event_id}/questions`.
#[debug_handler]
async fn create(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(event_id): Path<String>,
    ValidJson(params): ValidJson<CreateQuestionParams>,
) -> Result<Response> {
    let created = event_qa::create_question(
        &ctx,
        &current.actor,
        &event_id,
        CreateQuestionInput {
            body: params.body,
            is_anonymous: params.is_anonymous.unwrap_or(false),
            submission_id: params.submission_id,
        },
    )
    .await?;
    format::render()
        .status(StatusCode::CREATED)
        .header("Cache-Control", "no-store")
        .json(created)
}

/// `POST /api/v1/events/{event_id}/questions/{question_id}/upvote`.
#[debug_handler]
async fn upvote(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path((event_id, question_id)): Path<(String, String)>,
) -> Result<Response> {
    let view = event_qa::toggle_upvote(&ctx, &current.actor, &event_id, &question_id).await?;
    format::render()
        .header("Cache-Control", "no-store")
        .json(view)
}

/// `PATCH /api/v1/admin/events/{event_id}/questions/{question_id}`.
#[debug_handler]
async fn admin_moderate(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path((event_id, question_id)): Path<(String, String)>,
    ValidJson(params): ValidJson<ModerateQuestionParams>,
) -> Result<Response> {
    let view = event_qa::admin_moderate(
        &ctx,
        &admin.actor,
        &event_id,
        &question_id,
        ModerateQuestionInput {
            is_pinned: params.is_pinned,
            status: params.status,
        },
    )
    .await?;
    format::json(view)
}

pub fn public_routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/events")
        .add(
            "/{event_id}/questions",
            get(index).layer(axum::middleware::map_response(with_no_store)),
        )
        .add("/{event_id}/questions", post(create))
        .add("/{event_id}/questions/{question_id}/upvote", post(upvote))
}

pub fn admin_routes() -> Routes {
    Routes::new().prefix("/api/v1/admin/events").add(
        "/{event_id}/questions/{question_id}",
        patch(admin_moderate).layer(axum::middleware::map_response(with_no_store)),
    )
}
