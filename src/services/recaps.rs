//! Personalized post-event recap generator service (`Finding 46`).

use chrono::{DateTime, FixedOffset};
use loco_rs::{
    app::AppContext, controller::views::pagination::PagerMeta, model::query::PageResponse,
};
use sea_orm::{ColumnTrait, DbBackend, EntityTrait, FromQueryResult, QueryFilter, Statement};
use uuid::Uuid;

use crate::{
    authz::{AccountStatus, Actor},
    errors::AppError,
    extractors::listing::PageParams,
    models::{
        _entities::{event_check_ins, event_feedbacks, event_participations},
        events::{self, EventStatus},
        user_event_recaps as recap_model,
    },
    services::realtime::{self, EventAudience, RealtimeModule},
    views::{
        common::{rfc3339, ListResponse},
        recaps::{
            EventRecapSummary, MyEventRecapSummaryView, RecapBadgeItemView, RecapTalkItemView,
            UserEventRecapView,
        },
    },
};

fn build_view(
    recap: recap_model::Model,
    event_pid: Uuid,
    event_title: String,
) -> Result<UserEventRecapView, AppError> {
    let summary: EventRecapSummary = serde_json::from_value(recap.summary_json)
        .map_err(|e| AppError::Internal(e.to_string()))?;
    Ok(UserEventRecapView {
        id: recap.pid,
        event_id: event_pid,
        event_title,
        generated_at: rfc3339(recap.generated_at),
        summary,
    })
}

async fn resolve_completed_event_and_check_eligibility(
    ctx: &AppContext,
    actor: &Actor,
    event_pid_raw: &str,
) -> Result<events::Model, AppError> {
    match actor.status {
        AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
        AccountStatus::Suspended => return Err(AppError::AccountSuspended),
        AccountStatus::Active => {}
    }

    let pid = Uuid::parse_str(event_pid_raw.trim()).map_err(|_| AppError::NotFound)?;
    let event = events::Model::find_by_pid(&ctx.db, pid)
        .await?
        .ok_or(AppError::NotFound)?;

    match event.status_enum()? {
        EventStatus::Draft => return Err(AppError::NotFound),
        EventStatus::Completed => {}
        other => {
            return Err(AppError::EventNotCompleted {
                status: other.as_str().to_string(),
            })
        }
    }

    let has_confirmed_role = event_participations::Entity::find()
        .filter(event_participations::Column::EventId.eq(event.id))
        .filter(event_participations::Column::UserId.eq(actor.id))
        .all(&ctx.db)
        .await?
        .into_iter()
        .any(|p| {
            matches!(
                (p.participation_type.as_str(), p.status.as_str()),
                ("attendee", "registered") | ("speaker", "approved") | ("co_speaker", "approved")
            )
        });

    let has_checkin = event_check_ins::Entity::find()
        .filter(event_check_ins::Column::EventId.eq(event.id))
        .filter(event_check_ins::Column::UserId.eq(actor.id))
        .one(&ctx.db)
        .await?
        .is_some();

    if !has_confirmed_role && !has_checkin {
        return Err(AppError::RecapNotFound);
    }

    Ok(event)
}

pub async fn get_my_recap(
    ctx: &AppContext,
    actor: &Actor,
    event_pid_raw: &str,
) -> Result<UserEventRecapView, AppError> {
    let event = resolve_completed_event_and_check_eligibility(ctx, actor, event_pid_raw).await?;
    let row = recap_model::Model::find_for_event_user(&ctx.db, event.id, actor.id)
        .await?
        .ok_or(AppError::RecapNotFound)?;
    build_view(row, event.pid, event.title)
}

