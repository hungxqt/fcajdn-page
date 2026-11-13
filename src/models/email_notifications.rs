//! Per-recipient email notifications (design 6.10, 10.4.5). Rows are created by the outbox
//! fan-out and sent by `SendEmailNotificationWorker` under a lease. The claim/send SQL lives in
//! `services::email_notifications`; this module holds the entity wrapper, the status enum and
//! the key helpers.

use std::str::FromStr;

use loco_rs::prelude::*;
use uuid::Uuid;

pub use super::_entities::email_notifications::{self, ActiveModel, Column, Entity, Model};
use crate::errors::AppError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmailStatus {
    Pending,
    Sending,
    Sent,
    Failed,
    Skipped,
}

impl EmailStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Sending => "sending",
            Self::Sent => "sent",
            Self::Failed => "failed",
            Self::Skipped => "skipped",
        }
    }
}

impl FromStr for EmailStatus {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "pending" => Ok(Self::Pending),
            "sending" => Ok(Self::Sending),
            "sent" => Ok(Self::Sent),
            "failed" => Ok(Self::Failed),
            "skipped" => Ok(Self::Skipped),
            other => Err(AppError::Internal(format!(
                "unknown email notification status in database: {other}"
            ))),
        }
    }
}

/// `dedupe_key` of one recipient's notification: `<type>:<event id>:<user id>`
/// (for example `event_published:7:42`).
#[must_use]
pub fn recipient_dedupe_key(notification_type: &str, event_id: i64, user_id: i64) -> String {
    format!("{notification_type}:{event_id}:{user_id}")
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
    /// The row's status as an enum.
    ///
    /// # Errors
    ///
    /// `AppError::Internal` when the stored status is unknown.
    pub fn status_enum(&self) -> Result<EmailStatus, AppError> {
        self.status.parse()
    }

    /// The row with this public id, no lock.
    ///
    /// # Errors
    ///
    /// A DB error.
    pub async fn find_by_pid<C: ConnectionTrait>(db: &C, pid: Uuid) -> ModelResult<Option<Self>> {
        Ok(Entity::find().filter(Column::Pid.eq(pid)).one(db).await?)
    }

    /// The row with this internal id, no lock (workers address rows by id).
    ///
    /// # Errors
    ///
    /// A DB error.
    pub async fn find_by_id<C: ConnectionTrait>(db: &C, id: i64) -> ModelResult<Option<Self>> {
        Ok(Entity::find_by_id(id).one(db).await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_round_trips_and_rejects_unknown() {
        for s in [
            EmailStatus::Pending,
            EmailStatus::Sending,
            EmailStatus::Sent,
            EmailStatus::Failed,
            EmailStatus::Skipped,
        ] {
            assert_eq!(s.as_str().parse::<EmailStatus>().unwrap(), s);
        }
        assert!("queued".parse::<EmailStatus>().is_err());
    }

    #[test]
    fn dedupe_key_format() {
        assert_eq!(
            recipient_dedupe_key("event_published", 7, 42),
            "event_published:7:42"
        );
    }
}
