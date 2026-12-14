//! Subscribable public & personal `.ics` calendar feeds (`Finding 36` + `P4-F07`).

use std::collections::{HashMap, HashSet};

use axum::{
    extract::Query,
    http::{
        header::{self, HeaderValue},
        HeaderMap, StatusCode,
    },
    response::IntoResponse,
};
use chrono::{DateTime, FixedOffset, TimeZone, Utc};
use loco_rs::{
    controller::middleware::remote_ip::RemoteIP,
    prelude::{
        debug_handler, format, get, post, AppContext, Path, Response, Result, Routes, State,
    },
};
use sea_orm::{
    sea_query::Expr, ColumnTrait, Condition, ConnectionTrait, DbBackend, EntityTrait,
    FromQueryResult, QueryFilter, QueryOrder, QuerySelect, Statement, Value,
};
use serde::Deserialize;
use validator::Validate;

use crate::{
    authz::{policies, AccountStatus},
    errors::AppError,
    extractors::{
        current_user::CurrentUser,
        valid_json::{double_option, ValidJson},
    },
    models::{
        _entities::{event_participations, events, users},
        event_series,
        user_calendar_feeds::{
            self, generate_feed_token, hash_feed_token, validate_reminder_minutes,
        },
    },
    services::{
        begin_locking_tx,
        http_rate_limit::{self, RateLimitScope},
        icalendar::{
            build_events_feed_ics_with_options, compute_ics_etag, format_http_date,
            if_none_match_matches, CalendarFeedOptions, EventFeedEntry, VolunteerShiftFeedEntry,
        },
    },
    settings::AppSettings,
};

pub use crate::views::calendar_feeds::MyCalendarFeedView;

#[derive(Debug, Default, Deserialize)]
pub struct PublicCalendarFeedQuery {
    pub series: Option<String>,
    pub tag: Option<String>,
    pub alarm: Option<i16>,
}

#[derive(Debug, Deserialize, Validate)]
pub struct UpdateCalendarFeedPreferencesRequest {
    pub include_volunteer_shifts: Option<bool>,
    #[serde(default, deserialize_with = "double_option")]
    pub reminder_minutes: Option<Option<i16>>,
}

#[derive(Debug, FromQueryResult)]
struct TableExistsRow {
    exists: bool,
}

#[derive(Debug, FromQueryResult)]
struct VolunteerShiftRow {
    assignment_pid: uuid::Uuid,
    event_pid: uuid::Uuid,
    event_title: String,
    event_starts_at: DateTime<FixedOffset>,
    event_ends_at: DateTime<FixedOffset>,
    event_status: String,
    event_location_type: String,
    event_venue_name: Option<String>,
    event_venue_address: Option<String>,
    role_title: String,
    review_note: Option<String>,
    updated_at: DateTime<FixedOffset>,
}

pub(crate) struct IcsHttpSpec<'a> {
    pub etag: &'a str,
    pub last_modified: DateTime<Utc>,
    pub content_disposition: &'a str,
    pub cache_control: &'a str,
    pub vary: Option<&'a str>,
}

fn insert_header(headers: &mut HeaderMap, name: header::HeaderName, value: &str) -> Result<()> {
    let header_value = HeaderValue::from_str(value)
        .map_err(|_| AppError::Internal("invalid calendar response header".to_string()))?;
    headers.insert(name, header_value);
    Ok(())
}

/// Shared RFC 5545 + conditional HTTP (`ETag` / `If-None-Match` -> `304`) response builder.
pub(crate) fn render_ics_response(
    request_headers: &HeaderMap,
    spec: &IcsHttpSpec<'_>,
    ics_body: String,
) -> Result<Response> {
    let not_modified = request_headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|raw| if_none_match_matches(raw, spec.etag));

    let mut resp = if not_modified {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        (StatusCode::OK, ics_body).into_response()
    };

    let headers = resp.headers_mut();
    insert_header(headers, header::ETAG, spec.etag)?;
    insert_header(
        headers,
        header::LAST_MODIFIED,
        &format_http_date(spec.last_modified),
    )?;
    insert_header(headers, header::CACHE_CONTROL, spec.cache_control)?;
    insert_header(headers, header::X_CONTENT_TYPE_OPTIONS, "nosniff")?;
    if let Some(vary_val) = spec.vary {
        insert_header(headers, header::VARY, vary_val)?;
    }

    if !not_modified {
        insert_header(
            headers,
            header::CONTENT_TYPE,
            "text/calendar; charset=utf-8",
        )?;
        insert_header(
            headers,
            header::CONTENT_DISPOSITION,
            spec.content_disposition,
        )?;
    }

    Ok(resp)
}

fn recent_cancelled_condition(cancelled_cutoff: DateTime<FixedOffset>) -> Condition {
    Condition::all()
        .add(events::Column::Status.eq("cancelled"))
        .add(
            Condition::any()
                .add(events::Column::CancelledAt.gte(cancelled_cutoff))
                .add(
                    Condition::all()
                        .add(events::Column::CancelledAt.is_null())
                        .add(events::Column::UpdatedAt.gte(cancelled_cutoff)),
                ),
        )
}

