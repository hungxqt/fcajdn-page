//! Per-recipient email notifications (design 6.10, 10.4.5). Rows are created by the outbox
//! fan-out and sent by `SendEmailNotificationWorker` under a lease. The claim/send SQL lives in
//! `services::email_notifications`; this module holds the entity wrapper, the status enum and
//! the key helpers.

use std::str::FromStr;

use loco_rs::prelude::*;
use uuid::Uuid;

pub use super::_entities::email_notifications::{self, ActiveModel, Column, Entity, Model};
use crate::errors::AppError;

pub const TYPE_EVENT_PUBLISHED: &str = "event_published";
pub const TYPE_ATTENDEE_APPLICATION_RECEIVED: &str = "attendee_application_received";
pub const TYPE_ATTENDEE_APPLICATION_REVIEWED: &str = "attendee_application_reviewed";
pub const TYPE_WAITLIST_JOINED: &str = "waitlist_joined";
pub const TYPE_WAITLIST_PROMOTED: &str = "waitlist_promoted";
pub const TYPE_SPEAKER_FALLBACK_UNAVAILABLE: &str = "speaker_fallback_unavailable";

/// Catalogue of `email_notifications.notification_type` (`ck_email_notifications_type`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmailNotificationType {
    EventPublished,
    AttendeeApplicationReceived,
    AttendeeApplicationReviewed,
    WaitlistJoined,
    WaitlistPromoted,
    SpeakerFallbackUnavailable,
}

impl EmailNotificationType {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::EventPublished => TYPE_EVENT_PUBLISHED,
            Self::AttendeeApplicationReceived => TYPE_ATTENDEE_APPLICATION_RECEIVED,
            Self::AttendeeApplicationReviewed => TYPE_ATTENDEE_APPLICATION_REVIEWED,
            Self::WaitlistJoined => TYPE_WAITLIST_JOINED,
            Self::WaitlistPromoted => TYPE_WAITLIST_PROMOTED,
            Self::SpeakerFallbackUnavailable => TYPE_SPEAKER_FALLBACK_UNAVAILABLE,
        }
    }
}

impl FromStr for EmailNotificationType {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            TYPE_EVENT_PUBLISHED => Ok(Self::EventPublished),
            TYPE_ATTENDEE_APPLICATION_RECEIVED => Ok(Self::AttendeeApplicationReceived),
            TYPE_ATTENDEE_APPLICATION_REVIEWED => Ok(Self::AttendeeApplicationReviewed),
            TYPE_WAITLIST_JOINED => Ok(Self::WaitlistJoined),
            TYPE_WAITLIST_PROMOTED => Ok(Self::WaitlistPromoted),
            TYPE_SPEAKER_FALLBACK_UNAVAILABLE => Ok(Self::SpeakerFallbackUnavailable),
            other => Err(AppError::Internal(format!(
                "unknown email notification type in database: {other}"
            ))),
        }
    }
}

/// Outcome of reviewing an attendee application (design 10.15).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplicationDecision {
    Approved,
    Rejected,
}

impl ApplicationDecision {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Approved => "approved",
            Self::Rejected => "rejected",
        }
    }

    #[must_use]
    pub const fn status_label(self) -> &'static str {
        match self {
            Self::Approved => "đã được duyệt",
            Self::Rejected => "bị từ chối",
        }
    }

    #[must_use]
    pub const fn expected_participation_status(self) -> &'static str {
        match self {
            Self::Approved => "registered",
            Self::Rejected => "rejected",
        }
    }
}

impl FromStr for ApplicationDecision {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "approved" => Ok(Self::Approved),
            "rejected" => Ok(Self::Rejected),
            other => Err(AppError::Internal(format!(
                "unknown application decision: {other}"
            ))),
        }
    }
}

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

/// `dedupe_key` for an attendee application received notification:
/// `attendee_application_received:<application id>` (design 10.15).
#[must_use]
pub fn attendee_application_received_dedupe_key(application_id: i64) -> String {
    format!("{TYPE_ATTENDEE_APPLICATION_RECEIVED}:{application_id}")
}

/// `dedupe_key` for an attendee application reviewed notification:
/// `attendee_application_reviewed:<application id>:<approved|rejected>` (design 10.15).
#[must_use]
pub fn attendee_application_reviewed_dedupe_key(
    application_id: i64,
    decision: ApplicationDecision,
) -> String {
    format!(
        "{TYPE_ATTENDEE_APPLICATION_REVIEWED}:{application_id}:{}",
        decision.as_str()
    )
}

/// `dedupe_key` for a waiting-list join notification: `waitlist_joined:<application id>`
/// (design 10.18).
#[must_use]
pub fn waitlist_joined_dedupe_key(application_id: i64) -> String {
    format!("{TYPE_WAITLIST_JOINED}:{application_id}")
}

/// `dedupe_key` for a waiting-list promotion notification: `waitlist_promoted:<application id>`
/// (design 10.18).
#[must_use]
pub fn waitlist_promoted_dedupe_key(application_id: i64) -> String {
    format!("{TYPE_WAITLIST_PROMOTED}:{application_id}")
}

/// `dedupe_key` for an unavailable speaker fallback notification:
/// `speaker_fallback_unavailable:<fallback id>` (design 10.18).
#[must_use]
pub fn speaker_fallback_unavailable_dedupe_key(fallback_id: i64) -> String {
    format!("{TYPE_SPEAKER_FALLBACK_UNAVAILABLE}:{fallback_id}")
}

