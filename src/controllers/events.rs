//! Public event discovery and detail endpoints (API-14 to API-16, design 8.6).
//!
//! Event management (create, update, delete, publish, cancel) is restricted to Admins
//! and lives under `/api/v1/admin/events` (`admin_events` controller).

use loco_rs::prelude::{
    debug_handler, format, get, AppContext, Path, Response, Result, Routes, State,
};
use serde::Deserialize;
use validator::Validate;

use crate::{
    errors::AppError,
    extractors::{
        current_user::OptionalUser,
        listing::PageParams,
        valid_json::{single_line_opt, ValidQuery},
    },
    models::events::Model,
    services::{
        events::{self, EventFilter, ListScope, RawEventFilter},
        waitlist,
    },
    views::{
        common::ListResponse,
        events::{EventSummaryView, EventView},
        speaker_submissions::{PublicProgramItemView, PublicProgramSpeakerView},
    },
};

pub const TITLE_MIN: u64 = 3;
pub const TITLE_MAX: u64 = 200;

/// Query parameters for event listings.
#[derive(Debug, Deserialize, Validate)]
pub struct EventListQuery {
    pub status: Option<String>,
    pub date_mode: Option<String>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub location_type: Option<String>,
    #[serde(default, deserialize_with = "single_line_opt")]
    #[validate(length(min = 2, max = 100, message = "q phải từ 2 đến 100 ký tự."))]
    pub q: Option<String>,
    pub sort: Option<String>,
    #[serde(flatten)]
    #[validate(nested)]
    pub page: PageParams,
}

impl EventListQuery {
    pub fn into_filter(
        self,
        scope: ListScope,
    ) -> std::result::Result<(EventFilter, PageParams), AppError> {
        let filter = EventFilter::parse(
            scope,
            RawEventFilter {
                status: self.status,
                date_mode: self.date_mode,
                from: self.from,
                to: self.to,
                location_type: self.location_type,
                q: self.q,
                sort: self.sort,
            },
        )?;
        Ok((filter, self.page))
    }
}

/// A page of event rows formatted as `{data: [EventSummaryView], meta}`; `waitlist_available` is
/// resolved for the whole page with one query (v1.7).
///
/// # Errors
/// A database error.
pub async fn summary_list(
    ctx: &AppContext,
    page: loco_rs::model::query::PageResponse<Model>,
) -> std::result::Result<ListResponse<EventSummaryView>, AppError> {
    let refs: Vec<&Model> = page.page.iter().collect();
    let available = waitlist::waitlist_available_for_events(&ctx.db, &refs).await?;
    Ok(ListResponse::from_page(page, |event| {
        let flag = available.get(&event.id).copied().unwrap_or(false);
        EventSummaryView::new(&event, flag)
    }))
}

/// Query parameters for the public program endpoint.
#[derive(Debug, Deserialize, Validate)]
pub struct ProgramQuery {
    #[serde(flatten)]
    #[validate(nested)]
    pub page: PageParams,
}

/// `GET /api/v1/events` (API-14): list published events.
#[debug_handler]
async fn index(
    State(ctx): State<AppContext>,
    ValidQuery(query): ValidQuery<EventListQuery>,
) -> Result<Response> {
    let (filter, page) = query.into_filter(ListScope::Public)?;
    let rows = events::list_public(&ctx, filter, &page).await?;
    format::json(summary_list(&ctx, rows).await?)
}

/// `GET /api/v1/events/{event_id}` (API-15): event details.
#[debug_handler]
async fn show(
    State(ctx): State<AppContext>,
    OptionalUser(viewer): OptionalUser,
    Path(event_id): Path<String>,
) -> Result<Response> {
    let found = events::get_for_viewer(&ctx, viewer.as_ref().map(|c| &c.actor), &event_id).await?;
    format::json(EventView::new(
        &found.event,
        found.viewer_is_admin,
        found.viewer_participation,
        found.is_guest,
        found.waitlist_available,
        found.can_join_waitlist,
    ))
}

/// `GET /api/v1/events/{event_id}/program` (API-16): public event program.
#[debug_handler]
async fn program(
    State(ctx): State<AppContext>,
    Path(event_id): Path<String>,
    ValidQuery(query): ValidQuery<ProgramQuery>,
) -> Result<Response> {
    let (_event, page) = events::public_program(&ctx, &event_id, &query.page).await?;
    let data: Vec<PublicProgramItemView> = page
        .page
        .into_iter()
        .map(|row| PublicProgramItemView {
            submission_id: row.submission_pid,
            topic_title: row.topic_title,
            topic_description: row.topic_description,
            tags: row.tags,
            estimated_duration_minutes: row.estimated_duration_minutes,
            speaker: PublicProgramSpeakerView {
                id: row.speaker_pid,
                name: row.speaker_name,
                bio: row.speaker_bio,
            },
        })
        .collect();
    format::json(ListResponse {
        data,
        meta: page.meta,
    })
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/events")
        .add("", get(index))
        .add("/{event_id}", get(show))
        .add("/{event_id}/program", get(program))
}