fn unix_epoch_utc() -> DateTime<Utc> {
    Utc.timestamp_opt(0, 0).single().unwrap_or_else(Utc::now)
}

async fn load_volunteer_shifts_if_available<C: ConnectionTrait>(
    db: &C,
    user_id: i64,
    cancelled_cutoff: DateTime<FixedOffset>,
) -> std::result::Result<Vec<VolunteerShiftFeedEntry>, AppError> {
    let exists_stmt = Statement::from_string(
        DbBackend::Postgres,
        "SELECT (
           to_regclass('public.event_volunteer_assignments') IS NOT NULL
           AND to_regclass('public.event_volunteer_roles') IS NOT NULL
         ) AS exists",
    );
    let tables_exist = TableExistsRow::find_by_statement(exists_stmt)
        .one(db)
        .await?
        .is_some_and(|r| r.exists);
    if !tables_exist {
        return Ok(Vec::new());
    }

    let stmt = Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT
           a.pid AS assignment_pid,
           e.pid AS event_pid,
           e.title AS event_title,
           e.starts_at AS event_starts_at,
           e.ends_at AS event_ends_at,
           e.status AS event_status,
           e.location_type AS event_location_type,
           e.venue_name AS event_venue_name,
           e.venue_address AS event_venue_address,
           r.title AS role_title,
           a.briefing_note AS review_note,
           GREATEST(a.updated_at, e.updated_at, r.updated_at) AS updated_at
         FROM event_volunteer_assignments a
         INNER JOIN event_volunteer_roles r ON r.id = a.role_id
         INNER JOIN events e ON e.id = a.event_id
         WHERE a.user_id = $1::bigint
           AND a.status IN ('approved', 'completed')
           AND r.status <> 'archived'
           AND (
             e.status IN ('published', 'completed')
             OR (e.status = 'cancelled' AND COALESCE(e.cancelled_at, e.updated_at) >= $2)
           )
         ORDER BY e.starts_at ASC, a.id ASC
         LIMIT 200",
        vec![user_id.into(), cancelled_cutoff.into()],
    );
    let rows = VolunteerShiftRow::find_by_statement(stmt).all(db).await?;
    Ok(rows
        .into_iter()
        .map(|row| VolunteerShiftFeedEntry {
            assignment_pid: row.assignment_pid,
            event_pid: row.event_pid,
            event_title: row.event_title,
            event_starts_at: row.event_starts_at,
            event_ends_at: row.event_ends_at,
            event_status: row.event_status,
            event_location_type: row.event_location_type,
            event_venue_name: row.event_venue_name,
            event_venue_address: row.event_venue_address,
            role_title: row.role_title,
            review_note: row.review_note,
            updated_at: row.updated_at,
        })
        .collect())
}

/// `GET /api/v1/events/feed.ics`: public directory calendar feed
/// (includes recently cancelled events with `STATUS:CANCELLED`; never leaks `online_url` or drafts).
#[debug_handler]
async fn public_feed(
    State(ctx): State<AppContext>,
    ip: RemoteIP,
    headers: HeaderMap,
    Query(query): Query<PublicCalendarFeedQuery>,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_ip_scope(&ctx, ip, RateLimitScope::PublicCalendarFeedIp).await?
    {
        return Ok(resp);
    }
    validate_reminder_minutes(query.alarm)?;

    let settings = AppSettings::get(&ctx)?;
    let now = Utc::now().fixed_offset();
    let active_cutoff = now - chrono::Duration::days(30);
    let cancelled_cutoff =
        now - chrono::Duration::days(settings.calendar_feeds.cancelled_retention_days);

    let mut q = events::Entity::find().filter(
        Condition::any()
            .add(
                Condition::all()
                    .add(events::Column::Status.is_in(["published", "completed"]))
                    .add(events::Column::EndsAt.gte(active_cutoff)),
            )
            .add(recent_cancelled_condition(cancelled_cutoff)),
    );

    let mut calendar_title = "FCAJ Da Nang Community Events".to_string();
    let mut empty_series = false;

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
            empty_series = true;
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

    let event_rows = if empty_series {
        Vec::new()
    } else {
        q.order_by_asc(events::Column::StartsAt)
            .limit(200)
            .all(&ctx.db)
            .await?
    };

    let entries: Vec<EventFeedEntry<'_>> = event_rows
        .iter()
        .map(|ev| EventFeedEntry {
            event: ev,
            include_online_url: false,
        })
        .collect();

    let ics = build_events_feed_ics_with_options(
        &CalendarFeedOptions {
            calendar_name: &calendar_title,
            frontend_url: &settings.frontend_url,
            mail_domain: &settings.mail.domain,
            organizer_email: Some(&settings.mail.from),
            refresh_interval_minutes: settings.calendar_feeds.refresh_interval_minutes,
            reminder_minutes: query.alarm,
        },
        &entries,
        &[],
    )?;
    let etag = compute_ics_etag(&ics);
    let last_modified = event_rows
        .iter()
        .map(|ev| ev.updated_at)
        .max()
        .map_or_else(unix_epoch_utc, |dt| dt.with_timezone(&Utc));
    let cache_header = format!(
        "public, max-age={}",
        settings.calendar_feeds.cache_ttl_seconds
    );

    render_ics_response(
        &headers,
        &IcsHttpSpec {
            etag: &etag,
            last_modified,
            content_disposition: "inline; filename=\"fcaj-events.ics\"",
            cache_control: &cache_header,
            vary: None,
        },
        ics,
    )
}

