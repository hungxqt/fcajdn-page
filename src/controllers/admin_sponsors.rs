//! Admin sponsor catalog, logo lifecycle, and event-sponsor attachment endpoints (`P3-F01`).

use axum::{
    extract::{DefaultBodyLimit, Request},
    http::{header, HeaderMap, StatusCode},
    response::IntoResponse,
    routing::{get, put},
};
use loco_rs::prelude::{debug_handler, AppContext, Path, Response, Result, Routes, State};
use serde::Deserialize;
use tower_http::limit::RequestBodyLimitLayer;
use uuid::Uuid;
use validator::Validate;

use crate::{
    controllers::event_banners::{payload_too_large_json_on_413, EnforceGlobalBodyLimit},
    errors::AppError,
    extractors::{
        current_user::{RequireAdmin, StaffOrAdmin},
        listing::PageParams,
        valid_json::{single_line_nonempty_opt, ValidJson, ValidQuery},
    },
    models::{event_sponsors, sponsor_logos::format_logo_version_etag},
    services::{
        http_rate_limit::{self, RateLimitScope},
        sponsor_logos,
        sponsors::{
            self, AttachEventSponsorInput, CatalogFilter, CatalogStatusFilter, CreateSponsorInput,
            ReorderSponsorItem, UpdateEventSponsorInput, UpdateSponsorInput,
        },
    },
    settings::{AppSettings, SPONSOR_LOGO_MAX_BODY_BYTES_CAP},
    views::{
        common::ListResponse,
        sponsors::{
            AdminEventSponsorView, AdminEventSponsorsListResponse, AdminSponsorView,
            AttachEventSponsorRequest, CreateSponsorRequest, ReorderEventSponsorsRequest,
            UpdateEventSponsorRequest, UpdateSponsorRequest,
        },
        tickets::with_no_store,
    },
};

#[derive(Debug, Default, Deserialize, Validate)]
struct CatalogListQuery {
    #[serde(default, deserialize_with = "single_line_nonempty_opt")]
    q: Option<String>,
    #[serde(default, deserialize_with = "single_line_nonempty_opt")]
    status: Option<String>,
    #[serde(default)]
    community_partner: Option<bool>,
    #[serde(flatten)]
    #[validate(nested)]
    page: PageParams,
}

fn json_with_etag<T: serde::Serialize>(
    status: StatusCode,
    value: &T,
    etag: &str,
    location: Option<&str>,
) -> Result<Response> {
    let mut resp = (status, axum::Json(value)).into_response();
    if let Ok(etag_val) = header::HeaderValue::from_str(etag) {
        resp.headers_mut().insert(header::ETAG, etag_val);
    }
    if let Some(loc) = location {
        if let Ok(loc_val) = header::HeaderValue::from_str(loc) {
            resp.headers_mut().insert(header::LOCATION, loc_val);
        }
    }
    Ok(resp)
}

/// `GET /api/v1/admin/sponsors`
#[debug_handler]
async fn list_catalog(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    ValidQuery(query): ValidQuery<CatalogListQuery>,
) -> Result<Response> {
    let status = CatalogStatusFilter::parse(query.status.as_deref())?;
    let page = sponsors::list_catalog(
        &ctx,
        &staff.actor,
        CatalogFilter {
            status,
            community_partner: query.community_partner,
            q: query.q,
            page: query.page,
        },
    )
    .await?;

    let mut data = Vec::with_capacity(page.page.len());
    for item in &page.page {
        data.push(AdminSponsorView::try_from_hydrated(item)?);
    }
    let resp = ListResponse {
        data,
        meta: page.meta,
    };
    Ok((StatusCode::OK, axum::Json(resp)).into_response())
}

