//! Admin user management endpoints (API-43..API-46, API-49, API-57; design 8.2, 8.10, 8.14, 8.15).

use loco_rs::prelude::{
    debug_handler, format, get, patch, post, AppContext, Path, Response, Result, Routes, State,
};
use serde::Deserialize;
use validator::{Validate, ValidationError};

use crate::{
    errors::AppError,
    extractors::{
        current_user::RequireAdmin,
        listing::{lenient_u64, PageParams},
        valid_json::{
            multi_line_nonempty_opt, single_line, single_line_opt, OptionalValidJson, ValidJson,
            ValidQuery,
        },
    },
    models::event_check_ins::{UserAttendanceOutcomeFilter, USER_ATTENDANCE_DEFAULT_PAGE_SIZE},
    services::admin_users::{self, UserFilter, UserSort},
    views::{
        admin::{
            AdminUserDetailView, AdminUserView, AdminVerifyAccountView,
            UserAttendanceHistoryItemView, UserRegistrationHistoryItemView, VerificationAuditView,
        },
        common::ListResponse,
        tickets::with_no_store,
    },
};

const fn default_history_page() -> u64 {
    1
}

const fn default_attendance_page_size() -> u64 {
    USER_ATTENDANCE_DEFAULT_PAGE_SIZE
}

#[derive(Debug, Deserialize, Validate)]
pub struct UserAttendanceQuery {
    pub outcome: Option<String>,
    #[serde(default = "default_history_page", deserialize_with = "lenient_u64")]
    #[validate(range(
        min = 1,
        max = 1_000_000,
        message = "page must be between 1 and 1000000."
    ))]
    pub page: u64,
    #[serde(
        default = "default_attendance_page_size",
        deserialize_with = "lenient_u64"
    )]
    #[validate(range(min = 1, max = 100, message = "page_size must be between 1 and 100."))]
    pub page_size: u64,
}

const fn default_registration_page_size() -> u64 {
    20
}

#[derive(Debug, Deserialize, Validate)]
struct UserRegistrationHistoryQuery {
    #[serde(default = "default_history_page", deserialize_with = "lenient_u64")]
    #[validate(range(
        min = 1,
        max = 1_000_000,
        message = "page must be between 1 and 1000000."
    ))]
    page: u64,
    #[serde(
        default = "default_registration_page_size",
        deserialize_with = "lenient_u64"
    )]
    #[validate(range(min = 1, max = 100, message = "page_size must be between 1 and 100."))]
    page_size: u64,
}

#[derive(Debug, Deserialize, Validate)]
pub struct UserListQuery {
    pub role: Option<String>,
    pub status: Option<String>,
    pub verification: Option<String>,
    #[serde(default, deserialize_with = "single_line_opt")]
    #[validate(length(
        min = 2,
        max = 100,
        message = "The search query must be between 2 and 100 characters."
    ))]
    pub q: Option<String>,
    pub sort: Option<String>,
    #[serde(flatten)]
    #[validate(nested)]
    pub page: PageParams,
}

#[derive(Debug, Deserialize, Validate)]
pub struct SuspendParams {
    #[serde(deserialize_with = "single_line")]
    #[validate(length(
        min = 1,
        max = 1000,
        message = "The reason must be between 1 and 1,000 characters."
    ))]
    pub reason: String,
}

#[derive(Debug, Deserialize, Validate)]
pub struct ChangeRoleParams {
    #[serde(deserialize_with = "single_line")]
    pub role: String,
}

fn require_confirm(confirm: &bool) -> std::result::Result<(), ValidationError> {
    if *confirm {
        Ok(())
    } else {
        let mut err = ValidationError::new("confirmation_required");
        err.message = Some("Confirm that the account has been verified.".into());
        Err(err)
    }
}

#[derive(Debug, Deserialize, Validate)]
pub struct VerifyAccountParams {
    #[validate(custom(function = "require_confirm"))]
    pub confirm: bool,
    #[serde(default, deserialize_with = "multi_line_nonempty_opt")]
    #[validate(length(
        min = 1,
        max = 1000,
        message = "The reason must be between 1 and 1,000 characters."
    ))]
    pub reason: Option<String>,
}

/// `GET /api/v1/admin/users` (API-43).
#[debug_handler]
async fn index(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    ValidQuery(query): ValidQuery<UserListQuery>,
) -> Result<Response> {
    let filter = UserFilter {
        role: admin_users::parse_role_filter(query.role.as_deref())?,
        status: admin_users::parse_status_filter(query.status.as_deref())?,
        verification: admin_users::parse_verification_filter(query.verification.as_deref())?,
        q: query.q,
        sort: UserSort::parse(query.sort.as_deref())?,
    };
    let page = admin_users::list(&ctx, &admin.actor, filter, &query.page).await?;
    format::json(ListResponse::from_page(page, |item| {
        AdminUserView::with_avatar(&item.user, item.avatar.as_ref())
    }))
}

