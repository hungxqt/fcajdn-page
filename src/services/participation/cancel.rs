//! Attendee withdrawal, registration cancellation (`API-20`), and deactivation cleanup (`API-95`).
//!
//! Curated model (plan 2.7): a person may cancel any time before the event starts; there is no
//! cancellation deadline. Cancelling never promotes anybody. A `pending` withdrawal leaves the
//! counters alone, a `registered` cancellation releases exactly one seat, and a masked rejection
//! (applicant still sees `pending`, `rejection_notified_at IS NULL`) can be withdrawn silently.

use std::{str::FromStr, sync::Arc};

use chrono::{DateTime, Utc};
use loco_rs::app::AppContext;
use sea_orm::{DatabaseTransaction, EntityTrait, IntoActiveModel, QuerySelect};

use crate::{
    authz::{policies, Actor},
    errors::AppError,
    models::{
        attendee_applications::Model as AttendeeAppModel,
        event_check_ins,
        event_participations::{self, CancelledBy, ParticipationType, RegistrationStatus},
        events::{self, EventStatus},
    },
    services::{analytics::CommunityImpactCache, begin_locking_tx, realtime},
};

use super::validation::{not_open_reason, parse_pid};

/// Maximum length of the optional cancellation reason (`ck_event_participations_cancel_reason`).
pub const CANCEL_REASON_MAX_LENGTH: usize = 500;

/// Normalise the optional cancellation reason: trimmed, empty becomes `None`.
///
/// # Errors
/// `validation_failed` on `reason` when it is longer than [`CANCEL_REASON_MAX_LENGTH`].
pub(crate) fn normalize_cancel_reason(raw: Option<&str>) -> Result<Option<String>, AppError> {
    let Some(trimmed) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    if trimmed.chars().count() > CANCEL_REASON_MAX_LENGTH {
        return Err(AppError::validation_with_params(
            "reason",
            "too_long",
            &format!(
                "The cancellation reason must not exceed {CANCEL_REASON_MAX_LENGTH} characters."
            ),
            serde_json::json!({ "max": CANCEL_REASON_MAX_LENGTH }),
        ));
    }
    Ok(Some(trimmed.to_string()))
}

/// Withdraw a `pending` attendee application (T4), cancel a `registered` registration (T5) or
/// silently withdraw a masked rejection inside an existing transaction (design 6.11.8, 8.7.2).
///
/// Returns `(participation, application, event, previous_status)` where `previous_status` is the
/// post-lock status observed before any transition (the real status, not the masked one).
pub async fn cancel_in_tx(
    tx: &DatabaseTransaction,
    actor: &Actor,
    owned: &event_participations::Model,
    reason: Option<String>,
) -> Result<
    (
        event_participations::Model,
        Option<AttendeeAppModel>,
        events::Model,
        String,
    ),
    AppError,
> {
    // 1. events FOR UPDATE
    let mut event = events::Entity::find_by_id(owned.event_id)
        .lock_exclusive()
        .one(tx)
        .await?
        .ok_or_else(|| AppError::Internal("registration without event".into()))?;

    // 2. event_participations FOR UPDATE
    let part = event_participations::Model::find_by_id_for_update(tx, owned.id)
        .await?
        .filter(|r| {
            policies::can_cancel_own_participation(actor.id, r.user_id)
                && r.participation_type == ParticipationType::Attendee.as_str()
        })
        .ok_or(AppError::NotFound)?;

    let prev_status = part.status.clone();

    // 3. attendee_applications FOR UPDATE
    let app = AttendeeAppModel::find_by_participation_id_for_update(tx, part.id).await?;

    // 4. Idempotent return if already cancelled
    if part.status == RegistrationStatus::Cancelled.as_str() {
        return Ok((part, app, event, prev_status));
    }

    // 5. Event status check
    let event_status = event.status_enum()?;
    match event_status {
        EventStatus::Draft => return Err(AppError::NotFound),
        EventStatus::Cancelled | EventStatus::Completed => {
            return Err(AppError::EventNotOpenForRegistration {
                reason: not_open_reason(event_status),
            });
        }
        EventStatus::Published => {}
    }

    // 6. Rejected and revoked applications are terminal admin decisions that cannot be withdrawn.
    if part.status == RegistrationStatus::Rejected.as_str()
        || part.status == RegistrationStatus::Revoked.as_str()
    {
        return Err(AppError::RegistrationNotActive {
            status: Some(part.status),
        });
    }

    let now_utc = Utc::now();
    if now_utc >= event.starts_at {
        return Err(match RegistrationStatus::from_str(&part.status)? {
            RegistrationStatus::Registered => AppError::CancellationWindowClosed,
            _ => AppError::WithdrawalWindowClosed,
        });
    }

    // 7. A checked-in attendee keeps the seat: cancelling would undercount the room (BUG-03).
    //    `events FOR UPDATE` above serializes this read with `event_check_ins::Model::admit`.
    if event_check_ins::Model::exists_for_event_user(tx, event.id, part.user_id).await? {
        return Err(AppError::AttendeeAlreadyCheckedIn);
    }

    let updated_part = cancel_attendee_after_locks_in_tx(
        tx,
        &mut event,
        part,
        app.as_ref(),
        CancelledBy::User,
        reason,
        now_utc,
    )
    .await?;

    Ok((updated_part, app, event, prev_status))
}