/// `POST /api/v1/admin/sponsors`
#[debug_handler]
async fn create_sponsor(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    ValidJson(params): ValidJson<CreateSponsorRequest>,
) -> Result<Response> {
    if let Some(resp) = http_rate_limit::check_user_scope(
        &ctx,
        admin.actor.id,
        RateLimitScope::AdminSponsorMutation,
    )
    .await?
    {
        return Ok(resp);
    }
    let created = sponsors::create_sponsor(
        &ctx,
        &admin.actor,
        admin.user.token_version,
        CreateSponsorInput {
            name: params.name,
            description: params.description,
            website_url: params.website_url,
            promo_url: params.promo_url,
            promo_label: params.promo_label,
            is_community_partner: params.is_community_partner.unwrap_or(false),
            community_partner_tier: params.community_partner_tier,
            community_display_order: params.community_display_order,
        },
    )
    .await?;

    let etag = format_logo_version_etag(created.sponsor.logo_version);
    let location = format!("/api/v1/admin/sponsors/{}", created.sponsor.pid);
    let view = AdminSponsorView::try_from_hydrated(&created)?;
    json_with_etag(StatusCode::CREATED, &view, &etag, Some(&location))
}

/// `GET /api/v1/admin/sponsors/{sponsor_id}`
#[debug_handler]
async fn get_sponsor(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(sponsor_id): Path<String>,
) -> Result<Response> {
    let sponsor_pid = Uuid::parse_str(sponsor_id.trim()).map_err(|_| AppError::SponsorNotFound)?;
    let detail = sponsors::get_admin_detail(&ctx, &admin.actor, sponsor_pid).await?;
    let etag = format_logo_version_etag(detail.sponsor.logo_version);
    let view = AdminSponsorView::try_from_hydrated(&detail)?;
    json_with_etag(StatusCode::OK, &view, &etag, None)
}

/// `PATCH /api/v1/admin/sponsors/{sponsor_id}`
#[debug_handler]
async fn update_sponsor(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(sponsor_id): Path<String>,
    ValidJson(params): ValidJson<UpdateSponsorRequest>,
) -> Result<Response> {
    if let Some(resp) = http_rate_limit::check_user_scope(
        &ctx,
        admin.actor.id,
        RateLimitScope::AdminSponsorMutation,
    )
    .await?
    {
        return Ok(resp);
    }
    let sponsor_pid = Uuid::parse_str(sponsor_id.trim()).map_err(|_| AppError::SponsorNotFound)?;
    let updated = sponsors::update_sponsor(
        &ctx,
        &admin.actor,
        admin.user.token_version,
        sponsor_pid,
        UpdateSponsorInput {
            name: params.name,
            description: params.description,
            website_url: params.website_url,
            promo_url: params.promo_url,
            promo_label: params.promo_label,
            is_community_partner: params.is_community_partner,
            community_partner_tier: params.community_partner_tier,
            community_display_order: params.community_display_order,
            status: params.status,
        },
    )
    .await?;

    let etag = format_logo_version_etag(updated.sponsor.logo_version);
    let view = AdminSponsorView::try_from_hydrated(&updated)?;
    json_with_etag(StatusCode::OK, &view, &etag, None)
}

/// `PUT /api/v1/admin/sponsors/{sponsor_id}/logo`
#[debug_handler]
async fn upload_logo(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(sponsor_id): Path<String>,
    headers: HeaderMap,
    req: Request,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_user_scope(&ctx, admin.actor.id, RateLimitScope::SponsorLogoUpload)
            .await?
    {
        return Ok(resp);
    }
    let sponsor_pid = Uuid::parse_str(sponsor_id.trim()).map_err(|_| AppError::SponsorNotFound)?;
    let if_match = headers.get(header::IF_MATCH).and_then(|v| v.to_str().ok());

    let (sponsor, active_logo) = sponsor_logos::upload_logo(
        &ctx,
        &admin.actor,
        admin.user.token_version,
        sponsor_pid,
        if_match,
        req,
    )
    .await?;

    let counts = event_sponsors::count_events_by_sponsor(&ctx.db, &[sponsor.id]).await?;
    let attached_events_count = counts.get(&sponsor.id).copied().unwrap_or(0);
    let etag = format_logo_version_etag(sponsor.logo_version);
    let hydrated = sponsors::HydratedSponsor {
        sponsor,
        active_logo: Some(active_logo),
        attached_events_count,
    };
    let view = AdminSponsorView::try_from_hydrated(&hydrated)?;
    json_with_etag(StatusCode::OK, &view, &etag, None)
}

