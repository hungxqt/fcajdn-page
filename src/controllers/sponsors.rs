//! Public HTTP endpoints for community partners, event sponsors, and cached sponsor logo binaries (`P3-F01`).

use axum::{
    http::{header, HeaderMap, StatusCode},
    response::IntoResponse,
    routing::get,
};
use loco_rs::prelude::{debug_handler, AppContext, Path, Response, Result, Routes, State};
use uuid::Uuid;

use crate::{
    errors::AppError,
    extractors::current_user::OptionalUser,
    services::{
        sponsor_logos::{self, FetchLogoResult},
        sponsors,
    },
    views::{
        sponsors::{
            CommunityPartnerView, CommunityPartnersListResponse, EventSponsorPublicView,
            EventSponsorsListResponse,
        },
        tickets::with_no_store,
    },
};

/// `GET /api/v1/community-partners`
#[debug_handler]
async fn list_community_partners(State(ctx): State<AppContext>) -> Result<Response> {
    let items = sponsors::list_public_community_partners(&ctx).await?;
    let data: Vec<CommunityPartnerView> = items
        .iter()
        .filter_map(CommunityPartnerView::from_hydrated)
        .collect();
    Ok(axum::Json(CommunityPartnersListResponse { data }).into_response())
}

/// `GET /api/v1/events/{event_id}/sponsors`
#[debug_handler]
async fn list_event_sponsors(
    State(ctx): State<AppContext>,
    OptionalUser(viewer): OptionalUser,
    Path(event_id): Path<String>,
) -> Result<Response> {
    let actor = viewer.as_ref().map(|c| &c.actor);
    let rows = sponsors::list_public_event_sponsors(&ctx, actor, &event_id).await?;
    let mut data = Vec::with_capacity(rows.len());
    for row in &rows {
        data.push(EventSponsorPublicView::try_from_resolved(row)?);
    }
    Ok(axum::Json(EventSponsorsListResponse { data }).into_response())
}

/// `GET /api/v1/sponsors/{sponsor_id}/logo/{logo_id}`
#[debug_handler]
async fn show_logo(
    State(ctx): State<AppContext>,
    headers: HeaderMap,
    Path((sponsor_id, logo_id)): Path<(String, String)>,
) -> Result<Response> {
    let sponsor_pid = Uuid::parse_str(sponsor_id.trim()).map_err(|_| AppError::SponsorNotFound)?;
    let logo_pid =
        Uuid::parse_str(logo_id.trim()).map_err(|_| AppError::SponsorLogoUnavailable)?;
    let if_none_match = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok());

    match sponsor_logos::fetch_active_logo(&ctx, sponsor_pid, logo_pid, if_none_match).await {
        Ok(FetchLogoResult::NotModified { etag }) => {
            let mut resp = StatusCode::NOT_MODIFIED.into_response();
            let h = resp.headers_mut();
            if let Ok(val) = header::HeaderValue::from_str(&etag) {
                h.insert(header::ETAG, val);
            }
            h.insert(
                header::CACHE_CONTROL,
                header::HeaderValue::from_static("public, max-age=86400, immutable"),
            );
            Ok(resp)
        }
        Ok(FetchLogoResult::Ok {
            bytes,
            etag,
            content_type,
        }) => {
            let mut resp = (StatusCode::OK, bytes).into_response();
            let h = resp.headers_mut();
            h.insert(
                header::CONTENT_TYPE,
                header::HeaderValue::from_static(content_type),
            );
            h.insert(
                header::X_CONTENT_TYPE_OPTIONS,
                header::HeaderValue::from_static("nosniff"),
            );
            h.insert(
                header::CONTENT_SECURITY_POLICY,
                header::HeaderValue::from_static("default-src 'none'"),
            );
            h.insert(
                header::CONTENT_DISPOSITION,
                header::HeaderValue::from_static("inline; filename=\"sponsor-logo.webp\""),
            );
            if let Ok(val) = header::HeaderValue::from_str(&etag) {
                h.insert(header::ETAG, val);
            }
            h.insert(
                header::CACHE_CONTROL,
                header::HeaderValue::from_static("public, max-age=86400, immutable"),
            );
            Ok(resp)
        }
        Err(err) => {
            let loco_err: loco_rs::Error = err.into();
            let mut resp = loco_err.into_response();
            resp.headers_mut().insert(
                header::CACHE_CONTROL,
                header::HeaderValue::from_static("private, no-store"),
            );
            Ok(resp)
        }
    }
}

pub fn routes() -> Routes {
    let json_public_route_cp =
        get(list_community_partners).layer(axum::middleware::map_response(with_no_store));
    let json_public_route_ev =
        get(list_event_sponsors).layer(axum::middleware::map_response(with_no_store));

    Routes::new()
        .prefix("/api/v1")
        .add("/community-partners", json_public_route_cp)
        .add("/events/{event_id}/sponsors", json_public_route_ev)
        .add("/sponsors/{sponsor_id}/logo/{logo_id}", get(show_logo))
}
