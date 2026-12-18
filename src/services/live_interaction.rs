//! Live reaction streams & ephemeral PostgreSQL presence service (`Finding 42`).

use std::time::Duration;

use chrono::Utc;
use loco_rs::app::AppContext;
use sea_orm::EntityTrait;
use uuid::Uuid;

use crate::{
    authz::{AccountStatus, Actor, Role},
    errors::AppError,
    models::{
        _entities::users,
        event_presence,
        event_reactions::{self, validate_reaction_kind, REACTION_KINDS},
        events::{self, EventStatus},
    },
    services::realtime::{self, EventAudience, RealtimeModule},
    settings::AppSettings,
    views::{
        common::rfc3339,
        live_interaction::{
            EventPresenceSummaryView, EventReactionsSummaryView, ReactionKindCountView,
            RecentReactionItemView,
        },
    },
};

const DEFAULT_REACTION_WINDOW_SECS: i64 = 3_600;
const RECENT_REACTIONS_LIMIT: i64 = 20;

/// New reactions and presence heartbeats need the organizer switch and the live window
/// (check-in opening to the end). Existing rows stay; turning the switch back on reuses them.
fn ensure_live_engagement_open(event: &events::Model) -> Result<(), AppError> {
    match event.status_enum()? {
        EventStatus::Draft => return Err(AppError::NotFound),
        EventStatus::Cancelled => {
            return Err(AppError::EventNotOpenForRegistration {
                reason: "cancelled",
            })
        }
        EventStatus::Completed => return Err(AppError::LiveInteractionClosed { reason: "ended" }),
        EventStatus::Published => {}
    }
    if !event.live_engagement_enabled {
        return Err(AppError::LiveEngagementDisabled);
    }
    event.ensure_live_interaction_open(Utc::now())
}

async fn load_non_draft_or_admin_event(
    ctx: &AppContext,
    viewer: Option<&Actor>,
    event_pid_raw: &str,
) -> Result<events::Model, AppError> {
    let pid = Uuid::parse_str(event_pid_raw.trim()).map_err(|_| AppError::NotFound)?;
    let event = events::Model::find_by_pid(&ctx.db, pid)
        .await?
        .ok_or(AppError::NotFound)?;
    if event.status_enum()? == EventStatus::Draft
        && viewer.is_none_or(|a| a.role != Role::Admin || a.status != AccountStatus::Active)
    {
        return Err(AppError::NotFound);
    }
    Ok(event)
}

pub async fn get_reactions(
    ctx: &AppContext,
    viewer: Option<&Actor>,
    event_pid_raw: &str,
    window_minutes_opt: Option<i64>,
) -> Result<EventReactionsSummaryView, AppError> {
    let event = load_non_draft_or_admin_event(ctx, viewer, event_pid_raw).await?;
    let window_secs = window_minutes_opt.unwrap_or(60).clamp(1, 1_440) * 60;
    let count_rows =
        event_reactions::Model::counts_for_event(&ctx.db, event.id, window_secs).await?;
    let recent_rows = event_reactions::Model::recent_for_event(
        &ctx.db,
        event.id,
        window_secs,
        RECENT_REACTIONS_LIMIT,
    )
    .await?;

    let mut total_count = 0i64;
    let counts = REACTION_KINDS
        .into_iter()
        .map(|kind| {
            let c = count_rows
                .iter()
                .find(|r| r.reaction_kind == kind)
                .map_or(0, |r| r.total_count);
            total_count += c;
            ReactionKindCountView {
                reaction_kind: kind.to_string(),
                count: c,
            }
        })
        .collect();

    let recent = recent_rows
        .into_iter()
        .map(|r| RecentReactionItemView {
            id: r.pid,
            reaction_kind: r.reaction_kind,
            created_at: rfc3339(r.created_at),
        })
        .collect();

    Ok(EventReactionsSummaryView {
        window_seconds: window_secs,
        total_count,
        counts,
        recent,
    })
}

pub async fn post_reaction(
    ctx: &AppContext,
    actor: &Actor,
    event_pid_raw: &str,
    reaction_kind_raw: &str,
) -> Result<EventReactionsSummaryView, AppError> {
    match actor.status {
        AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
        AccountStatus::Suspended => return Err(AppError::AccountSuspended),
        AccountStatus::Active => {}
    }

    let kind = validate_reaction_kind(reaction_kind_raw)?;
    let pid = Uuid::parse_str(event_pid_raw.trim()).map_err(|_| AppError::NotFound)?;
    let event = events::Model::find_by_pid(&ctx.db, pid)
        .await?
        .ok_or(AppError::NotFound)?;
    ensure_live_engagement_open(&event)?;

    let user = users::Entity::find_by_id(actor.id)
        .one(&ctx.db)
        .await?
        .ok_or(AppError::Unauthorized)?;
    if user.email_verified_at.is_none() {
        return Err(AppError::EmailNotVerified);
    }

    event_reactions::Model::insert_reaction(&ctx.db, event.id, actor.id, kind).await?;
    realtime::publish_event_throttled(
        ctx,
        RealtimeModule::LiveQa,
        pid,
        format!("event:{pid}:live"),
        EventAudience::Public,
        Duration::from_secs(1),
    );
    get_reactions(
        ctx,
        Some(actor),
        event_pid_raw,
        Some(DEFAULT_REACTION_WINDOW_SECS / 60),
    )
    .await
}

pub async fn get_presence(
    ctx: &AppContext,
    viewer: Option<&Actor>,
    event_pid_raw: &str,
) -> Result<EventPresenceSummaryView, AppError> {
    let event = load_non_draft_or_admin_event(ctx, viewer, event_pid_raw).await?;
    let settings = AppSettings::get(ctx)?;
    let ttl = settings.live_interaction.presence_ttl_seconds;
    let row = event_presence::Model::summary_for_event(&ctx.db, event.id, ttl).await?;
    Ok(EventPresenceSummaryView {
        ttl_seconds: ttl,
        active_count: row.active_count,
        typing_count: row.typing_count,
        event_surface_count: row.event_surface_count,
        qa_surface_count: row.qa_surface_count,
        program_surface_count: row.program_surface_count,
    })
}

pub async fn heartbeat_presence(
    ctx: &AppContext,
    actor: &Actor,
    event_pid_raw: &str,
    surface_raw: Option<&str>,
    is_typing: bool,
) -> Result<EventPresenceSummaryView, AppError> {
    match actor.status {
        AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
        AccountStatus::Suspended => return Err(AppError::AccountSuspended),
        AccountStatus::Active => {}
    }
    let surface = event_presence::validate_surface(surface_raw)?;
    let pid = Uuid::parse_str(event_pid_raw.trim()).map_err(|_| AppError::NotFound)?;
    let event = events::Model::find_by_pid(&ctx.db, pid)
        .await?
        .ok_or(AppError::NotFound)?;
    ensure_live_engagement_open(&event)?;

    event_presence::Model::upsert_heartbeat(
        &ctx.db,
        event.id,
        actor.id,
        surface,
        is_typing && surface == "qa",
    )
    .await?;
    realtime::publish_event_throttled(
        ctx,
        RealtimeModule::LiveQa,
        pid,
        format!("event:{pid}:live"),
        EventAudience::Public,
        Duration::from_secs(1),
    );
    get_presence(ctx, Some(actor), event_pid_raw).await
}
