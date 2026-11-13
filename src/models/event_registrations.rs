//! Event registration model (design 6.7, 6.11). One row per (event, user); registering again
//! after a cancel reactivates the same row. The counter on `events` is maintained by the
//! registrations service in the same transaction (lock order: events -> event_registrations).

use std::str::FromStr;

use loco_rs::prelude::*;
use sea_orm::{
    sea_query::{Expr, OnConflict},
    DatabaseTransaction, QuerySelect,
};
use uuid::Uuid;

pub use super::_entities::event_registrations::{self, ActiveModel, Column, Entity, Model};
use super::events::EventStatus;
use crate::errors::AppError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegistrationStatus {
    Registered,
    Cancelled,
}

impl RegistrationStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Registered => "registered",
            Self::Cancelled => "cancelled",
        }
    }
}

impl FromStr for RegistrationStatus {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "registered" => Ok(Self::Registered),
            "cancelled" => Ok(Self::Cancelled),
            other => Err(AppError::Internal(format!(
                "unknown registration status in database: {other}"
            ))),
        }
    }
}

/// The status shown to the user, derived from the registration and its event (design 6.7):
/// `registered` / `cancelled` / `event_cancelled` / `event_completed`.
#[must_use]
pub const fn effective_status(
    registration: RegistrationStatus,
    event: EventStatus,
) -> &'static str {
    match (registration, event) {
        (RegistrationStatus::Cancelled, _) => "cancelled",
        (RegistrationStatus::Registered, EventStatus::Cancelled) => "event_cancelled",
        (RegistrationStatus::Registered, EventStatus::Completed) => "event_completed",
        (RegistrationStatus::Registered, EventStatus::Draft | EventStatus::Published) => {
            "registered"
        }
    }
}

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {
    async fn before_save<C>(self, _db: &C, insert: bool) -> Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        let mut this = self;
        if insert {
            this.pid = ActiveValue::Set(Uuid::new_v4());
        } else {
            // V3: nothing else maintains `updated_at`.
            this.updated_at = ActiveValue::Set(chrono::Utc::now().into());
        }
        Ok(this)
    }
}

impl Model {
    /// The registration's status as an enum.
    ///
    /// # Errors
    ///
    /// `AppError::Internal` when the stored status is unknown.
    pub fn status_enum(&self) -> Result<RegistrationStatus, AppError> {
        self.status.parse()
    }

    /// `SELECT ... FOR UPDATE` by (event, user). Lock order (design 5.6): take the event row
    /// lock first.
    ///
    /// # Errors
    ///
    /// A DB error, including `55P03` when `lock_timeout` expires.
    pub async fn find_for_update(
        tx: &DatabaseTransaction,
        event_id: i64,
        user_id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::UserId.eq(user_id))
            .lock_exclusive()
            .one(tx)
            .await?)
    }

    /// `SELECT ... FOR UPDATE` by public id. Lock order: after the event row.
    ///
    /// Does not check ownership: callers must first prove the pid belongs to the actor (for
    /// example with [`Model::find_own_by_pid`]) and pass the pid of that row.
    ///
    /// # Errors
    ///
    /// A DB error, including `55P03` when `lock_timeout` expires.
    pub async fn find_by_pid_for_update(
        tx: &DatabaseTransaction,
        pid: Uuid,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::Pid.eq(pid))
            .lock_exclusive()
            .one(tx)
            .await?)
    }

    /// The registration with this public id, only if it belongs to `user_id`. No lock. `None`
    /// for unknown ids and for somebody else's registration alike.
    ///
    /// # Errors
    ///
    /// A DB error.
    pub async fn find_own_by_pid<C: ConnectionTrait>(
        db: &C,
        pid: Uuid,
        user_id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::Pid.eq(pid))
            .filter(Column::UserId.eq(user_id))
            .one(db)
            .await?)
    }

    /// Create the registration, or reactivate a `cancelled` one (same `pid`, design 6.11 step 3):
    ///
    /// ```sql
    /// INSERT ... ON CONFLICT (event_id, user_id) DO UPDATE
    ///    SET status = 'registered', registered_at = now(), cancelled_at = NULL, updated_at = now()
    ///  WHERE event_registrations.status = 'cancelled'
    /// RETURNING ...
    /// ```
    ///
    /// `None` when the row exists and is already `registered` (the `WHERE` filtered it out).
    /// Does not touch `events.registered_count`; the caller bumps it in the same transaction.
    ///
    /// # Errors
    ///
    /// A DB error.
    pub async fn upsert_registered(
        tx: &DatabaseTransaction,
        event_id: i64,
        user_id: i64,
    ) -> ModelResult<Option<Self>> {
        let rows = Entity::insert(ActiveModel {
            pid: ActiveValue::Set(Uuid::new_v4()),
            event_id: ActiveValue::Set(event_id),
            user_id: ActiveValue::Set(user_id),
            status: ActiveValue::Set(RegistrationStatus::Registered.as_str().to_string()),
            ..Default::default()
        })
        .on_conflict(upsert_conflict())
        .exec_with_returning_many(tx)
        .await?;
        Ok(rows.into_iter().next())
    }
}

