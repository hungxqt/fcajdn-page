//! Admin user management endpoints #37 to #41 (design 8.2, 7.9, 7.10.1).

use loco_rs::prelude::{
    debug_handler, format, get, post, AppContext, Path, Response, Result, Routes, State,
};
use serde::Deserialize;
use validator::Validate;

use crate::{
    extractors::{
        current_user::RequireAdmin,
        listing::PageParams,
        valid_json::{single_line, single_line_opt, ValidJson, ValidQuery},
    },
    services::admin_users::{self, UserFilter, UserSort},
    views::{
        admin::{AdminUserDetailView, AdminUserView},
        common::ListResponse,
    },
};

#[derive(Debug, Deserialize, Validate)]
pub struct UserListQuery {
    pub role: Option<String>,
    pub status: Option<String>,
    #[serde(default, deserialize_with = "single_line_opt")]
    #[validate(length(min = 2, max = 100, message = "q phải từ 2 đến 100 ký tự."))]
    pub q: Option<String>,
    pub sort: Option<String>,
    #[serde(flatten)]
    #[validate(nested)]
    pub page: PageParams,
}

#[derive(Debug, Deserialize, Validate)]
pub struct SuspendParams {
    #[serde(deserialize_with = "single_line")]
    #[validate(length(min = 1, max = 1000, message = "Lý do phải từ 1 đến 1000 ký tự."))]
    pub reason: String,
}

#[derive(Debug, Deserialize, Validate)]
pub struct RevokeSpeakerParams {
    #[serde(deserialize_with = "single_line")]
    #[validate(length(min = 1, max = 1000, message = "Lý do phải từ 1 đến 1000 ký tự."))]
    pub reason: String,
}

/// `GET /api/v1/admin/users` (#37).
#[debug_handler]
async fn index(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    ValidQuery(query): ValidQuery<UserListQuery>,
) -> Result<Response> {
    let filter = UserFilter {
        role: admin_users::parse_role_filter(query.role.as_deref())?,
        status: admin_users::parse_status_filter(query.status.as_deref())?,
        q: query.q,
        sort: UserSort::parse(query.sort.as_deref())?,
    };
    let page = admin_users::list(&ctx, &admin.actor, filter, &query.page).await?;
    format::json(ListResponse::from_page(page, |u| AdminUserView::new(&u)))
}

/// `GET /api/v1/admin/users/{id}` (#38).
#[debug_handler]
async fn show(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(id): Path<String>,
) -> Result<Response> {
    let (user, managed_events, registrations) =
        admin_users::get_detail(&ctx, &admin.actor, &id).await?;
    format::json(AdminUserDetailView::new(
        &user,
        managed_events,
        registrations,
    ))
}

/// `POST /api/v1/admin/users/{id}/suspend` (#39).
#[debug_handler]
async fn suspend(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(id): Path<String>,
    ValidJson(params): ValidJson<SuspendParams>,
) -> Result<Response> {
    let user = admin_users::suspend(&ctx, &admin.actor, &id, params.reason).await?;
    format::json(AdminUserView::new(&user))
}

/// `POST /api/v1/admin/users/{id}/reactivate` (#40).
#[debug_handler]
async fn reactivate(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(id): Path<String>,
) -> Result<Response> {
    let user = admin_users::reactivate(&ctx, &admin.actor, &id).await?;
    format::json(AdminUserView::new(&user))
}

/// `POST /api/v1/admin/users/{id}/revoke-speaker` (#41).
#[debug_handler]
async fn revoke_speaker(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(id): Path<String>,
    ValidJson(params): ValidJson<RevokeSpeakerParams>,
) -> Result<Response> {
    let user = admin_users::revoke_speaker(&ctx, &admin.actor, &id, &params.reason).await?;
    format::json(AdminUserView::new(&user))
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/admin/users")
        .add("", get(index))
        .add("/{id}", get(show))
        .add("/{id}/suspend", post(suspend))
        .add("/{id}/reactivate", post(reactivate))
        .add("/{id}/revoke-speaker", post(revoke_speaker))
}
