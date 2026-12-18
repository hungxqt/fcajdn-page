//! Co-speaker invitation workflow and multi-speaker authorization (`Finding 31`).
//!
//! Global lock order (`docs/SYSTEM_DESIGN.md`):
//! `events FOR UPDATE` -> `event_participations FOR UPDATE` -> `speaker_submissions FOR UPDATE/SHARE`
//! -> `speaker_submission_co_speakers FOR UPDATE` -> `users FOR SHARE` (`id ASC`).

use std::collections::HashMap;

use chrono::Utc;
use loco_rs::prelude::*;
use sea_orm::{
    ActiveValue::Set, ColumnTrait, EntityTrait, IntoActiveModel, QueryFilter, QueryOrder,
};
use uuid::Uuid;

use crate::{
    authz::{policies, AccountStatus, Actor, Role},
    errors::AppError,
    models::{
        _entities::{event_participations, events, speaker_submissions, users},
        event_participations::ParticipationType,
        event_tickets,
        events::EventStatus,
        outbox_events,
        speaker_submission_co_speakers::{
            self as co_model, MyCoSpeakerInvitationRow, MAX_CO_SPEAKERS_PER_SUBMISSION,
            STATUS_ACCEPTED, STATUS_DECLINED, STATUS_PENDING, STATUS_REVOKED,
        },
    },
    services::{
        begin_locking_tx, outbox,
        realtime::{self, ControlSignal},
    },
};

#[derive(Debug, Clone)]
pub struct SubmissionCoSpeakerRow {
    pub invite: co_model::Model,
    pub user: users::Model,
    pub invited_by: users::Model,
}

fn parse_pid(raw: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(raw.trim()).map_err(|_| AppError::NotFound)
}

/// Hydrate co-speaker rows for one submission cleanly.
async fn hydrate_submission_co_speakers<C: sea_orm::ConnectionTrait>(
    db: &C,
    rows: Vec<co_model::Model>,
) -> Result<Vec<SubmissionCoSpeakerRow>, AppError> {
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    let mut user_ids: Vec<i64> = Vec::with_capacity(rows.len() * 2);
    for r in &rows {
        user_ids.push(r.user_id);
        user_ids.push(r.invited_by);
    }
    user_ids.sort_unstable();
    user_ids.dedup();
    let user_map: HashMap<i64, users::Model> = users::Entity::find()
        .filter(users::Column::Id.is_in(user_ids))
        .all(db)
        .await?
        .into_iter()
        .map(|u| (u.id, u))
        .collect();

    let mut out = Vec::with_capacity(rows.len());
    for invite in rows {
        let user = user_map
            .get(&invite.user_id)
            .cloned()
            .ok_or_else(|| AppError::Internal("co-speaker user missing".into()))?;
        let invited_by = user_map
            .get(&invite.invited_by)
            .cloned()
            .ok_or_else(|| AppError::Internal("co-speaker inviter missing".into()))?;
        out.push(SubmissionCoSpeakerRow {
            invite,
            user,
            invited_by,
        });
    }
    Ok(out)
}

