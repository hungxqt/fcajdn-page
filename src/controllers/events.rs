//! Public event discovery and detail endpoints (API-14 to API-16, design 8.6).
//!
//! Event management (create, update, delete, publish, cancel) is restricted to Admins
//! and lives under `/api/v1/admin/events` (`admin_events` controller).

use axum::{
    http::{header, StatusCode},
    response::IntoResponse,
};
use loco_rs::prelude::{
    debug_handler, format, get, AppContext, Path, Response, Result, Routes, State,
};
use serde::Deserialize;
use validator::Validate;

use crate::{
    errors::AppError,
    extractors::{
        current_user::{CurrentUser, OptionalUser},
        listing::{PageParams, PublicPageParams},
        valid_json::{single_line_opt, ValidQuery},
    },
    models::{event_banners, events::Model},
    services::{
        events::{self, EventFilter, ListScope, RawEventFilter},
        submission_files, waitlist,
    },
    views::{
        common::{rfc3339, ListResponse},
        events::{EventSummaryView, EventView},
        speaker_submissions::{
            DownloadUrlView, PublicProgramItemView, PublicProgramSpeakerView,
            SharedSlideProgramView,
        },
    },
};

pub const TITLE_MIN: u64 = 3;
pub const TITLE_MAX: u64 = 200;

/// Query parameters for admin event listings (`API-30`, allows up to `MAX_PAGE = 1_000_000`).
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

/// Bounded query parameters for public event discovery (`API-14`, `page <= MAX_PUBLIC_PAGE = 1_000`).
#[derive(Debug, Deserialize, Validate)]
pub struct PublicEventListQuery {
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
    pub page: PublicPageParams,
}

impl PublicEventListQuery {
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
        Ok((filter, self.page.to_page_params()))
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
    let event_ids: Vec<i64> = page.page.iter().map(|e| e.id).collect();
    let available = waitlist::waitlist_available_for_events(&ctx.db, &refs).await?;
    let banners = event_banners::Model::find_active_for_events(&ctx.db, &event_ids).await?;
    Ok(ListResponse::from_page(page, |event| {
        let flag = available.get(&event.id).copied().unwrap_or(false);
        let banner = banners.get(&event.id);
        EventSummaryView::new(&event, flag).with_banner(banner)
    }))
}

/// Query parameters for the public program endpoint.
#[derive(Debug, Deserialize, Validate)]
pub struct ProgramQuery {
    #[serde(flatten)]
    #[validate(nested)]
    pub page: PublicPageParams,
}

/// `GET /api/v1/events` (API-14): list published events.
#[debug_handler]
async fn index(
    State(ctx): State<AppContext>,
    ValidQuery(query): ValidQuery<PublicEventListQuery>,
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
    let banner = event_banners::Model::find_active_for_event(&ctx.db, found.event.id).await?;
    let intake_questions =
        crate::models::event_intake_questions::Model::find_active_for_event(&ctx.db, found.event.id)
            .await?
            .iter()
            .map(crate::views::intake_questions::IntakeQuestionView::from)
            .collect();
    let etag = format!("\"banner-{}\"", found.event.banner_version);
    format::render().header("ETag", etag).json(
        EventView::new(
            &found.event,
            found.viewer_is_admin,
            found.viewer_participation,
            found.is_guest,
            found.waitlist_available,
            found.can_join_waitlist,
        )
        .with_banner(banner.as_ref())
        .with_staff_role(found.viewer_staff_role)
        .with_intake_questions(intake_questions),
    )
}

/// `GET /api/v1/events/{event_id}/program` (API-16): public event program in agenda order.
#[debug_handler]
async fn program(
    State(ctx): State<AppContext>,
    OptionalUser(viewer): OptionalUser,
    Path(event_id): Path<String>,
    ValidQuery(query): ValidQuery<ProgramQuery>,
) -> Result<Response> {
    let (_event, page) = events::public_program(
        &ctx,
        viewer.as_ref().map(|c| &c.actor),
        &event_id,
        &query.page.to_page_params(),
    )
    .await?;
    let data: Vec<PublicProgramItemView> = page
        .page
        .into_iter()
        .map(|row| PublicProgramItemView {
            submission_id: row.submission_pid,
            topic_title: row.topic_title,
            topic_description: row.topic_description,
            tags: row.tags,
            estimated_duration_minutes: row.estimated_duration_minutes,
            session_starts_at: row.session_starts_at.map(rfc3339),
            session_ends_at: row.session_ends_at.map(rfc3339),
            session_room: row.session_room,
            display_order: row.display_order,
            speaker: PublicProgramSpeakerView {
                id: row.speaker_pid,
                name: row.speaker_name,
                headline: row.speaker_headline,
                bio: row.speaker_bio,
                avatar_url: row.speaker_avatar_url,
                github_url: row.speaker_github_url,
                linkedin_url: row.speaker_linkedin_url,
                website_url: row.speaker_website_url,
                has_portfolio: row.speaker_has_portfolio,
            },
            shared_slide: row.shared_slide.map(|s| SharedSlideProgramView {
                original_filename: s.original_filename,
                file_kind: s.file_kind,
                size_bytes: s.size_bytes,
                can_download: s.can_download,
            }),
            recording_url: row.recording_url,
            repo_url: row.repo_url,
        })
        .collect();
    let mut builder = format::render().header("Vary", "Authorization");
    if viewer.is_some() {
        builder = builder.header("Cache-Control", "private, no-store");
    }
    builder.json(ListResponse {
        data,
        meta: page.meta,
    })
}

/// `GET /api/v1/events/{event_id}/program/{submission_id}/slides/download-url` (API-75).
#[debug_handler]
async fn program_slide_download_url(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path((event_id, submission_id)): Path<(String, String)>,
) -> Result<Response> {
    match submission_files::presign_shared_program_slide(
        &ctx,
        &current.actor,
        &event_id,
        &submission_id,
    )
    .await
    {
        Ok(res) => format::render()
            .header("Cache-Control", "no-store")
            .json(DownloadUrlView {
                url: res.url.clone(),
                download_url: res.url,
                expires_at: rfc3339(res.expires_at.fixed_offset()),
            }),
        Err(err) => crate::controllers::speaker_submissions::map_submission_file_err(err),
    }
}

/// `GET /api/v1/events/{event_id}/calendar.ics` (API-76): RFC 5545 iCalendar export.
#[debug_handler]
async fn calendar_ics(
    State(ctx): State<AppContext>,
    OptionalUser(viewer): OptionalUser,
    Path(event_id): Path<String>,
) -> Result<Response> {
    let (pid, ics) =
        events::export_calendar_ics(&ctx, viewer.as_ref().map(|c| &c.actor), &event_id).await?;
    Ok((
        StatusCode::OK,
        [
            (
                header::CONTENT_TYPE,
                "text/calendar; charset=utf-8".to_string(),
            ),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"event-{pid}.ics\""),
            ),
            (header::CACHE_CONTROL, "private, no-store".to_string()),
            (header::VARY, "Authorization".to_string()),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
        ],
        ics,
    )
        .into_response())
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/events")
        .add("", get(index))
        .add("/{event_id}", get(show))
        .add("/{event_id}/program", get(program))
        .add(
            "/{event_id}/program/{submission_id}/slides/download-url",
            get(program_slide_download_url),
        )
        .add("/{event_id}/calendar.ics", get(calendar_ics))
}
