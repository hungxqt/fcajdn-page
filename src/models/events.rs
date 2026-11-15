//! Event model (design 6.6). Content rules live in the request DTOs; the database CHECK
//! constraints are the last line of defence.

use std::str::FromStr;

use loco_rs::prelude::*;
use sea_orm::{DatabaseTransaction, QuerySelect};
use uuid::Uuid;

pub use super::_entities::events::{self, ActiveModel, Column, Entity, Model};
use crate::errors::AppError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventStatus {
    Draft,
    Published,
    Cancelled,
    Completed,
}

impl EventStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Published => "published",
            Self::Cancelled => "cancelled",
            Self::Completed => "completed",
        }
    }
}

impl FromStr for EventStatus {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "draft" => Ok(Self::Draft),
            "published" => Ok(Self::Published),
            "cancelled" => Ok(Self::Cancelled),
            "completed" => Ok(Self::Completed),
            other => Err(AppError::Internal(format!(
                "unknown event status in database: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocationType {
    InPerson,
    Online,
    Hybrid,
}

impl LocationType {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InPerson => "in_person",
            Self::Online => "online",
            Self::Hybrid => "hybrid",
        }
    }
}

impl FromStr for LocationType {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "in_person" => Ok(Self::InPerson),
            "online" => Ok(Self::Online),
            "hybrid" => Ok(Self::Hybrid),
            other => Err(AppError::Internal(format!(
                "unknown location type in database: {other}"
            ))),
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
    /// The event's status as an enum.
    ///
    /// # Errors
    ///
    /// `AppError::Internal` when the stored status is unknown.
    pub fn status_enum(&self) -> Result<EventStatus, AppError> {
        self.status.parse()
    }

    /// The event's location type as an enum.
    ///
    /// # Errors
    ///
    /// `AppError::Internal` when the stored location type is unknown.
    pub fn location_type_enum(&self) -> Result<LocationType, AppError> {
        self.location_type.parse()
    }

    /// `SELECT ... FOR UPDATE` by public id. `None` when no such event exists.
    ///
    /// Lock order (design 5.6): `events` -> `users` (ascending id). Take this lock before any
    /// `users` row lock.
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

    /// Counter reconciliation (design 19.3): events whose `registered_count` differs from the
    /// number of `registered` rows. Returns `(event pid, registered_count, actual)`; an empty
    /// result means the invariant holds. Reads only, no locks.
    /// Counter reconciliation (design 19.3): events whose `registered_count` differs from the
    /// number of `registered` attendee rows. Returns `(event pid, registered_count, actual)`.
    ///
    /// # Errors
    ///
    /// A DB error.
    pub async fn registration_counter_mismatches<C: ConnectionTrait>(
        db: &C,
    ) -> ModelResult<Vec<(Uuid, i32, i64)>> {
        let rows = db
            .query_all_raw(sea_orm::Statement::from_string(
                db.get_database_backend(),
                "SELECT e.pid, e.registered_count, \
                        COUNT(r.id) FILTER (WHERE r.participation_type = 'attendee' AND r.status = 'registered') AS actual \
                 FROM events e \
                 LEFT JOIN event_participations r ON r.event_id = e.id \
                 GROUP BY e.id \
                 HAVING e.registered_count <> COUNT(r.id) FILTER (WHERE r.participation_type = 'attendee' AND r.status = 'registered') \
                 ORDER BY e.id",
            ))
            .await?;
        rows.iter()
            .map(|row| {
                Ok((
                    row.try_get::<Uuid>("", "pid")?,
                    row.try_get::<i32>("", "registered_count")?,
                    row.try_get::<i64>("", "actual")?,
                ))
            })
            .collect::<Result<Vec<_>, DbErr>>()
            .map_err(Into::into)
    }

    /// Counter reconciliation (design 19.3): events whose `approved_speaker_count` differs from the
    /// number of `approved` speaker rows. Returns `(event pid, approved_speaker_count, actual)`.
    ///
    /// # Errors
    ///
    /// A DB error.
    pub async fn speaker_counter_mismatches<C: ConnectionTrait>(
        db: &C,
    ) -> ModelResult<Vec<(Uuid, i32, i64)>> {
        let rows = db
            .query_all_raw(sea_orm::Statement::from_string(
                db.get_database_backend(),
                "SELECT e.pid, e.approved_speaker_count, \
                        COUNT(p.id) FILTER (WHERE p.participation_type = 'speaker' AND p.status = 'approved') AS actual \
                 FROM events e \
                 LEFT JOIN event_participations p ON p.event_id = e.id \
                 GROUP BY e.id \
                 HAVING e.approved_speaker_count <> COUNT(p.id) FILTER (WHERE p.participation_type = 'speaker' AND p.status = 'approved') \
                 ORDER BY e.id",
            ))
            .await?;
        rows.iter()
            .map(|row| {
                Ok((
                    row.try_get::<Uuid>("", "pid")?,
                    row.try_get::<i32>("", "approved_speaker_count")?,
                    row.try_get::<i64>("", "actual")?,
                ))
            })
            .collect::<Result<Vec<_>, DbErr>>()
            .map_err(Into::into)
    }

    /// Mark every published event that has ended as completed (design 10.1). One statement,
    /// idempotent; returns the number of events completed.
    ///
    /// # Errors
    ///
    /// A DB error.
    pub async fn complete_past<C: ConnectionTrait>(db: &C) -> ModelResult<u64> {
        let result = db
            .execute_unprepared(
                "UPDATE events SET status = 'completed', completed_at = now(), updated_at = now()                  WHERE status = 'published' AND ends_at < now()",
            )
            .await?;
        Ok(result.rows_affected())
    }
}
