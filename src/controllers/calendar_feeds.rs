//! Subscribable public & personal `.ics` calendar feeds (`Finding 36`).

use std::collections::{HashMap, HashSet};

use axum::{
    extract::Query,
    http::{header, StatusCode},
    response::IntoResponse,
};
use chrono::Utc;
use loco_rs::{
    controller::middleware::remote_ip::RemoteIP,
    prelude::{
        debug_handler, format, get, post, AppContext, Path, Response, Result, Routes, State,
    },
};
use sea_orm::{
    sea_query::Expr, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect, Value,
};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{
    authz::{policies, AccountStatus},
    errors::AppError,
    extractors::current_user::CurrentUser,
    models::{
        _entities::{event_participations, events, users},
        event_series,
        user_calendar_feeds::{self, generate_feed_token, hash_feed_token},
    },
    services::{
        begin_locking_tx,
        http_rate_limit::{self, RateLimitScope},
        icalendar::{build_events_feed_ics, EventFeedEntry},
    },
    settings::AppSettings,
    views::common::rfc3339,
};

#[derive(Debug, Default, Deserialize)]
pub struct PublicCalendarFeedQuery {
    pub series: Option<String>,
    pub tag: Option<String>,
}

#[derive(Debug, Serialize, TS)]
pub struct MyCalendarFeedView {
    pub has_token: bool,
    pub public_feed_url: String,
    pub feed_url: Option<String>,
    pub rotated_at: Option<String>,
    pub last_fetched_at: Option<String>,
}

/// `GET /api/v1/events/feed.ics`: public directory calendar feed (never leaks `online_url` or drafts).
#[debug_handler]
async fn public_feed(
    State(ctx): State<AppContext>,
    Query(query): Query<PublicCalendarFeedQuery>,
) -> Result<Response> {
    let settings = AppSettings::get(&ctx)?;
    let mut q = events::Entity::find()
        .filter(events::Column::Status.eq("published"))
        .filter(events::Column::EndsAt.gte(Utc::now().fixed_offset() - chrono::Duration::days(30)));

    let mut calendar_title = "FCAJ Da Nang Community Events".to_string();

    if let Some(series_raw) = query
        .series
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if let Some(series) = event_series::Model::find_by_pid_or_slug(&ctx.db, series_raw).await? {
            q = q.filter(events::Column::SeriesId.eq(series.id));
            calendar_title = format!("FCAJ Da Nang - {}", series.title);
        } else {
            // Nonexistent series -> empty valid calendar
            let empty_ics = build_events_feed_ics(
                &calendar_title,
                &[],
                &settings.frontend_url,
                &settings.mail.domain,
                Utc::now(),
            )?;
            let cache_header = format!(
                "public, max-age={}",
                settings.calendar_feeds.cache_ttl_seconds
            );
            return Ok((
                StatusCode::OK,
                [
                    (
                        header::CONTENT_TYPE,
                        "text/calendar; charset=utf-8".to_string(),
                    ),
                    (
                        header::CONTENT_DISPOSITION,
                        "inline; filename=\"fcaj-events.ics\"".to_string(),
                    ),
                    (header::CACHE_CONTROL, cache_header),
                    (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
                ],
                empty_ics,
            )
                .into_response());
        }
    }

    if let Some(tag_raw) = query
        .tag
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let tag_lower = tag_raw.to_ascii_lowercase();
        q = q.filter(Expr::cust_with_values(
            "topic_tags @> array_append('{}'::text[], $1::text)",
            [Value::from(tag_lower.clone())],
        ));
        calendar_title = format!("{calendar_title} (#{tag_lower})");
    }

    let event_rows = q
        .order_by_asc(events::Column::StartsAt)
        .limit(200)
        .all(&ctx.db)
        .await?;

    let entries: Vec<EventFeedEntry<'_>> = event_rows
        .iter()
        .map(|ev| EventFeedEntry {
            event: ev,
            include_online_url: false,
        })
        .collect();

    let ics = build_events_feed_ics(
        &calendar_title,
        &entries,
        &settings.frontend_url,
        &settings.mail.domain,
        Utc::now(),
    )?;
    let cache_header = format!(
        "public, max-age={}",
        settings.calendar_feeds.cache_ttl_seconds
    );

    Ok((
        StatusCode::OK,
        [
            (
                header::CONTENT_TYPE,
                "text/calendar; charset=utf-8".to_string(),
            ),
            (
                header::CONTENT_DISPOSITION,
                "inline; filename=\"fcaj-events.ics\"".to_string(),
            ),
            (header::CACHE_CONTROL, cache_header),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
        ],
        ics,
    )
        .into_response())
}

