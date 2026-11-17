//! Transactional outbox (design 6.9, 10.4). Rows are written by the publish transaction and
//! processed by `OutboxDispatchWorker` under a lease (`lease_token`, `lease_expires_at`). The
//! claim/renew/complete SQL lives in `services::outbox`; this module holds the entity wrapper,
//! the status enum and the key helpers.

use std::str::FromStr;

use loco_rs::prelude::*;

pub use super::_entities::outbox_events::{self, ActiveModel, Column, Entity, Model};
use crate::errors::AppError;

/// Event type for published event announcements (`ck_outbox_events_type`).
pub const EVENT_PUBLISHED: &str = "event.published";
/// Event type for attendee application received notifications (`ck_outbox_events_type`).
pub const ATTENDEE_APPLICATION_RECEIVED: &str = "attendee_application.received";
/// Event type for attendee application reviewed notifications (`ck_outbox_events_type`).
pub const ATTENDEE_APPLICATION_REVIEWED: &str = "attendee_application.reviewed";
/// Event type for an attendee joining the waiting list (`ck_outbox_events_type`, v1.7).
pub const WAITLIST_JOINED: &str = "waitlist.joined";
/// Event type for a waiting-list row promoted to `pending` (`ck_outbox_events_type`, v1.7).
pub const WAITLIST_PROMOTED: &str = "waitlist.promoted";
/// Event type for a speaker fallback that could not be activated (`ck_outbox_events_type`, v1.7).
pub const SPEAKER_FALLBACK_UNAVAILABLE: &str = "speaker_fallback.unavailable";
/// `aggregate_type` of an event row.
pub const AGGREGATE_EVENT: &str = "event";
/// `aggregate_type` of an attendee application row.
pub const AGGREGATE_ATTENDEE_APPLICATION: &str = "attendee_application";
/// `aggregate_type` of a speaker submission fallback row (v1.7).
pub const AGGREGATE_SPEAKER_SUBMISSION_FALLBACK: &str = "speaker_submission_fallback";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutboxStatus {
    Pending,
    Processing,
    Processed,
    Failed,
}

impl OutboxStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Processing => "processing",
            Self::Processed => "processed",
            Self::Failed => "failed",
        }
    }
}

impl FromStr for OutboxStatus {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "pending" => Ok(Self::Pending),
            "processing" => Ok(Self::Processing),
            "processed" => Ok(Self::Processed),
            "failed" => Ok(Self::Failed),
            other => Err(AppError::Internal(format!(
                "unknown outbox status in database: {other}"
            ))),
        }
    }
}

/// `dedupe_key` of the outbox row of a published event: `event.published:<event id>`.
#[must_use]
pub fn event_published_dedupe_key(event_id: i64) -> String {
    format!("{EVENT_PUBLISHED}:{event_id}")
}

/// `dedupe_key` of the outbox row for a submitted attendee application:
/// `attendee_application_received:<application id>` (design 10.15).
#[must_use]
pub fn attendee_application_received_dedupe_key(application_id: i64) -> String {
    format!("attendee_application_received:{application_id}")
}

/// `dedupe_key` of the outbox row for a reviewed attendee application:
/// `attendee_application_reviewed:<application id>:<approved|rejected>` (design 10.15).
#[must_use]
pub fn attendee_application_reviewed_dedupe_key(application_id: i64, decision: &str) -> String {
    format!("attendee_application_reviewed:{application_id}:{decision}")
}

/// `dedupe_key` of the outbox row for a waiting-list join: `waitlist_joined:<application id>`
/// (design 10.18).
#[must_use]
pub fn waitlist_joined_dedupe_key(application_id: i64) -> String {
    format!("waitlist_joined:{application_id}")
}

/// `dedupe_key` of the outbox row for a waiting-list promotion:
/// `waitlist_promoted:<application id>` (design 10.18).
#[must_use]
pub fn waitlist_promoted_dedupe_key(application_id: i64) -> String {
    format!("waitlist_promoted:{application_id}")
}

/// `dedupe_key` of the outbox row for an unavailable speaker fallback:
/// `speaker_fallback_unavailable:<fallback id>` (design 10.18).
#[must_use]
pub fn speaker_fallback_unavailable_dedupe_key(fallback_id: i64) -> String {
    format!("speaker_fallback_unavailable:{fallback_id}")
}

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {
    async fn before_save<C>(self, _db: &C, insert: bool) -> Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        let mut this = self;
        if !insert {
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
    pub fn status_enum(&self) -> Result<OutboxStatus, AppError> {
        self.status.parse()
    }

    /// The outbox row with this id, no lock.
    ///
    /// # Errors
    ///
    /// A DB error.
    pub async fn find_by_id<C: ConnectionTrait>(db: &C, id: i64) -> ModelResult<Option<Self>> {
        Ok(Entity::find_by_id(id).one(db).await?)
    }

    /// The outbox row with this `dedupe_key`, no lock.
    ///
    /// # Errors
    ///
    /// A DB error.
    pub async fn find_by_dedupe_key<C: ConnectionTrait>(
        db: &C,
        key: &str,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::DedupeKey.eq(key))
            .one(db)
            .await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_round_trips_and_rejects_unknown() {
        for s in [
            OutboxStatus::Pending,
            OutboxStatus::Processing,
            OutboxStatus::Processed,
            OutboxStatus::Failed,
        ] {
            assert_eq!(s.as_str().parse::<OutboxStatus>().unwrap(), s);
        }
        assert!(matches!(
            "done".parse::<OutboxStatus>(),
            Err(AppError::Internal(_))
        ));
    }

    #[test]
    fn dedupe_key_format() {
        assert_eq!(event_published_dedupe_key(42), "event.published:42");
        assert_eq!(
            attendee_application_received_dedupe_key(42),
            "attendee_application_received:42"
        );
        assert_eq!(
            attendee_application_reviewed_dedupe_key(42, "approved"),
            "attendee_application_reviewed:42:approved"
        );
        assert_eq!(
            attendee_application_reviewed_dedupe_key(42, "rejected"),
            "attendee_application_reviewed:42:rejected"
        );
        assert_eq!(waitlist_joined_dedupe_key(42), "waitlist_joined:42");
        assert_eq!(waitlist_promoted_dedupe_key(42), "waitlist_promoted:42");
        assert_eq!(
            speaker_fallback_unavailable_dedupe_key(7),
            "speaker_fallback_unavailable:7"
        );
    }
}
