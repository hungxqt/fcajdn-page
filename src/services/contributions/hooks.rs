//! Entry points for the existing flows (design 4.6). Each runs at the end of the flow's own
//! transaction, after the source change and its audit row, before `commit`.
//!
//! Every hook except event deletion runs inside a savepoint. When the reconciler fails, the hook
//! rolls the savepoint back, logs, and writes a repair marker in the outer transaction, so the
//! source action still commits and the next repair run fixes the gap. A failed marker insert
//! propagates and fails the source action. [`on_event_deleted`] has no savepoint: its repair input
//! disappears at commit, so its errors fail the deletion (`55P03`/`40P01` answer 503).

use sea_orm::{
    ConnectionTrait, DatabaseTransaction, DbBackend, DbErr, Statement, TransactionTrait,
};
use uuid::Uuid;

use super::{
    locks::EventLocks,
    queue::{self, HookKind, ReconcileScope},
    reconcile::{self, ApplyOptions, EventScope},
    ContributionChangeSet, SystemReason,
};
use crate::errors::AppError;

enum Work<'a> {
    /// Every member of these events; the caller holds them `FOR UPDATE`.
    Events(&'a [i64]),
    /// One member of one event the caller holds `FOR UPDATE`.
    MemberEvent {
        member_user_id: i64,
        event_id: i64,
    },
    /// A newly inserted check-in: the event's first one re-plans the whole event (design 4.6).
    CheckIn {
        member_user_id: i64,
        event_id: i64,
    },
    Topic(i64),
}

const fn award_reason(hook: HookKind) -> SystemReason {
    match hook {
        HookKind::EventCompleted => SystemReason::EventCompleted,
        HookKind::CheckInSynced => SystemReason::CheckInSynced,
        HookKind::VolunteerCompleted => SystemReason::VolunteerCompleted,
        HookKind::QaModerated => SystemReason::QaModerated,
        HookKind::TopicModerated => SystemReason::TopicModerated,
    }
}

/// The code stored with a repair marker: the SQLSTATE of a database error, else the `AppError`
/// code. Never a message that could carry row values.
fn error_code(err: &AppError) -> String {
    if let AppError::ServiceUnavailable(detail) = err {
        if let Some(code) = detail.strip_prefix("database sqlstate ") {
            return code.to_string();
        }
    }
    err.code().to_string()
}

async fn run_work(
    tx: &DatabaseTransaction,
    hook: HookKind,
    work: &Work<'_>,
) -> Result<ContributionChangeSet, AppError> {
    let options = ApplyOptions::hook(award_reason(hook));
    let (changes, _) = match work {
        Work::Events(ids) => {
            let locks = EventLocks::held_for_update(ids);
            reconcile::run_events(tx, &locks, ids, EventScope::AllMembers, options).await?
        }
        Work::MemberEvent {
            member_user_id,
            event_id,
        } => {
            let locks = EventLocks::held_for_update(&[*event_id]);
            reconcile::run_events(
                tx,
                &locks,
                &[*event_id],
                EventScope::Member(*member_user_id),
                options,
            )
            .await?
        }
        Work::CheckIn {
            member_user_id,
            event_id,
        } => {
            // Exact, because the caller holds the event row lock.
            let count = tx
                .query_one_raw(Statement::from_sql_and_values(
                    DbBackend::Postgres,
                    "SELECT COUNT(*)::bigint AS n FROM event_check_ins WHERE event_id = $1",
                    [(*event_id).into()],
                ))
                .await?
                .map(|r| r.try_get::<i64>("", "n"))
                .transpose()?
                .unwrap_or(0);
            let scope = if count <= 1 {
                EventScope::AllMembers
            } else {
                EventScope::Member(*member_user_id)
            };
            let locks = EventLocks::held_for_update(&[*event_id]);
            reconcile::run_events(tx, &locks, &[*event_id], scope, options).await?
        }
        Work::Topic(topic_id) => reconcile::run_topics(tx, &[*topic_id], options).await?,
    };
    Ok(changes)
}