pub async fn generate_my_recap(
    ctx: &AppContext,
    actor: &Actor,
    event_pid_raw: &str,
) -> Result<UserEventRecapView, AppError> {
    let event = resolve_completed_event_and_check_eligibility(ctx, actor, event_pid_raw).await?;
    crate::services::badges::try_reconcile_best_effort(&ctx.db, actor.id, Some(event.id)).await;

    let parts = event_participations::Entity::find()
        .filter(event_participations::Column::EventId.eq(event.id))
        .filter(event_participations::Column::UserId.eq(actor.id))
        .all(&ctx.db)
        .await?;

    let is_speaker = parts
        .iter()
        .any(|p| p.participation_type == "speaker" && p.status == "approved");
    let is_co_speaker = parts
        .iter()
        .any(|p| p.participation_type == "co_speaker" && p.status == "approved");
    let is_attendee = parts
        .iter()
        .any(|p| p.participation_type == "attendee" && p.status == "registered");

    let role_summary = match (is_speaker, is_co_speaker, is_attendee) {
        (true, _, true) => "Speaker & Attendee",
        (true, _, false) => "Speaker",
        (false, true, true) => "Co-Speaker & Attendee",
        (false, true, false) => "Co-Speaker",
        _ => "Attendee",
    }
    .to_string();

    let checkin = event_check_ins::Entity::find()
        .filter(event_check_ins::Column::EventId.eq(event.id))
        .filter(event_check_ins::Column::UserId.eq(actor.id))
        .one(&ctx.db)
        .await?;

    let feedback_submitted = event_feedbacks::Entity::find()
        .filter(event_feedbacks::Column::EventId.eq(event.id))
        .filter(event_feedbacks::Column::UserId.eq(actor.id))
        .one(&ctx.db)
        .await?
        .is_some();

    #[derive(Debug, FromQueryResult)]
    struct TalkRow {
        pid: Uuid,
        topic_title: String,
        role: String,
    }

    let talks = TalkRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT ss.pid, ss.topic_title, 'speaker'::text AS role
           FROM speaker_submissions ss
           JOIN event_participations ep ON ep.id = ss.participation_id
          WHERE ep.event_id = $1::bigint
            AND ep.user_id = $2::bigint
            AND ep.participation_type = 'speaker'
            AND ep.status = 'approved'
         UNION ALL
         SELECT ss.pid, ss.topic_title, 'co_speaker'::text AS role
           FROM speaker_submission_co_speakers cs
           JOIN speaker_submissions ss ON ss.id = cs.submission_id
           JOIN event_participations ep ON ep.id = ss.participation_id
          WHERE cs.event_id = $1::bigint
            AND cs.user_id = $2::bigint
            AND cs.status = 'accepted'
            AND ep.status = 'approved'",
        vec![event.id.into(), actor.id.into()],
    ))
    .all(&ctx.db)
    .await?
    .into_iter()
    .map(|t| RecapTalkItemView {
        id: t.pid,
        topic_title: t.topic_title,
        role: t.role,
    })
    .collect();

    #[derive(Debug, FromQueryResult)]
    struct EventStatsRow {
        questions_asked: i64,
        total_sessions: i64,
        total_checked_in: i64,
        cert_code: Option<String>,
    }

    let stats = EventStatsRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT
           (SELECT COUNT(*) FROM event_questions WHERE event_id = $1::bigint AND author_user_id = $2::bigint) AS questions_asked,
           (SELECT COUNT(*)
              FROM speaker_submissions ss
              JOIN event_participations ep ON ep.id = ss.participation_id
             WHERE ep.event_id = $1::bigint
               AND ep.participation_type = 'speaker'
               AND ep.status = 'approved') AS total_sessions,
           (SELECT COUNT(*) FROM event_check_ins WHERE event_id = $1::bigint) AS total_checked_in,
           (SELECT certificate_code FROM event_certificates WHERE event_id = $1::bigint AND user_id = $2::bigint ORDER BY issued_at DESC, id DESC LIMIT 1) AS cert_code",
        vec![event.id.into(), actor.id.into()],
    ))
    .one(&ctx.db)
    .await?
    .unwrap_or(EventStatsRow {
        questions_asked: 0,
        total_sessions: 0,
        total_checked_in: 0,
        cert_code: None,
    });

    #[derive(Debug, FromQueryResult)]
    struct BadgeRow {
        slug: String,
        name: String,
        icon_key: String,
    }

    let badge_rows = BadgeRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT b.slug, b.name, b.icon_key
           FROM user_badges ub
           JOIN badges b ON b.id = ub.badge_id
          WHERE ub.user_id = $1::bigint
            AND (ub.event_id = $2::bigint OR ub.event_id IS NULL)
          ORDER BY ub.awarded_at DESC",
        vec![actor.id.into(), event.id.into()],
    ))
    .all(&ctx.db)
    .await?;

    let summary = EventRecapSummary {
        role_summary,
        checked_in: checkin.is_some(),
        checked_in_at: checkin.map(|c| rfc3339(c.checked_in_at)),
        feedback_submitted,
        certificate_code: stats.cert_code,
        questions_asked_count: stats.questions_asked,
        talks,
        badges_earned: badge_rows
            .into_iter()
            .map(|b| RecapBadgeItemView {
                slug: b.slug,
                name: b.name,
                icon_key: b.icon_key,
            })
            .collect(),
        total_event_sessions: stats.total_sessions,
        total_event_attendees_checked_in: stats.total_checked_in,
    };

    let summary_json =
        serde_json::to_value(&summary).map_err(|e| AppError::Internal(e.to_string()))?;
    let saved =
        recap_model::Model::upsert_snapshot(&ctx.db, event.id, actor.id, summary_json).await?;
    realtime::publish(
        ctx,
        RealtimeModule::AttendeeRegistration,
        "me:tickets",
        EventAudience::User(actor.id),
    );
    build_view(saved, event.pid, event.title)
}

