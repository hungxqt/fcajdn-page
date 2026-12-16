//! Finalize the attendee selection and release deferred rejection notifications.

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use chrono::Utc;
use loco_rs::app::AppContext;
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ColumnTrait, ConnectionTrait, DbBackend, EntityTrait,
    FromQueryResult, IntoActiveModel, QueryFilter, QueryOrder, QuerySelect, Statement,
};
use serde::Serialize;

use crate::{
    authz::{policies, Actor},
    errors::AppError,
    models::{
        _entities::users,
        admin_audit_logs::{AuditPayload, Model as AdminAuditModel},
        attendee_applications,
        email_notifications::ApplicationDecision,
        event_participations,
        events::{self, EventStatus},
    },
    services::{analytics::CommunityImpactCache, begin_locking_tx, outbox, realtime},
};

#[derive(Debug, Serialize)]
pub struct FinalizePreview {
    pub pending_count: i64,
    pub unnotified_rejected_count: i64,
    pub already_finalized: bool,
}

#[derive(Debug, Serialize)]
pub struct FinalizeResult {
    pub rejected_count: i64,
    pub notified_count: i64,
    pub already_finalized: bool,
}

fn stmt(sql: &str, values: Vec<sea_orm::Value>) -> Statement {
    Statement::from_sql_and_values(DbBackend::Postgres, sql, values)
}

async fn counts<C: ConnectionTrait>(db: &C, event_id: i64) -> Result<(i64, i64), AppError> {
    let row = db
        .query_one_raw(stmt(
            "SELECT count(*) FILTER (WHERE p.status = 'pending') AS pending_count, \
                count(*) FILTER (WHERE p.status = 'rejected' AND a.rejection_notified_at IS NULL \
                  AND NOT EXISTS (SELECT 1 FROM event_participations live \
                    WHERE live.event_id = p.event_id AND live.user_id = p.user_id \
                      AND live.participation_type = 'attendee' AND live.status = 'registered')) \
                  AS unnotified_rejected_count \
           FROM event_participations p JOIN attendee_applications a ON a.participation_id = p.id \
          WHERE p.event_id = $1::bigint AND p.participation_type = 'attendee'",
            vec![event_id.into()],
        ))
        .await?
        .ok_or_else(|| AppError::Internal("finalize counts missing".into()))?;
    Ok((
        row.try_get("", "pending_count")?,
        row.try_get("", "unnotified_rejected_count")?,
    ))
}

