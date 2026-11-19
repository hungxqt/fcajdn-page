//! Attendee withdrawal, registration cancellation (`API-20`), and deactivation cleanup (`API-90`).

use std::str::FromStr;

use chrono::{DateTime, FixedOffset, Utc};
use loco_rs::app::AppContext;
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, DatabaseTransaction, EntityTrait, IntoActiveModel,
    QuerySelect,
};

use crate::{
    authz::{policies, Actor},
    errors::AppError,
    models::{
        attendee_applications::Model as AttendeeAppModel,
        event_extra_slot_allocations::{
            self, Model as ExtraSlotModel, STATUS_ALLOCATED, STATUS_CONSUMED,
            STATUS_RELEASED_CANCELLED, STATUS_RELEASED_WITHDRAWN,
        },
        event_participations::{self, CapacitySource, ParticipationType, RegistrationStatus},
        events::{self, EventStatus},
    },
    services::{begin_locking_tx, outbox, waitlist},
};

use super::validation::{not_open_reason, parse_pid};

/// Withdraw a `pending` attendee application (T4) or cancel a `registered` registration (T5)
/// inside an existing transaction (design 6.11.8, 8.7.2).
///
/// Returns `(participation, application, event, previous_status)` where `previous_status` is the
/// post-lock status observed before any transition. Auto-promotion outbox rows written by the
/// transaction are not returned (the outbox sweeper delivers them); use [`cancel_in_tx_full`] to
/// enqueue them.
pub async fn cancel_in_tx(
    tx: &DatabaseTransaction,
    actor: &Actor,
    owned: &event_participations::Model,
) -> Result<
    (
        event_participations::Model,
        Option<AttendeeAppModel>,
        events::Model,
        String,
    ),
    AppError,
> {
    cancel_in_tx_full(tx, actor, owned)
        .await
        .map(|(part, app, event, prev, _)| (part, app, event, prev))
}

/// [`cancel_in_tx`] plus the ids of the `waitlist.promoted` outbox rows written by the FIFO
/// auto-promotion that runs after T4 and T5 (D1). T9 (`waitlisted -> cancelled`) never promotes.
pub async fn cancel_in_tx_full(
    tx: &DatabaseTransaction,
    actor: &Actor,
    owned: &event_participations::Model,
) -> Result<
    (
        event_participations::Model,
        Option<AttendeeAppModel>,
        events::Model,
        String,
        Vec<i64>,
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

    // 3b. attendee_applications FOR UPDATE (optional for legacy pre-v1.4 rows)
    let app = AttendeeAppModel::find_by_participation_id_for_update(tx, part.id).await?;

    // 4. event_extra_slot_allocations FOR UPDATE (ascending id, `5.13.2`)
    let extra_slots = ExtraSlotModel::find_for_participation_for_update(tx, part.id).await?;

    // 5. Idempotent return if already cancelled
    if part.status == RegistrationStatus::Cancelled.as_str() {
        return Ok((part, app, event, prev_status, Vec::new()));
    }

    // 6. Rejected applications cannot be cancelled/withdrawn
    if part.status == RegistrationStatus::Rejected.as_str() {
        return Err(AppError::RegistrationNotActive {
            status: Some(part.status),
        });
    }

    // 7. Event status check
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

    let now_utc = Utc::now();
    let now = now_utc.fixed_offset();

    // 8. Branch strictly on post-lock status (T4 vs T5 vs T9, v1.10 `FR-XSLOT-07`)
    let (updated_part, promoted_ids) =
        cancel_attendee_after_locks_in_tx(tx, &mut event, part, extra_slots, now_utc, now, true)
            .await?;

    Ok((updated_part, app, event, prev_status, promoted_ids))
}