/// Paginated owner-scoped list of generated post-event recaps (`GET /api/v1/me/recaps`),
/// excluding `draft` events and ordered by `events.starts_at DESC, user_event_recaps.id DESC`.
pub async fn list_my_recaps(
    ctx: &AppContext,
    actor: &Actor,
    page: PageParams,
) -> Result<ListResponse<MyEventRecapSummaryView>, AppError> {
    match actor.status {
        AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
        AccountStatus::Suspended => return Err(AppError::AccountSuspended),
        AccountStatus::Active => {}
    }

    #[derive(Debug, FromQueryResult)]
    struct CountRow {
        total: i64,
    }

    let total_row = CountRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT COUNT(*)::bigint AS total
           FROM user_event_recaps r
           JOIN events e ON e.id = r.event_id
          WHERE r.user_id = $1::bigint
            AND e.status <> 'draft'",
        vec![actor.id.into()],
    ))
    .one(&ctx.db)
    .await?;

    let total_items = total_row
        .and_then(|r| u64::try_from(r.total).ok())
        .unwrap_or(0);
    let total_pages = if total_items == 0 {
        0
    } else {
        total_items.div_ceil(page.page_size)
    };
    let offset_u64 = page.page.saturating_sub(1).saturating_mul(page.page_size);
    let limit_i64 = i64::try_from(page.page_size).unwrap_or(50);
    let offset_i64 = i64::try_from(offset_u64).unwrap_or(i64::MAX);

    if total_items == 0 || offset_u64 >= total_items {
        return Ok(ListResponse::from_page(
            PageResponse {
                page: Vec::<MyEventRecapSummaryView>::new(),
                meta: PagerMeta {
                    page: page.page,
                    page_size: page.page_size,
                    total_pages,
                    total_items,
                },
            },
            |v| v,
        ));
    }

    #[derive(Debug, FromQueryResult)]
    struct MyRecapRow {
        recap_pid: Uuid,
        generated_at: DateTime<FixedOffset>,
        summary_json: serde_json::Value,
        event_pid: Uuid,
        event_title: String,
        event_starts_at: DateTime<FixedOffset>,
        event_ends_at: DateTime<FixedOffset>,
        event_timezone: String,
    }

    let rows = MyRecapRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT r.pid AS recap_pid,
                r.generated_at,
                r.summary_json,
                e.pid AS event_pid,
                e.title AS event_title,
                e.starts_at AS event_starts_at,
                e.ends_at AS event_ends_at,
                e.timezone AS event_timezone
           FROM user_event_recaps r
           JOIN events e ON e.id = r.event_id
          WHERE r.user_id = $1::bigint
            AND e.status <> 'draft'
          ORDER BY e.starts_at DESC, r.id DESC
          LIMIT $2::bigint OFFSET $3::bigint",
        vec![actor.id.into(), limit_i64.into(), offset_i64.into()],
    ))
    .all(&ctx.db)
    .await?;

    let mut items = Vec::with_capacity(rows.len());
    for row in rows {
        let summary: EventRecapSummary = serde_json::from_value(row.summary_json)
            .map_err(|e| AppError::Internal(e.to_string()))?;
        items.push(MyEventRecapSummaryView {
            id: row.recap_pid,
            event_id: row.event_pid,
            event_title: row.event_title,
            event_starts_at: rfc3339(row.event_starts_at),
            event_ends_at: rfc3339(row.event_ends_at),
            event_timezone: row.event_timezone,
            generated_at: rfc3339(row.generated_at),
            summary,
        });
    }

    Ok(ListResponse::from_page(
        PageResponse {
            page: items,
            meta: PagerMeta {
                page: page.page,
                page_size: page.page_size,
                total_pages,
                total_items,
            },
        },
        |v| v,
    ))
}