pub async fn preview(
    ctx: &AppContext,
    actor: &Actor,
    event_pid: &str,
) -> Result<FinalizePreview, AppError> {
    let pid = event_pid.parse().map_err(|_| AppError::NotFound)?;
    let event = events::Model::find_by_pid(&ctx.db, pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let admin = users::Entity::find_by_id(actor.id)
        .one(&ctx.db)
        .await?
        .ok_or(AppError::Unauthorized)?;
    if !policies::can_manage_events(admin.role()?, admin.account_status()?) {
        return Err(AppError::Forbidden);
    }
    let (pending_count, unnotified_rejected_count) = counts(&ctx.db, event.id).await?;
    Ok(FinalizePreview {
        pending_count,
        unnotified_rejected_count,
        already_finalized: event.finalized_at.is_some(),
    })
}

pub async fn finalize(
    ctx: &AppContext,
    actor: &Actor,
    event_pid: &str,
    reject_all_pending: bool,
) -> Result<FinalizeResult, AppError> {
    let pid = event_pid.parse().map_err(|_| AppError::NotFound)?;
    let tx = begin_locking_tx(&ctx.db).await?;
    let event = events::Model::find_by_pid_for_update(&tx, pid)
        .await?
        .ok_or(AppError::NotFound)?;
    if event.status_enum()? != EventStatus::Published {
        return Err(AppError::InvalidStateTransition {
            from: event.status,
            to: "finalized".into(),
        });
    }
    // Every writer for attendee decisions takes the event lock first. Lock the complete
    // participation set in id order before touching applications or the Admin row.
    let parts = event_participations::Entity::find()
        .filter(event_participations::Column::EventId.eq(event.id))
        .order_by_asc(event_participations::Column::Id)
        .lock_exclusive()
        .all(&tx)
        .await?;
    let apps = attendee_applications::Model::find_by_statement(stmt(
        "SELECT a.* FROM attendee_applications a \
           JOIN event_participations p ON p.id = a.participation_id \
          WHERE p.event_id = $1::bigint ORDER BY a.id FOR UPDATE OF a",
        vec![event.id.into()],
    ))
    .all(&tx)
    .await?;
    let admin = users::Entity::find_by_id(actor.id)
        .lock_shared()
        .one(&tx)
        .await?
        .ok_or(AppError::Unauthorized)?;
    if !policies::can_manage_events(admin.role()?, admin.account_status()?) {
        return Err(AppError::Forbidden);
    }
    let now = Utc::now().fixed_offset();
    let already_finalized = event.finalized_at.is_some();
    let mut event_active = event.clone().into_active_model();
    event_active.registration_closes_at = Set(Some(
        event.registration_closes_at.map_or(now, |d| d.min(now)),
    ));
    event_active.speaker_application_closes_at = Set(match event.speaker_application_closes_at {
        Some(deadline) => Some(deadline.min(now)),
        None if event.speaker_applications_enabled => Some(now),
        None => None,
    });
    // A future opening date cannot remain after intake is closed: the DB requires opens < closes.
    if event.registration_opens_at.is_some_and(|d| d >= now) {
        event_active.registration_opens_at = Set(None);
    }
    if !already_finalized {
        event_active.finalized_at = Set(Some(now));
        event_active.finalized_by = Set(Some(actor.id));
    }
    event_active.updated_at = Set(now);
    event_active.update(&tx).await?;

    let mut rejected_count = 0_i64;
    let mut notified_count = 0_i64;
    let mut outbox_ids = Vec::new();
    let mut affected_user_ids = Vec::new();
    let apps_by_participation: HashMap<i64, &attendee_applications::Model> =
        apps.iter().map(|app| (app.participation_id, app)).collect();
    let registered_users: HashSet<i64> = parts
        .iter()
        .filter(|part| part.participation_type == "attendee" && part.status == "registered")
        .map(|part| part.user_id)
        .collect();
    for part in parts.iter().filter(|p| p.participation_type == "attendee") {
        let Some(app) = apps_by_participation.get(&part.id) else {
            if part.status == "pending" || part.status == "rejected" {
                return Err(AppError::Internal(format!(
                    "attendee participation {} has no application",
                    part.id
                )));
            }
            continue;
        };
        let newly_rejected = reject_all_pending && part.status == "pending";
        if newly_rejected {
            event_participations::Model::guarded_transition_attendee(
                &tx,
                part.id,
                event_participations::RegistrationStatus::Pending,
                event_participations::RegistrationStatus::Rejected,
                None,
                now,
            )
            .await?;
            let mut app_active = (**app).clone().into_active_model();
            app_active.reviewed_by = Set(Some(actor.id));
            app_active.reviewed_at = Set(Some(now));
            app_active.review_note = Set(Some("Rejected during event finalization".into()));
            app_active.updated_at = Set(now);
            app_active.update(&tx).await?;
            rejected_count += 1;
            affected_user_ids.push(part.user_id);
        }
        if (newly_rejected || part.status == "rejected") && app.rejection_notified_at.is_none() {
            // A later manual admission supersedes an old rejection.
            if registered_users.contains(&part.user_id) {
                continue;
            }
            affected_user_ids.push(part.user_id);
            (**app)
                .clone()
                .into_active_model()
                .mark_rejection_notified(&tx, now)
                .await?;
            if let Some(id) = outbox::insert_attendee_application_reviewed(
                &tx,
                app.id,
                ApplicationDecision::Rejected,
            )
            .await?
            {
                outbox_ids.push(id);
            }
            notified_count += 1;
        }
    }
    AdminAuditModel::record_in_tx(
        &tx,
        actor.id,
        event.pid,
        AuditPayload::EventFinalized {
            reject_all_pending,
            rejected_count,
            notified_count,
        },
    )
    .await?;
    tx.commit().await?;
    for id in outbox_ids {
        outbox::enqueue_after_commit(ctx, id).await;
    }
    affected_user_ids.sort_unstable();
    affected_user_ids.dedup();
    if !already_finalized || rejected_count > 0 || notified_count > 0 {
        if rejected_count > 0 {
            if let Some(cache) = ctx.shared_store.get::<Arc<CommunityImpactCache>>() {
                cache.invalidate().await;
            }
        }
        realtime::notify_registration_changed(ctx, event.pid, &affected_user_ids, false, false);
        realtime::notify_audit_logged(ctx);
    }
    Ok(FinalizeResult {
        rejected_count,
        notified_count,
        already_finalized,
    })
}
