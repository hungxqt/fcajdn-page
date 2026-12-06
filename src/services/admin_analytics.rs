//! Organizer longitudinal & live event analytics compatibility facade (`Finding 33` + `Finding 45` + `P4-F05`).
//!
//! Cohort, domain, public impact, and CSV implementations now live under
//! `crate::services::analytics::*`.

use loco_rs::app::AppContext;
use sea_orm::{DbBackend, FromQueryResult, Statement};
use uuid::Uuid;

use crate::{
    authz::{policies, Actor},
    errors::AppError,
    models::{event_presence, event_reactions},
    services::analytics::{csv_export, organizer, round_pct, AdminAnalyticsQueryOptions},
    settings::AppSettings,
    views::admin_analytics::{
        AdminAnalyticsOverviewView, AdminLiveEventAnalyticsView, AdminLiveReactionCountView,
    },
};

pub async fn overview(
    ctx: &AppContext,
    actor: &Actor,
    months_opt: Option<i32>,
    series_pid: Option<Uuid>,
) -> Result<AdminAnalyticsOverviewView, AppError> {
    organizer::overview(ctx, actor, months_opt, series_pid).await
}

pub async fn overview_with_options(
    ctx: &AppContext,
    actor: &Actor,
    options: AdminAnalyticsQueryOptions,
) -> Result<AdminAnalyticsOverviewView, AppError> {
    organizer::overview_with_options(ctx, actor, options).await
}

pub async fn overview_csv(
    ctx: &AppContext,
    actor: &Actor,
    months_opt: Option<i32>,
    series_pid: Option<Uuid>,
) -> Result<String, AppError> {
    csv_export::overview_csv(ctx, actor, months_opt, series_pid).await
}

pub async fn overview_csv_with_options(
    ctx: &AppContext,
    actor: &Actor,
    options: AdminAnalyticsQueryOptions,
) -> Result<String, AppError> {
    csv_export::overview_csv_with_options(ctx, actor, options).await
}

/// Real-time live event analytics (`Finding 45`).
pub async fn live_event_analytics(
    ctx: &AppContext,
    actor: &Actor,
    event_pid_raw: &str,
) -> Result<AdminLiveEventAnalyticsView, AppError> {
    if !policies::can_manage_events(actor.role, actor.status) {
        return Err(AppError::Forbidden);
    }
    let event_pid = Uuid::parse_str(event_pid_raw.trim()).map_err(|_| AppError::NotFound)?;
    let event = crate::models::events::Model::find_by_pid(&ctx.db, event_pid)
        .await?
        .ok_or(AppError::NotFound)?;

    let settings = AppSettings::get(ctx)?;
    let presence = event_presence::Model::summary_for_event(
        &ctx.db,
        event.id,
        settings.live_interaction.presence_ttl_seconds,
    )
    .await?;

    #[derive(Debug, FromQueryResult)]
    struct LiveCounts {
        checked_in_count: i64,
        qa_total_count: i64,
        qa_open_count: i64,
        qa_answered_count: i64,
        open_polls_count: i64,
        total_polls_count: i64,
        unique_poll_voters_count: i64,
    }

    let counts = LiveCounts::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT
           (SELECT COUNT(*) FROM event_check_ins WHERE event_id = $1::bigint) AS checked_in_count,
           (SELECT COUNT(*) FROM event_questions WHERE event_id = $1::bigint) AS qa_total_count,
           (SELECT COUNT(*) FROM event_questions WHERE event_id = $1::bigint AND status = 'open') AS qa_open_count,
           (SELECT COUNT(*) FROM event_questions WHERE event_id = $1::bigint AND status = 'answered') AS qa_answered_count,
           (SELECT COUNT(*) FROM event_polls WHERE event_id = $1::bigint AND status = 'open') AS open_polls_count,
           (SELECT COUNT(*) FROM event_polls WHERE event_id = $1::bigint AND status <> 'archived') AS total_polls_count,
           (SELECT COUNT(DISTINCT user_id) FROM event_poll_vote_submissions WHERE event_id = $1::bigint) AS unique_poll_voters_count",
        vec![event.id.into()],
    ))
    .one(&ctx.db)
    .await?
    .unwrap_or(LiveCounts {
        checked_in_count: 0,
        qa_total_count: 0,
        qa_open_count: 0,
        qa_answered_count: 0,
        open_polls_count: 0,
        total_polls_count: 0,
        unique_poll_voters_count: 0,
    });

    let reaction_rows = event_reactions::Model::counts_for_event(&ctx.db, event.id, 3_600).await?;
    let mut reactions_total = 0i64;
    let reactions_by_kind = event_reactions::REACTION_KINDS
        .into_iter()
        .map(|kind| {
            let count = reaction_rows
                .iter()
                .find(|r| r.reaction_kind == kind)
                .map_or(0, |r| r.total_count);
            reactions_total += count;
            AdminLiveReactionCountView {
                reaction_kind: kind.to_string(),
                count,
            }
        })
        .collect();

    Ok(AdminLiveEventAnalyticsView {
        event_id: event.pid,
        event_title: event.title,
        status: event.status,
        registered_count: event.registered_count,
        capacity: event.capacity,
        checked_in_count: counts.checked_in_count,
        check_in_rate_pct: round_pct(counts.checked_in_count, i64::from(event.registered_count)),
        active_presence_count: presence.active_count,
        typing_count: presence.typing_count,
        qa_total_count: counts.qa_total_count,
        qa_open_count: counts.qa_open_count,
        qa_answered_count: counts.qa_answered_count,
        reactions_total,
        reactions_by_kind,
        open_polls_count: counts.open_polls_count,
        total_polls_count: counts.total_polls_count,
        unique_poll_voters_count: counts.unique_poll_voters_count,
    })
}
