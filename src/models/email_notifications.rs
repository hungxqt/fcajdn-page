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
pub const TYPE_SPEAKER_SUBMISSION_RECEIVED: &str = "speaker_submission_received";
pub const TYPE_SPEAKER_SUBMISSION_REVIEWED: &str = "speaker_submission_reviewed";
pub const TYPE_SPEAKER_SUBMISSION_REVOKED: &str = "speaker_submission_revoked";
pub const TYPE_SPEAKER_SUBMISSION_REVISION_REQUESTED: &str =
    "speaker_submission_revision_requested";
pub const TYPE_EVENT_CANCELLED: &str = "event_cancelled";
pub const TYPE_EVENT_SCHEDULE_CHANGED: &str = "event_schedule_changed";
pub const TYPE_EVENT_REMINDER_24H: &str = "event_reminder_24h";
pub const TYPE_EXTRA_SLOT_ALLOCATED: &str = "extra_slot_allocated";
pub const TYPE_ADMIN_STALLED_PENDING_ALERT: &str = "admin_stalled_pending_alert";
pub const TYPE_EVENT_ANNOUNCEMENT: &str = "event_announcement";

/// Catalogue of `email_notifications.notification_type` (`ck_email_notifications_type`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmailNotificationType {
    EventPublished,
    AttendeeApplicationReceived,
    AttendeeApplicationReviewed,
    WaitlistJoined,
    WaitlistPromoted,
    SpeakerFallbackUnavailable,
    SpeakerSubmissionReceived,
    SpeakerSubmissionReviewed,
    SpeakerSubmissionRevoked,
    SpeakerSubmissionRevisionRequested,
    EventCancelled,
    EventScheduleChanged,
    EventReminder24h,
    ExtraSlotAllocated,
    AdminStalledPendingAlert,
    EventAnnouncement,
}

impl EmailNotificationType {
    pub const ALL: [Self; 16] = [
        Self::EventPublished,
        Self::AttendeeApplicationReceived,
        Self::AttendeeApplicationReviewed,
        Self::WaitlistJoined,
        Self::WaitlistPromoted,
        Self::SpeakerFallbackUnavailable,
        Self::SpeakerSubmissionReceived,
        Self::SpeakerSubmissionReviewed,
        Self::SpeakerSubmissionRevoked,
        Self::SpeakerSubmissionRevisionRequested,
        Self::EventCancelled,
        Self::EventScheduleChanged,
        Self::EventReminder24h,
        Self::ExtraSlotAllocated,
        Self::AdminStalledPendingAlert,
        Self::EventAnnouncement,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::EventPublished => TYPE_EVENT_PUBLISHED,
            Self::AttendeeApplicationReceived => TYPE_ATTENDEE_APPLICATION_RECEIVED,
            Self::AttendeeApplicationReviewed => TYPE_ATTENDEE_APPLICATION_REVIEWED,
            Self::WaitlistJoined => TYPE_WAITLIST_JOINED,
            Self::WaitlistPromoted => TYPE_WAITLIST_PROMOTED,
            Self::SpeakerFallbackUnavailable => TYPE_SPEAKER_FALLBACK_UNAVAILABLE,
            Self::SpeakerSubmissionReceived => TYPE_SPEAKER_SUBMISSION_RECEIVED,
            Self::SpeakerSubmissionReviewed => TYPE_SPEAKER_SUBMISSION_REVIEWED,
            Self::SpeakerSubmissionRevoked => TYPE_SPEAKER_SUBMISSION_REVOKED,
            Self::SpeakerSubmissionRevisionRequested => TYPE_SPEAKER_SUBMISSION_REVISION_REQUESTED,
            Self::EventCancelled => TYPE_EVENT_CANCELLED,
            Self::EventScheduleChanged => TYPE_EVENT_SCHEDULE_CHANGED,
            Self::EventReminder24h => TYPE_EVENT_REMINDER_24H,
            Self::ExtraSlotAllocated => TYPE_EXTRA_SLOT_ALLOCATED,
            Self::AdminStalledPendingAlert => TYPE_ADMIN_STALLED_PENDING_ALERT,
            Self::EventAnnouncement => TYPE_EVENT_ANNOUNCEMENT,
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
            TYPE_SPEAKER_SUBMISSION_RECEIVED => Ok(Self::SpeakerSubmissionReceived),
            TYPE_SPEAKER_SUBMISSION_REVIEWED => Ok(Self::SpeakerSubmissionReviewed),
            TYPE_SPEAKER_SUBMISSION_REVOKED => Ok(Self::SpeakerSubmissionRevoked),
            TYPE_SPEAKER_SUBMISSION_REVISION_REQUESTED => {
                Ok(Self::SpeakerSubmissionRevisionRequested)
            }
            TYPE_EVENT_CANCELLED => Ok(Self::EventCancelled),
            TYPE_EVENT_SCHEDULE_CHANGED => Ok(Self::EventScheduleChanged),
            TYPE_EVENT_REMINDER_24H => Ok(Self::EventReminder24h),
            TYPE_EXTRA_SLOT_ALLOCATED => Ok(Self::ExtraSlotAllocated),
            TYPE_ADMIN_STALLED_PENDING_ALERT => Ok(Self::AdminStalledPendingAlert),
            TYPE_EVENT_ANNOUNCEMENT => Ok(Self::EventAnnouncement),
            other => Err(AppError::Internal(format!(
                "unknown email notification type in database: {other}"
            ))),
        }
    }
}