/// `DELETE /api/v1/admin/sponsors/{sponsor_id}/logo`
#[debug_handler]
async fn delete_logo(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(sponsor_id): Path<String>,
    headers: HeaderMap,
    _body_limit: EnforceGlobalBodyLimit,
) -> Result<Response> {
    if let Some(resp) = http_rate_limit::check_user_scope(
        &ctx,
        admin.actor.id,
        RateLimitScope::AdminSponsorMutation,
    )
    .await?
    {
        return Ok(resp);
    }
    let sponsor_pid = Uuid::parse_str(sponsor_id.trim()).map_err(|_| AppError::SponsorNotFound)?;
    let if_match = headers.get(header::IF_MATCH).and_then(|v| v.to_str().ok());

    let sponsor = sponsor_logos::delete_logo(
        &ctx,
        &admin.actor,
        admin.user.token_version,
        sponsor_pid,
        if_match,
    )
    .await?;

    let counts = event_sponsors::count_events_by_sponsor(&ctx.db, &[sponsor.id]).await?;
    let attached_events_count = counts.get(&sponsor.id).copied().unwrap_or(0);
    let etag = format_logo_version_etag(sponsor.logo_version);
    let hydrated = sponsors::HydratedSponsor {
        sponsor,
        active_logo: None,
        attached_events_count,
    };
    let view = AdminSponsorView::try_from_hydrated(&hydrated)?;
    json_with_etag(StatusCode::OK, &view, &etag, None)
}

/// `GET /api/v1/admin/events/{event_id}/sponsors`
#[debug_handler]
async fn list_event_sponsors(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path(event_id): Path<String>,
) -> Result<Response> {
    let rows = sponsors::list_admin_event_sponsors(&ctx, &staff.actor, &event_id).await?;
    let mut data = Vec::with_capacity(rows.len());
    for row in &rows {
        data.push(AdminEventSponsorView::try_from_resolved(row)?);
    }
    Ok((
        StatusCode::OK,
        axum::Json(AdminEventSponsorsListResponse { data }),
    )
        .into_response())
}

/// `POST /api/v1/admin/events/{event_id}/sponsors`
#[debug_handler]
async fn attach_event_sponsor(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path(event_id): Path<String>,
    ValidJson(params): ValidJson<AttachEventSponsorRequest>,
) -> Result<Response> {
    if let Some(resp) = http_rate_limit::check_user_scope(
        &ctx,
        staff.actor.id,
        RateLimitScope::AdminSponsorMutation,
    )
    .await?
    {
        return Ok(resp);
    }
    let row = sponsors::attach_event_sponsor(
        &ctx,
        &staff.actor,
        staff.user.token_version,
        &event_id,
        AttachEventSponsorInput {
            sponsor_id: params.sponsor_id,
            tier: params.tier,
            display_order: params.display_order,
            is_visible: params.is_visible,
            custom_note: params.custom_note,
            override_promo_url: params.override_promo_url,
            override_promo_label: params.override_promo_label,
        },
    )
    .await?;
    let view = AdminEventSponsorView::try_from_resolved(&row)?;
    Ok((StatusCode::CREATED, axum::Json(view)).into_response())
}

/// `PATCH /api/v1/admin/events/{event_id}/sponsors/{attachment_id}`
#[debug_handler]
async fn update_event_sponsor(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path((event_id, attachment_id)): Path<(String, String)>,
    ValidJson(params): ValidJson<UpdateEventSponsorRequest>,
) -> Result<Response> {
    if let Some(resp) = http_rate_limit::check_user_scope(
        &ctx,
        staff.actor.id,
        RateLimitScope::AdminSponsorMutation,
    )
    .await?
    {
        return Ok(resp);
    }
    let attachment_pid =
        Uuid::parse_str(attachment_id.trim()).map_err(|_| AppError::EventSponsorNotFound)?;
    let row = sponsors::update_event_sponsor(
        &ctx,
        &staff.actor,
        staff.user.token_version,
        &event_id,
        attachment_pid,
        UpdateEventSponsorInput {
            tier: params.tier,
            display_order: params.display_order,
            is_visible: params.is_visible,
            custom_note: params.custom_note,
            override_promo_url: params.override_promo_url,
            override_promo_label: params.override_promo_label,
        },
    )
    .await?;
    let view = AdminEventSponsorView::try_from_resolved(&row)?;
    Ok((StatusCode::OK, axum::Json(view)).into_response())
}

