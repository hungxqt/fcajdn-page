use std::sync::Arc;

use chrono::Utc;
use loco_rs::app::AppContext;
use sea_orm::{ColumnTrait, EntityTrait, IntoActiveModel, QueryFilter, QuerySelect};
use uuid::Uuid;

use crate::{
    authz::{policies, AccountStatus, Actor, Role},
    errors::AppError,
    models::{
        _entities::users,
        admin_audit_logs::{AuditPayload, Model as AuditModel},
        attendee_applications::{Model as AppModel, NewAttendeeApplicationRow, MANUAL_ADD_REASON},
        event_participation_restrictions::{self, RestrictionSourceType},
        event_participations::{self, ParticipationType, RegistrationStatus},
        event_tickets,
        events::{self, capacity_warnings, EventStatus},
    },
    services::{
        analytics::CommunityImpactCache,
        begin_locking_tx,
        moderation::{self, ModerationAction, ModerationDomain},
        outbox, realtime,
    },
    settings::AppSettings,
};

/// Result of an explicit admin lift of a per-event self-service restriction.
#[derive(Debug, Clone)]
pub struct LiftRestrictionOutcome {
    pub restriction: event_participation_restrictions::Model,
    pub event: events::Model,
    pub target_user: users::Model,
    pub actor: users::Model,
    pub transitioned: bool,
}

use super::review::{load_reviewer_opt, AttendeeReviewOutcome};

