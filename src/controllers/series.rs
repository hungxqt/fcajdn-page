//! Event series public discovery and admin management endpoints (`Finding 34`).

use axum::http::{header::CACHE_CONTROL, HeaderValue, StatusCode};
use loco_rs::prelude::{
    debug_handler, format, get, patch, post, AppContext, Path, Response, Result, Routes, State,
};
use serde::Deserialize;
use validator::Validate;

use crate::{
    extractors::{
        current_user::RequireAdmin,
        valid_json::{
            double_option, multi_line_opt, single_line, single_line_opt, single_line_present,
            ValidJson, ValidQuery,
        },
    },
    models::event_banners,
    services::event_series::{self, CreateSeriesInput, UpdateSeriesInput},
    views::{
        event_series::{EventSeriesDetailView, EventSeriesListResponse, EventSeriesView},
        events::EventSummaryView,
    },
};

#[derive(Debug, Default, Deserialize, Validate)]
pub struct SeriesListQuery {
    #[serde(default)]
    pub include_archived: Option<bool>,
}

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct CreateSeriesParams {
    #[serde(deserialize_with = "single_line")]
    pub slug: String,
    #[serde(deserialize_with = "single_line")]
    pub title: String,
    #[serde(default, deserialize_with = "multi_line_opt")]
    pub description: Option<String>,
    #[serde(default, deserialize_with = "single_line_opt")]
    pub region: Option<String>,
}

#[derive(Debug, Default, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct UpdateSeriesParams {
    #[serde(default, deserialize_with = "single_line_present")]
    pub title: Option<String>,
    #[serde(default, deserialize_with = "double_option")]
    pub description: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    pub region: Option<Option<String>>,
    #[serde(default)]
    pub is_archived: Option<bool>,
}

async fn with_no_store(mut resp: Response) -> Response {
    resp.headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    resp
}

/// `GET /api/v1/series`.
#[debug_handler]
async fn index(
    State(ctx): State<AppContext>,
    ValidQuery(query): ValidQuery<SeriesListQuery>,
) -> Result<Response> {
    let rows = event_series::list_public(&ctx, query.include_archived.unwrap_or(false)).await?;
    format::json(EventSeriesListResponse {
        data: rows.iter().map(EventSeriesView::from_row).collect(),
    })
}

/// `GET /api/v1/series/{id_or_slug}`.
#[debug_handler]
async fn show(State(ctx): State<AppContext>, Path(id_or_slug): Path<String>) -> Result<Response> {
    let (row, series_events) = event_series::get_public_by_id_or_slug(&ctx, &id_or_slug).await?;
    let event_ids: Vec<i64> = series_events.iter().map(|e| e.id).collect();
    let banners = event_banners::Model::find_active_for_events(&ctx.db, &event_ids).await?;
    let series_summary = crate::views::event_series::EventSeriesSummaryView {
        id: row.pid,
        slug: row.slug.clone(),
        title: row.title.clone(),
        region: row.region.clone(),
        is_archived: row.is_archived,
    };
    let events = series_events
        .iter()
        .map(|ev| {
            let banner = banners.get(&ev.id);
            EventSummaryView::new(ev)
                .with_banner(banner)
                .with_series(Some(series_summary.clone()))
        })
        .collect();
    format::json(EventSeriesDetailView {
        series: EventSeriesView::from_row(&row),
        events,
    })
}

/// `GET /api/v1/admin/series`.
#[debug_handler]
async fn admin_index(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
) -> Result<Response> {
    let rows = event_series::list_admin(&ctx, &admin.actor).await?;
    format::json(EventSeriesListResponse {
        data: rows.iter().map(EventSeriesView::from_row).collect(),
    })
}

/// `POST /api/v1/admin/series`.
#[debug_handler]
async fn admin_create(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    ValidJson(params): ValidJson<CreateSeriesParams>,
) -> Result<Response> {
    let created = event_series::create_admin(
        &ctx,
        &admin.actor,
        CreateSeriesInput {
            slug: params.slug,
            title: params.title,
            description: params.description,
            region: params.region,
        },
    )
    .await?;
    format::render()
        .status(StatusCode::CREATED)
        .header("Location", format!("/api/v1/series/{}", created.pid))
        .json(EventSeriesView::from_row(&created))
}

/// `PATCH /api/v1/admin/series/{id}`.
#[debug_handler]
async fn admin_update(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(id): Path<String>,
    ValidJson(params): ValidJson<UpdateSeriesParams>,
) -> Result<Response> {
    let updated = event_series::update_admin(
        &ctx,
        &admin.actor,
        &id,
        UpdateSeriesInput {
            title: params.title,
            description: params.description,
            region: params.region,
            is_archived: params.is_archived,
        },
    )
    .await?;
    format::json(EventSeriesView::from_row(&updated))
}

pub fn public_routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/series")
        .add("", get(index))
        .add("/{id_or_slug}", get(show))
}

pub fn admin_routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/admin/series")
        .add(
            "",
            get(admin_index).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "",
            post(admin_create).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{id}",
            patch(admin_update).layer(axum::middleware::map_response(with_no_store)),
        )
}
