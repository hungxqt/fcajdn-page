//! Community topic bank & open CFP demand voting endpoints (`Finding 37`, extended `P4-F03`).

use axum::http::{
    header::{CACHE_CONTROL, VARY},
    HeaderValue, StatusCode,
};
use loco_rs::{
    controller::middleware::remote_ip::RemoteIP,
    prelude::{
        debug_handler, format, get, patch, post, AppContext, Path, Response, Result, Routes, State,
    },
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
            OptionalValidJson, ValidJson, ValidQuery,
        },
    },
    services::{
        http_rate_limit::{self, RateLimitScope},
        topic_bank::{self, CreateTopicInput, ModerateTopicInput, UpdateTopicInput},
    },
    views::{
        common::ListResponse,
        topic_bank::{
            AdminTopicSpeakerInterestView, AdminTopicSpeakerInterestsResponse,
            MergeTopicResponseView, SimilarTopicView, SimilarTopicsResponse, TopicRequestView,
            TopicSpeakerInterestMutationView, TopicVoteResponseView,
        },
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
pub struct SimilarTopicsQuery {
    #[serde(default, deserialize_with = "single_line_opt")]
    pub q: Option<String>,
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
pub struct SpeakerInterestParams {
    #[serde(default, deserialize_with = "multi_line_opt")]
    pub note: Option<String>,
}

#[derive(Debug, Default, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct ModerateTopicParams {
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default, deserialize_with = "double_option")]
    pub target_event_id: Option<Option<Uuid>>,
    #[serde(default, deserialize_with = "double_option")]
    pub moderation_note: Option<Option<String>>,
}

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct MergeTopicParams {
    pub target_topic_id: Uuid,
    #[serde(default, deserialize_with = "multi_line_opt")]
    pub moderation_note: Option<String>,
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
    let is_signed_in = viewer.is_some();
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

    let mut builder = format::render().header(VARY, "Cookie");
    if is_signed_in {
        builder = builder.header(CACHE_CONTROL, "private, no-store");
    }
    builder.json(ListResponse::from_page(page, |row| {
        TopicRequestView::from_hydrated(&row)
    }))
}

/// `GET /api/v1/topic-bank/similar`.
#[debug_handler]
async fn similar(
    State(ctx): State<AppContext>,
    ip: RemoteIP,
    ValidQuery(query): ValidQuery<SimilarTopicsQuery>,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_ip_scope(&ctx, ip, RateLimitScope::TopicBankSimilar).await?
    {
        return Ok(resp);
    }
    let items = topic_bank::find_similar(&ctx, query.q.as_deref().unwrap_or(""))
        .await?
        .into_iter()
        .map(SimilarTopicView::from)
        .collect();
    format::json(SimilarTopicsResponse { items })
}

/// `GET /api/v1/topic-bank/{id}`.
#[debug_handler]
async fn show(
    State(ctx): State<AppContext>,
    OptionalUser(viewer): OptionalUser,
    Path(id): Path<String>,
) -> Result<Response> {
    let is_signed_in = viewer.is_some();
    let topic = topic_bank::get_public_by_pid(&ctx, viewer.as_ref().map(|c| &c.actor), &id).await?;
    let mut builder = format::render().header(VARY, "Cookie");
    if is_signed_in {
        builder = builder.header(CACHE_CONTROL, "private, no-store");
    }
    builder.json(TopicRequestView::from_hydrated(&topic))
}

