//! Gamified achievement badge evaluation & query service.

use loco_rs::app::AppContext;
use sea_orm::{ConnectionTrait, DbBackend, Statement};

use crate::{
    authz::{AccountStatus, Actor},
    errors::AppError,
    models::user_badges::{self, CatalogBadgeStatusRow},
};

/// Reconcile every eligible badge for `user_id` using idempotent `ON CONFLICT DO NOTHING` inserts.
pub async fn reconcile_user_badges<C: ConnectionTrait>(
    db: &C,
    user_id: i64,
    event_id_hint: Option<i64>,
) -> Result<(), AppError> {
    db.execute_raw(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "WITH stats AS (
           SELECT
             (SELECT COUNT(DISTINCT ci.event_id)
                FROM event_check_ins ci
               WHERE ci.user_id = $1::bigint) AS checkin_events,
             (SELECT MAX(ci.event_id)
                FROM event_check_ins ci
               WHERE ci.user_id = $1::bigint) AS last_checkin_event_id,
             (SELECT MAX(ep.event_id)
                FROM event_participations ep
               WHERE ep.user_id = $1::bigint
                 AND ep.participation_type = 'speaker'
                 AND ep.status = 'approved') AS last_speaker_event_id,
             COALESCE(
               (SELECT MAX(cs.event_id)
                  FROM speaker_submission_co_speakers cs
                 WHERE cs.user_id = $1::bigint
                   AND cs.status = 'accepted'),
               (SELECT MAX(ep.event_id)
                  FROM event_participations ep
                 WHERE ep.user_id = $1::bigint
                   AND ep.participation_type = 'co_speaker'
                   AND ep.status = 'approved')
             ) AS last_co_speaker_event_id,
             (SELECT MAX(q.event_id)
                FROM event_questions q
               WHERE q.author_user_id = $1::bigint
                 AND q.status IN ('open', 'answered')) AS last_qa_event_id,
             EXISTS (
               SELECT 1
                 FROM community_topic_requests tr
                WHERE tr.author_user_id = $1::bigint
                  AND tr.status <> 'withdrawn'
             ) AS has_topic_request,
             (
               SELECT count(DISTINCT eva.event_id)
                 FROM event_volunteer_assignments eva
                WHERE eva.user_id = $1::bigint
                  AND eva.status = 'completed'
             ) AS volunteer_events,
             (
               SELECT eva.event_id
                 FROM event_volunteer_assignments eva
                WHERE eva.user_id = $1::bigint
                  AND eva.status = 'completed'
                ORDER BY eva.confirmed_at ASC NULLS LAST, eva.id ASC
                LIMIT 1
             ) AS first_volunteer_event_id,
             (
               SELECT eva.event_id
                 FROM event_volunteer_assignments eva
                WHERE eva.user_id = $1::bigint
                  AND eva.status = 'completed'
                ORDER BY eva.confirmed_at DESC NULLS LAST, eva.id DESC
                LIMIT 1
             ) AS last_volunteer_event_id
         ),
         eligible AS (
           SELECT 'first-check-in'::text AS slug, COALESCE($2::bigint, stats.last_checkin_event_id) AS ev_id FROM stats WHERE stats.checkin_events >= 1
           UNION ALL
           SELECT 'regular-attendee'::text, COALESCE($2::bigint, stats.last_checkin_event_id) FROM stats WHERE stats.checkin_events >= 3
           UNION ALL
           SELECT 'first-talk'::text, COALESCE($2::bigint, stats.last_speaker_event_id) FROM stats WHERE stats.last_speaker_event_id IS NOT NULL
           UNION ALL
           SELECT 'co-speaker-collab'::text, COALESCE($2::bigint, stats.last_co_speaker_event_id) FROM stats WHERE stats.last_co_speaker_event_id IS NOT NULL
           UNION ALL
           SELECT 'qa-contributor'::text, COALESCE($2::bigint, stats.last_qa_event_id) FROM stats WHERE stats.last_qa_event_id IS NOT NULL
           UNION ALL
           SELECT 'topic-creator'::text, $2::bigint FROM stats WHERE stats.has_topic_request
           UNION ALL
           SELECT 'first-volunteer'::text, COALESCE($2::bigint, stats.first_volunteer_event_id) FROM stats WHERE stats.volunteer_events >= 1
           UNION ALL
           SELECT 'community-helper'::text, COALESCE($2::bigint, stats.last_volunteer_event_id) FROM stats WHERE stats.volunteer_events >= 3
         )
         INSERT INTO user_badges (pid, user_id, badge_id, event_id, awarded_at)
         SELECT gen_random_uuid(), $1::bigint, b.id, eligible.ev_id, now()
           FROM eligible
           JOIN badges b ON b.slug = eligible.slug
         ON CONFLICT (user_id, badge_id) DO NOTHING",
        vec![user_id.into(), event_id_hint.into()],
    ))
    .await?;
    Ok(())
}

/// Best-effort inline badge reconciliation (never fails the caller action).
pub async fn try_reconcile_best_effort<C: ConnectionTrait>(
    db: &C,
    user_id: i64,
    event_id_hint: Option<i64>,
) {
    if let Err(err) = reconcile_user_badges(db, user_id, event_id_hint).await {
        tracing::warn!(user_id, error = %err, "best-effort badge reconciliation failed");
    }
}

/// List catalog badges paired with the caller's earned status (`GET /api/v1/me/badges`).
pub async fn list_for_me(
    ctx: &AppContext,
    actor: &Actor,
) -> Result<Vec<CatalogBadgeStatusRow>, AppError> {
    match actor.status {
        AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
        AccountStatus::Suspended => return Err(AppError::AccountSuspended),
        AccountStatus::Active => {}
    }
    reconcile_user_badges(&ctx.db, actor.id, None).await?;
    Ok(user_badges::Model::catalog_status_for_user(&ctx.db, actor.id).await?)
}