/// `GET /api/v1/calendar/me/{token}.ics`: personal calendar feed authenticated solely by secret URL token.
#[debug_handler]
async fn personal_feed(
    State(ctx): State<AppContext>,
    ip: RemoteIP,
    headers: HeaderMap,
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

    let settings = AppSettings::get(&ctx)?;
    let now = Utc::now().fixed_offset();
    let cancelled_cutoff =
        now - chrono::Duration::days(settings.calendar_feeds.cancelled_retention_days);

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
            .filter(
                Condition::any()
                    .add(events::Column::Status.is_in(["published", "completed"]))
                    .add(recent_cancelled_condition(cancelled_cutoff)),
            )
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

    let volunteer_shifts = if feed.include_volunteer_shifts {
        load_volunteer_shifts_if_available(&ctx.db, user.id, cancelled_cutoff).await?
    } else {
        Vec::new()
    };

    let cal_name = format!("{} - My FCAJ Events", user.name);
    let ics = build_events_feed_ics_with_options(
        &CalendarFeedOptions {
            calendar_name: &cal_name,
            frontend_url: &settings.frontend_url,
            mail_domain: &settings.mail.domain,
            organizer_email: Some(&settings.mail.from),
            refresh_interval_minutes: settings.calendar_feeds.refresh_interval_minutes,
            reminder_minutes: feed.reminder_minutes,
        },
        &entries,
        &volunteer_shifts,
    )?;
    let etag = compute_ics_etag(&ics);

    let mut latest = feed.rotated_at;
    for ev in &event_rows {
        if ev.updated_at > latest {
            latest = ev.updated_at;
        }
    }
    for shift in &volunteer_shifts {
        if shift.updated_at > latest {
            latest = shift.updated_at;
        }
    }

    render_ics_response(
        &headers,
        &IcsHttpSpec {
            etag: &etag,
            last_modified: latest.with_timezone(&Utc),
            content_disposition: "inline; filename=\"my-fcaj-events.ics\"",
            cache_control: "private, no-cache",
            vary: None,
        },
        ics,
    )
}

/// `GET /api/v1/me/calendar-feed`: retrieve metadata about user's personal calendar feed.
#[debug_handler]
async fn show_me(State(ctx): State<AppContext>, current: CurrentUser) -> Result<Response> {
    let settings = AppSettings::get(&ctx)?;
    let row = user_calendar_feeds::Model::find_by_user_id(&ctx.db, current.actor.id).await?;
    let view = MyCalendarFeedView::from_row(&settings.frontend_url, row.as_ref(), None);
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

    let view = MyCalendarFeedView::from_row(
        &settings.frontend_url,
        Some(&saved),
        Some(format!("{frontend}/api/v1/calendar/me/{raw_token}.ics")),
    );
    format::render()
        .header("Cache-Control", "no-store")
        .json(view)
}

/// `DELETE /api/v1/me/calendar-feed`: soft-revoke the caller's personal calendar feed token.
#[debug_handler]
async fn revoke_me(State(ctx): State<AppContext>, current: CurrentUser) -> Result<Response> {
    let settings = AppSettings::get(&ctx)?;
    let tx = begin_locking_tx(&ctx.db).await?;
    let row = user_calendar_feeds::Model::revoke_in_tx(&tx, current.actor.id).await?;
    tx.commit().await?;

    let view = MyCalendarFeedView::from_row(&settings.frontend_url, row.as_ref(), None);
    format::render()
        .header("Cache-Control", "no-store")
        .json(view)
}

/// `PATCH /api/v1/me/calendar-feed`: update caller's personal feed preferences.
#[debug_handler]
async fn update_me_preferences(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    ValidJson(payload): ValidJson<UpdateCalendarFeedPreferencesRequest>,
) -> Result<Response> {
    validate_reminder_minutes(payload.reminder_minutes.flatten())?;

    let settings = AppSettings::get(&ctx)?;
    let tx = begin_locking_tx(&ctx.db).await?;
    let saved = user_calendar_feeds::Model::update_preferences_in_tx(
        &tx,
        current.actor.id,
        payload.include_volunteer_shifts,
        payload.reminder_minutes,
    )
    .await?;
    tx.commit().await?;

    let view = MyCalendarFeedView::from_row(&settings.frontend_url, Some(&saved), None);
    format::render()
        .header("Cache-Control", "no-store")
        .json(view)
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1")
        .add("/events/feed.ics", get(public_feed))
        .add("/calendar/me/{token}", get(personal_feed))
        .add(
            "/me/calendar-feed",
            get(show_me).patch(update_me_preferences).delete(revoke_me),
        )
        .add("/me/calendar-feed/rotate", post(rotate_me))
}