/// `GET /api/v1/calendar/me/{token}.ics`: personal calendar feed authenticated solely by secret URL token.
#[debug_handler]
async fn personal_feed(
    State(ctx): State<AppContext>,
    ip: RemoteIP,
    Path(raw_file): Path<String>,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_ip_scope(&ctx, ip, RateLimitScope::CalendarFeedIp).await?
    {
        return Ok(resp);
    }

    let token = raw_file.strip_suffix(".ics").unwrap_or(&raw_file).trim();
    if token.len() < 16 || token.len() > 128 {
        return Err(AppError::NotFound.into());
    }

    let hash = hash_feed_token(token);
    let feed = user_calendar_feeds::Model::find_by_token_hash(&ctx.db, &hash)
        .await?
        .ok_or(AppError::NotFound)?;

    let user = users::Entity::find_by_id(feed.user_id)
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;
    if user.account_status()? != AccountStatus::Active {
        return Err(AppError::NotFound.into());
    }

    let _ = user_calendar_feeds::Model::mark_fetched(&ctx.db, feed.id).await;

    let participations = event_participations::Entity::find()
        .filter(event_participations::Column::UserId.eq(user.id))
        .filter(event_participations::Column::Status.is_in([
            "registered",
            "pending",
            "revision_requested",
            "approved",
        ]))
        .all(&ctx.db)
        .await?;

    let mut pairs_by_event: HashMap<i64, Vec<(String, String)>> = HashMap::new();
    let mut event_ids: HashSet<i64> = HashSet::new();
    for part in participations {
        event_ids.insert(part.event_id);
        pairs_by_event
            .entry(part.event_id)
            .or_default()
            .push((part.participation_type, part.status));
    }

    let is_admin = policies::can_manage_events(user.role()?, user.account_status()?);
    let event_rows = if event_ids.is_empty() {
        Vec::new()
    } else {
        events::Entity::find()
            .filter(events::Column::Id.is_in(event_ids))
            .filter(events::Column::Status.is_in(["published", "completed", "cancelled"]))
            .order_by_asc(events::Column::StartsAt)
            .limit(200)
            .all(&ctx.db)
            .await?
    };

    let entries: Vec<EventFeedEntry<'_>> = event_rows
        .iter()
        .map(|ev| {
            let pairs = pairs_by_event
                .get(&ev.id)
                .map(|v| {
                    v.iter()
                        .map(|(k, s)| (k.as_str(), s.as_str()))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let include_online_url = policies::can_view_online_url_any(is_admin, &pairs);
            EventFeedEntry {
                event: ev,
                include_online_url,
            }
        })
        .collect();

    let settings = AppSettings::get(&ctx)?;
    let cal_name = format!("{} - My FCAJ Events", user.name);
    let ics = build_events_feed_ics(
        &cal_name,
        &entries,
        &settings.frontend_url,
        &settings.mail.domain,
        Utc::now(),
    )?;

    Ok((
        StatusCode::OK,
        [
            (
                header::CONTENT_TYPE,
                "text/calendar; charset=utf-8".to_string(),
            ),
            (
                header::CONTENT_DISPOSITION,
                "inline; filename=\"my-fcaj-events.ics\"".to_string(),
            ),
            (header::CACHE_CONTROL, "private, no-store".to_string()),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
        ],
        ics,
    )
        .into_response())
}

/// `GET /api/v1/me/calendar-feed`: retrieve metadata about user's personal calendar feed.
#[debug_handler]
async fn show_me(State(ctx): State<AppContext>, current: CurrentUser) -> Result<Response> {
    let settings = AppSettings::get(&ctx)?;
    let frontend = settings.frontend_url.trim_end_matches('/');
    let row = user_calendar_feeds::Model::find_by_user_id(&ctx.db, current.actor.id).await?;
    let view = MyCalendarFeedView {
        has_token: row.is_some(),
        public_feed_url: format!("{frontend}/api/v1/events/feed.ics"),
        feed_url: None,
        rotated_at: row.as_ref().map(|r| rfc3339(r.rotated_at)),
        last_fetched_at: row.and_then(|r| r.last_fetched_at).map(rfc3339),
    };
    format::render()
        .header("Cache-Control", "no-store")
        .json(view)
}

/// `POST /api/v1/me/calendar-feed/rotate`: mint or rotate user's secret personal feed token.
#[debug_handler]
async fn rotate_me(State(ctx): State<AppContext>, current: CurrentUser) -> Result<Response> {
    if let Some(resp) = http_rate_limit::check_user_scope(
        &ctx,
        current.actor.id,
        RateLimitScope::CalendarFeedRotate,
    )
    .await?
    {
        return Ok(resp);
    }

    let settings = AppSettings::get(&ctx)?;
    let frontend = settings.frontend_url.trim_end_matches('/');
    let (raw_token, token_hash) = generate_feed_token()?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let saved =
        user_calendar_feeds::Model::upsert_rotated_in_tx(&tx, current.actor.id, &token_hash)
            .await?;
    tx.commit().await?;

    let view = MyCalendarFeedView {
        has_token: true,
        public_feed_url: format!("{frontend}/api/v1/events/feed.ics"),
        feed_url: Some(format!("{frontend}/api/v1/calendar/me/{raw_token}.ics")),
        rotated_at: Some(rfc3339(saved.rotated_at)),
        last_fetched_at: saved.last_fetched_at.map(rfc3339),
    };
    format::render()
        .header("Cache-Control", "no-store")
        .json(view)
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1")
        .add("/events/feed.ics", get(public_feed))
        .add("/calendar/me/{token}", get(personal_feed))
        .add("/me/calendar-feed", get(show_me))
        .add("/me/calendar-feed/rotate", post(rotate_me))
}
