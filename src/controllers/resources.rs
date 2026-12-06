//! Public & Admin/Organizer HTTP endpoints for Community Resource Library (`P4-F02`).

use std::str::FromStr;

use axum::{
    http::{header, StatusCode},
    response::IntoResponse,
    routing::{get, patch, post},
};
use loco_rs::{
    controller::middleware::remote_ip::RemoteIP,
    controller::views::pagination::PagerMeta,
    prelude::{debug_handler, format, AppContext, Path, Response, Result, Routes, State},
};
use serde::Deserialize;
use uuid::Uuid;
use validator::Validate;

use crate::{
    controllers::speaker_submissions::map_submission_file_err,
    errors::AppError,
    extractors::{
        current_user::{CurrentUser, OptionalUser, RequireAdmin, StaffOrAdmin},
        listing::{lenient_u64, PageParams},
        valid_json::{single_line_nonempty_opt, ValidJson, ValidQuery},
    },
    models::{
        community_resource_reports::ResourceReportStatus,
        community_resources::{ResourceHealthStatus, ResourceSourceKind, ResourceStatus},
    },
    services::{
        http_rate_limit::{self, RateLimitScope},
        resources::{
            self, CreateCuratedResourceInput, PublicResourceFilter, ResolveReportInput,
            ResourceKindFilter, ResourceSort, SubmitReportInput, UpdateCuratedResourceInput,
            DEFAULT_PUBLIC_RESOURCE_PAGE_SIZE,
        },
        submission_files,
    },
    views::{
        common::{rfc3339, ListResponse},
        resources::{
            AdminCuratedResourceView, AdminResourceReportView, CreateCuratedResourceRequest,
            CreateResourceReportRequest, ResolveResourceReportRequest, ResourceFacetsView,
            ResourceLibraryItemView, ResourceReportReceiptView, ResourceTrackResponseView,
            UpdateCuratedResourceRequest,
        },
        speaker_submissions::DownloadUrlView,
        tickets::with_no_store,
    },
};

const fn default_public_page() -> u64 {
    1
}

#[derive(Debug, Default, Deserialize, Validate)]
struct PublicResourcesQuery {
    #[serde(default, deserialize_with = "single_line_nonempty_opt")]
    q: Option<String>,
    #[serde(default, deserialize_with = "single_line_nonempty_opt")]
    kind: Option<String>,
    #[serde(default, deserialize_with = "single_line_nonempty_opt")]
    tag: Option<String>,
    #[serde(default, deserialize_with = "single_line_nonempty_opt")]
    event_id: Option<String>,
    #[serde(default, deserialize_with = "single_line_nonempty_opt")]
    series_id: Option<String>,
    #[serde(default)]
    featured: Option<bool>,
    #[serde(default, deserialize_with = "single_line_nonempty_opt")]
    sort: Option<String>,
    #[serde(default = "default_public_page", deserialize_with = "lenient_u64")]
    #[validate(range(min = 1, max = 1000, message = "page must be between 1 and 1000."))]
    page: u64,
    #[serde(default)]
    #[validate(range(min = 1, max = 50, message = "per_page must be between 1 and 50."))]
    per_page: Option<u64>,
    #[serde(default)]
    #[validate(range(min = 1, max = 50, message = "page_size must be between 1 and 50."))]
    page_size: Option<u64>,
}

#[derive(Debug, Default, Deserialize, Validate)]
struct AdminResourcesListQuery {
    #[serde(default, deserialize_with = "single_line_nonempty_opt")]
    event_id: Option<String>,
    #[serde(default, deserialize_with = "single_line_nonempty_opt")]
    status: Option<String>,
    #[serde(default, deserialize_with = "single_line_nonempty_opt")]
    health_status: Option<String>,
    #[serde(default, deserialize_with = "single_line_nonempty_opt")]
    q: Option<String>,
    #[serde(flatten)]
    #[validate(nested)]
    page: PageParams,
}

#[derive(Debug, Default, Deserialize, Validate)]
struct AdminReportsListQuery {
    #[serde(default, deserialize_with = "single_line_nonempty_opt")]
    status: Option<String>,
    #[serde(default, deserialize_with = "single_line_nonempty_opt")]
    source_kind: Option<String>,
    #[serde(flatten)]
    #[validate(nested)]
    page: PageParams,
}

fn parse_optional_uuid(field: &'static str, raw: Option<&str>) -> Result<Option<Uuid>, AppError> {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        None => Ok(None),
        Some(s) => Uuid::parse_str(s).map(Some).map_err(|_| {
            AppError::validation(field, "invalid_uuid", &format!("Invalid {field} UUID."))
        }),
    }
}

fn build_pager_meta(page: u64, page_size: u64, total_items: u64) -> PagerMeta {
    let total_pages = if total_items == 0 {
        0
    } else {
        total_items.div_ceil(page_size.max(1))
    };
    PagerMeta {
        page,
        page_size,
        total_pages,
        total_items,
    }
}

