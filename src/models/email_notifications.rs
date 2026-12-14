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
pub const TYPE_ATTENDEE_REGISTRATION_REVOKED: &str = "attendee_registration_revoked";
pub const TYPE_SPEAKER_SUBMISSION_RECEIVED: &str = "speaker_submission_received";
pub const TYPE_SPEAKER_SUBMISSION_REVIEWED: &str = "speaker_submission_reviewed";
pub const TYPE_SPEAKER_SUBMISSION_REVOKED: &str = "speaker_submission_revoked";
pub const TYPE_SPEAKER_SUBMISSION_REVISION_REQUESTED: &str =
    "speaker_submission_revision_requested";
pub const TYPE_EVENT_CANCELLED: &str = "event_cancelled";
pub const TYPE_EVENT_SCHEDULE_CHANGED: &str = "event_schedule_changed";
pub const TYPE_EVENT_REMINDER_24H: &str = "event_reminder_24h";
pub const TYPE_EVENT_ANNOUNCEMENT: &str = "event_announcement";
pub const TYPE_ADMIN_FINALIZE_REMINDER: &str = "admin_finalize_reminder";
pub const TYPE_CO_SPEAKER_INVITED: &str = "co_speaker_invited";
pub const TYPE_POST_EVENT_FOLLOWUP: &str = "post_event_followup";
pub const TYPE_RSVP_RECONFIRMATION_REQUEST: &str = "rsvp_reconfirmation_request";
pub const TYPE_RSVP_RECONFIRMATION_AUTO_RELEASED: &str = "rsvp_reconfirmation_auto_released";
pub const TYPE_VOLUNTEER_APPLICATION_RECEIVED: &str = "volunteer_application_received";
pub const TYPE_VOLUNTEER_ASSIGNMENT_REVIEWED: &str = "volunteer_assignment_reviewed";
pub const TYPE_VOLUNTEER_ASSIGNMENT_COMPLETED: &str = "volunteer_assignment_completed";
pub const TYPE_VOLUNTEER_REMINDER: &str = "volunteer_reminder";
pub const TYPE_TOPIC_REQUEST_STATUS_CHANGED: &str = "topic_request_status_changed";

/// Catalogue of `email_notifications.notification_type` (`ck_email_notifications_type`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmailNotificationType {
    EventPublished,
    AttendeeApplicationReceived,
    AttendeeApplicationReviewed,
    AttendeeRegistrationRevoked,
    SpeakerSubmissionReceived,
    SpeakerSubmissionReviewed,
    SpeakerSubmissionRevoked,
    SpeakerSubmissionRevisionRequested,
    EventCancelled,
    EventScheduleChanged,
    EventReminder24h,
    EventAnnouncement,
    AdminFinalizeReminder,
    CoSpeakerInvited,
    PostEventFollowup,
    RsvpReconfirmationRequest,
    RsvpReconfirmationAutoReleased,
    VolunteerApplicationReceived,
    VolunteerAssignmentReviewed,
    VolunteerAssignmentCompleted,
    VolunteerReminder,
    TopicRequestStatusChanged,
}

