//! Speaker application model (design 6.4). Content rules live in the request DTOs; the database
//! CHECK constraints are the last line of defence.

use std::str::FromStr;

use loco_rs::prelude::*;
use sea_orm::{DatabaseTransaction, QuerySelect};
use uuid::Uuid;

pub use super::_entities::speaker_applications::{self, ActiveModel, Column, Entity, Model};
use crate::errors::AppError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplicationStatus {
    Pending,
    Approved,
    Rejected,
}

impl ApplicationStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Approved => "approved",
            Self::Rejected => "rejected",
        }
    }
}

impl FromStr for ApplicationStatus {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "pending" => Ok(Self::Pending),
            "approved" => Ok(Self::Approved),
            "rejected" => Ok(Self::Rejected),
            other => Err(AppError::Internal(format!(
                "unknown application status in database: {other}"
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
    /// The application's status as an enum.
    ///
    /// # Errors
    ///
    /// `AppError::Internal` when the stored status is unknown.
    pub fn status_enum(&self) -> Result<ApplicationStatus, AppError> {
        self.status.parse()
    }

    /// `SELECT ... FOR UPDATE` by public id. `None` when no such application exists.
    ///
    /// Lock order (design 5.6/9.3): `speaker_applications` -> `users` -> `speaker_profiles`.
    /// Take this lock before any `users` row lock.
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
}