/// Parse the single id (application id; fallback id for `speaker_fallback_unavailable`) from a
/// v1.7 `dedupe_key`.
#[must_use]
pub fn parse_waitlist_dedupe_key(notification_type: &str, dedupe_key: &str) -> Option<i64> {
    let prefix = match notification_type {
        TYPE_WAITLIST_JOINED => "waitlist_joined:",
        TYPE_WAITLIST_PROMOTED => "waitlist_promoted:",
        TYPE_SPEAKER_FALLBACK_UNAVAILABLE => "speaker_fallback_unavailable:",
        _ => return None,
    };
    dedupe_key.strip_prefix(prefix)?.parse::<i64>().ok()
}

/// Parse `(application_id, optional decision)` from a transactional attendee `dedupe_key`.
#[must_use]
pub fn parse_attendee_application_dedupe_key(
    notification_type: &str,
    dedupe_key: &str,
) -> Option<(i64, Option<ApplicationDecision>)> {
    match notification_type {
        TYPE_ATTENDEE_APPLICATION_RECEIVED => {
            let rest = dedupe_key.strip_prefix("attendee_application_received:")?;
            let id = rest.parse::<i64>().ok()?;
            Some((id, None))
        }
        TYPE_ATTENDEE_APPLICATION_REVIEWED => {
            let rest = dedupe_key.strip_prefix("attendee_application_reviewed:")?;
            let (id_str, dec_str) = rest.split_once(':')?;
            let id = id_str.parse::<i64>().ok()?;
            let decision = dec_str.parse::<ApplicationDecision>().ok()?;
            Some((id, Some(decision)))
        }
        _ => None,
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
        assert_eq!(
            attendee_application_received_dedupe_key(99),
            "attendee_application_received:99"
        );
        assert_eq!(
            attendee_application_reviewed_dedupe_key(99, ApplicationDecision::Approved),
            "attendee_application_reviewed:99:approved"
        );
        assert_eq!(
            attendee_application_reviewed_dedupe_key(99, ApplicationDecision::Rejected),
            "attendee_application_reviewed:99:rejected"
        );
    }

    #[test]
    fn notification_types_and_dedupe_parsing_round_trip() {
        for t in [
            EmailNotificationType::EventPublished,
            EmailNotificationType::AttendeeApplicationReceived,
            EmailNotificationType::AttendeeApplicationReviewed,
            EmailNotificationType::WaitlistJoined,
            EmailNotificationType::WaitlistPromoted,
            EmailNotificationType::SpeakerFallbackUnavailable,
        ] {
            assert_eq!(t.as_str().parse::<EmailNotificationType>().unwrap(), t);
        }
        assert!("newsletter".parse::<EmailNotificationType>().is_err());

        assert_eq!(
            parse_attendee_application_dedupe_key(
                TYPE_ATTENDEE_APPLICATION_RECEIVED,
                "attendee_application_received:42"
            ),
            Some((42, None))
        );
        assert_eq!(
            parse_attendee_application_dedupe_key(
                TYPE_ATTENDEE_APPLICATION_REVIEWED,
                "attendee_application_reviewed:42:approved"
            ),
            Some((42, Some(ApplicationDecision::Approved)))
        );
        assert_eq!(
            parse_attendee_application_dedupe_key(
                TYPE_ATTENDEE_APPLICATION_REVIEWED,
                "attendee_application_reviewed:42:rejected"
            ),
            Some((42, Some(ApplicationDecision::Rejected)))
        );
        assert_eq!(
            parse_attendee_application_dedupe_key(
                TYPE_ATTENDEE_APPLICATION_REVIEWED,
                "attendee_application_reviewed:42:pending"
            ),
            None
        );
        assert_eq!(
            parse_attendee_application_dedupe_key(
                TYPE_ATTENDEE_APPLICATION_RECEIVED,
                "attendee_application_received:abc"
            ),
            None
        );
    }

    #[test]
    fn v17_dedupe_keys_format_and_parse() {
        assert_eq!(waitlist_joined_dedupe_key(5), "waitlist_joined:5");
        assert_eq!(waitlist_promoted_dedupe_key(5), "waitlist_promoted:5");
        assert_eq!(
            speaker_fallback_unavailable_dedupe_key(9),
            "speaker_fallback_unavailable:9"
        );
        assert_eq!(
            parse_waitlist_dedupe_key(TYPE_WAITLIST_JOINED, "waitlist_joined:5"),
            Some(5)
        );
        assert_eq!(
            parse_waitlist_dedupe_key(TYPE_WAITLIST_PROMOTED, "waitlist_promoted:5"),
            Some(5)
        );
        assert_eq!(
            parse_waitlist_dedupe_key(
                TYPE_SPEAKER_FALLBACK_UNAVAILABLE,
                "speaker_fallback_unavailable:9"
            ),
            Some(9)
        );
        assert_eq!(
            parse_waitlist_dedupe_key(TYPE_WAITLIST_JOINED, "waitlist_promoted:5"),
            None
        );
        assert_eq!(
            parse_waitlist_dedupe_key(TYPE_WAITLIST_JOINED, "waitlist_joined:x"),
            None
        );
        assert_eq!(
            parse_waitlist_dedupe_key(TYPE_EVENT_PUBLISHED, "waitlist_joined:5"),
            None
        );
    }
}