async fn guarded(
    tx: &DatabaseTransaction,
    hook: HookKind,
    scopes: &[ReconcileScope],
    work: Work<'_>,
) -> Result<ContributionChangeSet, DbErr> {
    let savepoint = tx.begin().await?;
    let failure = match run_work(&savepoint, hook, &work).await {
        Ok(changes) => match savepoint.commit().await {
            Ok(()) => return Ok(changes),
            Err(err) => AppError::from(err),
        },
        Err(err) => {
            savepoint.rollback().await?;
            err
        }
    };
    let code = error_code(&failure);
    for scope in scopes {
        if code == "55P03" {
            tracing::warn!(
                hook = hook.as_str(),
                scope_type = scope.scope_type(),
                scope_id = scope.scope_id(),
                error_code = %code,
                "contribution hook timed out; repair marker queued"
            );
        } else {
            tracing::error!(
                hook = hook.as_str(),
                scope_type = scope.scope_type(),
                scope_id = scope.scope_id(),
                error_code = %code,
                "contribution hook failed; repair marker queued"
            );
        }
        queue::enqueue_in_tx(tx, *scope, hook, Some(&code)).await?;
    }
    Ok(ContributionChangeSet::default())
}

/// Event completion (`complete_past_with_outbox`): the events just moved to `completed`.
///
/// # Errors
/// A database error while opening the savepoint or writing a repair marker.
pub async fn on_events_completed(
    tx: &DatabaseTransaction,
    event_ids: &[i64],
) -> Result<ContributionChangeSet, DbErr> {
    if event_ids.is_empty() {
        return Ok(ContributionChangeSet::default());
    }
    let scopes: Vec<ReconcileScope> = event_ids
        .iter()
        .map(|id| ReconcileScope::Event(*id))
        .collect();
    guarded(
        tx,
        HookKind::EventCompleted,
        &scopes,
        Work::Events(event_ids),
    )
    .await
}

/// A check-in inserted on a completed event (offline sync).
///
/// # Errors
/// See [`on_events_completed`].
pub async fn on_check_in_recorded(
    tx: &DatabaseTransaction,
    event_id: i64,
    member_user_id: i64,
) -> Result<ContributionChangeSet, DbErr> {
    guarded(
        tx,
        HookKind::CheckInSynced,
        &[ReconcileScope::Event(event_id)],
        Work::CheckIn {
            member_user_id,
            event_id,
        },
    )
    .await
}

/// Volunteer assignments completed on a completed event.
///
/// # Errors
/// See [`on_events_completed`].
pub async fn on_volunteers_completed(
    tx: &DatabaseTransaction,
    event_id: i64,
) -> Result<ContributionChangeSet, DbErr> {
    guarded(
        tx,
        HookKind::VolunteerCompleted,
        &[ReconcileScope::Event(event_id)],
        Work::Events(&[event_id]),
    )
    .await
}

/// A question's status or answerer changed on a completed event.
///
/// # Errors
/// See [`on_events_completed`].
pub async fn on_question_changed(
    tx: &DatabaseTransaction,
    event_id: i64,
    author_user_id: i64,
) -> Result<ContributionChangeSet, DbErr> {
    guarded(
        tx,
        HookKind::QaModerated,
        &[ReconcileScope::Event(event_id)],
        Work::MemberEvent {
            member_user_id: author_user_id,
            event_id,
        },
    )
    .await
}

/// A topic's status changed (after its moderation audit row).
///
/// # Errors
/// See [`on_events_completed`].
pub async fn on_topic_changed(
    tx: &DatabaseTransaction,
    topic_id: i64,
) -> Result<ContributionChangeSet, DbErr> {
    guarded(
        tx,
        HookKind::TopicModerated,
        &[ReconcileScope::Topic(topic_id)],
        Work::Topic(topic_id),
    )
    .await
}

/// Event hard delete, after `hard_delete_with_relations_in_tx`. No savepoint: errors propagate.
///
/// # Errors
/// A database error; `55P03` and `40P01` map to 503 through `RETRYABLE_SQLSTATES`.
pub async fn on_event_deleted(
    tx: &DatabaseTransaction,
    event_pid: Uuid,
) -> Result<ContributionChangeSet, AppError> {
    reconcile::on_event_deleted(tx, event_pid).await
}
