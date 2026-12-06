//! Public event discovery and detail endpoints (API-14 to API-16, design 8.6).
//!
//! Event management (create, update, delete, publish, cancel) is restricted to Admins
//! and lives under `/api/v1/admin/events` (`admin_events` controller).

use axum::{extract::Query, http::HeaderMap};
use loco_rs::{
    controller::middleware::remote_ip::RemoteIP,
    prelude::{
        debug_handler, format, get, AppContext, Path, Response, Result, Routes, State,
    },
};
use serde::Deserialize;
use sha2::Digest;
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
        http_rate_limit::{self, RateLimitScope},
        icalendar::compute_ics_etag,
        recommendations, submission_files,
    },
    views::{
        common::{rfc3339, ListResponse},
        event_agenda::AgendaListView,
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
    #[validate(length(
        min = 2,
        max = 100,
        message = "The search query must be between 2 and 100 characters."
    ))]
    pub q: Option<String>,
    pub sort: Option<String>,
    pub series: Option<String>,
    pub tag: Option<String>,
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
                series: self.series,
                tag: self.tag,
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
    pub series: Option<String>,
    pub tag: Option<String>,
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
                series: self.series,
                tag: self.tag,
            },
        )?;
        Ok((filter, self.page.to_page_params()))
    }
}

