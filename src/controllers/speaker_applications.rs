//! Speaker application endpoints #18 to #20 (design 8.5.1, 8.5.2), plus the request DTOs shared
//! with the profile and admin controllers.

use loco_rs::prelude::{
    debug_handler, format, get, post, AppContext, Error, Path, Response, Result, Routes, State,
};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use validator::{Validate, ValidationError};

use crate::{
    extractors::{
        current_user::CurrentUser,
        listing::PageParams,
        valid_json::{trimmed, trimmed_opt, ValidJson, ValidQuery},
    },
    services::speakers::{self, NewApplication},
    views::{common::ListResponse, speakers::SpeakerApplicationView},
};

pub const HEADLINE_MIN: u64 = 5;
pub const HEADLINE_MAX: u64 = 150;
pub const BIO_MIN: u64 = 50;
pub const BIO_MAX: u64 = 5000;
pub const MOTIVATION_MAX: u64 = 2000;
const EXPERTISE_MAX_ITEMS: usize = 10;
const EXPERTISE_ITEM_MIN: usize = 2;
const EXPERTISE_ITEM_MAX: usize = 50;
const LINKS_MAX_ITEMS: u64 = 5;

/// One external link of a speaker. Only `https` URLs are accepted.
#[derive(Debug, Deserialize, Serialize, Validate)]
pub struct LinkParam {
    #[serde(deserialize_with = "trimmed")]
    #[validate(length(min = 1, max = 50, message = "Nhãn liên kết phải từ 1 đến 50 ký tự."))]
    pub label: String,
    #[serde(deserialize_with = "trimmed")]
    #[validate(
        length(max = 2048, message = "URL tối đa 2048 ký tự."),
        url(message = "URL không hợp lệ."),
        custom(function = "https_required")
    )]
    pub url: String,
}

pub fn https_required(url: &str) -> Result<(), ValidationError> {
    if url
        .get(..8)
        .is_some_and(|p| p.eq_ignore_ascii_case("https://"))
    {
        Ok(())
    } else {
        let mut e = ValidationError::new("https_required");
        e.message = Some("URL phải dùng https.".into());
        Err(e)
    }
}

/// serde `deserialize_with`: trim every item.
pub fn trimmed_vec<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    Ok(Vec::<String>::deserialize(d)?
        .into_iter()
        .map(|s| s.trim().to_string())
        .collect())
}

/// serde `deserialize_with`: trim every item of an optional list.
pub fn trimmed_vec_opt<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Vec<String>>, D::Error> {
    Ok(Option::<Vec<String>>::deserialize(d)?
        .map(|v| v.into_iter().map(|s| s.trim().to_string()).collect()))
}

/// serde `deserialize_with`: trim; an empty result becomes `None`.
fn trimmed_nonempty_opt<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Ok(trimmed_opt(d)?.filter(|s| !s.is_empty()))
}

/// 1 to 10 items of 2 to 50 characters each.
pub fn expertise_rules(items: &[String]) -> Result<(), ValidationError> {
    if items.is_empty() || items.len() > EXPERTISE_MAX_ITEMS {
        let mut e = ValidationError::new("length");
        e.message = Some("Cần từ 1 đến 10 lĩnh vực chuyên môn.".into());
        return Err(e);
    }
    let ok = items
        .iter()
        .all(|s| (EXPERTISE_ITEM_MIN..=EXPERTISE_ITEM_MAX).contains(&s.chars().count()));
    if ok {
        Ok(())
    } else {
        let mut e = ValidationError::new("item_length");
        e.message = Some("Mỗi lĩnh vực phải từ 2 đến 50 ký tự.".into());
        Err(e)
    }
}

/// `POST /api/v1/me/speaker-applications` body (PLAN 1.5). Unknown fields (`status`, `user_id`,
/// ...) are ignored by serde, so they cannot be mass-assigned.
#[derive(Debug, Deserialize, Validate)]
pub struct SubmitApplicationParams {
    #[serde(deserialize_with = "trimmed")]
    #[validate(length(
        min = HEADLINE_MIN,
        max = HEADLINE_MAX,
        message = "Tiêu đề phải từ 5 đến 150 ký tự."
    ))]
    pub headline: String,
    #[serde(deserialize_with = "trimmed")]
    #[validate(length(
        min = BIO_MIN,
        max = BIO_MAX,
        message = "Giới thiệu phải từ 50 đến 5000 ký tự."
    ))]
    pub bio: String,
    #[serde(deserialize_with = "trimmed_vec")]
    #[validate(custom(function = "expertise_rules"))]
    pub expertise: Vec<String>,
    #[serde(default)]
    #[validate(length(max = LINKS_MAX_ITEMS, message = "Tối đa 5 liên kết."), nested)]
    pub links: Vec<LinkParam>,
    #[serde(default, deserialize_with = "trimmed_nonempty_opt")]
    #[validate(length(max = MOTIVATION_MAX, message = "Động lực tối đa 2000 ký tự."))]
    pub motivation: Option<String>,
}

/// Links as the JSON array stored in the `links` column.
pub fn links_json(links: &[LinkParam]) -> Result<Value> {
    serde_json::to_value(links).map_err(|e| Error::string(&e.to_string()))
}

#[derive(Debug, Default, Deserialize, Validate)]
pub struct ListQuery {
    #[serde(flatten)]
    #[validate(nested)]
    pub page: PageParams,
}

/// `POST /api/v1/me/speaker-applications` (#18).
#[debug_handler]
async fn create(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    ValidJson(params): ValidJson<SubmitApplicationParams>,
) -> Result<Response> {
    let links = links_json(&params.links)?;
    let application = speakers::submit_application(
        &ctx,
        &current.actor,
        NewApplication {
            headline: params.headline,
            bio: params.bio,
            expertise: params.expertise,
            links,
            motivation: params.motivation,
        },
    )
    .await?;
    format::render()
        .status(201)
        .header(
            "Location",
            format!("/api/v1/me/speaker-applications/{}", application.pid),
        )
        .json(SpeakerApplicationView::new(&application))
}

/// `GET /api/v1/me/speaker-applications` (#19).
#[debug_handler]
async fn index(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    ValidQuery(query): ValidQuery<ListQuery>,
) -> Result<Response> {
    let page = speakers::list_my_applications(&ctx, &current.actor, &query.page).await?;
    format::json(ListResponse::from_page(page, |a| {
        SpeakerApplicationView::new(&a)
    }))
}

/// `GET /api/v1/me/speaker-applications/{application_id}` (#20).
#[debug_handler]
async fn show(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(application_id): Path<String>,
) -> Result<Response> {
    let application = speakers::get_my_application(&ctx, &current.actor, &application_id).await?;
    format::json(SpeakerApplicationView::new(&application))
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/me/speaker-applications")
        .add("", post(create))
        .add("", get(index))
        .add("/{application_id}", get(show))
}
