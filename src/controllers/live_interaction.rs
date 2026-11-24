//! Live reaction streams & ephemeral presence endpoints (`Finding 42`).

use loco_rs::prelude::{
    debug_handler, format, get, AppContext, Path, Response, Result, Routes, State,
};
use serde::Deserialize;
use validator::Validate;

use crate::{
    extractors::{
        current_user::{CurrentUser, OptionalUser},
        valid_json::{single_line, single_line_opt, ValidJson, ValidQuery},
    },
    services::{
        http_rate_limit::{self, RateLimitScope},
        live_interaction,
    },
};

#[derive(Debug, Default, Deserialize, Validate)]
pub struct ReactionsQuery {
    pub window_minutes: Option<i64>,
}

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct PostReactionParams {
    #[serde(deserialize_with = "single_line")]
    pub reaction_kind: String,
}

#[derive(Debug, Default, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct PresenceHeartbeatParams {
    #[serde(default, deserialize_with = "single_line_opt")]
    pub surface: Option<String>,
    #[serde(default)]
    pub is_typing: Option<bool>,
}

/// `GET /api/v1/events/{event_id}/reactions`.
#[debug_handler]
async fn get_reactions(
    State(ctx): State<AppContext>,
    OptionalUser(viewer): OptionalUser,
    Path(event_id): Path<String>,
    ValidQuery(query): ValidQuery<ReactionsQuery>,
) -> Result<Response> {
    let view = live_interaction::get_reactions(
        &ctx,
        viewer.as_ref().map(|c| &c.actor),
        &event_id,
        query.window_minutes,
    )
    .await?;
    format::render()
        .header("Cache-Control", "no-store")
        .json(view)
}

/// `POST /api/v1/events/{event_id}/reactions`.
#[debug_handler]
async fn post_reaction(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(event_id): Path<String>,
    ValidJson(params): ValidJson<PostReactionParams>,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_user_scope(&ctx, current.actor.id, RateLimitScope::LiveReaction)
            .await?
    {
        return Ok(resp);
    }

    let view =
        live_interaction::post_reaction(&ctx, &current.actor, &event_id, &params.reaction_kind)
            .await?;
    format::render()
        .header("Cache-Control", "no-store")
        .json(view)
}

/// `GET /api/v1/events/{event_id}/presence`.
#[debug_handler]
async fn get_presence(
    State(ctx): State<AppContext>,
    OptionalUser(viewer): OptionalUser,
    Path(event_id): Path<String>,
) -> Result<Response> {
    let view =
        live_interaction::get_presence(&ctx, viewer.as_ref().map(|c| &c.actor), &event_id).await?;
    format::render()
        .header("Cache-Control", "no-store")
        .json(view)
}

/// `POST /api/v1/events/{event_id}/presence`.
#[debug_handler]
async fn post_presence(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(event_id): Path<String>,
    ValidJson(params): ValidJson<PresenceHeartbeatParams>,
) -> Result<Response> {
    let view = live_interaction::heartbeat_presence(
        &ctx,
        &current.actor,
        &event_id,
        params.surface.as_deref(),
        params.is_typing.unwrap_or(false),
    )
    .await?;
    format::render()
        .header("Cache-Control", "no-store")
        .json(view)
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/events")
        .add(
            "/{event_id}/reactions",
            get(get_reactions).post(post_reaction),
        )
        .add(
            "/{event_id}/presence",
            get(get_presence).post(post_presence),
        )
}
