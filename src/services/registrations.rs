//! Registration write side (design 6.11, 9.6, 9.7): register (#32) and cancel (#16).
//!
//! Lock order (5.6): event `FOR UPDATE`, then the registration row. Users are not locked here;
//! the `CurrentUser` extractor already guaranteed an active, verified account. The counter on
//! `events` only ever changes through a SQL expression under the event lock.

use chrono::Utc;
use loco_rs::app::AppContext;
use sea_orm::{
    sea_query::Expr, ActiveModelTrait, ActiveValue::Set, ColumnTrait, DatabaseTransaction,
    EntityTrait, ExprTrait, IntoActiveModel, QueryFilter, QuerySelect,
};
use uuid::Uuid;

use crate::{
    authz::Actor,
    errors::AppError,
    models::{
        event_registrations::{self, RegistrationStatus},
        events::{self, EventStatus},
    },
    services::begin_locking_tx,
};

fn parse_pid(raw: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(raw).map_err(|_| AppError::NotFound)
}

/// `errors.reason` for an event that is not (or no longer) open.
const fn not_open_reason(status: EventStatus) -> &'static str {
    match status {
        EventStatus::Cancelled => "cancelled",
        EventStatus::Completed => "completed",
        EventStatus::Draft | EventStatus::Published => "registration_closed",
    }
}

/// `registered_count = registered_count + 1` as a SQL expression (never a value read earlier).
/// The increment keeps the `event_full` safety net of the CHECK constraint
/// (`ck_events_registered_count_range`, mapped by `AppError::from`).
async fn bump_counter(tx: &DatabaseTransaction, event_id: i64) -> Result<(), AppError> {
    events::Entity::update_many()
        .col_expr(
            events::Column::RegisteredCount,
            Expr::col(events::Column::RegisteredCount).add(1),
        )
        .col_expr(events::Column::UpdatedAt, Expr::cust("now()"))
        .filter(events::Column::Id.eq(event_id))
        .exec(tx)
        .await?;
    Ok(())
}

/// The decrement is guarded: it never goes below 0. Zero rows updated means the counter drifted
/// from the registrations, which is a bug (19.3), so it is an `Internal` error (error-level log,
/// 500) and not a misleading `event_full` (review-a MINOR-1).
async fn drop_counter(tx: &DatabaseTransaction, event_id: i64) -> Result<(), AppError> {
    let result = events::Entity::update_many()
        .col_expr(
            events::Column::RegisteredCount,
            Expr::col(events::Column::RegisteredCount).sub(1),
        )
        .col_expr(events::Column::UpdatedAt, Expr::cust("now()"))
        .filter(events::Column::Id.eq(event_id))
        .filter(events::Column::RegisteredCount.gt(0))
        .exec(tx)
        .await?;
    if result.rows_affected == 0 {
        return Err(AppError::Internal(format!(
            "registered_count underflow on event id {event_id}"
        )));
    }
    Ok(())
}

/// Register the actor for a published event (design 6.11, 9.6). Any role may register.
///
/// # Errors
/// `not_found` (unknown, malformed or draft event), `event_not_open_for_registration`,
/// `already_registered`, `event_full`, `service_unavailable`, database errors.
pub async fn register(
    ctx: &AppContext,
    actor: &Actor,
    event_pid: &str,
) -> Result<(event_registrations::Model, events::Model), AppError> {
    let pid = parse_pid(event_pid)?;
    let tx = begin_locking_tx(&ctx.db).await?;
    // 1. Event row lock.
    let mut event = events::Model::find_by_pid_for_update(&tx, pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let status = event.status_enum()?;
    // 2. Status and window.
    match status {
        EventStatus::Draft => return Err(AppError::NotFound),
        EventStatus::Cancelled | EventStatus::Completed => {
            return Err(AppError::EventNotOpenForRegistration {
                reason: not_open_reason(status),
            });
        }
        EventStatus::Published => {}
    }
    let closes_at = event.registration_closes_at.unwrap_or(event.starts_at);
    if Utc::now() >= closes_at {
        return Err(AppError::EventNotOpenForRegistration {
            reason: not_open_reason(status),
        });
    }
    // 3. Existing registration of the actor.
    if let Some(existing) =
        event_registrations::Model::find_for_update(&tx, event.id, actor.id).await?
    {
        if existing.status_enum()? == RegistrationStatus::Registered {
            return Err(AppError::AlreadyRegistered {
                registration_id: Some(existing.pid),
            });
        }
    }
    // 4. Capacity.
    if event.registered_count >= event.capacity {
        return Err(AppError::EventFull);
    }
    // 5. Insert or reactivate (same pid). `None` means it is registered after all.
    let registration = event_registrations::Model::upsert_registered(&tx, event.id, actor.id)
        .await?
        .ok_or(AppError::AlreadyRegistered {
            registration_id: None,
        })?;
    // 6. Counter.
    bump_counter(&tx, event.id).await?;
    tx.commit().await?;
    event.registered_count += 1;
    tracing::info!(
        event_pid = %event.pid,
        registration_pid = %registration.pid,
        actor_pid = %actor.pid,
        "registered for event"
    );
    Ok((registration, event))
}

/// Cancel the actor's own registration (design 9.7). Cancelling twice is a 200 with no change.
///
/// # Errors
/// `not_found` (unknown, malformed or somebody else's registration),
/// `event_not_open_for_registration`, `cancellation_window_closed`, `service_unavailable`,
/// database errors; `internal_server_error` when the counter has drifted.
pub async fn cancel(
    ctx: &AppContext,
    actor: &Actor,
    registration_pid: &str,
) -> Result<(event_registrations::Model, events::Model), AppError> {
    let pid = parse_pid(registration_pid)?;
    // 1. Ownership pre-read, no lock. Everything below uses ids taken from this row.
    let owned = event_registrations::Model::find_own_by_pid(&ctx.db, pid, actor.id)
        .await?
        .ok_or(AppError::NotFound)?;
    let tx = begin_locking_tx(&ctx.db).await?;
    // 2. Event lock first (by id), then the registration.
    let mut event = events::Entity::find_by_id(owned.event_id)
        .lock_exclusive()
        .one(&tx)
        .await?
        .ok_or_else(|| AppError::Internal("registration without event".into()))?;
    let registration = event_registrations::Model::find_by_pid_for_update(&tx, owned.pid)
        .await?
        .filter(|r| r.user_id == actor.id)
        .ok_or(AppError::NotFound)?;
    // 3. Already cancelled: unchanged.
    if registration.status_enum()? == RegistrationStatus::Cancelled {
        return Ok((registration, event));
    }
    // 4. Event state.
    let status = event.status_enum()?;
    if matches!(status, EventStatus::Cancelled | EventStatus::Completed) {
        return Err(AppError::EventNotOpenForRegistration {
            reason: not_open_reason(status),
        });
    }
    // 5. Window.
    let deadline = event.cancellation_deadline.unwrap_or(event.starts_at);
    if Utc::now() >= deadline {
        return Err(AppError::CancellationWindowClosed);
    }
    // 6. Cancel and decrement.
    let mut am = registration.into_active_model();
    am.status = Set(RegistrationStatus::Cancelled.as_str().to_string());
    am.cancelled_at = Set(Some(Utc::now().fixed_offset()));
    let registration = am.update(&tx).await?;
    drop_counter(&tx, event.id).await?;
    tx.commit().await?;
    event.registered_count -= 1;
    tracing::info!(
        event_pid = %event.pid,
        registration_pid = %registration.pid,
        actor_pid = %actor.pid,
        "registration cancelled"
    );
    Ok((registration, event))
}
