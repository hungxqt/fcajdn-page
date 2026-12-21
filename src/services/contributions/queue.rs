//! Durable repair markers (`contribution_reconcile_queue`, design 3.9, 4.6). A failed hook writes
//! one marker in the outer transaction, so it commits atomically with the source change; the
//! repair task drains the queue and re-plans those scopes, whatever the event's age.

use sea_orm::{ConnectionTrait, DatabaseTransaction, DbBackend, DbErr, Statement};

/// The flow whose hook failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HookKind {
    EventCompleted,
    CheckInSynced,
    VolunteerCompleted,
    QaModerated,
    TopicModerated,
}

impl HookKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::EventCompleted => "event_completed",
            Self::CheckInSynced => "check_in_synced",
            Self::VolunteerCompleted => "volunteer_completed",
            Self::QaModerated => "qa_moderated",
            Self::TopicModerated => "topic_moderated",
        }
    }
}

/// What a marker asks the repair task to re-plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ReconcileScope {
    Event(i64),
    Topic(i64),
}

impl ReconcileScope {
    #[must_use]
    pub const fn scope_type(self) -> &'static str {
        match self {
            Self::Event(_) => "event",
            Self::Topic(_) => "topic",
        }
    }

    #[must_use]
    pub const fn scope_id(self) -> i64 {
        match self {
            Self::Event(id) | Self::Topic(id) => id,
        }
    }
}

/// Insert one marker. `error_code` is a SQLSTATE or an `AppError` code, never a message.
///
/// # Errors
/// A database error. The hook propagates it, so the source action fails rather than losing the
/// repair.
pub async fn enqueue_in_tx(
    tx: &DatabaseTransaction,
    scope: ReconcileScope,
    hook: HookKind,
    error_code: Option<&str>,
) -> Result<(), DbErr> {
    let code: Option<String> = error_code.map(|c| c.chars().take(64).collect());
    tx.execute_raw(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "INSERT INTO contribution_reconcile_queue (scope_type, scope_id, hook, error_code)
         VALUES ($1, $2, $3, $4)",
        [
            scope.scope_type().into(),
            scope.scope_id().into(),
            hook.as_str().into(),
            code.into(),
        ],
    ))
    .await?;
    Ok(())
}

/// Claim and delete up to `limit` markers (`FOR UPDATE SKIP LOCKED`) and return their scopes,
/// de-duplicated and ordered. A rolled-back batch leaves its markers for the next run.
///
/// # Errors
/// A database error.
pub async fn drain_batch(
    tx: &DatabaseTransaction,
    limit: u64,
) -> Result<Vec<ReconcileScope>, DbErr> {
    let rows = tx
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "DELETE FROM contribution_reconcile_queue
              WHERE id IN (
                SELECT id FROM contribution_reconcile_queue
                 ORDER BY id
                 FOR UPDATE SKIP LOCKED
                 LIMIT $1
              )
             RETURNING scope_type, scope_id",
            [i64::try_from(limit).unwrap_or(i64::MAX).into()],
        ))
        .await?;
    let mut scopes = Vec::with_capacity(rows.len());
    for row in rows {
        let scope_type: String = row.try_get("", "scope_type")?;
        let scope_id: i64 = row.try_get("", "scope_id")?;
        scopes.push(if scope_type == "topic" {
            ReconcileScope::Topic(scope_id)
        } else {
            ReconcileScope::Event(scope_id)
        });
    }
    scopes.sort_unstable();
    scopes.dedup();
    Ok(scopes)
}

/// Number of markers waiting for repair.
///
/// # Errors
/// A database error.
pub async fn backlog<C: ConnectionTrait>(db: &C) -> Result<i64, DbErr> {
    let row = db
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            "SELECT COUNT(*)::bigint AS n FROM contribution_reconcile_queue",
        ))
        .await?;
    Ok(row.map_or(Ok(0), |r| r.try_get("", "n"))?)
}