/// List co-speaker entries for a submission owned by `actor` (or inspected by an Admin / co-organizer).
pub async fn list_for_submission(
    ctx: &AppContext,
    actor: &Actor,
    submission_pid_raw: &str,
) -> Result<Vec<SubmissionCoSpeakerRow>, AppError> {
    match actor.status {
        AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
        AccountStatus::Suspended => return Err(AppError::AccountSuspended),
        AccountStatus::Active => {}
    }
    let pid = parse_pid(submission_pid_raw)?;
    let sub = speaker_submissions::Model::find_by_pid(&ctx.db, pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let part = event_participations::Entity::find_by_id(sub.participation_id)
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;
    let event = events::Entity::find_by_id(part.event_id)
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;
    let event_status = event.status_enum()?;

    if part.user_id != actor.id {
        if actor.role != Role::Admin && event_status == EventStatus::Draft {
            return Err(AppError::NotFound);
        }
        let staff_role = if actor.role == Role::Admin {
            None
        } else {
            let caller_row = users::Entity::find_by_id(actor.id)
                .one(&ctx.db)
                .await?
                .ok_or(AppError::Unauthorized)?;
            if caller_row.email_verified_at.is_none() {
                return Err(AppError::Forbidden);
            }
            let r = crate::models::event_staff_assignments::Model::verify_active_eligible_role(
                &ctx.db,
                event.id,
                actor.id,
                crate::authz::EventStaffRole::CoOrganizer,
            )
            .await?;
            if r.is_none() {
                return Err(AppError::NotFound);
            }
            r
        };
        if !policies::can_view_event_intake_questions(actor, true, staff_role) {
            return Err(AppError::NotFound);
        }
    }

    let rows = co_model::Model::list_for_submission(&ctx.db, sub.id).await?;
    hydrate_submission_co_speakers(&ctx.db, rows).await
}

/// Invite an active registered user as a co-speaker on the caller's submission.
pub async fn invite(
    ctx: &AppContext,
    actor: &Actor,
    submission_pid_raw: &str,
    email: &str,
) -> Result<SubmissionCoSpeakerRow, AppError> {
    match actor.status {
        AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
        AccountStatus::Suspended => return Err(AppError::AccountSuspended),
        AccountStatus::Active => {}
    }

    let email_clean = email.trim().to_ascii_lowercase();
    if email_clean.is_empty() || !email_clean.contains('@') {
        return Err(AppError::validation(
            "email",
            "invalid_email",
            "Enter a valid registered email address.",
        ));
    }

    let pid = parse_pid(submission_pid_raw)?;
    let sub_pre = speaker_submissions::Model::find_by_pid(&ctx.db, pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let part_pre = event_participations::Entity::find_by_id(sub_pre.participation_id)
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;
    if part_pre.user_id != actor.id {
        return Err(AppError::NotFound);
    }

    let target_pre = users::Entity::find()
        .filter(users::Column::Email.eq(&email_clean))
        .one(&ctx.db)
        .await?
        .ok_or_else(|| {
            AppError::validation(
                "email",
                "user_not_found",
                "No active registered account found for that email address.",
            )
        })?;
    if target_pre.id == actor.id {
        return Err(AppError::CoSpeakerConflict);
    }
    if target_pre.account_status()? != AccountStatus::Active {
        return Err(AppError::validation(
            "email",
            "user_not_found",
            "No active registered account found for that email address.",
        ));
    }

    let tx = begin_locking_tx(&ctx.db).await?;

    // 1. events FOR UPDATE
    let event = events::Entity::find_by_id(part_pre.event_id)
        .lock_exclusive()
        .one(&tx)
        .await?
        .ok_or(AppError::NotFound)?;

    // 2. event_participations FOR UPDATE (submission owner)
    let part = event_participations::Entity::find_by_id(part_pre.id)
        .lock_exclusive()
        .one(&tx)
        .await?
        .ok_or(AppError::NotFound)?;
    if part.user_id != actor.id || part.participation_type != ParticipationType::Speaker.as_str() {
        return Err(AppError::NotFound);
    }

    // 3. speaker_submissions FOR UPDATE
    let sub = speaker_submissions::Model::find_by_pid_for_update(&tx, pid)
        .await?
        .ok_or(AppError::NotFound)?;

    // 4. speaker_submission_co_speakers FOR UPDATE
    let existing = co_model::Model::find_for_submission_for_update(&tx, sub.id).await?;

    // 5. users FOR SHARE in ascending id order
    let mut uids = vec![actor.id, target_pre.id];
    uids.sort_unstable();
    uids.dedup();
    let locked_users = users::Model::find_by_ids_for_share(&tx, &uids).await?;
    let inviter = locked_users
        .iter()
        .find(|u| u.id == actor.id)
        .cloned()
        .ok_or(AppError::Unauthorized)?;
    let invitee = locked_users
        .iter()
        .find(|u| u.id == target_pre.id)
        .cloned()
        .ok_or(AppError::NotFound)?;

    if inviter.account_status()? != AccountStatus::Active {
        return Err(AppError::Forbidden);
    }
    if invitee.account_status()? != AccountStatus::Active {
        return Err(AppError::validation(
            "email",
            "user_not_found",
            "No active registered account found for that email address.",
        ));
    }

    match event.status_enum()? {
        EventStatus::Draft => return Err(AppError::NotFound),
        EventStatus::Cancelled => {
            return Err(AppError::EventNotOpenForSpeakerApplications {
                reason: "cancelled",
            })
        }
        EventStatus::Completed => {
            return Err(AppError::EventNotOpenForSpeakerApplications {
                reason: "completed",
            })
        }
        EventStatus::Published => {}
    }
    if Utc::now() >= event.starts_at {
        return Err(AppError::EventNotOpenForSpeakerApplications { reason: "started" });
    }

    if !matches!(
        part.status.as_str(),
        "pending" | "revision_requested" | "approved"
    ) {
        return Err(AppError::InvalidStateTransition {
            from: part.status,
            to: "invite_co_speaker".to_string(),
        });
    }

    if existing.iter().any(|r| {
        r.user_id == invitee.id && matches!(r.status.as_str(), STATUS_PENDING | STATUS_ACCEPTED)
    }) {
        return Err(AppError::CoSpeakerAlreadyInvited);
    }

    let active_count = existing
        .iter()
        .filter(|r| matches!(r.status.as_str(), STATUS_PENDING | STATUS_ACCEPTED))
        .count();
    if active_count >= MAX_CO_SPEAKERS_PER_SUBMISSION {
        return Err(AppError::CoSpeakerLimitReached {
            limit: MAX_CO_SPEAKERS_PER_SUBMISSION,
        });
    }

    let event_pid = event.pid;
    let part_user_id = part.user_id;
    let invitee_id = invitee.id;
    let now = Utc::now().fixed_offset();
    let active = co_model::ActiveModel {
        pid: Set(Uuid::new_v4()),
        submission_id: Set(sub.id),
        event_id: Set(event.id),
        user_id: Set(invitee.id),
        invited_by: Set(inviter.id),
        status: Set(STATUS_PENDING.to_string()),
        speaker_bio: Set(None),
        responded_at: Set(None),
        revoked_at: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    };
    let inserted = sea_orm::ActiveModelTrait::insert(active, &tx).await?;
    let outbox_id = outbox_events::insert_co_speaker_invited(&tx, inserted.id).await?;
    tx.commit().await?;

    if let Some(id) = outbox_id {
        outbox::enqueue_after_commit(ctx, id).await;
    }
    realtime::notify_submission_changed(ctx, event_pid, &[part_user_id, invitee_id], false, false);

    Ok(SubmissionCoSpeakerRow {
        invite: inserted,
        user: invitee,
        invited_by: inviter,
    })
}

/// Revoke a co-speaker invitation (by primary speaker owner before event ends).
pub async fn revoke(
    ctx: &AppContext,
    actor: &Actor,
    submission_pid_raw: &str,
    invite_pid_raw: &str,
) -> Result<(), AppError> {
    match actor.status {
        AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
        AccountStatus::Suspended => return Err(AppError::AccountSuspended),
        AccountStatus::Active => {}
    }

    let sub_pid = parse_pid(submission_pid_raw)?;
    let invite_pid = parse_pid(invite_pid_raw)?;

    let sub_pre = speaker_submissions::Model::find_by_pid(&ctx.db, sub_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let part_pre = event_participations::Entity::find_by_id(sub_pre.participation_id)
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;
    if part_pre.user_id != actor.id {
        return Err(AppError::NotFound);
    }

    let invite_pre = co_model::Model::find_by_pid(&ctx.db, invite_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    if invite_pre.submission_id != sub_pre.id {
        return Err(AppError::NotFound);
    }

    let tx = begin_locking_tx(&ctx.db).await?;

    let event = events::Entity::find_by_id(part_pre.event_id)
        .lock_exclusive()
        .one(&tx)
        .await?
        .ok_or(AppError::NotFound)?;
    if event.status_enum()? == EventStatus::Completed {
        return Err(AppError::EventNotOpenForSpeakerApplications {
            reason: "completed",
        });
    }

    let _locked_parts = crate::models::event_participations::Model::find_all_for_update(
        &tx,
        event.id,
        invite_pre.user_id,
    )
    .await?;

    let _sub = speaker_submissions::Model::find_by_pid_for_update(&tx, sub_pid)
        .await?
        .ok_or(AppError::NotFound)?;

    let invite = co_model::Model::find_by_pid_for_update(&tx, invite_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    if invite.submission_id != sub_pre.id {
        return Err(AppError::NotFound);
    }
    if invite.status == STATUS_REVOKED {
        tx.commit().await?;
        return Ok(());
    }
    if invite.status == STATUS_DECLINED {
        return Err(AppError::InvalidStateTransition {
            from: invite.status,
            to: STATUS_REVOKED.to_string(),
        });
    }

    let was_accepted = invite.status == STATUS_ACCEPTED;
    let now = Utc::now().fixed_offset();
    let mut am = invite.into_active_model();
    am.status = Set(STATUS_REVOKED.to_string());
    am.revoked_at = Set(Some(now));
    am.updated_at = Set(now);
    sea_orm::ActiveModelTrait::update(am, &tx).await?;

    if was_accepted
        && !co_model::Model::has_other_accepted_approved_for_event(
            &tx,
            event.id,
            invite_pre.user_id,
            sub_pre.id,
        )
        .await?
    {
        let closed = crate::models::event_participations::Model::close_co_speaker_in_tx(
            &tx,
            event.id,
            invite_pre.user_id,
            STATUS_REVOKED,
            now,
        )
        .await?;
        if !closed.is_empty() {
            crate::models::event_tickets::Model::invalidate_for_participations_in_tx(
                &tx, &closed, None, None, now,
            )
            .await?;
        }
    }

    tx.commit().await?;
    realtime::notify_submission_changed(
        ctx,
        event.pid,
        &[part_pre.user_id, invite_pre.user_id],
        was_accepted,
        false,
    );
    if was_accepted {
        realtime::publish_control(ctx, ControlSignal::RefreshPrincipal(invite_pre.user_id));
    }
    Ok(())
}

/// List co-speaker invitations addressed to `actor`.
pub async fn list_mine(
    ctx: &AppContext,
    actor: &Actor,
) -> Result<Vec<MyCoSpeakerInvitationRow>, AppError> {
    match actor.status {
        AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
        AccountStatus::Suspended => return Err(AppError::AccountSuspended),
        AccountStatus::Active => {}
    }
    Ok(co_model::Model::list_invitations_for_user(&ctx.db, actor.id).await?)
}

/// Accept a co-speaker invitation addressed to `actor`.
pub async fn accept(
    ctx: &AppContext,
    actor: &Actor,
    invite_pid_raw: &str,
    speaker_bio: Option<String>,
) -> Result<MyCoSpeakerInvitationRow, AppError> {
    match actor.status {
        AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
        AccountStatus::Suspended => return Err(AppError::AccountSuspended),
        AccountStatus::Active => {}
    }
    let clean_bio = speaker_bio
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    if clean_bio.as_ref().is_some_and(|b| b.chars().count() > 2000) {
        return Err(AppError::validation(
            "speaker_bio",
            "length",
            "Co-speaker bio must not exceed 2,000 characters.",
        ));
    }

    let invite_pid = parse_pid(invite_pid_raw)?;
    let invite_pre = co_model::Model::find_by_pid(&ctx.db, invite_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    if invite_pre.user_id != actor.id {
        return Err(AppError::NotFound);
    }

    let tx = begin_locking_tx(&ctx.db).await?;

    let event = events::Entity::find_by_id(invite_pre.event_id)
        .lock_exclusive()
        .one(&tx)
        .await?
        .ok_or(AppError::NotFound)?;
    let _actor_parts =
        crate::models::event_participations::Model::find_all_for_update(&tx, event.id, actor.id)
            .await?;

    let sub = speaker_submissions::Entity::find_by_id(invite_pre.submission_id)
        .lock_shared()
        .one(&tx)
        .await?
        .ok_or(AppError::NotFound)?;
    let primary_part = event_participations::Entity::find_by_id(sub.participation_id)
        .one(&tx)
        .await?
        .ok_or(AppError::NotFound)?;

    let invite = co_model::Model::find_by_pid_for_update(&tx, invite_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    if invite.user_id != actor.id {
        return Err(AppError::NotFound);
    }

    let actor_user = users::Entity::find_by_id(actor.id)
        .one(&tx)
        .await?
        .ok_or(AppError::Unauthorized)?;
    if actor_user.account_status()? != AccountStatus::Active {
        return Err(AppError::Forbidden);
    }

    if event.status_enum()? != EventStatus::Published {
        return Err(AppError::EventNotOpenForSpeakerApplications {
            reason: "not_published",
        });
    }
    if Utc::now() >= event.ends_at {
        return Err(AppError::EventNotOpenForSpeakerApplications { reason: "ended" });
    }
    if !matches!(
        primary_part.status.as_str(),
        "pending" | "revision_requested" | "approved"
    ) {
        return Err(AppError::InvalidStateTransition {
            from: primary_part.status,
            to: STATUS_ACCEPTED.to_string(),
        });
    }
    crate::services::moderation::ensure_no_active_restriction_for_self_service(
        &tx, event.id, actor.id,
    )
    .await?;

    if invite.status == STATUS_ACCEPTED {
        if primary_part.status == "approved" {
            let co_part =
                crate::models::event_participations::Model::ensure_approved_co_speaker_in_tx(
                    &tx,
                    event.id,
                    actor.id,
                    Utc::now().fixed_offset(),
                )
                .await?;
            event_tickets::Model::issue_in_tx(&tx, &co_part).await?;
        }
        tx.commit().await?;
        return find_hydrated_mine(&ctx.db, actor.id, invite_pid).await;
    }

    if invite.status != STATUS_PENDING {
        return Err(AppError::InvalidStateTransition {
            from: invite.status,
            to: STATUS_ACCEPTED.to_string(),
        });
    }

    let event_pid = event.pid;
    let primary_user_id = primary_part.user_id;
    let is_approved = primary_part.status == "approved";
    let now = Utc::now().fixed_offset();
    let mut am = invite.into_active_model();
    am.status = Set(STATUS_ACCEPTED.to_string());
    am.responded_at = Set(Some(now));
    if clean_bio.is_some() {
        am.speaker_bio = Set(clean_bio);
    }
    am.updated_at = Set(now);
    sea_orm::ActiveModelTrait::update(am, &tx).await?;

    if primary_part.status == "approved" {
        let co_part = crate::models::event_participations::Model::ensure_approved_co_speaker_in_tx(
            &tx, event.id, actor.id, now,
        )
        .await?;
        event_tickets::Model::issue_in_tx(&tx, &co_part).await?;
    }

    tx.commit().await?;
    realtime::notify_submission_changed(
        ctx,
        event_pid,
        &[primary_user_id, actor.id],
        is_approved,
        false,
    );
    if is_approved {
        realtime::publish_control(ctx, ControlSignal::RefreshPrincipal(actor.id));
    }
    find_hydrated_mine(&ctx.db, actor.id, invite_pid).await
}

/// Decline a co-speaker invitation addressed to `actor`.
pub async fn decline(
    ctx: &AppContext,
    actor: &Actor,
    invite_pid_raw: &str,
) -> Result<MyCoSpeakerInvitationRow, AppError> {
    match actor.status {
        AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
        AccountStatus::Suspended => return Err(AppError::AccountSuspended),
        AccountStatus::Active => {}
    }

    let invite_pid = parse_pid(invite_pid_raw)?;
    let invite_pre = co_model::Model::find_by_pid(&ctx.db, invite_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    if invite_pre.user_id != actor.id {
        return Err(AppError::NotFound);
    }

    let tx = begin_locking_tx(&ctx.db).await?;
    let event = events::Entity::find_by_id(invite_pre.event_id)
        .lock_exclusive()
        .one(&tx)
        .await?
        .ok_or(AppError::NotFound)?;
    let _actor_parts =
        crate::models::event_participations::Model::find_all_for_update(&tx, event.id, actor.id)
            .await?;

    let invite = co_model::Model::find_by_pid_for_update(&tx, invite_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    if invite.user_id != actor.id {
        return Err(AppError::NotFound);
    }

    if invite.status == STATUS_DECLINED {
        tx.commit().await?;
        return find_hydrated_mine(&ctx.db, actor.id, invite_pid).await;
    }
    if invite.status == STATUS_REVOKED {
        return Err(AppError::InvalidStateTransition {
            from: invite.status,
            to: STATUS_DECLINED.to_string(),
        });
    }
    if invite.status == STATUS_ACCEPTED && Utc::now() >= event.starts_at {
        return Err(AppError::WithdrawalWindowClosed);
    }

    let was_accepted = invite.status == STATUS_ACCEPTED;
    let now = Utc::now().fixed_offset();
    let sub_id = invite.submission_id;
    let primary_user_id = if let Some(sub_row) = speaker_submissions::Entity::find_by_id(sub_id)
        .one(&tx)
        .await?
    {
        event_participations::Entity::find_by_id(sub_row.participation_id)
            .one(&tx)
            .await?
            .map(|p| p.user_id)
    } else {
        None
    };
    let mut am = invite.into_active_model();
    am.status = Set(STATUS_DECLINED.to_string());
    am.responded_at = Set(Some(now));
    am.updated_at = Set(now);
    sea_orm::ActiveModelTrait::update(am, &tx).await?;

    if was_accepted
        && !co_model::Model::has_other_accepted_approved_for_event(&tx, event.id, actor.id, sub_id)
            .await?
    {
        let closed = crate::models::event_participations::Model::close_co_speaker_in_tx(
            &tx,
            event.id,
            actor.id,
            "withdrawn",
            now,
        )
        .await?;
        if !closed.is_empty() {
            crate::models::event_tickets::Model::invalidate_for_participations_in_tx(
                &tx, &closed, None, None, now,
            )
            .await?;
        }
    }

    tx.commit().await?;
    let mut notify_users = vec![actor.id];
    if let Some(uid) = primary_user_id {
        if uid != actor.id {
            notify_users.push(uid);
        }
    }
    realtime::notify_submission_changed(ctx, event.pid, &notify_users, was_accepted, false);
    if was_accepted {
        realtime::publish_control(ctx, ControlSignal::RefreshPrincipal(actor.id));
    }
    find_hydrated_mine(&ctx.db, actor.id, invite_pid).await
}

async fn find_hydrated_mine<C: sea_orm::ConnectionTrait>(
    db: &C,
    user_id: i64,
    invite_pid: Uuid,
) -> Result<MyCoSpeakerInvitationRow, AppError> {
    co_model::Model::list_invitations_for_user(db, user_id)
        .await?
        .into_iter()
        .find(|row| row.invite_pid == invite_pid)
        .ok_or(AppError::NotFound)
}

/// Ensure all accepted co-speakers for `submission_id` receive approved `co_speaker` participations
/// and durable tickets inside the submission approval transaction.
pub async fn activate_accepted_co_speakers_on_approval(
    tx: &sea_orm::DatabaseTransaction,
    event_id: i64,
    submission_id: i64,
    now: chrono::DateTime<chrono::FixedOffset>,
) -> Result<(), AppError> {
    let accepted = co_model::Entity::find()
        .filter(co_model::Column::SubmissionId.eq(submission_id))
        .filter(co_model::Column::Status.eq(STATUS_ACCEPTED))
        .order_by_asc(co_model::Column::Id)
        .lock_exclusive()
        .all(tx)
        .await?;

    for cs in accepted {
        let co_part = crate::models::event_participations::Model::ensure_approved_co_speaker_in_tx(
            tx, event_id, cs.user_id, now,
        )
        .await?;
        event_tickets::Model::issue_in_tx(tx, &co_part).await?;
    }
    Ok(())
}

/// Revoke all pending/accepted co-speakers for `submission_id` when the primary talk is revoked or
/// withdrawn, closing any `co_speaker/approved` participations that have no remaining accepted talks.
pub async fn revoke_co_speakers_for_closed_submission(
    tx: &sea_orm::DatabaseTransaction,
    event_id: i64,
    submission_id: i64,
    actor_user_id: Option<i64>,
    invalidation_reason: Option<&str>,
    now: chrono::DateTime<chrono::FixedOffset>,
) -> Result<u64, AppError> {
    let affected_users =
        co_model::Model::revoke_all_for_submission_in_tx(tx, submission_id, now).await?;
    let mut closed_participation_ids = Vec::new();
    for uid in affected_users {
        if !co_model::Model::has_other_accepted_approved_for_event(tx, event_id, uid, submission_id)
            .await?
        {
            let closed = crate::models::event_participations::Model::close_co_speaker_in_tx(
                tx,
                event_id,
                uid,
                STATUS_REVOKED,
                now,
            )
            .await?;
            closed_participation_ids.extend(closed);
        }
    }
    if closed_participation_ids.is_empty() {
        return Ok(0);
    }
    crate::models::event_tickets::Model::invalidate_for_participations_in_tx(
        tx,
        &closed_participation_ids,
        actor_user_id,
        invalidation_reason,
        now,
    )
    .await
}