async fn cancel_attendee_after_locks_in_tx(
    tx: &DatabaseTransaction,
    event: &mut events::Model,
    part: event_participations::Model,
    extra_slots: Vec<event_extra_slot_allocations::Model>,
    now_utc: DateTime<Utc>,
    now: DateTime<FixedOffset>,
    enforce_deadlines: bool,
) -> Result<(event_participations::Model, Vec<i64>), AppError> {
    let mut promote = false;
    let updated_part = match RegistrationStatus::from_str(&part.status)? {
        // T9: leaving the waiting list never frees a seat or a pending slot.
        RegistrationStatus::Waitlisted => {
            if enforce_deadlines && now_utc >= event.starts_at {
                return Err(AppError::WithdrawalWindowClosed);
            }
            event_participations::Model::guarded_transition_attendee(
                tx,
                part.id,
                RegistrationStatus::Waitlisted,
                RegistrationStatus::Cancelled,
                Some(now_utc),
                now,
            )
            .await?
        }
        RegistrationStatus::Pending => {
            if enforce_deadlines && now_utc >= event.starts_at {
                return Err(AppError::WithdrawalWindowClosed);
            }
            let updated = event_participations::Model::guarded_transition_attendee(
                tx,
                part.id,
                RegistrationStatus::Pending,
                RegistrationStatus::Cancelled,
                Some(now_utc),
                now,
            )
            .await?;
            if let Some(esa) = extra_slots
                .into_iter()
                .find(|a| a.status == STATUS_ALLOCATED)
            {
                let mut esa_am = esa.into_active_model();
                esa_am.status = Set(STATUS_RELEASED_WITHDRAWN.to_string());
                esa_am.released_at = Set(Some(now));
                esa_am.updated_at = Set(now);
                esa_am.update(tx).await?;
                events::Model::drop_allocated_extra_count(tx, event.id).await?;
                event.allocated_extra_count = (event.allocated_extra_count - 1).max(0);
                // Withdrawing a targeted extra-slot pending row never opens a general review slot!
                promote = false;
            } else {
                promote = true;
            }
            updated
        }
        RegistrationStatus::Registered => {
            if enforce_deadlines {
                let deadline = event.cancellation_deadline.unwrap_or(event.starts_at);
                if now_utc >= deadline {
                    return Err(AppError::CancellationWindowClosed);
                }
            }
            let cap_source = part.capacity_source_enum()?;
            let updated = event_participations::Model::guarded_transition_attendee(
                tx,
                part.id,
                RegistrationStatus::Registered,
                RegistrationStatus::Cancelled,
                Some(now_utc),
                now,
            )
            .await?;
            match cap_source {
                Some(CapacitySource::TargetedExtra) => {
                    if let Some(esa) = extra_slots
                        .into_iter()
                        .find(|a| a.status == STATUS_CONSUMED)
                    {
                        let mut esa_am = esa.into_active_model();
                        esa_am.status = Set(STATUS_RELEASED_CANCELLED.to_string());
                        esa_am.released_at = Set(Some(now));
                        esa_am.updated_at = Set(now);
                        esa_am.update(tx).await?;
                    }
                    events::Model::drop_registered_count(
                        tx,
                        event.id,
                        CapacitySource::TargetedExtra,
                    )
                    .await?;
                    event.registered_count -= 1;
                    event.extra_registered_count -= 1;
                    // Never decrement `general_registered_count` and never trigger general `auto_fifo`!
                    promote = false;
                }
                Some(CapacitySource::General) | None => {
                    events::Model::drop_registered_count(tx, event.id, CapacitySource::General)
                        .await?;
                    event.registered_count -= 1;
                    event.general_registered_count -= 1;
                    promote = true;
                }
            }
            updated
        }
        RegistrationStatus::Rejected | RegistrationStatus::Cancelled => {
            return Err(AppError::Internal(format!(
                "unexpected registration status after guard: {}",
                part.status
            )));
        }
    };

    // General T4 and T5 free a general pending slot or general seat: promote FIFO head (`FR-FAIR-07`).
    let promoted_ids = if promote {
        waitlist::promote_eligible_in_tx(tx, event).await?
    } else {
        Vec::new()
    };

    Ok((updated_part, promoted_ids))
}

/// Shared deactivation primitive for `identity::deactivate_account` (`API-90`).
/// Caller must already hold `events FOR UPDATE` and `part FOR UPDATE` on `event`.
/// Locks `attendee_applications` and `event_extra_slot_allocations` before transitioning,
/// freeing v1.10 two-ledger counters / extra slots and auto-promoting eligible general waitlist rows.
pub(crate) async fn deactivate_attendee_participation_in_tx(
    tx: &DatabaseTransaction,
    event: &mut events::Model,
    part: event_participations::Model,
    now_utc: DateTime<Utc>,
    now_fixed: DateTime<FixedOffset>,
) -> Result<Vec<i64>, AppError> {
    let _app = AttendeeAppModel::find_by_participation_id_for_update(tx, part.id).await?;
    let extra_slots = ExtraSlotModel::find_for_participation_for_update(tx, part.id).await?;
    let (_, promoted_ids) =
        cancel_attendee_after_locks_in_tx(tx, event, part, extra_slots, now_utc, now_fixed, false)
            .await?;
    Ok(promoted_ids)
}

/// Withdraw/cancel the actor's own attendee application or registration (`API-20`), returning any linked application.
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
    let pid = parse_pid(registration_pid)?;

    // Pre-read owner-scoped attendee record before acquiring locks
    let owned = event_participations::Model::find_own_attendee_by_pid(&ctx.db, pid, actor.id)
        .await?
        .filter(|r| policies::can_cancel_own_participation(actor.id, r.user_id))
        .ok_or(AppError::NotFound)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let (registration, application, event, prev_status, promoted_ids) =
        cancel_in_tx_full(&tx, actor, &owned).await?;
    tx.commit().await?;
    for id in promoted_ids {
        outbox::enqueue_after_commit(ctx, id).await;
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

/// Withdraw/cancel the actor's own attendee participation (`API-20`).
pub async fn cancel(
    ctx: &AppContext,
    actor: &Actor,
    registration_pid: &str,
) -> Result<(event_participations::Model, events::Model), AppError> {
    let (registration, _, event) = cancel_with_application(ctx, actor, registration_pid).await?;
    Ok((registration, event))
}