/// `GET /api/v1/admin/users/{id}` (API-44).
#[debug_handler]
async fn show(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(id): Path<String>,
) -> Result<Response> {
    let detail = admin_users::get_detail_with_pending(&ctx, &admin.actor, &id).await?;
    let pending = u64::try_from(detail.pending_application_count.max(0)).unwrap_or(0);
    format::json(
        AdminUserDetailView::with_details(
            &detail.user,
            detail.avatar.as_ref(),
            detail.speaker_submission_count,
            detail.registration_count,
            pending,
            detail.verification_audit,
            detail.ownership_audit,
        )
        .with_attendance(detail.attendance_summary),
    )
}

/// `GET /api/v1/admin/users/{id}/attendance` (API-77).
#[debug_handler]
async fn attendance(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(id): Path<String>,
    ValidQuery(query): ValidQuery<UserAttendanceQuery>,
) -> Result<Response> {
    let outcome = UserAttendanceOutcomeFilter::parse(query.outcome.as_deref())?;
    let page = admin_users::list_attendance_history(
        &ctx,
        &admin.actor,
        &id,
        outcome,
        query.page,
        query.page_size,
    )
    .await?;
    format::render()
        .header("Cache-Control", "no-store")
        .json(ListResponse::from_page(
            page,
            UserAttendanceHistoryItemView::from_row,
        ))
}

/// `GET /api/v1/admin/users/{id}/registrations`.
#[debug_handler]
async fn registrations(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(id): Path<String>,
    query: std::result::Result<ValidQuery<UserRegistrationHistoryQuery>, loco_rs::Error>,
) -> Result<Response> {
    let ValidQuery(query) = query.map_err(|err| match &err {
        loco_rs::Error::CustomError(_, detail)
            if detail.error.as_deref() == Some("invalid_request") =>
        {
            AppError::validation(
                "query",
                "invalid_pagination",
                "Pagination requires a single integer for each parameter.",
            )
            .into()
        }
        _ => err,
    })?;
    let page = admin_users::list_registration_history(
        &ctx,
        &admin.actor,
        &id,
        &PageParams {
            page: query.page,
            page_size: query.page_size,
        },
    )
    .await?;
    format::json(ListResponse::from_page(
        page,
        UserRegistrationHistoryItemView::from_row,
    ))
}

/// `POST /api/v1/admin/users/{id}/suspend` (API-45).
#[debug_handler]
async fn suspend(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(id): Path<String>,
    ValidJson(params): ValidJson<SuspendParams>,
) -> Result<Response> {
    let (user, avatar) =
        admin_users::suspend_with_avatar(&ctx, &admin.actor, &id, params.reason).await?;
    format::json(AdminUserView::with_avatar(&user, avatar.as_ref()))
}

#[derive(Debug, Default, Deserialize, Validate)]
pub struct ReactivateParams {
    #[serde(default, deserialize_with = "multi_line_nonempty_opt")]
    #[validate(length(
        min = 1,
        max = 500,
        message = "The reactivation reason must be between 1 and 500 characters."
    ))]
    pub reason: Option<String>,
}

/// `POST /api/v1/admin/users/{id}/reactivate` (API-46).
#[debug_handler]
async fn reactivate(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(id): Path<String>,
    OptionalValidJson(params): OptionalValidJson<ReactivateParams>,
) -> Result<Response> {
    let (user, avatar) =
        admin_users::reactivate_with_reason_and_avatar(&ctx, &admin.actor, &id, params.reason)
            .await?;
    format::json(AdminUserView::with_avatar(&user, avatar.as_ref()))
}

/// `PATCH /api/v1/admin/users/{id}/role` (API-49).
#[debug_handler]
async fn update_role(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(id): Path<String>,
    ValidJson(params): ValidJson<ChangeRoleParams>,
) -> Result<Response> {
    let role = admin_users::parse_role(&params.role)?;
    let (user, avatar) =
        admin_users::change_role_with_avatar(&ctx, &admin.actor, &id, role).await?;
    format::json(AdminUserView::with_avatar(&user, avatar.as_ref()))
}

/// `POST /api/v1/admin/users/{id}/verify-account` (API-57).
#[debug_handler]
async fn verify_account(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(id): Path<String>,
    ValidJson(params): ValidJson<VerifyAccountParams>,
) -> Result<Response> {
    let res = admin_users::verify_account(
        &ctx,
        &admin.actor,
        admin.user.token_version,
        &id,
        params.reason.as_deref(),
    )
    .await?;
    let audit = res
        .verification_audit
        .as_ref()
        .map(VerificationAuditView::from_with_actor);
    format::render()
        .header("Cache-Control", "no-store")
        .json(AdminVerifyAccountView::new(
            &res.user,
            res.avatar.as_ref(),
            audit,
        ))
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/admin/users")
        .add("", get(index))
        .add("/{id}", get(show))
        .add("/{id}/attendance", get(attendance))
        .add(
            "/{id}/registrations",
            get(registrations).layer(axum::middleware::map_response(with_no_store)),
        )
        .add("/{id}/suspend", post(suspend))
        .add("/{id}/reactivate", post(reactivate))
        .add("/{id}/role", patch(update_role))
        .add("/{id}/verify-account", post(verify_account))
}