/// `PUT /api/v1/admin/events/{event_id}/sponsors/order`
#[debug_handler]
async fn reorder_event_sponsors(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path(event_id): Path<String>,
    ValidJson(params): ValidJson<ReorderEventSponsorsRequest>,
) -> Result<Response> {
    if let Some(resp) = http_rate_limit::check_user_scope(
        &ctx,
        staff.actor.id,
        RateLimitScope::AdminSponsorMutation,
    )
    .await?
    {
        return Ok(resp);
    }
    let items: Vec<ReorderSponsorItem> = params
        .items
        .into_iter()
        .map(|i| ReorderSponsorItem {
            attachment_id: i.attachment_id,
            display_order: i.display_order,
        })
        .collect();
    let rows = sponsors::reorder_event_sponsors(
        &ctx,
        &staff.actor,
        staff.user.token_version,
        &event_id,
        items,
    )
    .await?;
    let mut data = Vec::with_capacity(rows.len());
    for row in &rows {
        data.push(AdminEventSponsorView::try_from_resolved(row)?);
    }
    Ok((
        StatusCode::OK,
        axum::Json(AdminEventSponsorsListResponse { data }),
    )
        .into_response())
}

/// `DELETE /api/v1/admin/events/{event_id}/sponsors/{attachment_id}`
#[debug_handler]
async fn detach_event_sponsor(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path((event_id, attachment_id)): Path<(String, String)>,
    _body_limit: EnforceGlobalBodyLimit,
) -> Result<Response> {
    if let Some(resp) = http_rate_limit::check_user_scope(
        &ctx,
        staff.actor.id,
        RateLimitScope::AdminSponsorMutation,
    )
    .await?
    {
        return Ok(resp);
    }
    let attachment_pid =
        Uuid::parse_str(attachment_id.trim()).map_err(|_| AppError::EventSponsorNotFound)?;
    sponsors::detach_event_sponsor(
        &ctx,
        &staff.actor,
        staff.user.token_version,
        &event_id,
        attachment_pid,
    )
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

pub fn routes(ctx: &AppContext) -> Routes {
    let max_body_bytes = AppSettings::get(ctx)
        .map(|s| s.sponsor_logos.max_body_bytes)
        .unwrap_or(SPONSOR_LOGO_MAX_BODY_BYTES_CAP);

    let logo_upload_route = put(upload_logo)
        .route_layer(DefaultBodyLimit::max(max_body_bytes))
        .route_layer(RequestBodyLimitLayer::new(max_body_bytes))
        .route_layer(axum::middleware::map_response(
            payload_too_large_json_on_413,
        ))
        .layer(axum::middleware::map_response(with_no_store));

    Routes::new()
        .prefix("/api/v1/admin")
        .add(
            "/sponsors",
            get(list_catalog)
                .post(create_sponsor)
                .layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/sponsors/{sponsor_id}",
            get(get_sponsor)
                .patch(update_sponsor)
                .layer(axum::middleware::map_response(with_no_store)),
        )
        .add("/sponsors/{sponsor_id}/logo", logo_upload_route)
        .add(
            "/sponsors/{sponsor_id}/logo",
            axum::routing::delete(delete_logo).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/events/{event_id}/sponsors",
            get(list_event_sponsors)
                .post(attach_event_sponsor)
                .layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/events/{event_id}/sponsors/order",
            put(reorder_event_sponsors).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/events/{event_id}/sponsors/{attachment_id}",
            axum::routing::patch(update_event_sponsor)
                .delete(detach_event_sponsor)
                .layer(axum::middleware::map_response(with_no_store)),
        )
}