impl EmailNotificationType {
    pub const ALL: [Self; 22] = [
        Self::EventPublished,
        Self::AttendeeApplicationReceived,
        Self::AttendeeApplicationReviewed,
        Self::AttendeeRegistrationRevoked,
        Self::SpeakerSubmissionReceived,
        Self::SpeakerSubmissionReviewed,
        Self::SpeakerSubmissionRevoked,
        Self::SpeakerSubmissionRevisionRequested,
        Self::EventCancelled,
        Self::EventScheduleChanged,
        Self::EventReminder24h,
        Self::EventAnnouncement,
        Self::AdminFinalizeReminder,
        Self::CoSpeakerInvited,
        Self::PostEventFollowup,
        Self::RsvpReconfirmationRequest,
        Self::RsvpReconfirmationAutoReleased,
        Self::VolunteerApplicationReceived,
        Self::VolunteerAssignmentReviewed,
        Self::VolunteerAssignmentCompleted,
        Self::VolunteerReminder,
        Self::TopicRequestStatusChanged,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::EventPublished => TYPE_EVENT_PUBLISHED,
            Self::AttendeeApplicationReceived => TYPE_ATTENDEE_APPLICATION_RECEIVED,
            Self::AttendeeApplicationReviewed => TYPE_ATTENDEE_APPLICATION_REVIEWED,
            Self::AttendeeRegistrationRevoked => TYPE_ATTENDEE_REGISTRATION_REVOKED,
            Self::SpeakerSubmissionReceived => TYPE_SPEAKER_SUBMISSION_RECEIVED,
            Self::SpeakerSubmissionReviewed => TYPE_SPEAKER_SUBMISSION_REVIEWED,
            Self::SpeakerSubmissionRevoked => TYPE_SPEAKER_SUBMISSION_REVOKED,
            Self::SpeakerSubmissionRevisionRequested => TYPE_SPEAKER_SUBMISSION_REVISION_REQUESTED,
            Self::EventCancelled => TYPE_EVENT_CANCELLED,
            Self::EventScheduleChanged => TYPE_EVENT_SCHEDULE_CHANGED,
            Self::EventReminder24h => TYPE_EVENT_REMINDER_24H,
            Self::EventAnnouncement => TYPE_EVENT_ANNOUNCEMENT,
            Self::AdminFinalizeReminder => TYPE_ADMIN_FINALIZE_REMINDER,
            Self::CoSpeakerInvited => TYPE_CO_SPEAKER_INVITED,
            Self::PostEventFollowup => TYPE_POST_EVENT_FOLLOWUP,
            Self::RsvpReconfirmationRequest => TYPE_RSVP_RECONFIRMATION_REQUEST,
            Self::RsvpReconfirmationAutoReleased => TYPE_RSVP_RECONFIRMATION_AUTO_RELEASED,
            Self::VolunteerApplicationReceived => TYPE_VOLUNTEER_APPLICATION_RECEIVED,
            Self::VolunteerAssignmentReviewed => TYPE_VOLUNTEER_ASSIGNMENT_REVIEWED,
            Self::VolunteerAssignmentCompleted => TYPE_VOLUNTEER_ASSIGNMENT_COMPLETED,
            Self::VolunteerReminder => TYPE_VOLUNTEER_REMINDER,
            Self::TopicRequestStatusChanged => TYPE_TOPIC_REQUEST_STATUS_CHANGED,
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
            TYPE_ATTENDEE_REGISTRATION_REVOKED => Ok(Self::AttendeeRegistrationRevoked),
            TYPE_SPEAKER_SUBMISSION_RECEIVED => Ok(Self::SpeakerSubmissionReceived),
            TYPE_SPEAKER_SUBMISSION_REVIEWED => Ok(Self::SpeakerSubmissionReviewed),
            TYPE_SPEAKER_SUBMISSION_REVOKED => Ok(Self::SpeakerSubmissionRevoked),
            TYPE_SPEAKER_SUBMISSION_REVISION_REQUESTED => {
                Ok(Self::SpeakerSubmissionRevisionRequested)
            }
            TYPE_EVENT_CANCELLED => Ok(Self::EventCancelled),
            TYPE_EVENT_SCHEDULE_CHANGED => Ok(Self::EventScheduleChanged),
            TYPE_EVENT_REMINDER_24H => Ok(Self::EventReminder24h),
            TYPE_EVENT_ANNOUNCEMENT => Ok(Self::EventAnnouncement),
            TYPE_ADMIN_FINALIZE_REMINDER => Ok(Self::AdminFinalizeReminder),
            TYPE_CO_SPEAKER_INVITED => Ok(Self::CoSpeakerInvited),
            TYPE_POST_EVENT_FOLLOWUP => Ok(Self::PostEventFollowup),
            TYPE_RSVP_RECONFIRMATION_REQUEST => Ok(Self::RsvpReconfirmationRequest),
            TYPE_RSVP_RECONFIRMATION_AUTO_RELEASED => Ok(Self::RsvpReconfirmationAutoReleased),
            TYPE_VOLUNTEER_APPLICATION_RECEIVED => Ok(Self::VolunteerApplicationReceived),
            TYPE_VOLUNTEER_ASSIGNMENT_REVIEWED => Ok(Self::VolunteerAssignmentReviewed),
            TYPE_VOLUNTEER_ASSIGNMENT_COMPLETED => Ok(Self::VolunteerAssignmentCompleted),
            TYPE_VOLUNTEER_REMINDER => Ok(Self::VolunteerReminder),
            TYPE_TOPIC_REQUEST_STATUS_CHANGED => Ok(Self::TopicRequestStatusChanged),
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
        TYPE_ATTENDEE_REGISTRATION_REVOKED => {
            let id = dedupe_key
                .strip_prefix("attendee_registration_revoked:")?
                .parse::<i64>()
                .ok()?;
            Some((id, None))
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

/// `dedupe_key` for a co-speaker invitation notification:
/// `co_speaker_invited:<co_speaker id>`.
#[must_use]
pub fn co_speaker_invited_dedupe_key(co_speaker_id: i64) -> String {
    format!("{TYPE_CO_SPEAKER_INVITED}:{co_speaker_id}")
}

/// Parse `co_speaker_invited:<co_speaker id>`.
#[must_use]
pub fn parse_co_speaker_invited_dedupe_key(dedupe_key: &str) -> Option<i64> {
    dedupe_key
        .strip_prefix("co_speaker_invited:")
        .and_then(|s| s.parse::<i64>().ok())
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

/// `dedupe_key` for a recipient's RSVP reconfirmation prompt:
/// `rsvp_reconfirmation:<event id>:<schedule_revision>:<user id>`.
#[must_use]
pub fn rsvp_reconfirmation_recipient_dedupe_key(
    event_id: i64,
    schedule_revision: i32,
    user_id: i64,
) -> String {
    format!("rsvp_reconfirmation:{event_id}:{schedule_revision}:{user_id}")
}

/// Parse `(event_id, schedule_revision, user_id)` from `rsvp_reconfirmation:<event id>:<schedule_revision>:<user id>`.
#[must_use]
pub fn parse_rsvp_reconfirmation_dedupe_key(dedupe_key: &str) -> Option<(i64, i32, i64)> {
    let rest = dedupe_key.strip_prefix("rsvp_reconfirmation:")?;
    let mut parts = rest.split(':');
    let event_id = parts.next()?.parse::<i64>().ok()?;
    let rev = parts.next()?.parse::<i32>().ok()?;
    let user_id = parts.next()?.parse::<i64>().ok()?;
    if parts.next().is_some() || event_id <= 0 || rev < 0 || user_id <= 0 {
        return None;
    }
    Some((event_id, rev, user_id))
}

/// `dedupe_key` for a recipient's topic request status-change email:
/// `topic_request_status_changed:<outbox_event_id>:<user_id>`.
#[must_use]
pub fn topic_request_status_changed_recipient_dedupe_key(
    outbox_event_id: i64,
    user_id: i64,
) -> String {
    format!("{TYPE_TOPIC_REQUEST_STATUS_CHANGED}:{outbox_event_id}:{user_id}")
}

/// Parse `(outbox_event_id, user_id)` from `topic_request_status_changed:<outbox_event_id>:<user_id>`.
#[must_use]
pub fn parse_topic_request_status_changed_dedupe_key(dedupe_key: &str) -> Option<(i64, i64)> {
    let rest = dedupe_key.strip_prefix("topic_request_status_changed:")?;
    let (outbox_id_str, user_id_str) = rest.split_once(':')?;
    let outbox_id = outbox_id_str.parse::<i64>().ok()?;
    let user_id = user_id_str.parse::<i64>().ok()?;
    if outbox_id <= 0 || user_id <= 0 {
        return None;
    }
    Some((outbox_id, user_id))
}

/// `dedupe_key` for a recipient's opt-in RSVP auto-release notification:
/// `rsvp_reconfirmation_auto_released:<event id>:<schedule_revision>:<user id>`.
#[must_use]
pub fn rsvp_reconfirmation_auto_released_recipient_dedupe_key(
    event_id: i64,
    schedule_revision: i32,
    user_id: i64,
) -> String {
    format!("{TYPE_RSVP_RECONFIRMATION_AUTO_RELEASED}:{event_id}:{schedule_revision}:{user_id}")
}

/// `dedupe_key` for a volunteer application receipt email:
/// `volunteer_application_received:<assignment id>`.
#[must_use]
pub fn volunteer_application_received_dedupe_key(assignment_id: i64) -> String {
    format!("{TYPE_VOLUNTEER_APPLICATION_RECEIVED}:{assignment_id}")
}

/// `dedupe_key` for a volunteer assignment reviewed email:
/// `volunteer_assignment_reviewed:<assignment id>:<approve|decline>`.
#[must_use]
pub fn volunteer_assignment_reviewed_dedupe_key(
    assignment_id: i64,
    decision: crate::models::event_volunteer_assignments::VolunteerReviewDecision,
) -> String {
    format!(
        "{TYPE_VOLUNTEER_ASSIGNMENT_REVIEWED}:{assignment_id}:{}",
        decision.as_str()
    )
}

/// `dedupe_key` for a volunteer assignment completion thank-you email:
/// `volunteer_assignment_completed:<assignment id>`.
#[must_use]
pub fn volunteer_assignment_completed_dedupe_key(assignment_id: i64) -> String {
    format!("{TYPE_VOLUNTEER_ASSIGNMENT_COMPLETED}:{assignment_id}")
}

/// `dedupe_key` for a volunteer event reminder email:
/// `volunteer_reminder:<event id>:<user id>`.
#[must_use]
pub fn volunteer_reminder_dedupe_key(event_id: i64, user_id: i64) -> String {
    format!("{TYPE_VOLUNTEER_REMINDER}:{event_id}:{user_id}")
}

/// Inverse of volunteer single-recipient dedupe keys.
#[must_use]
pub fn parse_volunteer_assignment_dedupe_key(
    notification_type: &str,
    dedupe_key: &str,
) -> Option<(
    i64,
    Option<crate::models::event_volunteer_assignments::VolunteerReviewDecision>,
)> {
    match notification_type {
        TYPE_VOLUNTEER_APPLICATION_RECEIVED => {
            let id = dedupe_key
                .strip_prefix("volunteer_application_received:")?
                .parse::<i64>()
                .ok()?;
            Some((id, None))
        }
        TYPE_VOLUNTEER_ASSIGNMENT_REVIEWED => {
            let rest = dedupe_key.strip_prefix("volunteer_assignment_reviewed:")?;
            let (id_str, dec_str) = rest.split_once(':')?;
            let id = id_str.parse::<i64>().ok()?;
            let decision =
                crate::models::event_volunteer_assignments::VolunteerReviewDecision::parse_token(
                    dec_str,
                )?;
            Some((id, Some(decision)))
        }
        TYPE_VOLUNTEER_ASSIGNMENT_COMPLETED => {
            let id = dedupe_key
                .strip_prefix("volunteer_assignment_completed:")?
                .parse::<i64>()
                .ok()?;
            Some((id, None))
        }
        _ => None,
    }
}

/// Parse `(event_id, user_id)` from `volunteer_reminder:<event id>:<user id>`.
#[must_use]
pub fn parse_volunteer_reminder_dedupe_key(dedupe_key: &str) -> Option<(i64, i64)> {
    let rest = dedupe_key.strip_prefix("volunteer_reminder:")?;
    let (ev_str, user_str) = rest.split_once(':')?;
    let event_id = ev_str.parse::<i64>().ok()?;
    let user_id = user_str.parse::<i64>().ok()?;
    if event_id <= 0 || user_id <= 0 {
        return None;
    }
    Some((event_id, user_id))
}

/// Parse `(event_id, schedule_revision, user_id)` from `rsvp_reconfirmation_auto_released:<event id>:<schedule_revision>:<user id>`.
#[must_use]
pub fn parse_rsvp_reconfirmation_auto_released_dedupe_key(
    dedupe_key: &str,
) -> Option<(i64, i32, i64)> {
    let rest = dedupe_key.strip_prefix("rsvp_reconfirmation_auto_released:")?;
    let mut parts = rest.split(':');
    let event_id = parts.next()?.parse::<i64>().ok()?;
    let rev = parts.next()?.parse::<i32>().ok()?;
    let user_id = parts.next()?.parse::<i64>().ok()?;
    if parts.next().is_some() || event_id <= 0 || rev < 0 || user_id <= 0 {
        return None;
    }
    Some((event_id, rev, user_id))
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
        assert_eq!(EmailNotificationType::ALL.len(), 22);
        for retired in [
            "waitlist_joined",
            "waitlist_promoted",
            "speaker_fallback_unavailable",
            "extra_slot_allocated",
            "admin_stalled_pending_alert",
        ] {
            assert!(
                retired.parse::<EmailNotificationType>().is_err(),
                "{retired}"
            );
        }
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
            volunteer_application_received_dedupe_key(12),
            "volunteer_application_received:12"
        );
        assert_eq!(
            parse_volunteer_assignment_dedupe_key(
                TYPE_VOLUNTEER_APPLICATION_RECEIVED,
                "volunteer_application_received:12"
            ),
            Some((12, None))
        );
        assert_eq!(
            parse_volunteer_assignment_dedupe_key(
                TYPE_VOLUNTEER_ASSIGNMENT_REVIEWED,
                "volunteer_assignment_reviewed:12:approve"
            ),
            Some((
                12,
                Some(crate::models::event_volunteer_assignments::VolunteerReviewDecision::Approve)
            ))
        );
        assert_eq!(
            parse_volunteer_assignment_dedupe_key(
                TYPE_VOLUNTEER_ASSIGNMENT_COMPLETED,
                "volunteer_assignment_completed:12"
            ),
            Some((12, None))
        );
        assert_eq!(
            parse_volunteer_reminder_dedupe_key("volunteer_reminder:7:42"),
            Some((7, 42))
        );
    }
}
