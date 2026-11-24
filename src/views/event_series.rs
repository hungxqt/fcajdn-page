//! Event series DTOs (`Finding 34`).

use serde::Serialize;
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    models::{_entities::event_series, event_series::SeriesWithCountsRow},
    views::common::rfc3339,
};

#[derive(Debug, Clone, Serialize, TS)]
pub struct EventSeriesSummaryView {
    pub id: Uuid,
    pub slug: String,
    pub title: String,
    pub region: Option<String>,
    pub is_archived: bool,
}

impl EventSeriesSummaryView {
    #[must_use]
    pub fn from_model(model: &event_series::Model) -> Self {
        Self {
            id: model.pid,
            slug: model.slug.clone(),
            title: model.title.clone(),
            region: model.region.clone(),
            is_archived: model.is_archived,
        }
    }
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct EventSeriesView {
    pub id: Uuid,
    pub slug: String,
    pub title: String,
    pub description: Option<String>,
    pub region: Option<String>,
    pub is_archived: bool,
    #[ts(type = "number")]
    pub public_event_count: i64,
    #[ts(type = "number")]
    pub upcoming_event_count: i64,
    pub created_at: String,
    pub updated_at: String,
}

impl EventSeriesView {
    #[must_use]
    pub fn from_row(row: &SeriesWithCountsRow) -> Self {
        Self {
            id: row.pid,
            slug: row.slug.clone(),
            title: row.title.clone(),
            description: row.description.clone(),
            region: row.region.clone(),
            is_archived: row.is_archived,
            public_event_count: row.public_event_count,
            upcoming_event_count: row.upcoming_event_count,
            created_at: rfc3339(row.created_at),
            updated_at: rfc3339(row.updated_at),
        }
    }
}

#[derive(Debug, Serialize, TS)]
pub struct EventSeriesListResponse {
    pub data: Vec<EventSeriesView>,
}

#[derive(Debug, Serialize, TS)]
pub struct EventSeriesDetailView {
    #[serde(flatten)]
    pub series: EventSeriesView,
    pub events: Vec<crate::views::events::EventSummaryView>,
}