/// `GET /api/v1/resources`
#[debug_handler]
async fn list_public(
    State(ctx): State<AppContext>,
    OptionalUser(viewer): OptionalUser,
    ValidQuery(query): ValidQuery<PublicResourcesQuery>,
) -> Result<Response> {
    let kind = query
        .kind
        .as_deref()
        .map(ResourceKindFilter::from_str)
        .transpose()?;
    let event_id = parse_optional_uuid("event_id", query.event_id.as_deref())?;
    let series_id = parse_optional_uuid("series_id", query.series_id.as_deref())?;
    let sort = match query.sort.as_deref() {
        Some(raw) => ResourceSort::from_str(raw)?,
        None => ResourceSort::Featured,
    };
    let per_page = query
        .per_page
        .or(query.page_size)
        .unwrap_or(DEFAULT_PUBLIC_RESOURCE_PAGE_SIZE);

    let outcome = resources::list_public_resources(
        &ctx,
        viewer.as_ref().map(|c| &c.actor),
        PublicResourceFilter {
            q: query.q,
            kind,
            tag: query.tag,
            event_id,
            series_id,
            featured: query.featured,
            sort,
            page: query.page,
            per_page,
        },
    )
    .await?;

    let data: Vec<ResourceLibraryItemView> = outcome.items.into_iter().map(Into::into).collect();
    let body = ListResponse {
        data,
        meta: build_pager_meta(query.page, per_page, outcome.total_items),
    };
    Ok(with_no_store(axum::Json(body).into_response()))
}

/// `GET /api/v1/resources/facets`
#[debug_handler]
async fn get_facets(State(ctx): State<AppContext>) -> Result<Response> {
    let facets = resources::get_public_facets(&ctx).await?;
    let view = ResourceFacetsView::from(facets.as_ref());
    let mut resp = (StatusCode::OK, axum::Json(view)).into_response();
    resp.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("public, max-age=60"),
    );
    Ok(resp)
}

/// `GET /api/v1/resources/slides/{submission_id}/download`
#[debug_handler]
async fn download_slide(
    State(ctx): State<AppContext>,
    ip: RemoteIP,
    OptionalUser(viewer): OptionalUser,
    Path(submission_id): Path<String>,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_ip_scope(&ctx, ip, RateLimitScope::PublicSlideDownloadIp).await?
    {
        return Ok(resp);
    }

    match submission_files::presign_public_library_slide(
        &ctx,
        viewer.as_ref().map(|c| &c.actor),
        &submission_id,
    )
    .await
    {
        Ok(res) => format::render()
            .header("Cache-Control", "no-store")
            .header("Vary", "Cookie")
            .json(DownloadUrlView {
                url: res.url.clone(),
                download_url: res.url,
                expires_at: rfc3339(res.expires_at.fixed_offset()),
            }),
        Err(err) => map_submission_file_err(err),
    }
}

/// `POST /api/v1/resources/{source_kind}/{target_pid}/track`
#[debug_handler]
async fn track_access(
    State(ctx): State<AppContext>,
    ip: RemoteIP,
    OptionalUser(_viewer): OptionalUser,
    Path((source_kind_raw, target_pid_raw)): Path<(String, String)>,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_ip_scope(&ctx, ip, RateLimitScope::ResourceTrackIp).await?
    {
        return Ok(resp);
    }

    let source_kind = ResourceSourceKind::from_str(&source_kind_raw)?;
    let target_pid =
        Uuid::parse_str(target_pid_raw.trim()).map_err(|_| AppError::ResourceNotFound)?;

    let access_count = resources::track_resource_access(&ctx, source_kind, target_pid).await?;
    let mut resp = (
        StatusCode::OK,
        axum::Json(ResourceTrackResponseView {
            source_kind,
            id: target_pid,
            access_count,
        }),
    )
        .into_response();
    resp.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    Ok(resp)
}

/// `POST /api/v1/resources/reports`
#[debug_handler]
async fn create_report(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    ValidJson(params): ValidJson<CreateResourceReportRequest>,
) -> Result<Response> {
    if let Some(resp) = http_rate_limit::check_user_scope(
        &ctx,
        current.actor.id,
        RateLimitScope::ResourceReport,
    )
    .await?
    {
        return Ok(resp);
    }

    let report = resources::submit_resource_report(
        &ctx,
        &current.actor,
        &current.user,
        SubmitReportInput {
            source_kind: params.source_kind,
            target_pid: params.target_pid,
            reason: params.reason,
            details: params.details,
        },
    )
    .await?;

    let receipt = ResourceReportReceiptView::try_from_model(&report)?;
    Ok(with_no_store(
        (StatusCode::CREATED, axum::Json(receipt)).into_response(),
    ))
}

