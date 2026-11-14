//! Speaker profile endpoints #21 to #23 (design 8.5.2).

use loco_rs::prelude::{
    debug_handler, format, get, patch, AppContext, Path, Response, Result, Routes, State,
};
use serde::Deserialize;
use validator::Validate;

use super::speaker_applications::{
    expertise_rules, links_json, LinkParam, BIO_MAX, BIO_MIN, HEADLINE_MAX, HEADLINE_MIN,
};
use crate::{
    extractors::{
        current_user::CurrentUser,
        valid_json::{multi_line_opt, single_line_opt, single_line_vec_opt, ValidJson},
    },
    services::speakers::{self, ProfilePatch},
    views::speakers::{PublicSpeakerView, SpeakerProfileView},
};

/// `PATCH /api/v1/me/speaker-profile` body: same rules as an application, all fields optional.
/// `user_id` and `source_application_id` are not fields here and are ignored if sent.
#[derive(Debug, Deserialize, Validate)]
pub struct UpdateSpeakerProfileParams {
    #[serde(default, deserialize_with = "single_line_opt")]
    #[validate(length(
        min = HEADLINE_MIN,
        max = HEADLINE_MAX,
        message = "Tiêu đề phải từ 5 đến 150 ký tự."
    ))]
    pub headline: Option<String>,
    #[serde(default, deserialize_with = "multi_line_opt")]
    #[validate(length(
        min = BIO_MIN,
        max = BIO_MAX,
        message = "Giới thiệu phải từ 50 đến 5000 ký tự."
    ))]
    pub bio: Option<String>,
    #[serde(default, deserialize_with = "single_line_vec_opt")]
    #[validate(custom(function = "expertise_rules"))]
    pub expertise: Option<Vec<String>>,
    #[serde(default)]
    #[validate(length(max = 5, message = "Tối đa 5 liên kết."), nested)]
    pub links: Option<Vec<LinkParam>>,
}

/// `GET /api/v1/me/speaker-profile` (#21).
#[debug_handler]
async fn show_mine(State(ctx): State<AppContext>, current: CurrentUser) -> Result<Response> {
    let profile = speakers::get_my_profile(&ctx, &current.actor).await?;
    format::json(SpeakerProfileView::new(&profile))
}

/// `PATCH /api/v1/me/speaker-profile` (#22).
#[debug_handler]
async fn update_mine(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    ValidJson(params): ValidJson<UpdateSpeakerProfileParams>,
) -> Result<Response> {
    let links = params.links.as_deref().map(links_json).transpose()?;
    let profile = speakers::update_my_profile(
        &ctx,
        &current.actor,
        ProfilePatch {
            headline: params.headline,
            bio: params.bio,
            expertise: params.expertise,
            links,
        },
    )
    .await?;
    format::json(SpeakerProfileView::new(&profile))
}

/// `GET /api/v1/speakers/{user_id}` (#23), public.
#[debug_handler]
async fn show_public(
    State(ctx): State<AppContext>,
    Path(user_id): Path<String>,
) -> Result<Response> {
    let (user, profile) = speakers::public_profile(&ctx, &user_id).await?;
    format::json(PublicSpeakerView::new(&user, &profile))
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1")
        .add("/me/speaker-profile", get(show_mine))
        .add("/me/speaker-profile", patch(update_mine))
        .add("/speakers/{user_id}", get(show_public))
}