pub async fn manual_add(
    ctx: &AppContext,
    admin: &Actor,
    event_pid: &str,
    user_pid: &str,
    note: Option<String>,
    confirm_over_limit: bool,
) -> Result<Uuid, AppError> {
    if admin.status != AccountStatus::Active {
        return Err(AppError::Forbidden);
    }
    let event_pid = Uuid::parse_str(event_pid).map_err(|_| AppError::NotFound)?;
    let user_pid = Uuid::parse_str(user_pid).map_err(|_| AppError::NotFound)?;
    let user = users::Entity::find()
        .filter(users::Column::Pid.eq(user_pid))
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;
    if user.id == admin.id {
        return Err(AppError::Forbidden);
    }
    let settings = AppSettings::get(ctx)?;
    let tx = begin_locking_tx(&ctx.db).await?;
    let event = events::Model::find_by_pid_for_update(&tx, event_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let rows = event_participations::Model::find_all_for_update(&tx, event.id, user.id).await?;
    let users_locked =
        crate::models::users::Model::find_by_ids_for_share(&tx, &[admin.id, user.id]).await?;
    let applicant = users_locked
        .iter()
        .find(|u| u.id == user.id)
        .cloned()
        .ok_or(AppError::NotFound)?;
    let fresh_admin = users_locked
        .iter()
        .find(|u| u.id == admin.id)
        .ok_or(AppError::Unauthorized)?;
    if fresh_admin.account_status()? != AccountStatus::Active {
        return Err(AppError::Forbidden);
    }
    if fresh_admin.role()? != crate::authz::Role::Admin {
        return Err(AppError::Forbidden);
    }
    if rows.iter().any(|r| {
        r.participation_type == ParticipationType::Speaker.as_str() && r.status == "approved"
    }) {
        return Err(AppError::AlreadySpeaker);
    }
    let attendee = rows.iter().find(|r| {
        r.participation_type == ParticipationType::Attendee.as_str()
            && r.status == RegistrationStatus::Registered.as_str()
    });
    if let Some(r) = attendee {
        return Err(AppError::AlreadyRegistered {
            registration_id: Some(r.pid),
        });
    }
    let prior_pending = rows.iter().find(|r| {
        r.participation_type == "attendee" && r.status == RegistrationStatus::Pending.as_str()
    });
    let participation_pid;
    let approved_existing_pending = prior_pending.is_some();
    if let Some(pending) = prior_pending {
        AppModel::find_by_participation_id_for_update(&tx, pending.id)
            .await?
            .ok_or_else(|| AppError::Internal("pending application missing".into()))?;
        participation_pid = pending.pid;
    } else {
        match event.status_enum()? {
            EventStatus::Published => (),
            _ => return Err(AppError::EventNotOpenForRegistration { reason: "closed" }),
        }
        if event.starts_at <= Utc::now().fixed_offset() {
            return Err(AppError::EventNotOpenForRegistration { reason: "started" });
        }
        if applicant.account_status()? != AccountStatus::Active {
            return Err(AppError::ApplicantNotActive);
        }
        let warnings = capacity_warnings(&event.capacity_counts(), 1, 0);
        if !warnings.is_empty() && !confirm_over_limit {
            return Err(AppError::ConfirmationRequired {
                warnings: warnings.codes(),
            });
        }
        let now = Utc::now().fixed_offset();
        let part = event_participations::Model::insert_attendee(
            &tx,
            event.id,
            applicant.id,
            RegistrationStatus::Pending,
            now,
        )
        .await?;
        participation_pid = part.pid;
        let app = AppModel::insert_application(
            &tx,
            NewAttendeeApplicationRow {
                participation_id: part.id,
                reason: MANUAL_ADD_REASON.to_string(),
                submitted_at: now,
            },
        )
        .await?;
        // Any old unannounced rejection is superseded by this admission.
        for old in rows.iter().filter(|r| {
            r.participation_type == "attendee" && r.status == RegistrationStatus::Rejected.as_str()
        }) {
            if let Some(old_app) =
                AppModel::find_by_participation_id_for_update(&tx, old.id).await?
            {
                if old_app.rejection_notified_at.is_none() {
                    old_app
                        .into_active_model()
                        .mark_rejection_notified(&tx, now)
                        .await?;
                }
            }
        }
        let _ = app;
    }
    let part = event_participations::Entity::find()
        .filter(event_participations::Column::Pid.eq(participation_pid))
        .one(&tx)
        .await?
        .ok_or(AppError::NotFound)?;
    let mut outbox_id = None;
    if part.status == RegistrationStatus::Pending.as_str() {
        // Use the regular approve transition, counter update, ticket creation and approval outbox.
        let outcome = super::review::approve_confirmed_in_tx_with_outbox(
            &tx,
            admin,
            &settings.registration,
            &participation_pid.to_string(),
            note,
            confirm_over_limit,
        )
        .await?;
        outbox_id = outcome.1;
    }
    AuditModel::record_in_tx(
        &tx,
        admin.id,
        participation_pid,
        AuditPayload::AttendeeManuallyAdded {
            event_pid,
            applicant_user_id: applicant.pid,
            approved_existing_pending,
            confirmed_over_limit: confirm_over_limit,
        },
    )
    .await?;
    tx.commit().await?;
    if let Some(id) = outbox_id {
        outbox::enqueue_after_commit(ctx, id).await;
    }
    if let Some(cache) = ctx.shared_store.get::<Arc<CommunityImpactCache>>() {
        cache.invalidate().await;
    }
    realtime::notify_registration_changed(ctx, event.pid, &[applicant.id], true, true);
    realtime::notify_audit_logged(ctx);
    if let Ok(Some(ev)) = events::Model::find_by_pid(&ctx.db, event.pid).await {
        if let Err(err) = crate::services::chatops::triggers::on_capacity_updated(ctx, &ev).await {
            tracing::warn!(
                event_pid = %event.pid,
                error = %err,
                "failed to evaluate ChatOps capacity threshold after manual attendee add"
            );
        }
    }
    Ok(participation_pid)
}

pub async fn revoke(
    ctx: &AppContext,
    admin: &Actor,
    registration_pid: &str,
    note: &str,
) -> Result<AttendeeReviewOutcome, AppError> {
    revoke_with_request_id(ctx, admin, registration_pid, note, None).await
}

/// Revoke an attendee registration (`pending` or `registered` -> `revoked`), recording a
/// per-(event, user) self-service participation restriction and full audit metadata.
pub async fn revoke_with_request_id(
    ctx: &AppContext,
    admin: &Actor,
    registration_pid: &str,
    note: &str,
    request_id: Option<String>,
) -> Result<AttendeeReviewOutcome, AppError> {
    revoke_with_expected_status_and_request_id(
        ctx,
        admin,
        registration_pid,
        note,
        None,
        request_id,
    )
    .await
}

/// [`revoke_with_request_id`] enforcing an optional expected participation status inside the transaction.
pub async fn revoke_with_expected_status_and_request_id(
    ctx: &AppContext,
    admin: &Actor,
    registration_pid: &str,
    note: &str,
    expected_status: Option<&str>,
    request_id: Option<String>,
) -> Result<AttendeeReviewOutcome, AppError> {
    if admin.status != AccountStatus::Active {
        return Err(AppError::Forbidden);
    }
    let pid = Uuid::parse_str(registration_pid).map_err(|_| AppError::NotFound)?;
    let pre = event_participations::Entity::find()
        .filter(event_participations::Column::Pid.eq(pid))
        .filter(event_participations::Column::ParticipationType.eq("attendee"))
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;
    let settings = AppSettings::get(ctx)?;
    let note = super::validation::normalize_required_review_note(note, &settings.registration)?;
    let tx = begin_locking_tx(&ctx.db).await?;
    let mut event = events::Entity::find_by_id(pre.event_id)
        .lock_exclusive()
        .one(&tx)
        .await?
        .ok_or(AppError::NotFound)?;
    let rows = event_participations::Model::find_all_for_update(&tx, event.id, pre.user_id).await?;
    let part = rows
        .iter()
        .find(|r| r.id == pre.id && r.participation_type == "attendee")
        .cloned()
        .ok_or(AppError::NotFound)?;
    let already_revoked = part.status == RegistrationStatus::Revoked.as_str();
    let application = AppModel::find_by_participation_id_for_update(&tx, part.id).await?;
    let users_locked =
        crate::models::users::Model::find_by_ids_for_share(&tx, &[admin.id, part.user_id]).await?;
    let admin_row = users_locked
        .iter()
        .find(|u| u.id == admin.id)
        .ok_or(AppError::Unauthorized)?;
    let fresh_actor = Actor {
        id: admin_row.id,
        pid: admin_row.pid,
        role: admin_row.role()?,
        status: admin_row.account_status()?,
    };
    if fresh_actor.status != AccountStatus::Active || fresh_actor.role != Role::Admin {
        return Err(AppError::Forbidden);
    }
    if admin_row.id == part.user_id {
        return Err(AppError::CannotReviewOwnSubmission);
    }
    if !policies::can_revoke_attendee_for_event(&fresh_actor, part.user_id) {
        return Err(AppError::Forbidden);
    }
    let applicant = users_locked
        .iter()
        .find(|u| u.id == part.user_id)
        .cloned()
        .ok_or(AppError::NotFound)?;

    if expected_status
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .is_some_and(|expected| part.status != expected)
    {
        return Err(AppError::InvalidStateTransition {
            from: part.status,
            to: "revoked".to_string(),
        });
    }

    if already_revoked {
        let reviewer = load_reviewer_opt(
            &tx,
            application.as_ref().and_then(|app| app.reviewed_by),
            admin_row,
        )
        .await?;
        tx.commit().await?;
        return Ok(AttendeeReviewOutcome {
            participation: part,
            application,
            event,
            applicant,
            reviewer,
            transitioned: false,
        });
    }
    let prev_status = part.registration_status_enum()?;
    if !ModerationAction::Revoke.allows_attendee_source(prev_status) {
        return Err(AppError::RegistrationNotActive {
            status: Some(part.status),
        });
    }

    let now = Utc::now();
    let now_fixed = now.fixed_offset();
    let was_registered = prev_status == RegistrationStatus::Registered;
    if was_registered {
        moderation::ensure_post_approval_moderation_allowed(
            &tx,
            &event,
            part.id,
            now,
            ModerationDomain::Attendee,
        )
        .await?;
    } else {
        moderation::ensure_event_published_for_moderation(&event, ModerationDomain::Attendee)?;
    }

    let app =
        application.ok_or_else(|| AppError::Internal("attendee application missing".into()))?;

    let updated_part =
        event_participations::Model::guarded_revoke_attendee(&tx, part.id, prev_status, &note, now)
            .await?;

    let ticket_invalidated = if was_registered {
        events::Model::drop_registered_count(&tx, event.id).await?;
        event.registered_count -= 1;
        event_tickets::Model::invalidate_for_participations_in_tx(
            &tx,
            &[updated_part.id],
            Some(admin.id),
            Some(&note),
            now_fixed,
        )
        .await?
            > 0
    } else {
        false
    };

    let app = app
        .into_active_model()
        .record_decision(
            &tx,
            admin.id,
            Some(note.clone()),
            prev_status.as_str(),
            now_fixed,
        )
        .await?;
    let application_id = app.id;
    let application = app
        .into_active_model()
        .mark_rejection_notified(&tx, now_fixed)
        .await?;

    event_participation_restrictions::Model::ensure_active_in_tx(
        &tx,
        event.id,
        updated_part.user_id,
        updated_part.id,
        RestrictionSourceType::Attendee,
        &note,
        admin.id,
        now_fixed,
    )
    .await?;

    let outbox_id = outbox::insert_attendee_registration_revoked(&tx, application_id).await?;
    AuditModel::record_in_tx(
        &tx,
        admin.id,
        pid,
        AuditPayload::AttendeeRevoked {
            event_pid: event.pid,
            registration_id: pid,
            applicant_user_id: applicant.pid,
            previous_status: prev_status.as_str(),
            reason: note,
            ticket_invalidated,
            request_id,
        },
    )
    .await?;
    tx.commit().await?;
    if let Some(id) = outbox_id {
        outbox::enqueue_after_commit(ctx, id).await;
    }
    let seat_released = prev_status == RegistrationStatus::Registered;
    if seat_released {
        if let Some(cache) = ctx.shared_store.get::<Arc<CommunityImpactCache>>() {
            cache.invalidate().await;
        }
    }
    realtime::notify_registration_changed(ctx, event.pid, &[applicant.id], seat_released, true);
    realtime::notify_audit_logged(ctx);
    if let Ok(Some(ev)) = events::Model::find_by_pid(&ctx.db, event.pid).await {
        if let Err(err) = crate::services::chatops::triggers::on_capacity_updated(ctx, &ev).await {
            tracing::warn!(
                event_pid = %event.pid,
                error = %err,
                "failed to evaluate ChatOps capacity threshold after attendee revocation"
            );
        }
    }
    Ok(AttendeeReviewOutcome {
        participation: updated_part,
        application: Some(application),
        event,
        applicant,
        reviewer: Some(admin_row.clone()),
        transitioned: true,
    })
}

/// Explicitly lift an active per-(event, user) self-service revocation restriction (`RequireAdmin`).
/// Preserves historical `revoked` participations while allowing future self-service applications
/// under the event's normal rules.
pub async fn lift_participation_restriction(
    ctx: &AppContext,
    admin: &Actor,
    event_pid_raw: &str,
    user_pid_raw: &str,
    reason: &str,
    request_id: Option<String>,
) -> Result<LiftRestrictionOutcome, AppError> {
    if !policies::can_lift_participation_restriction(admin.role, admin.status) {
        return Err(AppError::Forbidden);
    }
    let event_pid = Uuid::parse_str(event_pid_raw.trim()).map_err(|_| AppError::NotFound)?;
    let user_pid = Uuid::parse_str(user_pid_raw.trim()).map_err(|_| AppError::NotFound)?;
    let cleaned_reason = moderation::normalize_required_note(
        reason,
        moderation::MODERATION_NOTE_MAX_LENGTH,
        "reason",
    )?;

    let target_pre = users::Entity::find()
        .filter(users::Column::Pid.eq(user_pid))
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let event = events::Model::find_by_pid_for_update(&tx, event_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    if event.status_enum()? == EventStatus::Draft {
        return Err(AppError::NotFound);
    }

    let users_locked =
        crate::models::users::Model::find_by_ids_for_share(&tx, &[admin.id, target_pre.id]).await?;
    let admin_row = users_locked
        .iter()
        .find(|u| u.id == admin.id)
        .cloned()
        .ok_or(AppError::Unauthorized)?;
    let target_user = users_locked
        .iter()
        .find(|u| u.id == target_pre.id)
        .cloned()
        .ok_or(AppError::NotFound)?;

    if !policies::can_lift_participation_restriction(admin_row.role()?, admin_row.account_status()?)
        || admin_row.id == target_user.id
    {
        return Err(AppError::Forbidden);
    }

    let now_fixed = Utc::now().fixed_offset();
    if let Some(lifted) = event_participation_restrictions::Model::lift_active_in_tx(
        &tx,
        event.id,
        target_user.id,
        admin_row.id,
        &cleaned_reason,
        now_fixed,
    )
    .await?
    {
        AuditModel::record_in_tx(
            &tx,
            admin_row.id,
            event.pid,
            AuditPayload::ParticipationRestrictionLifted {
                restriction_id: lifted.pid,
                target_user_id: target_user.pid,
                reason: cleaned_reason,
                request_id,
            },
        )
        .await?;
        tx.commit().await?;
        realtime::notify_registration_changed(ctx, event.pid, &[target_user.id], false, false);
        realtime::notify_audit_logged(ctx);
        return Ok(LiftRestrictionOutcome {
            restriction: lifted,
            event,
            target_user,
            actor: admin_row,
            transitioned: true,
        });
    }

    if let Some(existing) = event_participation_restrictions::Model::find_latest_for_event_user(
        &tx,
        event.id,
        target_user.id,
    )
    .await?
    {
        tx.commit().await?;
        realtime::notify_registration_changed(ctx, event.pid, &[target_user.id], false, false);
        realtime::notify_audit_logged(ctx);
        return Ok(LiftRestrictionOutcome {
            restriction: existing,
            event,
            target_user,
            actor: admin_row,
            transitioned: false,
        });
    }

    Err(AppError::InvalidStateTransition {
        from: "none".to_string(),
        to: "lifted".to_string(),
    })
}
