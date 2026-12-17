//! Organizer longitudinal & live analytics HTTP endpoints (`Finding 33` + `Finding 45`).

use axum::{
    http::{header, StatusCode},
    response::IntoResponse,
};
use loco_rs::prelude::{
    debug_handler, format, get, AppContext, Path, Response, Result, Routes, State,
};
use serde::Deserialize;
use uuid::Uuid;
use validator::Validate;

use crate::{
    extractors::{current_user::RequireAdmin, valid_json::ValidQuery},
    services::{
        admin_analytics,
        analytics::{
            event_overlap::{self, EventOverlapQuery},
            AdminAnalyticsQueryOptions, ReportingGranularity,
        },
    },
    views::tickets::with_no_store,
};

#[derive(Debug, Default, Deserialize, Validate)]
pub struct AnalyticsOverviewQuery {
    pub months: Option<i32>,
    pub all_time: Option<bool>,
    #[validate(length(max = 16))]
    pub granularity: Option<String>,
    pub series_id: Option<Uuid>,
}

/// `GET /api/v1/admin/analytics/event-overlap`.
#[debug_handler]
async fn compare_events(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    ValidQuery(query): ValidQuery<EventOverlapQuery>,
) -> Result<Response> {
    format::json(event_overlap::compare(&ctx.db, &admin.actor, query).await?)
}

/// `GET /api/v1/admin/analytics/overview`.
#[debug_handler]
async fn overview(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    ValidQuery(query): ValidQuery<AnalyticsOverviewQuery>,
) -> Result<Response> {
    let granularity = ReportingGranularity::parse(query.granularity.as_deref())?;
    let report = admin_analytics::overview_with_options(
        &ctx,
        &admin.actor,
        AdminAnalyticsQueryOptions {
            months: query.months,
            all_time: query.all_time.unwrap_or(false),
            granularity,
            series_id: query.series_id,
        },
    )
    .await?;
    format::render()
        .header("Cache-Control", "no-store")
        .json(report)
}

/// `GET /api/v1/admin/analytics/overview.csv`.
#[debug_handler]
async fn overview_csv(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    ValidQuery(query): ValidQuery<AnalyticsOverviewQuery>,
) -> Result<Response> {
    let granularity = ReportingGranularity::parse(query.granularity.as_deref())?;
    let csv = admin_analytics::overview_csv_with_options(
        &ctx,
        &admin.actor,
        AdminAnalyticsQueryOptions {
            months: query.months,
            all_time: query.all_time.unwrap_or(false),
            granularity,
            series_id: query.series_id,
        },
    )
    .await?;
    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8".to_string()),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"fcaj-analytics-overview.csv\"".to_string(),
            ),
            (header::CACHE_CONTROL, "no-store".to_string()),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
        ],
        csv,
    )
        .into_response())
}

/// `GET /api/v1/admin/events/{event_id}/live-analytics`.
#[debug_handler]
async fn live_event(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(event_id): Path<String>,
) -> Result<Response> {
    let view = admin_analytics::live_event_analytics(&ctx, &admin.actor, &event_id).await?;
    format::render()
        .header("Cache-Control", "no-store")
        .json(view)
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/admin")
        .add(
            "/analytics/event-overlap",
            get(compare_events).layer(axum::middleware::map_response(with_no_store)),
        )
        .add("/analytics/overview", get(overview))
        .add("/analytics/overview.csv", get(overview_csv))
        .add("/events/{event_id}/live-analytics", get(live_event))
}