/// A page of event rows formatted as `{data: [EventSummaryView], meta}`.
///
/// # Errors
/// A database error.
pub async fn summary_list(
    ctx: &AppContext,
    page: loco_rs::model::query::PageResponse<Model>,
) -> std::result::Result<ListResponse<EventSummaryView>, AppError> {
    let event_ids: Vec<i64> = page.page.iter().map(|e| e.id).collect();
    let series_ids: Vec<i64> = page.page.iter().filter_map(|e| e.series_id).collect();
    let banners = event_banners::Model::find_active_for_events(&ctx.db, &event_ids).await?;
    let series_map =
        crate::models::event_series::Model::find_map_by_ids(&ctx.db, &series_ids).await?;
    Ok(ListResponse::from_page(page, |event| {
        let banner = banners.get(&event.id);
        let series = event
            .series_id
            .and_then(|sid| series_map.get(&sid))
            .map(crate::views::event_series::EventSeriesSummaryView::from_model);
        EventSummaryView::new(&event)
            .with_banner(banner)
            .with_series(series)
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

#[derive(Debug, Default, Deserialize, Validate)]
#[serde(default)]
struct EventRecommendationsQuery {
    #[validate(range(min = 1, max = 12, message = "limit must be between 1 and 12."))]
    limit: Option<u64>,
    exclude_full: Option<bool>,
}

/// `GET /api/v1/events/recommendations` (`P4-F06`): deterministic personalized upcoming
/// event recommendations (or `popular_fallback` for guests/cold-start, `opted_out` when disabled).
#[debug_handler]
async fn recommendations(
    State(ctx): State<AppContext>,
    ip: RemoteIP,
    OptionalUser(viewer): OptionalUser,
    ValidQuery(query): ValidQuery<EventRecommendationsQuery>,
) -> Result<Response> {
    if viewer.is_none() {
        if let Some(resp) = http_rate_limit::check_ip_scope(
            &ctx,
            ip,
            RateLimitScope::EventRecommendationsIp,
        )
        .await?
        {
            return Ok(resp);
        }
    }

    let limit = query.limit.map_or(recommendations::DEFAULT_RECOMMENDATIONS_LIMIT, |n| {
        usize::try_from(n).unwrap_or(recommendations::MAX_RECOMMENDATIONS_LIMIT)
    });
    let exclude_full = query.exclude_full.unwrap_or(true);
    let payload = recommendations::list_recommended_events(
        &ctx,
        viewer.as_ref().map(|c| &c.user),
        limit,
        exclude_full,
    )
    .await?;

    format::render()
        .header("Cache-Control", "private, no-store")
        .header("Vary", "Cookie")
        .header("X-Content-Type-Options", "nosniff")
        .json(payload)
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
    let intake_questions = crate::models::event_intake_questions::Model::find_active_for_event(
        &ctx.db,
        found.event.id,
    )
    .await?
    .iter()
    .map(crate::views::intake_questions::IntakeQuestionView::from)
    .collect();
    let banner_version = found.event.banner_version;
    let series = match found.event.series_id {
        Some(sid) => crate::models::event_series::Model::find_map_by_ids(&ctx.db, &[sid])
            .await?
            .get(&sid)
            .map(crate::views::event_series::EventSeriesSummaryView::from_model),
        None => None,
    };
    let view = EventView::new(
        &found.event,
        found.viewer_is_admin,
        found.viewer_participations,
        found.is_guest,
    )
    .with_banner(banner.as_ref())
    .with_staff_role(found.viewer_staff_role)
    .with_series(series)
    .with_intake_questions(intake_questions);
    // The body carries per-viewer live data (participation, registration window state), so the
    // validator is derived from the serialized body and never from the banner version alone.
    let etag = body_etag(banner_version, &view)?;
    format::render()
        .header("ETag", etag)
        .header("Cache-Control", "private, no-cache")
        .header("Vary", "Cookie")
        .json(view)
}

/// `"banner-{version}-{first 16 hex of sha256(body JSON)}"`: changes whenever the body does.
fn body_etag<T: serde::Serialize>(banner_version: i64, view: &T) -> Result<String> {
    let bytes = serde_json::to_vec(view).map_err(|e| AppError::Internal(e.to_string()))?;
    let digest = sha2::Sha256::digest(&bytes);
    Ok(format!(
        "\"banner-{banner_version}-{}\"",
        hex::encode(&digest[..8])
    ))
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
            co_speakers: row
                .co_speakers
                .into_iter()
                .map(|cs| PublicProgramSpeakerView {
                    id: cs.pid,
                    name: cs.name,
                    headline: cs.headline,
                    bio: cs.bio,
                    avatar_url: cs.avatar_url,
                    github_url: cs.github_url,
                    linkedin_url: cs.linkedin_url,
                    website_url: cs.website_url,
                    has_portfolio: cs.has_portfolio,
                })
                .collect(),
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
    let mut builder = format::render().header("Vary", "Cookie");
    if viewer.is_some() {
        builder = builder.header("Cache-Control", "private, no-store");
    }
    builder.json(ListResponse {
        data,
        meta: page.meta,
    })
}

/// `GET /api/v1/events/{event_id}/agenda`: admin-entered agenda items of a non-draft event.
#[debug_handler]
async fn agenda(State(ctx): State<AppContext>, Path(event_id): Path<String>) -> Result<Response> {
    let items = events::public_agenda(&ctx, &event_id).await?;
    format::json(AgendaListView::from_models(items))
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

#[derive(Debug, Default, Deserialize)]
pub struct CalendarIcsQuery {
    pub alarm: Option<i16>,
}

/// `GET /api/v1/events/{event_id}/calendar.ics` (`API-76` + `P4-F07`): RFC 5545 iCalendar export.
#[debug_handler]
async fn calendar_ics(
    State(ctx): State<AppContext>,
    OptionalUser(viewer): OptionalUser,
    headers: HeaderMap,
    Path(event_id): Path<String>,
    Query(query): Query<CalendarIcsQuery>,
) -> Result<Response> {
    let (pid, last_modified, ics) = events::export_calendar_ics_with_options(
        &ctx,
        viewer.as_ref().map(|c| &c.actor),
        &event_id,
        query.alarm,
    )
    .await?;
    let etag = compute_ics_etag(&ics);
    let disposition = format!("attachment; filename=\"event-{pid}.ics\"");
    crate::controllers::calendar_feeds::render_ics_response(
        &headers,
        &crate::controllers::calendar_feeds::IcsHttpSpec {
            etag: &etag,
            last_modified,
            content_disposition: &disposition,
            cache_control: "private, no-store",
            vary: Some("Cookie"),
        },
        ics,
    )
}

/// `GET /api/v1/events/{event_id}/sessions/{submission_id}/calendar.ics` (`P4-F07-T05`):
/// single scheduled talk `.ics` download.
#[debug_handler]
async fn session_calendar_ics(
    State(ctx): State<AppContext>,
    OptionalUser(viewer): OptionalUser,
    headers: HeaderMap,
    Path((event_id, submission_id)): Path<(String, String)>,
    Query(query): Query<CalendarIcsQuery>,
) -> Result<Response> {
    let (sub_pid, last_modified, ics) = events::export_session_calendar_ics(
        &ctx,
        viewer.as_ref().map(|c| &c.actor),
        &event_id,
        &submission_id,
        query.alarm,
    )
    .await?;
    let etag = compute_ics_etag(&ics);
    let disposition = format!("attachment; filename=\"session-{sub_pid}.ics\"");
    crate::controllers::calendar_feeds::render_ics_response(
        &headers,
        &crate::controllers::calendar_feeds::IcsHttpSpec {
            etag: &etag,
            last_modified,
            content_disposition: &disposition,
            cache_control: "private, no-store",
            vary: Some("Cookie"),
        },
        ics,
    )
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/events")
        .add("", get(index))
        .add("/recommendations", get(recommendations))
        .add("/{event_id}", get(show))
        .add("/{event_id}/program", get(program))
        .add("/{event_id}/agenda", get(agenda))
        .add(
            "/{event_id}/program/{submission_id}/slides/download-url",
            get(program_slide_download_url),
        )
        .add("/{event_id}/calendar.ics", get(calendar_ics))
        .add(
            "/{event_id}/sessions/{submission_id}/calendar.ics",
            get(session_calendar_ics),
        )
}
