//! Community topic bank & open CFP demand voting endpoints (`Finding 37`).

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
        listing::{PageParams, PublicPageParams},
        valid_json::{
            double_option, multi_line_opt, single_line, single_line_opt, single_line_present,
            ValidJson, ValidQuery,
        },
    },
    services::topic_bank::{self, CreateTopicInput, ModerateTopicInput, UpdateTopicInput},
    views::{
        common::ListResponse,
        topic_bank::{TopicRequestView, TopicVoteResponseView},
    },
};

#[derive(Debug, Default, Deserialize, Validate)]
pub struct TopicBankQuery {
    pub topic_id: Option<Uuid>,
    pub status: Option<String>,
    #[serde(default)]
    pub include_archived: Option<bool>,
    #[serde(default, deserialize_with = "single_line_opt")]
    pub tag: Option<String>,
    #[serde(default, deserialize_with = "single_line_opt")]
    pub q: Option<String>,
    pub sort: Option<String>,
    #[serde(flatten)]
    #[validate(nested)]
    pub page: PublicPageParams,
}

#[derive(Debug, Default, Deserialize, Validate)]
pub struct AdminTopicBankQuery {
    pub status: Option<String>,
    #[serde(default, deserialize_with = "single_line_opt")]
    pub q: Option<String>,
    pub sort: Option<String>,
    #[serde(flatten)]
    #[validate(nested)]
    pub page: PageParams,
}

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct CreateTopicParams {
    #[serde(deserialize_with = "single_line")]
    pub title: String,
    #[serde(default, deserialize_with = "multi_line_opt")]
    pub description: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Debug, Default, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct UpdateTopicParams {
    #[serde(default, deserialize_with = "single_line_present")]
    pub title: Option<String>,
    #[serde(default, deserialize_with = "double_option")]
    pub description: Option<Option<String>>,
    #[serde(default)]
    pub tags: Option<Vec<String>>,
}

#[derive(Debug, Default, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct ModerateTopicParams {
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default, deserialize_with = "double_option")]
    pub target_event_id: Option<Option<Uuid>>,
}

async fn with_no_store(mut resp: Response) -> Response {
    resp.headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    resp
}

/// `GET /api/v1/topic-bank`.
#[debug_handler]
async fn index(
    State(ctx): State<AppContext>,
    OptionalUser(viewer): OptionalUser,
    ValidQuery(query): ValidQuery<TopicBankQuery>,
) -> Result<Response> {
    let page = topic_bank::list_public(
        &ctx,
        viewer.as_ref().map(|c| &c.actor),
        topic_bank::TopicBankListFilter {
            topic_id: query.topic_id,
            status: query.status.as_deref(),
            include_archived: query.include_archived.unwrap_or(false),
            tag: query.tag.as_deref(),
            q: query.q.as_deref(),
            sort: query.sort.as_deref(),
        },
        &query.page.to_page_params(),
    )
    .await?;

    format::json(ListResponse::from_page(page, |row| {
        TopicRequestView::from_hydrated(&row)
    }))
}

/// `POST /api/v1/topic-bank`.
#[debug_handler]
async fn create(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    ValidJson(params): ValidJson<CreateTopicParams>,
) -> Result<Response> {
    let created = topic_bank::create(
        &ctx,
        &current.actor,
        CreateTopicInput {
            title: params.title,
            description: params.description,
            tags: params.tags,
        },
    )
    .await?;
    format::render()
        .status(StatusCode::CREATED)
        .header(
            "Location",
            format!("/api/v1/topic-bank/{}", created.topic.pid),
        )
        .json(TopicRequestView::from_hydrated(&created))
}

/// `PATCH /api/v1/topic-bank/{id}`.
#[debug_handler]
async fn update(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(id): Path<String>,
    ValidJson(params): ValidJson<UpdateTopicParams>,
) -> Result<Response> {
    let updated = topic_bank::update_own(
        &ctx,
        &current.actor,
        &id,
        UpdateTopicInput {
            title: params.title,
            description: params.description,
            tags: params.tags,
        },
    )
    .await?;
    format::json(TopicRequestView::from_hydrated(&updated))
}

/// `POST /api/v1/topic-bank/{id}/vote`.
#[debug_handler]
async fn toggle_vote(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(id): Path<String>,
) -> Result<Response> {
    let (pid, vote_count, viewer_has_voted) =
        topic_bank::toggle_vote(&ctx, &current.actor, &id).await?;
    format::json(TopicVoteResponseView {
        id: pid,
        vote_count,
        viewer_has_voted,
    })
}

/// `GET /api/v1/admin/topic-bank`.
#[debug_handler]
async fn admin_index(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    ValidQuery(query): ValidQuery<AdminTopicBankQuery>,
) -> Result<Response> {
    let page = topic_bank::list_admin(
        &ctx,
        &admin.actor,
        topic_bank::TopicBankListFilter {
            status: query.status.as_deref(),
            q: query.q.as_deref(),
            sort: query.sort.as_deref(),
            ..Default::default()
        },
        &query.page,
    )
    .await?;

    format::json(ListResponse::from_page(page, |row| {
        TopicRequestView::from_hydrated(&row)
    }))
}

/// `PATCH /api/v1/admin/topic-bank/{id}`.
#[debug_handler]
async fn admin_moderate(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(id): Path<String>,
    ValidJson(params): ValidJson<ModerateTopicParams>,
) -> Result<Response> {
    let updated = topic_bank::admin_moderate(
        &ctx,
        &admin.actor,
        &id,
        ModerateTopicInput {
            status: params.status,
            target_event_id: params.target_event_id,
        },
    )
    .await?;
    format::json(TopicRequestView::from_hydrated(&updated))
}

pub fn public_routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/topic-bank")
        .add("", get(index))
        .add(
            "",
            post(create).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{id}",
            patch(update).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{id}/vote",
            post(toggle_vote).layer(axum::middleware::map_response(with_no_store)),
        )
}

pub fn admin_routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/admin/topic-bank")
        .add(
            "",
            get(admin_index).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{id}",
            patch(admin_moderate).layer(axum::middleware::map_response(with_no_store)),
        )
}