/// The `ON CONFLICT` clause of [`Model::upsert_registered`].
fn upsert_conflict() -> OnConflict {
    OnConflict::columns([Column::EventId, Column::UserId])
        .value(Column::Status, Expr::value("registered"))
        .value(Column::RegisteredAt, Expr::cust("now()"))
        .value(Column::CancelledAt, Expr::cust("NULL"))
        .value(Column::UpdatedAt, Expr::cust("now()"))
        .action_and_where(Expr::cust("event_registrations.status = 'cancelled'"))
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use sea_orm::QueryTrait;

    const EVENTS: [EventStatus; 4] = [
        EventStatus::Draft,
        EventStatus::Published,
        EventStatus::Cancelled,
        EventStatus::Completed,
    ];

    #[test]
    fn effective_status_table() {
        for event in EVENTS {
            assert_eq!(
                effective_status(RegistrationStatus::Cancelled, event),
                "cancelled"
            );
        }
        assert_eq!(
            effective_status(RegistrationStatus::Registered, EventStatus::Published),
            "registered"
        );
        assert_eq!(
            effective_status(RegistrationStatus::Registered, EventStatus::Cancelled),
            "event_cancelled"
        );
        assert_eq!(
            effective_status(RegistrationStatus::Registered, EventStatus::Completed),
            "event_completed"
        );
        // A registered row on a draft event cannot occur; it still reads as registered.
        assert_eq!(
            effective_status(RegistrationStatus::Registered, EventStatus::Draft),
            "registered"
        );
    }

    #[test]
    fn status_round_trips_and_rejects_unknown() {
        for s in [
            RegistrationStatus::Registered,
            RegistrationStatus::Cancelled,
        ] {
            assert_eq!(s.as_str().parse::<RegistrationStatus>().unwrap(), s);
        }
        assert!("nope".parse::<RegistrationStatus>().is_err());
    }

    /// V4: `OnConflict::action_and_where` expresses `DO UPDATE ... WHERE` (design 6.11).
    #[test]
    fn upsert_emits_do_update_where() {
        let sql = Entity::insert(ActiveModel {
            pid: ActiveValue::Set(Uuid::nil()),
            event_id: ActiveValue::Set(1),
            user_id: ActiveValue::Set(2),
            status: ActiveValue::Set("registered".to_string()),
            ..Default::default()
        })
        .on_conflict(upsert_conflict())
        .build(sea_orm::DatabaseBackend::Postgres)
        .to_string();
        assert!(
            sql.contains(
                r#"ON CONFLICT ("event_id", "user_id") DO UPDATE SET "status" = 'registered', "registered_at" = now(), "cancelled_at" = NULL, "updated_at" = now() WHERE event_registrations.status = 'cancelled'"#
            ),
            "{sql}"
        );
    }
}