/// `GET /api/v1/admin/resources`
#[debug_handler]
async fn admin_list(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    ValidQuery(query): ValidQuery<AdminResourcesListQuery>,
) -> Result<Response> {
    let event_id = parse_optional_uuid("event_id", query.event_id.as_deref())?;
    let status = match query.status.as_deref() {
        None | Some("all") => None,
        Some(raw) => Some(ResourceStatus::from_str(raw)?),
    };
    let health_status = match query.health_status.as_deref() {
        None | Some("all") => None,
        Some(raw) => Some(ResourceHealthStatus::from_str(raw)?),
    };

    let outcome = resources::list_admin_curated_resources(
        &ctx,
        &staff.actor,
        event_id,
        status,
        health_status,
        query.q,
        query.page.page,
        query.page.page_size,
    )
    .await?;

    let mut data = Vec::with_capacity(outcome.items.len());
    for item in outcome.items {
        data.push(AdminCuratedResourceView::try_from_item(item)?);
    }
    let body = ListResponse {
        data,
        meta: build_pager_meta(query.page.page, query.page.page_size, outcome.total_items),
    };
    Ok(with_no_store(axum::Json(body).into_response()))
}

/// `POST /api/v1/admin/resources`
#[debug_handler]
async fn admin_create(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    ValidJson(params): ValidJson<CreateCuratedResourceRequest>,
) -> Result<Response> {
    let item = resources::create_curated_resource(
        &ctx,
        &staff.actor,
        CreateCuratedResourceInput {
            title: params.title,
            description: params.description,
            resource_kind: params.resource_kind,
            url: params.url,
            tags: params.tags,
            event_id: params.event_id,
            series_id: params.series_id,
            is_featured: params.is_featured.unwrap_or(false),
        },
    )
    .await?;

    let view = AdminCuratedResourceView::try_from_item(item)?;
    Ok(with_no_store(
        (StatusCode::CREATED, axum::Json(view)).into_response(),
    ))
}

/// `PATCH /api/v1/admin/resources/{id}`
#[debug_handler]
async fn admin_update(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path(id): Path<String>,
    ValidJson(params): ValidJson<UpdateCuratedResourceRequest>,
) -> Result<Response> {
    if params.is_empty() {
        return Err(AppError::validation(
            "body",
            "at_least_one_field_required",
            "Provide at least one field to update.",
        )
        .into());
    }
    let resource_pid = Uuid::parse_str(id.trim()).map_err(|_| AppError::ResourceNotFound)?;
    let item = resources::update_curated_resource(
        &ctx,
        &staff.actor,
        resource_pid,
        UpdateCuratedResourceInput {
            title: params.title,
            description: params.description,
            resource_kind: params.resource_kind,
            url: params.url,
            tags: params.tags,
            event_id: params.event_id,
            series_id: params.series_id,
            status: params.status,
            health_status: params.health_status,
            is_featured: params.is_featured,
        },
    )
    .await?;

    let view = AdminCuratedResourceView::try_from_item(item)?;
    Ok(with_no_store(axum::Json(view).into_response()))
}

/// `GET /api/v1/admin/resources/reports`
#[debug_handler]
async fn admin_list_reports(
    State(ctx): State<AppContext>,
    RequireAdmin(_admin): RequireAdmin,
    ValidQuery(query): ValidQuery<AdminReportsListQuery>,
) -> Result<Response> {
    let status_filter = match query.status.as_deref() {
        None => Some(ResourceReportStatus::Open),
        Some("all") => None,
        Some(raw) => Some(ResourceReportStatus::from_str(raw)?),
    };
    let source_kind_filter = query
        .source_kind
        .as_deref()
        .map(ResourceSourceKind::from_str)
        .transpose()?;

    let outcome = resources::list_admin_resource_reports(
        &ctx,
        status_filter,
        source_kind_filter,
        query.page.page,
        query.page.page_size,
    )
    .await?;

    let mut data = Vec::with_capacity(outcome.items.len());
    for item in outcome.items {
        data.push(AdminResourceReportView::try_from_item(item)?);
    }
    let body = ListResponse {
        data,
        meta: build_pager_meta(query.page.page, query.page.page_size, outcome.total_items),
    };
    Ok(with_no_store(axum::Json(body).into_response()))
}

/// `PATCH /api/v1/admin/resources/reports/{id}`
#[debug_handler]
async fn admin_resolve_report(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(id): Path<String>,
    ValidJson(params): ValidJson<ResolveResourceReportRequest>,
) -> Result<Response> {
    let report_pid = Uuid::parse_str(id.trim()).map_err(|_| AppError::ResourceNotFound)?;
    let item = resources::resolve_resource_report(
        &ctx,
        &admin.actor,
        report_pid,
        ResolveReportInput {
            status: params.status,
            resolution_note: params.resolution_note,
            health_status: params.health_status,
            updated_url: params.updated_url,
        },
    )
    .await?;

    let view = AdminResourceReportView::try_from_item(item)?;
    Ok(with_no_store(axum::Json(view).into_response()))
}

pub fn public_routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/resources")
        .add("", get(list_public))
        .add("/facets", get(get_facets))
        .add("/slides/{submission_id}/download", get(download_slide))
        .add("/{source_kind}/{target_pid}/track", post(track_access))
        .add("/reports", post(create_report))
}

pub fn admin_routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/admin/resources")
        .add("", get(admin_list).post(admin_create))
        .add("/reports", get(admin_list_reports))
        .add("/reports/{id}", patch(admin_resolve_report))
        .add("/{id}", patch(admin_update))
}