/// Outcome of reviewing a speaker proposal (Wave 1 Feature 1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpeakerReviewDecision {
    Approved,
    Rejected,
}

impl SpeakerReviewDecision {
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
            Self::Rejected => "không được chọn",
        }
    }

    #[must_use]
    pub const fn expected_participation_status(self) -> &'static str {
        match self {
            Self::Approved => "approved",
            Self::Rejected => "rejected",
        }
    }
}

impl FromStr for SpeakerReviewDecision {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "approved" => Ok(Self::Approved),
            "rejected" => Ok(Self::Rejected),
            other => Err(AppError::Internal(format!(
                "unknown speaker review decision: {other}"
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

/// `dedupe_key` for a speaker submission received notification:
/// `speaker_submission_received:<submission id>`.
#[must_use]
pub fn speaker_submission_received_dedupe_key(submission_id: i64) -> String {
    format!("{TYPE_SPEAKER_SUBMISSION_RECEIVED}:{submission_id}")
}

/// `dedupe_key` for a speaker submission reviewed notification:
/// `speaker_submission_reviewed:<submission id>:<approved|rejected>`.
#[must_use]
pub fn speaker_submission_reviewed_dedupe_key(
    submission_id: i64,
    decision: SpeakerReviewDecision,
) -> String {
    format!(
        "{TYPE_SPEAKER_SUBMISSION_REVIEWED}:{submission_id}:{}",
        decision.as_str()
    )
}

/// `dedupe_key` for a speaker submission revoked notification:
/// `speaker_submission_revoked:<submission id>`.
#[must_use]
pub fn speaker_submission_revoked_dedupe_key(submission_id: i64) -> String {
    format!("{TYPE_SPEAKER_SUBMISSION_REVOKED}:{submission_id}")
}

/// `dedupe_key` for a speaker submission revision-requested notification:
/// `speaker_submission_revision_requested:<submission id>:<revision count>`.
#[must_use]
pub fn speaker_submission_revision_requested_dedupe_key(
    submission_id: i64,
    revision_count: i32,
) -> String {
    format!("{TYPE_SPEAKER_SUBMISSION_REVISION_REQUESTED}:{submission_id}:{revision_count}")
}

/// `dedupe_key` for a recipient's cancelled-event notification:
/// `event_cancelled:<event id>:<user id>`.
#[must_use]
pub fn event_cancelled_recipient_dedupe_key(event_id: i64, user_id: i64) -> String {
    recipient_dedupe_key(TYPE_EVENT_CANCELLED, event_id, user_id)
}

/// `dedupe_key` for a recipient's schedule-changed notification:
/// `event_schedule_changed:<event id>:<schedule_revision>:<user id>`.
#[must_use]
pub fn event_schedule_changed_recipient_dedupe_key(
    event_id: i64,
    schedule_revision: i32,
    user_id: i64,
) -> String {
    format!("{TYPE_EVENT_SCHEDULE_CHANGED}:{event_id}:{schedule_revision}:{user_id}")
}

/// `dedupe_key` for a recipient's 24-hour reminder notification:
/// `event_reminder_24h:<event id>:<user id>`.
#[must_use]
pub fn event_reminder_24h_recipient_dedupe_key(event_id: i64, user_id: i64) -> String {
    recipient_dedupe_key(TYPE_EVENT_REMINDER_24H, event_id, user_id)
}

/// Parse `(submission_id, optional decision)` from a speaker submission `dedupe_key`.
#[must_use]
pub fn parse_speaker_submission_dedupe_key(
    notification_type: &str,
    dedupe_key: &str,
) -> Option<(i64, Option<SpeakerReviewDecision>)> {
    match notification_type {
        TYPE_SPEAKER_SUBMISSION_RECEIVED => {
            let rest = dedupe_key.strip_prefix("speaker_submission_received:")?;
            let id = rest.parse::<i64>().ok()?;
            Some((id, None))
        }
        TYPE_SPEAKER_SUBMISSION_REVIEWED => {
            let rest = dedupe_key.strip_prefix("speaker_submission_reviewed:")?;
            let (id_str, dec_str) = rest.split_once(':')?;
            let id = id_str.parse::<i64>().ok()?;
            let decision = dec_str.parse::<SpeakerReviewDecision>().ok()?;
            Some((id, Some(decision)))
        }
        TYPE_SPEAKER_SUBMISSION_REVOKED => {
            let rest = dedupe_key.strip_prefix("speaker_submission_revoked:")?;
            let id = rest.parse::<i64>().ok()?;
            Some((id, None))
        }
        TYPE_SPEAKER_SUBMISSION_REVISION_REQUESTED => {
            let rest = dedupe_key.strip_prefix("speaker_submission_revision_requested:")?;
            let (id_str, rev_str) = rest.split_once(':')?;
            let id = id_str.parse::<i64>().ok()?;
            let rev = rev_str.parse::<i32>().ok()?;
            if rev <= 0 {
                return None;
            }
            Some((id, None))
        }
        _ => None,
    }
}

/// Parse `(event_id, schedule_revision, user_id)` from `event_schedule_changed:<event_id>:<rev>:<user_id>`.
#[must_use]
pub fn parse_event_schedule_changed_dedupe_key(dedupe_key: &str) -> Option<(i64, i32, i64)> {
    let rest = dedupe_key.strip_prefix("event_schedule_changed:")?;
    let mut parts = rest.split(':');
    let event_id = parts.next()?.parse::<i64>().ok()?;
    let rev = parts.next()?.parse::<i32>().ok()?;
    let user_id = parts.next()?.parse::<i64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((event_id, rev, user_id))
}

/// `dedupe_key` for an organizer event announcement email:
/// `event_announcement:<announcement_id>:<user_id>`.
#[must_use]
pub fn event_announcement_recipient_dedupe_key(announcement_id: i64, user_id: i64) -> String {
    format!("{TYPE_EVENT_ANNOUNCEMENT}:{announcement_id}:{user_id}")
}

/// Parse `(announcement_id, user_id)` from `event_announcement:<announcement_id>:<user_id>`.
#[must_use]
pub fn parse_event_announcement_dedupe_key(dedupe_key: &str) -> Option<(i64, i64)> {
    let rest = dedupe_key.strip_prefix("event_announcement:")?;
    let mut parts = rest.split(':');
    let announcement_id = parts.next()?.parse::<i64>().ok()?;
    let user_id = parts.next()?.parse::<i64>().ok()?;
    if parts.next().is_some() || announcement_id <= 0 || user_id <= 0 {
        return None;
    }
    Some((announcement_id, user_id))
}

/// Parse `(event_id, user_id)` from `<notification_type>:<event_id>:<user_id>`.
#[must_use]
pub fn parse_event_recipient_dedupe_key(
    notification_type: &str,
    dedupe_key: &str,
) -> Option<(i64, i64)> {
    let rest = dedupe_key
        .strip_prefix(notification_type)?
        .strip_prefix(':')?;
    let (event_str, user_str) = rest.split_once(':')?;
    if user_str.contains(':') {
        return None;
    }
    Some((
        event_str.parse::<i64>().ok()?,
        user_str.parse::<i64>().ok()?,
    ))
}

/// `dedupe_key` for a targeted extra-slot allocation email notification:
/// `extra_slot_allocated:<allocation id>` (design `10.20.1`).
#[must_use]
pub fn extra_slot_allocated_dedupe_key(allocation_id: i64) -> String {
    format!("{TYPE_EXTRA_SLOT_ALLOCATED}:{allocation_id}")
}

/// Parse `allocation_id` from `extra_slot_allocated:<allocation_id>`.
#[must_use]
pub fn parse_extra_slot_allocated_dedupe_key(dedupe_key: &str) -> Option<i64> {
    dedupe_key
        .strip_prefix("extra_slot_allocated:")?
        .parse::<i64>()
        .ok()
}

/// `dedupe_key` for one admin recipient of a stalled-pending alert:
/// `admin.stalled_pending_alert:<event id>:<bucket>:<user id>` (design `10.20.1`).
#[must_use]
pub fn admin_stalled_pending_alert_recipient_dedupe_key(
    event_id: i64,
    bucket: i64,
    user_id: i64,
) -> String {
    format!("admin.stalled_pending_alert:{event_id}:{bucket}:{user_id}")
}

/// Parse `(event_id, bucket, user_id)` from either
/// `admin.stalled_pending_alert:<event_id>:<bucket>:<user_id>` or
/// `admin_stalled_pending_alert:<event_id>:<bucket>:<user_id>`.
#[must_use]
pub fn parse_admin_stalled_pending_alert_dedupe_key(dedupe_key: &str) -> Option<(i64, i64, i64)> {
    let rest = dedupe_key
        .strip_prefix("admin.stalled_pending_alert:")
        .or_else(|| dedupe_key.strip_prefix("admin_stalled_pending_alert:"))?;
    let mut parts = rest.split(':');
    let event_id = parts.next()?.parse::<i64>().ok()?;
    let bucket = parts.next()?.parse::<i64>().ok()?;
    let user_id = parts.next()?.parse::<i64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((event_id, bucket, user_id))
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

    /// Reset an existing row (failed, skipped, or sent) to pending for manual re-send.
    pub async fn reset_for_manual_send<C: ConnectionTrait>(
        db: &C,
        id: i64,
        recipient_email: &str,
        message_id: &str,
    ) -> ModelResult<Option<Self>> {
        let sql = "UPDATE email_notifications \
                   SET recipient_email = $2, \
                       status = 'pending', \
                       attempts = 0, \
                       available_at = now(), \
                       queued_at = now(), \
                       lease_token = NULL, \
                       lease_expires_at = NULL, \
                       send_started_at = CASE WHEN status = 'sent' THEN NULL ELSE send_started_at END, \
                       sent_at = NULL, \
                       failed_at = NULL, \
                       skipped_reason = NULL, \
                       last_error_code = NULL, \
                       last_error = NULL, \
                       message_id = $3, \
                       updated_at = now() \
                 WHERE id = $1 \
                   AND status IN ('failed', 'skipped', 'sent') \
                RETURNING *";
        let res = db
            .query_one_raw(sea_orm::Statement::from_sql_and_values(
                sea_orm::DatabaseBackend::Postgres,
                sql,
                vec![id.into(), recipient_email.into(), message_id.into()],
            ))
            .await?;
        if let Some(row) = res {
            Ok(Some(<Self as sea_orm::FromQueryResult>::from_query_result(
                &row, "",
            )?))
        } else {
            Ok(None)
        }
    }

    /// Atomically reset a `failed` row to `pending` for admin retry (design 10.9).
    ///
    /// # Errors
    /// `AppError::NotFound`, `AppError::InvalidStateTransition`, or a DB error.
    pub async fn reset_failed_for_admin_retry<C: ConnectionTrait>(
        db: &C,
        pid: Uuid,
    ) -> Result<Self, AppError> {
        let updated = Entity::find()
            .from_raw_sql(sea_orm::Statement::from_sql_and_values(
                sea_orm::DatabaseBackend::Postgres,
                r"UPDATE email_notifications
   SET status = 'pending', attempts = 0, available_at = now(), queued_at = now(),
       failed_at = NULL, last_error_code = NULL, last_error = NULL,
       lease_token = NULL, lease_expires_at = NULL, updated_at = now()
 WHERE pid = $1::uuid AND status = 'failed'
RETURNING *",
                vec![pid.into()],
            ))
            .one(db)
            .await?;
        if let Some(row) = updated {
            return Ok(row);
        }
        match Self::find_by_pid(db, pid).await? {
            None => Err(AppError::NotFound),
            Some(current) => Err(AppError::InvalidStateTransition {
                from: current.status,
                to: "pending".to_string(),
            }),
        }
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
        for t in EmailNotificationType::ALL {
            assert_eq!(t.as_str().parse::<EmailNotificationType>().unwrap(), t);
        }
        assert_eq!(EmailNotificationType::ALL.len(), 16);
        assert!("newsletter".parse::<EmailNotificationType>().is_err());

        assert_eq!(
            event_announcement_recipient_dedupe_key(77, 19),
            "event_announcement:77:19"
        );
        assert_eq!(
            parse_event_announcement_dedupe_key("event_announcement:77:19"),
            Some((77, 19))
        );
        assert_eq!(
            parse_event_announcement_dedupe_key("event_announcement:0:19"),
            None
        );
        assert_eq!(
            parse_event_announcement_dedupe_key("event_announcement:77:19:extra"),
            None
        );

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

    #[test]
    fn wave1_lifecycle_and_reminder_dedupe_keys_format_and_parse() {
        assert_eq!(
            speaker_submission_received_dedupe_key(42),
            "speaker_submission_received:42"
        );
        assert_eq!(
            speaker_submission_reviewed_dedupe_key(42, SpeakerReviewDecision::Approved),
            "speaker_submission_reviewed:42:approved"
        );
        assert_eq!(
            speaker_submission_reviewed_dedupe_key(42, SpeakerReviewDecision::Rejected),
            "speaker_submission_reviewed:42:rejected"
        );
        assert_eq!(
            speaker_submission_revoked_dedupe_key(42),
            "speaker_submission_revoked:42"
        );
        assert_eq!(
            speaker_submission_revision_requested_dedupe_key(42, 2),
            "speaker_submission_revision_requested:42:2"
        );
        assert_eq!(
            parse_speaker_submission_dedupe_key(
                TYPE_SPEAKER_SUBMISSION_REVOKED,
                "speaker_submission_revoked:42"
            ),
            Some((42, None))
        );
        assert_eq!(
            parse_speaker_submission_dedupe_key(
                TYPE_SPEAKER_SUBMISSION_REVISION_REQUESTED,
                "speaker_submission_revision_requested:42:2"
            ),
            Some((42, None))
        );
        assert_eq!(
            parse_speaker_submission_dedupe_key(
                TYPE_SPEAKER_SUBMISSION_REVISION_REQUESTED,
                "speaker_submission_revision_requested:42:0"
            ),
            None
        );
        assert_eq!(
            event_cancelled_recipient_dedupe_key(7, 99),
            "event_cancelled:7:99"
        );
        assert_eq!(
            event_schedule_changed_recipient_dedupe_key(7, 3, 99),
            "event_schedule_changed:7:3:99"
        );
        assert_eq!(
            event_reminder_24h_recipient_dedupe_key(7, 42),
            "event_reminder_24h:7:42"
        );

        assert_eq!(
            parse_speaker_submission_dedupe_key(
                TYPE_SPEAKER_SUBMISSION_RECEIVED,
                "speaker_submission_received:42"
            ),
            Some((42, None))
        );
        assert_eq!(
            parse_speaker_submission_dedupe_key(
                TYPE_SPEAKER_SUBMISSION_REVIEWED,
                "speaker_submission_reviewed:42:approved"
            ),
            Some((42, Some(SpeakerReviewDecision::Approved)))
        );
        assert_eq!(
            parse_speaker_submission_dedupe_key(
                TYPE_SPEAKER_SUBMISSION_REVIEWED,
                "speaker_submission_reviewed:42:rejected"
            ),
            Some((42, Some(SpeakerReviewDecision::Rejected)))
        );
        assert_eq!(
            parse_speaker_submission_dedupe_key(
                TYPE_SPEAKER_SUBMISSION_REVIEWED,
                "speaker_submission_reviewed:42:pending"
            ),
            None
        );

        assert_eq!(
            parse_event_schedule_changed_dedupe_key("event_schedule_changed:7:3:99"),
            Some((7, 3, 99))
        );
        assert_eq!(
            parse_event_schedule_changed_dedupe_key("event_schedule_changed:7:99"),
            None
        );
        assert_eq!(
            parse_event_recipient_dedupe_key(TYPE_EVENT_CANCELLED, "event_cancelled:7:99"),
            Some((7, 99))
        );
        assert_eq!(
            parse_event_recipient_dedupe_key(TYPE_EVENT_REMINDER_24H, "event_reminder_24h:7:42"),
            Some((7, 42))
        );
        assert_eq!(
            extra_slot_allocated_dedupe_key(15),
            "extra_slot_allocated:15"
        );
        assert_eq!(
            parse_extra_slot_allocated_dedupe_key("extra_slot_allocated:15"),
            Some(15)
        );
        assert_eq!(
            admin_stalled_pending_alert_recipient_dedupe_key(7, 19850, 3),
            "admin.stalled_pending_alert:7:19850:3"
        );
        assert_eq!(
            parse_admin_stalled_pending_alert_dedupe_key("admin.stalled_pending_alert:7:19850:3"),
            Some((7, 19850, 3))
        );
        assert_eq!(
            parse_admin_stalled_pending_alert_dedupe_key("admin_stalled_pending_alert:7:19850:3"),
            Some((7, 19850, 3))
        );
    }
}
