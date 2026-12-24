//! Pending offline check-ins of the signed-in account (Multi-account Switch level B,
//! ADR-multi-account 3.10.5, R7 and R8). The records stay on the scanner's device; the server
//! only audits a deliberate discard by their owner, and never sees ticket data for it.

use loco_rs::app::AppContext;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use uuid::Uuid;

use crate::{
    authz::{Actor, Role},
    errors::AppError,
    models::{
        _entities::events,
        admin_audit_logs::{AuditPayload, Model as AdminAuditLog},
        event_staff_assignments,
    },
    services::{begin_locking_tx, realtime},
};

/// Record that `actor` deliberately discarded `count` pending offline check-ins of event
/// `event_pid` on their device: one `check_in.offline_discarded` admin audit row with the event as
/// target. Allowed for admins and for users with any staff assignment for the event, in any
/// status (revision 4, A6); anyone else gets `403` and no row. The device deletes its records only
/// after this succeeded.
///
/// # Errors
/// `NotFound` when the event does not exist, `Forbidden`, or database errors.
pub async fn record_discard(
    ctx: &AppContext,
    actor: &Actor,
    event_pid: Uuid,
    count: u32,
) -> Result<(), AppError> {
    let event = events::Entity::find()
        .filter(events::Column::Pid.eq(event_pid))
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;
    if actor.role != Role::Admin
        && !event_staff_assignments::Model::has_any_assignment_for_event(
            &ctx.db, event.id, actor.id,
        )
        .await?
    {
        return Err(AppError::Forbidden);
    }
    let tx = begin_locking_tx(&ctx.db).await?;
    AdminAuditLog::record_in_tx(
        &tx,
        actor.id,
        event.pid,
        AuditPayload::CheckInOfflineDiscarded { count },
    )
    .await?;
    tx.commit().await?;
    realtime::notify_audit_logged(ctx);
    tracing::info!(
        event_id = %event.pid,
        actor_pid = %actor.pid,
        count,
        "offline check-ins discarded by their owner"
    );
    Ok(())
}