/// Move a locked, active-or-masked attendee row to `cancelled` and write the cancel log.
///
/// `registered` releases one seat; `pending` leaves the counters alone; a masked `rejected` row
/// is cancelled without a log of a real approval state and its rejection e-mail is suppressed.
/// Nobody is promoted.
async fn cancel_attendee_after_locks_in_tx(
    tx: &DatabaseTransaction,
    event: &mut events::Model,
    part: event_participations::Model,
    app: Option<&AttendeeAppModel>,
    cancelled_by: CancelledBy,
    reason: Option<String>,
    now_utc: DateTime<Utc>,
) -> Result<event_participations::Model, AppError> {
    let status = RegistrationStatus::from_str(&part.status)?;
    let updated = match status {
        RegistrationStatus::Pending => {
            event_participations::Model::guarded_cancel_attendee(
                tx,
                part.id,
                status,
                Some(RegistrationStatus::Pending),
                cancelled_by,
                reason,
                now_utc,
            )
            .await?
        }
        RegistrationStatus::Registered => {
            let updated = event_participations::Model::guarded_cancel_attendee(
                tx,
                part.id,
                RegistrationStatus::Registered,
                Some(RegistrationStatus::Registered),
                cancelled_by,
                reason,
                now_utc,
            )
            .await?;
            events::Model::drop_registered_count(tx, event.id).await?;
            event.registered_count -= 1;
            updated
        }
        RegistrationStatus::Rejected => {
            let updated = event_participations::Model::guarded_cancel_attendee(
                tx,
                part.id,
                RegistrationStatus::Rejected,
                None,
                cancelled_by,
                reason,
                now_utc,
            )
            .await?;
            if let Some(app) = app {
                app.clone()
                    .into_active_model()
                    .mark_rejection_notified(tx, now_utc.fixed_offset())
                    .await?;
            }
            updated
        }
        RegistrationStatus::Cancelled | RegistrationStatus::Revoked => {
            return Err(AppError::Internal(format!(
                "unexpected registration status after guard: {}",
                part.status
            )));
        }
    };
    Ok(updated)
}

/// Shared deactivation primitive for `identity::deactivate_account` (`API-95`).
/// Caller must already hold `events FOR UPDATE` and `part FOR UPDATE` on `event`.
/// The row is cancelled by the system (never counted by tracking) and the seat, if any, is
/// released; nobody is promoted.
pub(crate) async fn deactivate_attendee_participation_in_tx(
    tx: &DatabaseTransaction,
    event: &mut events::Model,
    part: event_participations::Model,
    now_utc: DateTime<Utc>,
) -> Result<(), AppError> {
    let app = AttendeeAppModel::find_by_participation_id_for_update(tx, part.id).await?;
    cancel_attendee_after_locks_in_tx(
        tx,
        event,
        part,
        app.as_ref(),
        CancelledBy::System,
        None,
        now_utc,
    )
    .await?;
    Ok(())
}

/// Withdraw/cancel the actor's own attendee application or registration (`API-20`), returning any linked application.
pub async fn cancel_with_reason(
    ctx: &AppContext,
    actor: &Actor,
    registration_pid: &str,
    reason: Option<&str>,
) -> Result<
    (
        event_participations::Model,
        Option<AttendeeAppModel>,
        events::Model,
    ),
    AppError,
> {
    let pid = parse_pid(registration_pid)?;
    let cleaned_reason = normalize_cancel_reason(reason)?;

    // Pre-read owner-scoped attendee record before acquiring locks
    let owned = event_participations::Model::find_own_attendee_by_pid(&ctx.db, pid, actor.id)
        .await?
        .filter(|r| policies::can_cancel_own_participation(actor.id, r.user_id))
        .ok_or(AppError::NotFound)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let (registration, application, event, prev_status) =
        cancel_in_tx(&tx, actor, &owned, cleaned_reason).await?;
    tx.commit().await?;

    let registered_released = prev_status == RegistrationStatus::Registered.as_str();
    if registered_released {
        if let Some(cache) = ctx.shared_store.get::<Arc<CommunityImpactCache>>() {
            cache.invalidate().await;
        }
    }
    realtime::notify_registration_changed(
        ctx,
        event.pid,
        &[actor.id],
        registered_released,
        registered_released,
    );

    if prev_status == RegistrationStatus::Registered.as_str() {
        if let Err(err) = crate::services::chatops::triggers::on_seat_released(ctx, event.id).await
        {
            tracing::warn!(
                event_pid = %event.pid,
                error = %err,
                "failed to evaluate ChatOps seat release trigger on attendee cancel"
            );
        }
    }

    tracing::info!(
        event_pid = %event.pid,
        registration_pid = %registration.pid,
        actor_pid = %actor.pid,
        previous_status = %prev_status,
        "attendee registration cancelled"
    );

    Ok((registration, application, event))
}

/// [`cancel_with_reason`] without a reason.
pub async fn cancel_with_application(
    ctx: &AppContext,
    actor: &Actor,
    registration_pid: &str,
) -> Result<
    (
        event_participations::Model,
        Option<AttendeeAppModel>,
        events::Model,
    ),
    AppError,
> {
    cancel_with_reason(ctx, actor, registration_pid, None).await
}

/// Withdraw/cancel the actor's own attendee participation (`API-20`).
pub async fn cancel(
    ctx: &AppContext,
    actor: &Actor,
    registration_pid: &str,
) -> Result<(event_participations::Model, events::Model), AppError> {
    let (registration, _, event) = cancel_with_application(ctx, actor, registration_pid).await?;
    Ok((registration, event))
}
