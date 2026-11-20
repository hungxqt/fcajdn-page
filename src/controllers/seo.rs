//! Public SEO endpoints: `GET /robots.txt`, `GET /sitemap.xml`, and `GET /events/{event_id}`
//! OpenGraph / Twitter Card / JSON-LD `schema.org/Event` SPA HTML shell enrichment (Finding 17).

use axum::http::{
    header::{CACHE_CONTROL, CONTENT_TYPE},
    HeaderValue, StatusCode,
};
use loco_rs::prelude::*;
use uuid::Uuid;

use crate::{models::events, services::seo, settings::AppSettings};

/// Serve crawler directives (`GET /robots.txt`).
///
/// # Errors
/// Returns an error if application settings are missing from `shared_store`.
#[allow(clippy::unused_async)]
#[debug_handler]
pub async fn robots_txt(State(ctx): State<AppContext>) -> Result<Response> {
    let settings = AppSettings::get(&ctx)?;
    let body = seo::render_robots_txt(&settings.frontend_url);
    Ok((
        StatusCode::OK,
        [
            (
                CONTENT_TYPE,
                HeaderValue::from_static("text/plain; charset=utf-8"),
            ),
            (
                CACHE_CONTROL,
                HeaderValue::from_static("public, max-age=3600"),
            ),
        ],
        body,
    )
        .into_response())
}

/// Serve the XML sitemap of public non-draft events (`GET /sitemap.xml`).
///
/// # Errors
/// Returns an error if settings cannot be loaded or the database query fails.
#[debug_handler]
pub async fn sitemap_xml(State(ctx): State<AppContext>) -> Result<Response> {
    let settings = AppSettings::get(&ctx)?;
    let events =
        events::Model::list_public_for_sitemap(&ctx.db, settings.seo.sitemap_max_events).await?;
    let body = seo::render_sitemap_xml(&settings.frontend_url, &events);
    Ok((
        StatusCode::OK,
        [
            (
                CONTENT_TYPE,
                HeaderValue::from_static("application/xml; charset=utf-8"),
            ),
            (
                CACHE_CONTROL,
                HeaderValue::from_static("public, max-age=300"),
            ),
        ],
        body,
    )
        .into_response())
}

/// Serve the SPA HTML shell for `GET /events/{event_id}`, enriching public non-draft events with
/// per-event OpenGraph, Twitter Card, canonical URL, and JSON-LD `schema.org/Event` metadata.
///
/// Invalid UUIDs, unknown UUIDs, and `draft` events return the exact same unmodified `default_html`
/// with identical `200 OK` status and headers to prevent draft-existence enumeration (§3.3).
///
/// # Errors
/// Returns an error if settings/template loading, database lookup, or JSON-LD serialization fails.
#[debug_handler]
pub async fn event_shell(
    State(ctx): State<AppContext>,
    Path(event_id): Path<String>,
) -> Result<Response> {
    let template = seo::SpaShellTemplate::get_or_load(&ctx)?;
    let html = match Uuid::parse_str(&event_id) {
        Ok(pid) => match events::Model::find_public_for_seo(&ctx.db, pid).await? {
            Some(event) => {
                let settings = AppSettings::get(&ctx)?;
                let banner = events::Model::find_active_banner_for_seo(&ctx.db, event.id).await?;
                seo::render_event_shell(
                    &template,
                    &settings.frontend_url,
                    &settings.seo,
                    &event,
                    banner.as_ref(),
                )?
            }
            None => template.default_html().to_string(),
        },
        Err(_) => template.default_html().to_string(),
    };

    Ok((
        StatusCode::OK,
        [
            (
                CONTENT_TYPE,
                HeaderValue::from_static("text/html; charset=utf-8"),
            ),
            (CACHE_CONTROL, HeaderValue::from_static("no-cache")),
        ],
        html,
    )
        .into_response())
}

/// Register root-level SEO routes before Loco's `StaticAssets` SPA fallback.
#[must_use]
pub fn routes() -> Routes {
    Routes::new()
        .add("/robots.txt", get(robots_txt))
        .add("/sitemap.xml", get(sitemap_xml))
        .add("/events/{event_id}", get(event_shell))
}