/// `POST /api/v1/topic-bank`.
#[debug_handler]
async fn create(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    ValidJson(params): ValidJson<CreateTopicParams>,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_user_scope(&ctx, current.actor.id, RateLimitScope::TopicBankCreate)
            .await?
    {
        return Ok(resp);
    }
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
    if let Some(resp) =
        http_rate_limit::check_user_scope(&ctx, current.actor.id, RateLimitScope::TopicBankMutate)
            .await?
    {
        return Ok(resp);
    }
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

/// `POST /api/v1/topic-bank/{id}/withdraw`.
#[debug_handler]
async fn withdraw(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(id): Path<String>,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_user_scope(&ctx, current.actor.id, RateLimitScope::TopicBankMutate)
            .await?
    {
        return Ok(resp);
    }
    let withdrawn = topic_bank::withdraw_own(&ctx, &current.actor, &id).await?;
    format::json(TopicRequestView::from_hydrated(&withdrawn))
}

/// `POST /api/v1/topic-bank/{id}/vote`.
#[debug_handler]
async fn toggle_vote(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(id): Path<String>,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_user_scope(&ctx, current.actor.id, RateLimitScope::TopicBankVote)
            .await?
    {
        return Ok(resp);
    }
    let (pid, vote_count, viewer_has_voted) =
        topic_bank::toggle_vote(&ctx, &current.actor, &id).await?;
    format::json(TopicVoteResponseView {
        id: pid,
        vote_count,
        viewer_has_voted,
    })
}

/// `POST /api/v1/topic-bank/{id}/speaker-interest`.
#[debug_handler]
async fn upsert_speaker_interest(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(id): Path<String>,
    OptionalValidJson(params): OptionalValidJson<SpeakerInterestParams>,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_user_scope(&ctx, current.actor.id, RateLimitScope::TopicBankMutate)
            .await?
    {
        return Ok(resp);
    }
    let (pid, speaker_interest_count, note) =
        topic_bank::upsert_speaker_interest(&ctx, &current.actor, &id, params.note).await?;
    format::json(TopicSpeakerInterestMutationView {
        id: pid,
        speaker_interest_count,
        viewer_has_speaker_interest: true,
        note,
    })
}

/// `DELETE /api/v1/topic-bank/{id}/speaker-interest`.
#[debug_handler]
async fn remove_speaker_interest(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(id): Path<String>,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_user_scope(&ctx, current.actor.id, RateLimitScope::TopicBankMutate)
            .await?
    {
        return Ok(resp);
    }
    let (pid, speaker_interest_count) =
        topic_bank::remove_speaker_interest(&ctx, &current.actor, &id).await?;
    format::json(TopicSpeakerInterestMutationView {
        id: pid,
        speaker_interest_count,
        viewer_has_speaker_interest: false,
        note: None,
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
            moderation_note: params.moderation_note,
        },
    )
    .await?;
    format::json(TopicRequestView::from_hydrated(&updated))
}

/// `POST /api/v1/admin/topic-bank/{id}/merge`.
#[debug_handler]
async fn admin_merge(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(id): Path<String>,
    ValidJson(params): ValidJson<MergeTopicParams>,
) -> Result<Response> {
    let target_str = params.target_topic_id.to_string();
    let res = topic_bank::admin_merge(
        &ctx,
        &admin.actor,
        &id,
        &target_str,
        params.moderation_note,
    )
    .await?;
    format::json(MergeTopicResponseView::from_result(&res))
}

/// `GET /api/v1/admin/topic-bank/{id}/speaker-interests`.
#[debug_handler]
async fn admin_speaker_interests(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(id): Path<String>,
) -> Result<Response> {
    let items = topic_bank::list_admin_speaker_interests(&ctx, &admin.actor, &id)
        .await?
        .into_iter()
        .map(AdminTopicSpeakerInterestView::from)
        .collect();
    format::json(AdminTopicSpeakerInterestsResponse { items })
}

pub fn public_routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/topic-bank")
        .add("", get(index))
        .add("/similar", get(similar))
        .add("/{id}", get(show))
        .add(
            "",
            post(create).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{id}",
            patch(update).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{id}/withdraw",
            post(withdraw).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{id}/vote",
            post(toggle_vote).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{id}/speaker-interest",
            post(upsert_speaker_interest)
                .delete(remove_speaker_interest)
                .layer(axum::middleware::map_response(with_no_store)),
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
        .add(
            "/{id}/merge",
            post(admin_merge).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{id}/speaker-interests",
            get(admin_speaker_interests).layer(axum::middleware::map_response(with_no_store)),
        )
}
