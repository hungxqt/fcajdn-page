//! Event notification emails (design 10.6). Rendered with `tera` directly, like
//! `mailers::auth` (`loco_rs::mailer::template` is crate-private in 1.3.1), and sent only through
//! `Mailer::deliver_now` by `SendEmailNotificationWorker` (never `Mailer::mail*`: the mail is
//! rendered per attempt from current data, not enqueued).
//!
//! Hard rules: no `online_url` in the mail (only registered users may see it), every
//! user-supplied value goes through `| escape_html` in `html.t`, and `Message-ID` is
//! `<en-<email pid>@<mail domain>>`, identical on every attempt.
// The statics hold embedded template directories and follow the starter's naming.
#![allow(non_upper_case_globals)]

use std::borrow::Cow;
use std::fmt::{self, Write as _};
use std::sync::{Arc, Mutex};

use chrono::DateTime;
use include_dir::include_dir;
use lettre::{
    message::{
        header::{self, ContentType, HeaderName, HeaderValue},
        Attachment, Body, MultiPart, SinglePart,
    },
    transport::smtp::{authentication::Credentials, extension::ClientId},
    AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor,
};
use loco_rs::{
    app::AppContext,
    config::{MailerTls, SmtpMailer},
    mailer::{Email, EmailHeaders, Mailer, DEFAULT_FROM_SENDER},
};
use sea_orm::prelude::DateTimeWithTimeZone;
use serde_json::json;
use tera::Context;

use super::EmbeddedTemplates;
use uuid::Uuid;

use crate::{
    errors::AppError,
    models::{
        email_notifications::{ApplicationDecision, SpeakerReviewDecision},
        event_announcements::AnnouncementAudience,
    },
    services::{
        ticket_qr::{RenderedQrPng, QR_INLINE_CONTENT_TYPE, QR_INLINE_FILENAME},
        unsubscribe_tokens,
    },
    settings::AppSettings,
};

const HEADER_LIST_UNSUBSCRIBE: HeaderName = HeaderName::new_from_ascii_str("List-Unsubscribe");
const HEADER_LIST_UNSUBSCRIBE_POST: HeaderName =
    HeaderName::new_from_ascii_str("List-Unsubscribe-Post");

static event_published: EmbeddedTemplates = EmbeddedTemplates::new(include_dir!(
    "$CARGO_MANIFEST_DIR/src/mailers/event_notifications/event_published"
));
static attendee_application_received: EmbeddedTemplates = EmbeddedTemplates::new(include_dir!(
    "$CARGO_MANIFEST_DIR/src/mailers/event_notifications/attendee_application_received"
));
static attendee_application_reviewed: EmbeddedTemplates = EmbeddedTemplates::new(include_dir!(
    "$CARGO_MANIFEST_DIR/src/mailers/event_notifications/attendee_application_reviewed"
));
static attendee_registration_revoked: EmbeddedTemplates = EmbeddedTemplates::new(include_dir!(
    "$CARGO_MANIFEST_DIR/src/mailers/event_notifications/attendee_registration_revoked"
));
static speaker_submission_received: EmbeddedTemplates = EmbeddedTemplates::new(include_dir!(
    "$CARGO_MANIFEST_DIR/src/mailers/event_notifications/speaker_submission_received"
));
static speaker_submission_reviewed: EmbeddedTemplates = EmbeddedTemplates::new(include_dir!(
    "$CARGO_MANIFEST_DIR/src/mailers/event_notifications/speaker_submission_reviewed"
));
static speaker_submission_revoked: EmbeddedTemplates = EmbeddedTemplates::new(include_dir!(
    "$CARGO_MANIFEST_DIR/src/mailers/event_notifications/speaker_submission_revoked"
));
static speaker_submission_revision_requested: EmbeddedTemplates =
    EmbeddedTemplates::new(include_dir!(
        "$CARGO_MANIFEST_DIR/src/mailers/event_notifications/speaker_submission_revision_requested"
    ));
static co_speaker_invited: EmbeddedTemplates = EmbeddedTemplates::new(include_dir!(
    "$CARGO_MANIFEST_DIR/src/mailers/event_notifications/co_speaker_invited"
));
static event_cancelled: EmbeddedTemplates = EmbeddedTemplates::new(include_dir!(
    "$CARGO_MANIFEST_DIR/src/mailers/event_notifications/event_cancelled"
));
static event_schedule_changed: EmbeddedTemplates = EmbeddedTemplates::new(include_dir!(
    "$CARGO_MANIFEST_DIR/src/mailers/event_notifications/event_schedule_changed"
));
static event_reminder_24h: EmbeddedTemplates = EmbeddedTemplates::new(include_dir!(
    "$CARGO_MANIFEST_DIR/src/mailers/event_notifications/event_reminder_24h"
));
static rsvp_reconfirmation_request: EmbeddedTemplates = EmbeddedTemplates::new(include_dir!(
    "$CARGO_MANIFEST_DIR/src/mailers/event_notifications/rsvp_reconfirmation_request"
));
static rsvp_reconfirmation_auto_released: EmbeddedTemplates = EmbeddedTemplates::new(include_dir!(
    "$CARGO_MANIFEST_DIR/src/mailers/event_notifications/rsvp_reconfirmation_auto_released"
));
static event_announcement: EmbeddedTemplates = EmbeddedTemplates::new(include_dir!(
    "$CARGO_MANIFEST_DIR/src/mailers/event_notifications/event_announcement"
));
static admin_finalize_reminder: EmbeddedTemplates = EmbeddedTemplates::new(include_dir!(
    "$CARGO_MANIFEST_DIR/src/mailers/event_notifications/admin_finalize_reminder"
));
static post_event_followup: EmbeddedTemplates = EmbeddedTemplates::new(include_dir!(
    "$CARGO_MANIFEST_DIR/src/mailers/event_notifications/post_event_followup"
));
static volunteer_application_received: EmbeddedTemplates = EmbeddedTemplates::new(include_dir!(
    "$CARGO_MANIFEST_DIR/src/mailers/event_notifications/volunteer_application_received"
));
static volunteer_assignment_reviewed: EmbeddedTemplates = EmbeddedTemplates::new(include_dir!(
    "$CARGO_MANIFEST_DIR/src/mailers/event_notifications/volunteer_assignment_reviewed"
));
static volunteer_assignment_completed: EmbeddedTemplates = EmbeddedTemplates::new(include_dir!(
    "$CARGO_MANIFEST_DIR/src/mailers/event_notifications/volunteer_assignment_completed"
));
static volunteer_reminder: EmbeddedTemplates = EmbeddedTemplates::new(include_dir!(
    "$CARGO_MANIFEST_DIR/src/mailers/event_notifications/volunteer_reminder"
));
static topic_request_status_changed: EmbeddedTemplates = EmbeddedTemplates::new(include_dir!(
    "$CARGO_MANIFEST_DIR/src/mailers/event_notifications/topic_request_status_changed"
));

pub struct EventNotificationMailer {}

impl Mailer for EventNotificationMailer {}

/// Extra RFC 8058 transport headers attached only to opt-in marketing mails (`event_published`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExtraMailHeaders {
    pub list_unsubscribe: Option<String>,
    pub list_unsubscribe_post: Option<String>,
}

impl ExtraMailHeaders {
    /// Returns `true` when no RFC 8058 extra headers are present.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.list_unsubscribe.is_none() && self.list_unsubscribe_post.is_none()
    }
}

/// An inline binary resource embedded into a multipart/related MIME email (`cid:<content_id>`).
#[derive(Clone, PartialEq, Eq)]
pub struct InlineEmailResource {
    pub content_id: String,
    pub content_type: String,
    pub filename: Option<String>,
    bytes: Vec<u8>,
}

impl InlineEmailResource {
    /// Construct an inline MIME resource whose raw bytes are redacted from `Debug` logs.
    #[must_use]
    pub fn new(
        content_id: impl Into<String>,
        content_type: impl Into<String>,
        filename: Option<String>,
        bytes: Vec<u8>,
    ) -> Self {
        Self {
            content_id: content_id.into(),
            content_type: content_type.into(),
            filename,
            bytes,
        }
    }

    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

impl fmt::Debug for InlineEmailResource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("InlineEmailResource")
            .field("content_id", &self.content_id)
            .field("content_type", &self.content_type)
            .field("filename", &self.filename)
            .field("byte_len", &self.bytes.len())
            .finish()
    }
}

/// Ticket QR display configuration for approval emails.
#[derive(Debug, Clone, Copy)]
pub enum ApprovalQrDisplay<'a> {
    /// Production SMTP delivery: inline MIME image part (`cid:<content_id>`) + canonical Ticket ID.
    InlineCid {
        ticket_id_display: &'a str,
        content_id: &'a str,
        width_px: &'a str,
        height_px: &'a str,
    },
    /// Safe admin preview (`API-103`): no `cid:` or `data:` URI; renders demo placeholder box & ID.
    PreviewPlaceholder {
        ticket_id_display: &'a str,
        demo_qr_payload: &'a str,
    },
}

/// Rendered inline QR asset attached to an approval outbound email.
#[derive(Clone)]
pub struct RenderedApprovalQr {
    pub content_id: String,
    pub ticket_id_display: String,
    pub png: RenderedQrPng,
}

impl fmt::Debug for RenderedApprovalQr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RenderedApprovalQr")
            .field("content_id", &self.content_id)
            .field("png", &self.png)
            .finish()
    }
}

/// Rendered email plus optional RFC 8058 extra transport headers and inline MIME resources.
///
/// Custom `Debug` intentionally redacts `email` text/HTML bodies and inline binary bytes so
/// debug logs never expose ticket codes or rendered QR payloads.
#[derive(Clone)]
pub struct OutboundEmail {
    pub email: Email,
    pub extra_headers: ExtraMailHeaders,
    pub inline_resources: Vec<InlineEmailResource>,
}

impl fmt::Debug for OutboundEmail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OutboundEmail")
            .field("to", &self.email.to)
            .field("subject", &self.email.subject)
            .field("has_extra_headers", &(!self.extra_headers.is_empty()))
            .field("inline_resources", &self.inline_resources)
            .finish()
    }
}

impl OutboundEmail {
    /// Wrap a transactional or operational email with no RFC 8058 extra headers or inline parts.
    #[must_use]
    pub fn plain(email: Email) -> Self {
        Self {
            email,
            extra_headers: ExtraMailHeaders::default(),
            inline_resources: Vec::new(),
        }
    }

    /// Wrap an email with inline MIME resources (e.g., approval ticket QR PNGs).
    #[must_use]
    pub fn with_inline_resources(email: Email, inline_resources: Vec<InlineEmailResource>) -> Self {
        Self {
            email,
            extra_headers: ExtraMailHeaders::default(),
            inline_resources,
        }
    }
}

/// Everything the `event_published` mail shows, already loaded from the database.
#[derive(Debug)]
pub struct EventPublishedMail<'a> {
    /// The user's current address.
    pub to: &'a str,
    pub recipient_name: &'a str,
    pub notification_type: &'a str,
    pub user_pid: Uuid,
    /// `email_notifications.pid`, the base of the `Message-ID`.
    pub email_pid: Uuid,
    pub event_pid: Uuid,
    pub event_title: &'a str,
    pub starts_at: DateTimeWithTimeZone,
    /// IANA name (`events.timezone`).
    pub timezone: &'a str,
    /// `in_person`, `online` or `hybrid`.
    pub location_type: &'a str,
    pub venue_name: Option<&'a str>,
    pub venue_address: Option<&'a str>,
}

/// Transactional "application received" email (design 10.15, FR-NOTI-10).
/// Never includes `reason`, `online_url`, or unsubscribe links.
#[derive(Debug)]
pub struct AttendeeApplicationReceivedMail<'a> {
    pub to: &'a str,
    pub recipient_name: &'a str,
    pub email_pid: Uuid,
    pub event_pid: Uuid,
    pub event_title: &'a str,
    pub starts_at: DateTimeWithTimeZone,
    pub ends_at: DateTimeWithTimeZone,
    /// IANA name (`events.timezone`).
    pub timezone: &'a str,
    /// `in_person`, `online` or `hybrid`.
    pub location_type: &'a str,
    pub venue_name: Option<&'a str>,
    pub venue_address: Option<&'a str>,
}

/// Transactional "registration revoked" email: a seat or pending registration revoked by an admin.
/// Includes the sanitized admin revocation reason; never includes `online_url`, applicant `reason`, or unsubscribe links.
#[derive(Debug)]
pub struct AttendeeRegistrationRevokedMail<'a> {
    pub to: &'a str,
    pub recipient_name: &'a str,
    pub email_pid: Uuid,
    pub event_pid: Uuid,
    pub event_title: &'a str,
    pub revoke_note: Option<&'a str>,
    pub after_approval: bool,
}

/// Transactional "application reviewed" email (design 10.15, FR-NOTI-11).
/// Includes the admin's rejection reason when rejected (never includes applicant `reason`, approval notes, `online_url`, or unsubscribe links).
#[derive(Debug)]
pub struct AttendeeApplicationReviewedMail<'a> {
    pub to: &'a str,
    pub recipient_name: &'a str,
    pub email_pid: Uuid,
    pub event_pid: Uuid,
    pub event_title: &'a str,
    pub starts_at: DateTimeWithTimeZone,
    pub ends_at: DateTimeWithTimeZone,
    /// IANA name (`events.timezone`).
    pub timezone: &'a str,
    /// `in_person`, `online` or `hybrid`.
    pub location_type: &'a str,
    pub venue_name: Option<&'a str>,
    pub venue_address: Option<&'a str>,
    pub decision: ApplicationDecision,
    pub review_note: Option<&'a str>,
    pub after_approval: bool,
    pub qr: Option<ApprovalQrDisplay<'a>>,
}

/// Transactional "speaker submission received" email (Wave 1 Feature 1).
/// Never includes `notes_to_admin`, `online_url`, or unsubscribe links.
#[derive(Debug)]
pub struct SpeakerSubmissionReceivedMail<'a> {
    pub to: &'a str,
    pub recipient_name: &'a str,
    pub email_pid: Uuid,
    pub event_title: &'a str,
    pub topic_title: &'a str,
    pub submission_pid: Uuid,
}

/// Transactional "speaker submission reviewed" email (Wave 1 Feature 1).
/// Includes the rejection review reason; never includes applicant notes, private notes, online URLs,
/// or unsubscribe links.
#[derive(Debug)]
pub struct SpeakerSubmissionReviewedMail<'a> {
    pub to: &'a str,
    pub recipient_name: &'a str,
    pub email_pid: Uuid,
    pub event_pid: Uuid,
    pub event_title: &'a str,
    pub topic_title: &'a str,
    pub decision: SpeakerReviewDecision,
    pub review_note: Option<&'a str>,
    pub after_approval: bool,
    pub attendee_application_cancelled: bool,
    pub materials_closes_at: Option<DateTimeWithTimeZone>,
    pub timezone: &'a str,
    pub submission_pid: Uuid,
    pub qr: Option<ApprovalQrDisplay<'a>>,
}

/// Transactional "speaker submission revoked" email (Wave 2 Finding 10, `API-98`).
/// Includes the sanitized revocation reason; never includes `notes_to_admin`, `private_notes`, `online_url`, or unsubscribe links.
#[derive(Debug)]
pub struct SpeakerSubmissionRevokedMail<'a> {
    pub to: &'a str,
    pub recipient_name: &'a str,
    pub email_pid: Uuid,
    pub event_title: &'a str,
    pub topic_title: &'a str,
    pub submission_pid: Uuid,
    pub revoke_note: Option<&'a str>,
    pub after_approval: bool,
}

/// Transactional "speaker submission revision requested" email (Wave 2 Finding 10, `API-99`).
/// Never includes `review_note`, `notes_to_admin`, `online_url`, or unsubscribe links.
#[derive(Debug)]
pub struct SpeakerSubmissionRevisionRequestedMail<'a> {
    pub to: &'a str,
    pub recipient_name: &'a str,
    pub email_pid: Uuid,
    pub event_title: &'a str,
    pub topic_title: &'a str,
    pub submission_pid: Uuid,
}

/// Transactional "event cancelled" email (Wave 1 Feature 1).
/// Never includes `cancellation_reason`, `online_url`, or unsubscribe links.
#[derive(Debug)]
pub struct EventCancelledMail<'a> {
    pub to: &'a str,
    pub recipient_name: &'a str,
    pub email_pid: Uuid,
    pub event_pid: Uuid,
    pub event_title: &'a str,
    pub starts_at: DateTimeWithTimeZone,
    pub timezone: &'a str,
}

/// Transactional "event schedule/venue changed" email (Wave 1 Feature 1).
/// Never includes `online_url` or unsubscribe links.
#[derive(Debug)]
pub struct EventScheduleChangedMail<'a> {
    pub to: &'a str,
    pub recipient_name: &'a str,
    pub email_pid: Uuid,
    pub event_pid: Uuid,
    pub event_title: &'a str,
    pub starts_at: DateTimeWithTimeZone,
    pub ends_at: DateTimeWithTimeZone,
    pub timezone: &'a str,
    pub location_type: &'a str,
    pub venue_name: Option<&'a str>,
    pub venue_address: Option<&'a str>,
}

/// Transactional 24-hour pre-event reminder email (Wave 1 Feature 3, coordinated with `P1-F04`).
/// Never includes `online_url` or unsubscribe links.
#[derive(Debug)]
pub struct EventReminderMail<'a> {
    pub to: &'a str,
    pub recipient_name: &'a str,
    pub email_pid: Uuid,
    pub event_pid: Uuid,
    pub event_title: &'a str,
    pub starts_at: DateTimeWithTimeZone,
    pub ends_at: DateTimeWithTimeZone,
    pub timezone: &'a str,
    pub location_type: &'a str,
    pub venue_name: Option<&'a str>,
    pub venue_address: Option<&'a str>,
    pub reconfirmation_pending: bool,
    pub reconfirmation_confirmed: bool,
    pub reconfirmation_confirm_url: Option<&'a str>,
    pub reconfirmation_release_url: Option<&'a str>,
    pub auto_release_deadline_at: Option<DateTimeWithTimeZone>,
    pub lab_checklist: Option<crate::models::lab_checklists::ReminderChecklistCounts>,
}

/// Pre-event RSVP reconfirmation prompt email (`rsvp_reconfirmation_request`, `P1-F04`).
/// Never includes `online_url` or stores raw HMAC tokens in the database.
#[derive(Debug)]
pub struct RsvpReconfirmationRequestMail<'a> {
    pub to: &'a str,
    pub recipient_name: &'a str,
    pub email_pid: Uuid,
    pub event_pid: Uuid,
    pub event_title: &'a str,
    pub starts_at: DateTimeWithTimeZone,
    pub ends_at: DateTimeWithTimeZone,
    pub timezone: &'a str,
    pub location_type: &'a str,
    pub venue_name: Option<&'a str>,
    pub venue_address: Option<&'a str>,
    pub confirm_url: &'a str,
    pub release_url: &'a str,
    pub auto_release_deadline_at: Option<DateTimeWithTimeZone>,
}

/// Opt-in deadline auto-release notice email (`rsvp_reconfirmation_auto_released`, `P1-F04`).
#[derive(Debug)]
pub struct RsvpReconfirmationAutoReleasedMail<'a> {
    pub to: &'a str,
    pub recipient_name: &'a str,
    pub email_pid: Uuid,
    pub event_pid: Uuid,
    pub event_title: &'a str,
    pub deadline_hours: i32,
}

#[derive(Debug)]
pub struct AdminFinalizeReminderMail<'a> {
    pub to: &'a str,
    pub recipient_name: &'a str,
    pub email_pid: Uuid,
    pub event_pid: Uuid,
    pub event_title: &'a str,
    pub pending_count: i64,
}

/// Transactional co-speaker invitation email (`co_speaker_invited`, Wave 5 Finding 31).
#[derive(Debug)]
pub struct CoSpeakerInvitedMail<'a> {
    pub to: &'a str,
    pub recipient_name: &'a str,
    pub email_pid: Uuid,
    pub event_title: &'a str,
    pub topic_title: &'a str,
    pub inviter_name: &'a str,
}

/// Post-event follow-up email (`post_event_followup`), sent once per eligible checked-in
/// attendee or approved speaker/co-speaker after an event transitions to `completed`.
/// Never includes `online_url`, presigned download URLs, or personal feedback data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostEventFollowupSponsor<'a> {
    pub name: &'a str,
    pub tier_label: &'a str,
    pub custom_note: Option<&'a str>,
    pub website_url: Option<&'a str>,
    pub promo_url: Option<&'a str>,
    pub promo_label: Option<&'a str>,
}

/// Post-event follow-up email (`post_event_followup`), sent once per eligible checked-in
/// attendee or approved speaker/co-speaker after an event transitions to `completed`.
/// Never includes `online_url`, presigned download URLs, or personal feedback data.
#[derive(Debug)]
pub struct PostEventFollowupMail<'a> {
    pub to: &'a str,
    pub recipient_name: &'a str,
    pub user_pid: Uuid,
    pub email_pid: Uuid,
    pub event_pid: Uuid,
    pub event_title: &'a str,
    pub starts_at: DateTimeWithTimeZone,
    pub ends_at: DateTimeWithTimeZone,
    pub timezone: &'a str,
    pub location_type: &'a str,
    pub venue_name: Option<&'a str>,
    pub venue_address: Option<&'a str>,
    pub attendee_checked_in: bool,
    pub attendee_participation_pid: Option<Uuid>,
    pub speaker_participation_pid: Option<Uuid>,
    pub primary_submission_pid: Option<Uuid>,
    pub has_event_recap: bool,
    pub has_event_recording: bool,
    pub shared_slides_count: i64,
    pub session_recordings_count: i64,
    pub session_repos_count: i64,
    pub has_personal_recap: bool,
    pub feedback_closes_at: DateTimeWithTimeZone,
    pub feedback_window_open: bool,
    pub sponsors: Vec<PostEventFollowupSponsor<'a>>,
}

/// Volunteer application receipt email (`volunteer_application_received`, `P4-F04`).
#[derive(Debug)]
pub struct VolunteerApplicationReceivedMail<'a> {
    pub to: &'a str,
    pub recipient_name: &'a str,
    pub email_pid: Uuid,
    pub event_pid: Uuid,
    pub event_title: &'a str,
    pub starts_at: DateTimeWithTimeZone,
    pub ends_at: DateTimeWithTimeZone,
    pub timezone: &'a str,
    pub location_type: &'a str,
    pub venue_name: Option<&'a str>,
    pub venue_address: Option<&'a str>,
    pub role_title: &'a str,
}

/// Volunteer assignment reviewed email (`volunteer_assignment_reviewed`, `P4-F04`).
#[derive(Debug)]
pub struct VolunteerAssignmentReviewedMail<'a> {
    pub to: &'a str,
    pub recipient_name: &'a str,
    pub email_pid: Uuid,
    pub event_pid: Uuid,
    pub event_title: &'a str,
    pub starts_at: DateTimeWithTimeZone,
    pub ends_at: DateTimeWithTimeZone,
    pub timezone: &'a str,
    pub location_type: &'a str,
    pub venue_name: Option<&'a str>,
    pub venue_address: Option<&'a str>,
    pub role_title: &'a str,
    pub decision: crate::models::event_volunteer_assignments::VolunteerReviewDecision,
    pub briefing_note: Option<&'a str>,
}

/// Volunteer shift completion thank-you email (`volunteer_assignment_completed`, `P4-F04`).
#[derive(Debug)]
pub struct VolunteerAssignmentCompletedMail<'a> {
    pub to: &'a str,
    pub recipient_name: &'a str,
    pub user_pid: Uuid,
    pub email_pid: Uuid,
    pub event_title: &'a str,
    pub role_title: &'a str,
}

/// Volunteer 24h pre-event reminder email (`volunteer_reminder`, `P4-F04`).
#[derive(Debug)]
pub struct VolunteerReminderMail<'a> {
    pub to: &'a str,
    pub recipient_name: &'a str,
    pub user_pid: Uuid,
    pub email_pid: Uuid,
    pub event_pid: Uuid,
    pub event_title: &'a str,
    pub starts_at: DateTimeWithTimeZone,
    pub ends_at: DateTimeWithTimeZone,
    pub timezone: &'a str,
    pub location_type: &'a str,
    pub venue_name: Option<&'a str>,
    pub venue_address: Option<&'a str>,
    pub role_title: &'a str,
    pub briefing_note: Option<&'a str>,
}

/// Community topic status-change notification (`topic_request_status_changed`, `P4-F03`), sent
/// when a topic moves to `accepted_for_cfp` or `scheduled`. Never includes unpublished draft event
/// titles or `online_url`.
#[derive(Debug)]
pub struct TopicRequestStatusChangedMail<'a> {
    pub to: &'a str,
    pub recipient_name: &'a str,
    pub user_pid: Uuid,
    pub email_pid: Uuid,
    pub topic_pid: Uuid,
    pub topic_title: &'a str,
    pub status: &'a str,
    pub event_pid: Option<Uuid>,
    pub event_title: Option<&'a str>,
    pub moderation_note: Option<&'a str>,
}

/// Transactional organizer announcement broadcast (`event_announcement`, Wave 3 Finding 15).
/// Never includes `online_url`; every interpolated value is HTML-escaped in `html.t`.
#[derive(Debug)]
pub struct EventAnnouncementMail<'a> {
    pub to: &'a str,
    pub recipient_name: &'a str,
    pub email_pid: Uuid,
    pub event_pid: Uuid,
    pub event_title: &'a str,
    pub starts_at: DateTimeWithTimeZone,
    pub ends_at: DateTimeWithTimeZone,
    pub timezone: &'a str,
    pub location_type: &'a str,
    pub venue_name: Option<&'a str>,
    pub venue_address: Option<&'a str>,
    pub audience: AnnouncementAudience,
    pub announcement_subject: &'a str,
    pub body_markdown: &'a str,
}

/// `<en-<pid>@<domain>>`, the header value (angle brackets included).
#[must_use]
pub fn message_id(settings: &AppSettings, email_pid: Uuid) -> String {
    format!("<en-{email_pid}@{}>", settings.mail.domain)
}

/// `dt` in the event's own timezone, English style: `Sat, Nov 14, 1:00 PM (GMT+07:00)`.
///
/// # Errors
/// `AppError::Internal` for an unknown timezone name.
pub fn format_starts_at_local(
    starts_at: DateTime<chrono::FixedOffset>,
    timezone: &str,
) -> Result<String, AppError> {
    let tz: chrono_tz::Tz = timezone
        .parse()
        .map_err(|_| AppError::Internal("unknown event timezone".to_string()))?;
    Ok(starts_at
        .with_timezone(&tz)
        .format("%a, %b %-d, %-I:%M %p (GMT%:z)")
        .to_string())
}

fn location_label(location_type: &str) -> &'static str {
    match location_type {
        "online" => "Online",
        "hybrid" => "Hybrid",
        _ => "In person",
    }
}

fn venue_maps_url(
    location_type: &str,
    venue_name: Option<&str>,
    venue_address: Option<&str>,
) -> Option<String> {
    if !matches!(location_type, "in_person" | "hybrid") {
        return None;
    }

    // JavaScript trim includes a BOM and excludes NEXT LINE.
    let trim = |c: char| c == '\u{feff}' || (c != '\u{0085}' && c.is_whitespace());
    let name = venue_name
        .map(|value| value.trim_matches(trim))
        .filter(|value| !value.is_empty());
    let address = venue_address
        .map(|value| value.trim_matches(trim))
        .filter(|value| !value.is_empty());
    let query = match (name, address) {
        (Some(name), Some(address)) if !address.contains(name) => {
            Cow::Owned(format!("{name}, {address}"))
        }
        _ => Cow::Borrowed(address.or(name)?),
    };

    let mut url = String::from("https://www.google.com/maps/search/?api=1&query=");
    // Match encodeURIComponent in ticketVenue.ts, including %20 for spaces.
    for byte in query.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            url.push(char::from(byte));
        } else {
            write!(url, "%{byte:02X}").expect("writing to a String cannot fail");
        }
    }
    Some(url)
}

struct EventDetails<'a> {
    title: &'a str,
    starts_at: DateTimeWithTimeZone,
    ends_at: DateTimeWithTimeZone,
    timezone: &'a str,
    location_type: &'a str,
    venue_name: Option<&'a str>,
    venue_address: Option<&'a str>,
}

/// The `event` object of a template context, with local times and the English location label.
fn event_context(input: &EventDetails<'_>) -> Result<serde_json::Value, AppError> {
    Ok(json!({
        "title": input.title,
        "starts_at_local": format_starts_at_local(input.starts_at, input.timezone)?,
        "ends_at_local": format_starts_at_local(input.ends_at, input.timezone)?,
        "location_type": input.location_type,
        "location_label": location_label(input.location_type),
        "venue_name": input.venue_name,
        "venue_address": input.venue_address,
        "venue_maps_url": venue_maps_url(input.location_type, input.venue_name, input.venue_address),
    }))
}

/// `{frontend}/me/events/{pid}` and `{frontend}/me/events/{pid}#ticket`.
fn insert_my_event_urls(context: &mut Context, frontend: &str, event_pid: Uuid) {
    context.insert(
        "registration_url",
        &format!("{frontend}/me/events/{event_pid}"),
    );
    context.insert(
        "ticket_url",
        &format!("{frontend}/me/events/{event_pid}#ticket"),
    );
}

impl EventNotificationMailer {
    /// Render the `event_published` mail along with its RFC 8058 one-click unsubscribe headers.
    ///
    /// # Errors
    /// `AppError::Internal` when the timezone is unknown or a template fails to render.
    pub fn build_event_published_outbound(
        settings: &AppSettings,
        input: &EventPublishedMail<'_>,
    ) -> Result<OutboundEmail, AppError> {
        let frontend = settings.frontend_url.trim_end_matches('/');
        let token = unsubscribe_tokens::issue(
            settings.notifications.unsubscribe_token_secret.expose(),
            input.user_pid,
            input.notification_type,
        );

        let mut context = Context::new();
        context.insert("contact_url", settings.mail.contact_url.as_str());
        context.insert("recipient_name", input.recipient_name);
        // `online_url` is deliberately not a local (design 10.6).
        context.insert(
            "event",
            &json!({
                "title": input.event_title,
                "starts_at_local": format_starts_at_local(input.starts_at, input.timezone)?,
                "location_type": input.location_type,
                "location_label": location_label(input.location_type),
                "venue_name": input.venue_name,
                "venue_address": input.venue_address,
                "venue_maps_url": venue_maps_url(input.location_type, input.venue_name, input.venue_address),
            }),
        );
        context.insert(
            "event_url",
            &format!("{frontend}/events/{}", input.event_pid),
        );
        context.insert(
            "preferences_url",
            &format!("{frontend}/settings/notifications"),
        );
        context.insert(
            "unsubscribe_url",
            &format!("{frontend}/unsubscribe?token={token}"),
        );

        let email = render_from_dir(
            settings,
            &event_published,
            &context,
            input.to,
            input.email_pid,
        )?;
        Ok(OutboundEmail {
            email,
            extra_headers: ExtraMailHeaders {
                list_unsubscribe: Some(format!(
                    "<{frontend}/api/v1/notification-preferences/unsubscribe-one-click?token={token}>"
                )),
                list_unsubscribe_post: Some("List-Unsubscribe=One-Click".to_string()),
            },
            inline_resources: Vec::new(),
        })
    }

    /// Render the `event_published` mail.
    ///
    /// # Errors
    /// `AppError::Internal` when the timezone is unknown or a template fails to render.
    pub fn build_event_published(
        settings: &AppSettings,
        input: &EventPublishedMail<'_>,
    ) -> Result<Email, AppError> {
        Self::build_event_published_outbound(settings, input).map(|outbound| outbound.email)
    }

    /// Deliver a prepared notification email, preserving RFC 8058 headers and inline MIME parts
    /// over SMTP.
    ///
    /// # Errors
    /// Propagates Loco mailer / `lettre` address, message build, or SMTP transport errors.
    pub async fn deliver_outbound(
        ctx: &AppContext,
        outbound: &OutboundEmail,
    ) -> loco_rs::Result<()> {
        if outbound.extra_headers.is_empty() && outbound.inline_resources.is_empty() {
            return Self::deliver_now(ctx, &outbound.email).await;
        }
        if ctx.mailer.is_none() {
            return Self::deliver_now(ctx, &outbound.email).await;
        }
        let msg = build_lettre_outbound_message(outbound)?;
        if let Some(smtp_cfg) = active_smtp_config(ctx) {
            let transport = cached_smtp_transport(ctx, smtp_cfg)?;
            transport.send(msg).await?;
            return Ok(());
        }
        // Loco 1.3.1 keeps `EmailTransport` inside a private module, so non-SMTP stub deliveries
        // still validate `build_lettre_outbound_message` before delegating to `Mailer::deliver_now`.
        Self::deliver_now(ctx, &outbound.email).await
    }

    /// Render the transactional `attendee_application_received` mail (design 10.15).
    ///
    /// # Errors
    /// `AppError::Internal` when a template fails to render.
    pub fn build_attendee_application_received(
        settings: &AppSettings,
        input: &AttendeeApplicationReceivedMail<'_>,
    ) -> Result<Email, AppError> {
        let frontend = settings.frontend_url.trim_end_matches('/');
        let mut context = Context::new();
        context.insert("contact_url", settings.mail.contact_url.as_str());
        context.insert("recipient_name", input.recipient_name);
        context.insert(
            "event",
            &event_context(&EventDetails {
                title: input.event_title,
                starts_at: input.starts_at,
                ends_at: input.ends_at,
                timezone: input.timezone,
                location_type: input.location_type,
                venue_name: input.venue_name,
                venue_address: input.venue_address,
            })?,
        );
        insert_my_event_urls(&mut context, frontend, input.event_pid);

        render_from_dir(
            settings,
            &attendee_application_received,
            &context,
            input.to,
            input.email_pid,
        )
    }

    /// Render the transactional `attendee_application_reviewed` mail (design 10.15).
    ///
    /// # Errors
    /// `AppError::Internal` when a template fails to render or QR options conflict with rejection.
    pub fn build_attendee_application_reviewed(
        settings: &AppSettings,
        input: &AttendeeApplicationReviewedMail<'_>,
    ) -> Result<Email, AppError> {
        let frontend = settings.frontend_url.trim_end_matches('/');
        let approved = matches!(input.decision, ApplicationDecision::Approved);
        let mut context = Context::new();
        context.insert("contact_url", settings.mail.contact_url.as_str());
        context.insert("recipient_name", input.recipient_name);
        context.insert(
            "event",
            &event_context(&EventDetails {
                title: input.event_title,
                starts_at: input.starts_at,
                ends_at: input.ends_at,
                timezone: input.timezone,
                location_type: input.location_type,
                venue_name: input.venue_name,
                venue_address: input.venue_address,
            })?,
        );
        let rejection_note = (!approved)
            .then_some(input.review_note)
            .flatten()
            .filter(|s| !s.trim().is_empty());
        let after_approval = !approved && input.after_approval;
        context.insert("approved", &approved);
        context.insert("after_approval", &after_approval);
        context.insert("review_note", &rejection_note);
        insert_approval_qr_context(&mut context, approved, input.qr)?;
        insert_my_event_urls(&mut context, frontend, input.event_pid);

        render_from_dir(
            settings,
            &attendee_application_reviewed,
            &context,
            input.to,
            input.email_pid,
        )
    }

    /// Render the transactional `attendee_application_reviewed` outbound message, attaching inline
    /// QR PNG MIME resources when `inline_qr` is provided for an approved decision.
    ///
    /// # Errors
    /// `AppError::Internal` if template rendering fails or an inline QR is supplied for a non-approved decision.
    pub fn build_attendee_application_reviewed_outbound(
        settings: &AppSettings,
        input: &AttendeeApplicationReviewedMail<'_>,
        inline_qr: Option<RenderedApprovalQr>,
    ) -> Result<OutboundEmail, AppError> {
        let email = Self::build_attendee_application_reviewed(settings, input)?;
        finalize_approval_outbound(
            email,
            matches!(input.decision, ApplicationDecision::Approved),
            input.qr,
            inline_qr,
        )
    }

    /// Render the transactional `attendee_registration_revoked` mail.
    ///
    /// # Errors
    /// `AppError::Internal` when a template fails to render.
    pub fn build_attendee_registration_revoked(
        settings: &AppSettings,
        input: &AttendeeRegistrationRevokedMail<'_>,
    ) -> Result<Email, AppError> {
        let frontend = settings.frontend_url.trim_end_matches('/');
        let revoke_note = input.revoke_note.filter(|s| !s.trim().is_empty());
        let mut context = Context::new();
        context.insert("contact_url", settings.mail.contact_url.as_str());
        context.insert("recipient_name", input.recipient_name);
        context.insert("event", &json!({ "title": input.event_title }));
        context.insert("revoke_note", &revoke_note);
        context.insert("after_approval", &input.after_approval);
        insert_my_event_urls(&mut context, frontend, input.event_pid);
        render_from_dir(
            settings,
            &attendee_registration_revoked,
            &context,
            input.to,
            input.email_pid,
        )
    }

    /// Render the transactional `speaker_submission_received` mail (Wave 1 Feature 1).
    ///
    /// # Errors
    /// `AppError::Internal` when a template fails to render.
    pub fn build_speaker_submission_received(
        settings: &AppSettings,
        input: &SpeakerSubmissionReceivedMail<'_>,
    ) -> Result<Email, AppError> {
        let frontend = settings.frontend_url.trim_end_matches('/');
        let mut context = Context::new();
        context.insert("contact_url", settings.mail.contact_url.as_str());
        context.insert("recipient_name", input.recipient_name);
        context.insert("event", &json!({ "title": input.event_title }));
        context.insert("topic_title", input.topic_title);
        context.insert(
            "submission_url",
            &format!("{frontend}/me/submissions/{}", input.submission_pid),
        );

        render_from_dir(
            settings,
            &speaker_submission_received,
            &context,
            input.to,
            input.email_pid,
        )
    }

    /// Render the transactional `speaker_submission_reviewed` mail (Wave 1 Feature 1).
    ///
    /// # Errors
    /// `AppError::Internal` when the timezone is unknown, QR options conflict with rejection, or a
    /// template fails to render.
    pub fn build_speaker_submission_reviewed(
        settings: &AppSettings,
        input: &SpeakerSubmissionReviewedMail<'_>,
    ) -> Result<Email, AppError> {
        let frontend = settings.frontend_url.trim_end_matches('/');
        let approved = matches!(input.decision, SpeakerReviewDecision::Approved);
        let materials_closes_at_local = if approved {
            input
                .materials_closes_at
                .map(|dt| format_starts_at_local(dt, input.timezone))
                .transpose()?
        } else {
            None
        };

        let mut context = Context::new();
        context.insert("contact_url", settings.mail.contact_url.as_str());
        context.insert("recipient_name", input.recipient_name);
        context.insert("event", &json!({ "title": input.event_title }));
        context.insert("topic_title", input.topic_title);
        context.insert("approved", &approved);
        context.insert("after_approval", &(!approved && input.after_approval));
        context.insert("review_note", &input.review_note);
        context.insert(
            "attendee_application_cancelled",
            &input.attendee_application_cancelled,
        );
        context.insert("materials_closes_at_local", &materials_closes_at_local);
        context.insert(
            "submission_url",
            &format!("{frontend}/me/submissions/{}", input.submission_pid),
        );
        insert_approval_qr_context(&mut context, approved, input.qr)?;
        insert_my_event_urls(&mut context, frontend, input.event_pid);

        render_from_dir(
            settings,
            &speaker_submission_reviewed,
            &context,
            input.to,
            input.email_pid,
        )
    }

    /// Render the transactional `speaker_submission_reviewed` outbound message, attaching inline
    /// QR PNG MIME resources when `inline_qr` is provided for an approved decision.
    ///
    /// # Errors
    /// `AppError::Internal` if template rendering fails or an inline QR is supplied for a non-approved decision.
    pub fn build_speaker_submission_reviewed_outbound(
        settings: &AppSettings,
        input: &SpeakerSubmissionReviewedMail<'_>,
        inline_qr: Option<RenderedApprovalQr>,
    ) -> Result<OutboundEmail, AppError> {
        let email = Self::build_speaker_submission_reviewed(settings, input)?;
        finalize_approval_outbound(
            email,
            matches!(input.decision, SpeakerReviewDecision::Approved),
            input.qr,
            inline_qr,
        )
    }

    /// Render the transactional `speaker_submission_revoked` mail (Wave 2 Finding 10, `API-98`).
    ///
    /// # Errors
    /// `AppError::Internal` when a template fails to render.
    pub fn build_speaker_submission_revoked(
        settings: &AppSettings,
        input: &SpeakerSubmissionRevokedMail<'_>,
    ) -> Result<Email, AppError> {
        let frontend = settings.frontend_url.trim_end_matches('/');
        let revoke_note = input.revoke_note.filter(|s| !s.trim().is_empty());
        let mut context = Context::new();
        context.insert("contact_url", settings.mail.contact_url.as_str());
        context.insert("recipient_name", input.recipient_name);
        context.insert("event", &json!({ "title": input.event_title }));
        context.insert("topic_title", input.topic_title);
        context.insert("revoke_note", &revoke_note);
        context.insert("after_approval", &input.after_approval);
        context.insert(
            "submission_url",
            &format!("{frontend}/me/submissions/{}", input.submission_pid),
        );

        render_from_dir(
            settings,
            &speaker_submission_revoked,
            &context,
            input.to,
            input.email_pid,
        )
    }

    /// Render the transactional `speaker_submission_revision_requested` mail
    /// (Wave 2 Finding 10, `API-99`).
    ///
    /// # Errors
    /// `AppError::Internal` when a template fails to render.
    pub fn build_speaker_submission_revision_requested(
        settings: &AppSettings,
        input: &SpeakerSubmissionRevisionRequestedMail<'_>,
    ) -> Result<Email, AppError> {
        let frontend = settings.frontend_url.trim_end_matches('/');
        let mut context = Context::new();
        context.insert("contact_url", settings.mail.contact_url.as_str());
        context.insert("recipient_name", input.recipient_name);
        context.insert("event", &json!({ "title": input.event_title }));
        context.insert("topic_title", input.topic_title);
        context.insert(
            "submission_url",
            &format!("{frontend}/me/submissions/{}", input.submission_pid),
        );

        render_from_dir(
            settings,
            &speaker_submission_revision_requested,
            &context,
            input.to,
            input.email_pid,
        )
    }

    /// Render the transactional `event_cancelled` mail (Wave 1 Feature 1).
    ///
    /// # Errors
    /// `AppError::Internal` when the timezone is unknown or a template fails to render.
    pub fn build_event_cancelled(
        settings: &AppSettings,
        input: &EventCancelledMail<'_>,
    ) -> Result<Email, AppError> {
        let frontend = settings.frontend_url.trim_end_matches('/');
        let mut context = Context::new();
        context.insert("contact_url", settings.mail.contact_url.as_str());
        context.insert("recipient_name", input.recipient_name);
        context.insert(
            "event",
            &json!({
                "title": input.event_title,
                "starts_at_local": format_starts_at_local(input.starts_at, input.timezone)?,
            }),
        );
        context.insert(
            "event_url",
            &format!("{frontend}/events/{}", input.event_pid),
        );

        render_from_dir(
            settings,
            &event_cancelled,
            &context,
            input.to,
            input.email_pid,
        )
    }

    /// Render the transactional `event_schedule_changed` mail (Wave 1 Feature 1).
    ///
    /// # Errors
    /// `AppError::Internal` when the timezone is unknown or a template fails to render.
    pub fn build_event_schedule_changed(
        settings: &AppSettings,
        input: &EventScheduleChangedMail<'_>,
    ) -> Result<Email, AppError> {
        let frontend = settings.frontend_url.trim_end_matches('/');
        let mut context = Context::new();
        context.insert("contact_url", settings.mail.contact_url.as_str());
        context.insert("recipient_name", input.recipient_name);
        context.insert(
            "event",
            &event_context(&EventDetails {
                title: input.event_title,
                starts_at: input.starts_at,
                ends_at: input.ends_at,
                timezone: input.timezone,
                location_type: input.location_type,
                venue_name: input.venue_name,
                venue_address: input.venue_address,
            })?,
        );
        context.insert(
            "event_url",
            &format!("{frontend}/events/{}", input.event_pid),
        );
        insert_my_event_urls(&mut context, frontend, input.event_pid);

        render_from_dir(
            settings,
            &event_schedule_changed,
            &context,
            input.to,
            input.email_pid,
        )
    }

    /// Render the transactional `event_reminder_24h` mail (Wave 1 Feature 3).
    ///
    /// # Errors
    /// `AppError::Internal` when the timezone is unknown or a template fails to render.
    pub fn build_event_reminder_24h(
        settings: &AppSettings,
        input: &EventReminderMail<'_>,
    ) -> Result<Email, AppError> {
        let frontend = settings.frontend_url.trim_end_matches('/');
        let mut context = Context::new();
        context.insert("contact_url", settings.mail.contact_url.as_str());
        context.insert("recipient_name", input.recipient_name);
        context.insert(
            "event",
            &event_context(&EventDetails {
                title: input.event_title,
                starts_at: input.starts_at,
                ends_at: input.ends_at,
                timezone: input.timezone,
                location_type: input.location_type,
                venue_name: input.venue_name,
                venue_address: input.venue_address,
            })?,
        );
        context.insert(
            "event_url",
            &format!("{frontend}/events/{}", input.event_pid),
        );
        context.insert("reconfirmation_pending", &input.reconfirmation_pending);
        context.insert("reconfirmation_confirmed", &input.reconfirmation_confirmed);
        context.insert(
            "reconfirmation_confirm_url",
            input.reconfirmation_confirm_url.unwrap_or(""),
        );
        context.insert(
            "reconfirmation_release_url",
            input.reconfirmation_release_url.unwrap_or(""),
        );
        let auto_release_deadline_local = input
            .auto_release_deadline_at
            .map(|dt| format_starts_at_local(dt, input.timezone))
            .transpose()?;
        context.insert("auto_release_deadline_local", &auto_release_deadline_local);
        let lab_checklist_ctx = input
            .lab_checklist
            .filter(|c| c.total_items > 0)
            .map(|lab| {
                let all_required_done = if lab.required_items > 0 {
                    lab.completed_required_items >= lab.required_items
                } else {
                    lab.completed_items >= lab.total_items
                };
                serde_json::json!({
                    "total_items": lab.total_items,
                    "required_items": lab.required_items,
                    "completed_items": lab.completed_items,
                    "completed_required_items": lab.completed_required_items,
                    "all_required_done": all_required_done,
                    "checklist_url": format!("{frontend}/me/events/{}#lab-checklist", input.event_pid),
                })
            });
        context.insert("lab_checklist", &lab_checklist_ctx);
        insert_my_event_urls(&mut context, frontend, input.event_pid);

        render_from_dir(
            settings,
            &event_reminder_24h,
            &context,
            input.to,
            input.email_pid,
        )
    }

    /// Render the pre-event RSVP reconfirmation prompt email (`rsvp_reconfirmation_request`).
    ///
    /// # Errors
    /// `AppError::Internal` when the timezone is unknown or a template fails to render.
    pub fn build_rsvp_reconfirmation_request(
        settings: &AppSettings,
        input: &RsvpReconfirmationRequestMail<'_>,
    ) -> Result<Email, AppError> {
        let frontend = settings.frontend_url.trim_end_matches('/');
        let mut context = Context::new();
        context.insert("contact_url", settings.mail.contact_url.as_str());
        context.insert("recipient_name", input.recipient_name);
        context.insert(
            "event",
            &event_context(&EventDetails {
                title: input.event_title,
                starts_at: input.starts_at,
                ends_at: input.ends_at,
                timezone: input.timezone,
                location_type: input.location_type,
                venue_name: input.venue_name,
                venue_address: input.venue_address,
            })?,
        );
        context.insert("confirm_url", input.confirm_url);
        context.insert("release_url", input.release_url);
        let auto_release_deadline_local = input
            .auto_release_deadline_at
            .map(|dt| format_starts_at_local(dt, input.timezone))
            .transpose()?;
        context.insert("auto_release_deadline_local", &auto_release_deadline_local);
        context.insert(
            "event_url",
            &format!("{frontend}/events/{}", input.event_pid),
        );

        render_from_dir(
            settings,
            &rsvp_reconfirmation_request,
            &context,
            input.to,
            input.email_pid,
        )
    }

    /// Render the opt-in deadline auto-release notification email (`rsvp_reconfirmation_auto_released`).
    ///
    /// # Errors
    /// `AppError::Internal` when a template fails to render.
    pub fn build_rsvp_reconfirmation_auto_released(
        settings: &AppSettings,
        input: &RsvpReconfirmationAutoReleasedMail<'_>,
    ) -> Result<Email, AppError> {
        let frontend = settings.frontend_url.trim_end_matches('/');
        let mut context = Context::new();
        context.insert("contact_url", settings.mail.contact_url.as_str());
        context.insert("recipient_name", input.recipient_name);
        context.insert("event", &json!({ "title": input.event_title }));
        context.insert("deadline_hours", &input.deadline_hours.to_string());
        context.insert(
            "event_url",
            &format!("{frontend}/events/{}", input.event_pid),
        );

        render_from_dir(
            settings,
            &rsvp_reconfirmation_auto_released,
            &context,
            input.to,
            input.email_pid,
        )
    }

    pub fn build_admin_finalize_reminder(
        settings: &AppSettings,
        input: &AdminFinalizeReminderMail<'_>,
    ) -> Result<Email, AppError> {
        let mut context = Context::new();
        context.insert("recipient_name", input.recipient_name);
        context.insert("event_title", input.event_title);
        context.insert("pending_count", &input.pending_count);
        context.insert(
            "review_queue_url",
            &format!(
                "{}/admin/registrations?event_id={}&status=pending",
                settings.frontend_url.trim_end_matches('/'),
                input.event_pid
            ),
        );
        render_from_dir(
            settings,
            &admin_finalize_reminder,
            &context,
            input.to,
            input.email_pid,
        )
    }

    /// Render the transactional `co_speaker_invited` email (Wave 5 Finding 31).
    ///
    /// # Errors
    /// `AppError::Internal` when a template fails to render.
    pub fn build_co_speaker_invited(
        settings: &AppSettings,
        input: &CoSpeakerInvitedMail<'_>,
    ) -> Result<Email, AppError> {
        let frontend = settings.frontend_url.trim_end_matches('/');
        let mut context = Context::new();
        context.insert("contact_url", settings.mail.contact_url.as_str());
        context.insert("recipient_name", input.recipient_name);
        context.insert("event", &json!({ "title": input.event_title }));
        context.insert("topic_title", input.topic_title);
        context.insert("inviter_name", input.inviter_name);
        context.insert("invitations_url", &format!("{frontend}/me/submissions"));

        render_from_dir(
            settings,
            &co_speaker_invited,
            &context,
            input.to,
            input.email_pid,
        )
    }

    /// Render an organizer event announcement email (`event_announcement`, Wave 3 Finding 15).
    /// Never includes `online_url`; every user-supplied value is escaped via Tera `escape_html`.
    ///
    /// # Errors
    /// `AppError::Internal` when the timezone is unknown or a template fails to render.
    pub fn build_event_announcement(
        settings: &AppSettings,
        input: &EventAnnouncementMail<'_>,
    ) -> Result<Email, AppError> {
        let frontend = settings.frontend_url.trim_end_matches('/');

        let mut context = Context::new();
        context.insert("recipient_name", input.recipient_name);
        // `online_url` is deliberately omitted from announcement emails.
        context.insert(
            "event",
            &event_context(&EventDetails {
                title: input.event_title,
                starts_at: input.starts_at,
                ends_at: input.ends_at,
                timezone: input.timezone,
                location_type: input.location_type,
                venue_name: input.venue_name,
                venue_address: input.venue_address,
            })?,
        );
        context.insert("audience_label", input.audience.label_vi());
        context.insert("announcement_subject", input.announcement_subject);
        context.insert("body_markdown", input.body_markdown);
        let body_lines: Vec<&str> = input.body_markdown.lines().collect();
        context.insert("body_lines", &body_lines);
        context.insert(
            "announcements_url",
            &format!("{frontend}/events/{}?tab=announcements", input.event_pid),
        );
        context.insert(
            "event_url",
            &format!("{frontend}/events/{}", input.event_pid),
        );

        render_from_dir(
            settings,
            &event_announcement,
            &context,
            input.to,
            input.email_pid,
        )
    }

    /// Render the `post_event_followup` email along with its RFC 8058 one-click unsubscribe headers.
    ///
    /// # Errors
    /// `AppError::Internal` when the timezone is unknown or a template fails to render.
    pub fn build_post_event_followup_outbound(
        settings: &AppSettings,
        input: &PostEventFollowupMail<'_>,
    ) -> Result<OutboundEmail, AppError> {
        let frontend = settings.frontend_url.trim_end_matches('/');
        let token = unsubscribe_tokens::issue(
            settings.notifications.unsubscribe_token_secret.expose(),
            input.user_pid,
            crate::models::email_notifications::TYPE_POST_EVENT_FOLLOWUP,
        );

        let mut available_items: Vec<&str> = Vec::new();
        if input.shared_slides_count > 0 {
            available_items.push("speaker-shared slides");
        }
        if input.has_event_recording || input.session_recordings_count > 0 {
            available_items.push("recordings");
        }
        if input.session_repos_count > 0 {
            available_items.push("repository links");
        }
        let materials_summary = if available_items.is_empty() {
            "Presentation slides, recordings, and repository links have not been posted yet. When speakers or organizers share them, they will appear on the event page.".to_string()
        } else {
            format!(
                "Available on the event page: {}.",
                available_items.join(", ")
            )
        };

        let closes_at_local = format_starts_at_local(input.feedback_closes_at, input.timezone)?;
        let has_attendee_seat = input.attendee_participation_pid.is_some();
        let has_speaker_role = input.speaker_participation_pid.is_some();
        let (feedback_summary, feedback_cta_label) = match (
            has_attendee_seat,
            input.feedback_window_open,
            has_speaker_role,
        ) {
            (true, true, _) => (
                format!(
                    "Tell us what worked well and rate sessions you attended before {closes_at_local}."
                ),
                "Share your feedback",
            ),
            (true, false, _) => (
                format!(
                    "The 30-day feedback window closed on {closes_at_local}. You can still view any ratings you submitted."
                ),
                "View feedback status",
            ),
            (false, true, true) => (
                format!(
                    "Attendees can submit anonymous feedback on event sessions until {closes_at_local}."
                ),
                "Open feedback section",
            ),
            (false, false, _) | (false, true, false) => (
                format!(
                    "Event and session feedback stays open until {closes_at_local}."
                ),
                "Open feedback section",
            ),
        };

        let event_base = format!("{frontend}/events/{}", input.event_pid);
        let after_event_url = format!("{event_base}#after-this-event");
        let materials_url = format!("{event_base}#materials");
        let feedback_url = format!("{event_base}#feedback");
        let personal_recap_url = format!("{event_base}#personal-recap");
        let cert_hub_url = format!("{event_base}#certificate");

        let att_cert = input
            .attendee_participation_pid
            .filter(|_| input.attendee_checked_in)
            .map(|pid| {
                (
                    "View your Attendance Certificate".to_string(),
                    format!("{frontend}/me/participations/{pid}/certificate"),
                )
            });
        let spk_cert = input.speaker_participation_pid.map(|pid| {
            (
                "View your Speaker Certificate".to_string(),
                format!("{frontend}/me/participations/{pid}/certificate"),
            )
        });

        let (
            certificate_summary,
            primary_certificate_label,
            primary_certificate_url,
            secondary_certificate_label,
            secondary_certificate_url,
        ) = match (att_cert, spk_cert) {
            (Some((a_lbl, a_url)), Some((s_lbl, s_url))) => (
                "Both your Attendance Certificate and Speaker Certificate are ready to view, download, and verify."
                    .to_string(),
                a_lbl,
                a_url,
                Some(s_lbl),
                Some(s_url),
            ),
            (Some((a_lbl, a_url)), None) => (
                "Your verified Attendance Certificate is ready to view, download, and share."
                    .to_string(),
                a_lbl,
                a_url,
                None,
                None,
            ),
            (None, Some((s_lbl, s_url))) => (
                "Your verified Speaker Certificate is ready to view, download, and share."
                    .to_string(),
                s_lbl,
                s_url,
                None,
                None,
            ),
            (None, None) => (
                "Check your certificate status and verification options on the event page."
                    .to_string(),
                "Open certificate section".to_string(),
                cert_hub_url,
                None,
                None,
            ),
        };

        let event_recap_summary = if input.has_event_recap {
            "The organizer recap is published in Event Materials."
        } else {
            "An organizer recap has not been posted yet."
        };
        let personal_recap_summary = if input.has_personal_recap {
            "Your Personal Recap with attendance, Q&A activity, talks, and badges is ready."
        } else {
            "Generate your Personal Recap anytime to see your attendance, talks, Q&A activity, and badges."
        };
        let submission_url = input
            .primary_submission_pid
            .map(|pid| format!("{frontend}/me/submissions/{pid}"));

        let mut context = Context::new();
        context.insert("contact_url", settings.mail.contact_url.as_str());
        context.insert("recipient_name", input.recipient_name);
        context.insert(
            "organizer_name",
            "FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang",
        );
        context.insert(
            "event",
            &event_context(&EventDetails {
                title: input.event_title,
                starts_at: input.starts_at,
                ends_at: input.ends_at,
                timezone: input.timezone,
                location_type: input.location_type,
                venue_name: input.venue_name,
                venue_address: input.venue_address,
            })?,
        );
        context.insert("after_event_url", &after_event_url);
        context.insert("materials_url", &materials_url);
        context.insert("materials_summary", &materials_summary);
        context.insert("feedback_url", &feedback_url);
        context.insert("feedback_summary", &feedback_summary);
        context.insert("feedback_cta_label", feedback_cta_label);
        context.insert("submission_url", &submission_url);
        context.insert("certificate_summary", &certificate_summary);
        context.insert("primary_certificate_label", &primary_certificate_label);
        context.insert("primary_certificate_url", &primary_certificate_url);
        context.insert("secondary_certificate_label", &secondary_certificate_label);
        context.insert("secondary_certificate_url", &secondary_certificate_url);
        context.insert("event_recap_summary", event_recap_summary);
        context.insert("personal_recap_summary", personal_recap_summary);
        context.insert("personal_recap_url", &personal_recap_url);
        context.insert(
            "preferences_url",
            &format!("{frontend}/settings/notifications"),
        );
        context.insert(
            "unsubscribe_url",
            &format!("{frontend}/unsubscribe?token={token}"),
        );

        #[derive(serde::Serialize)]
        struct FollowupSponsorCtx<'a> {
            name: &'a str,
            tier_label: &'a str,
            custom_note: Option<&'a str>,
            website_url: Option<&'a str>,
            promo_url: Option<&'a str>,
            promo_label: &'a str,
        }
        let sponsors_ctx: Vec<FollowupSponsorCtx<'_>> = input
            .sponsors
            .iter()
            .map(|s| FollowupSponsorCtx {
                name: s.name,
                tier_label: s.tier_label,
                custom_note: s.custom_note.filter(|n| !n.trim().is_empty()),
                website_url: s.website_url.filter(|u| u.starts_with("https://")),
                promo_url: s.promo_url.filter(|u| u.starts_with("https://")),
                promo_label: s
                    .promo_label
                    .filter(|l| !l.trim().is_empty())
                    .unwrap_or("Partner link"),
            })
            .collect();
        context.insert("sponsors", &sponsors_ctx);

        let email = render_from_dir(
            settings,
            &post_event_followup,
            &context,
            input.to,
            input.email_pid,
        )?;
        Ok(OutboundEmail {
            email,
            extra_headers: ExtraMailHeaders {
                list_unsubscribe: Some(format!(
                    "<{frontend}/api/v1/notification-preferences/unsubscribe-one-click?token={token}>"
                )),
                list_unsubscribe_post: Some("List-Unsubscribe=One-Click".to_string()),
            },
            inline_resources: Vec::new(),
        })
    }

    /// Render the transactional `volunteer_application_received` email (`P4-F04`).
    pub fn build_volunteer_application_received(
        settings: &AppSettings,
        input: &VolunteerApplicationReceivedMail<'_>,
    ) -> Result<Email, AppError> {
        let frontend = settings.frontend_url.trim_end_matches('/');
        let mut context = Context::new();
        context.insert("contact_url", settings.mail.contact_url.as_str());
        context.insert("recipient_name", input.recipient_name);
        context.insert("role_title", input.role_title);
        context.insert(
            "event",
            &event_context(&EventDetails {
                title: input.event_title,
                starts_at: input.starts_at,
                ends_at: input.ends_at,
                timezone: input.timezone,
                location_type: input.location_type,
                venue_name: input.venue_name,
                venue_address: input.venue_address,
            })?,
        );
        context.insert(
            "volunteer_url",
            &format!("{frontend}/me/events/{}", input.event_pid),
        );
        render_from_dir(
            settings,
            &volunteer_application_received,
            &context,
            input.to,
            input.email_pid,
        )
    }

    /// Render the transactional `volunteer_assignment_reviewed` email (`P4-F04`).
    pub fn build_volunteer_assignment_reviewed(
        settings: &AppSettings,
        input: &VolunteerAssignmentReviewedMail<'_>,
    ) -> Result<Email, AppError> {
        let frontend = settings.frontend_url.trim_end_matches('/');
        let approved = matches!(
            input.decision,
            crate::models::event_volunteer_assignments::VolunteerReviewDecision::Approve
        );
        let note = input.briefing_note.filter(|s| !s.trim().is_empty());
        let mut context = Context::new();
        context.insert("contact_url", settings.mail.contact_url.as_str());
        context.insert("recipient_name", input.recipient_name);
        context.insert("role_title", input.role_title);
        context.insert("approved", &approved);
        context.insert("briefing_note", &note);
        context.insert(
            "event",
            &event_context(&EventDetails {
                title: input.event_title,
                starts_at: input.starts_at,
                ends_at: input.ends_at,
                timezone: input.timezone,
                location_type: input.location_type,
                venue_name: input.venue_name,
                venue_address: input.venue_address,
            })?,
        );
        context.insert(
            "volunteer_url",
            &format!("{frontend}/me/events/{}", input.event_pid),
        );
        render_from_dir(
            settings,
            &volunteer_assignment_reviewed,
            &context,
            input.to,
            input.email_pid,
        )
    }

    /// Render `volunteer_assignment_completed` email + RFC 8058 unsubscribe headers (`P4-F04`).
    pub fn build_volunteer_assignment_completed_outbound(
        settings: &AppSettings,
        input: &VolunteerAssignmentCompletedMail<'_>,
    ) -> Result<OutboundEmail, AppError> {
        let frontend = settings.frontend_url.trim_end_matches('/');
        let token = unsubscribe_tokens::issue(
            settings.notifications.unsubscribe_token_secret.expose(),
            input.user_pid,
            crate::models::notification_preferences::NotificationType::VolunteerUpdates.as_str(),
        );
        let mut context = Context::new();
        context.insert("contact_url", settings.mail.contact_url.as_str());
        context.insert("recipient_name", input.recipient_name);
        context.insert("role_title", input.role_title);
        context.insert("event", &json!({ "title": input.event_title }));
        context.insert("badges_url", &format!("{frontend}/me/engagement"));
        context.insert(
            "unsubscribe_url",
            &format!("{frontend}/unsubscribe?token={token}"),
        );
        let email = render_from_dir(
            settings,
            &volunteer_assignment_completed,
            &context,
            input.to,
            input.email_pid,
        )?;
        Ok(OutboundEmail {
            email,
            extra_headers: ExtraMailHeaders {
                list_unsubscribe: Some(format!(
                    "<{frontend}/api/v1/notification-preferences/unsubscribe-one-click?token={token}>"
                )),
                list_unsubscribe_post: Some("List-Unsubscribe=One-Click".to_string()),
            },
            inline_resources: Vec::new(),
        })
    }

    /// Render `volunteer_reminder` email + RFC 8058 unsubscribe headers (`P4-F04`).
    pub fn build_volunteer_reminder_outbound(
        settings: &AppSettings,
        input: &VolunteerReminderMail<'_>,
    ) -> Result<OutboundEmail, AppError> {
        let frontend = settings.frontend_url.trim_end_matches('/');
        let token = unsubscribe_tokens::issue(
            settings.notifications.unsubscribe_token_secret.expose(),
            input.user_pid,
            crate::models::notification_preferences::NotificationType::VolunteerUpdates.as_str(),
        );
        let note = input.briefing_note.filter(|s| !s.trim().is_empty());
        let mut context = Context::new();
        context.insert("contact_url", settings.mail.contact_url.as_str());
        context.insert("recipient_name", input.recipient_name);
        context.insert("role_title", input.role_title);
        context.insert("briefing_note", &note);
        context.insert(
            "event",
            &event_context(&EventDetails {
                title: input.event_title,
                starts_at: input.starts_at,
                ends_at: input.ends_at,
                timezone: input.timezone,
                location_type: input.location_type,
                venue_name: input.venue_name,
                venue_address: input.venue_address,
            })?,
        );
        context.insert(
            "volunteer_url",
            &format!("{frontend}/me/events/{}", input.event_pid),
        );
        context.insert(
            "unsubscribe_url",
            &format!("{frontend}/unsubscribe?token={token}"),
        );
        let email = render_from_dir(
            settings,
            &volunteer_reminder,
            &context,
            input.to,
            input.email_pid,
        )?;
        Ok(OutboundEmail {
            email,
            extra_headers: ExtraMailHeaders {
                list_unsubscribe: Some(format!(
                    "<{frontend}/api/v1/notification-preferences/unsubscribe-one-click?token={token}>"
                )),
                list_unsubscribe_post: Some("List-Unsubscribe=One-Click".to_string()),
            },
            inline_resources: Vec::new(),
        })
    }

    /// Render the `topic_request_status_changed` email along with RFC 8058 one-click unsubscribe headers.
    ///
    /// # Errors
    /// `AppError::Internal` when template rendering fails.
    pub fn build_topic_request_status_changed_outbound(
        settings: &AppSettings,
        input: &TopicRequestStatusChangedMail<'_>,
    ) -> Result<OutboundEmail, AppError> {
        let frontend = settings.frontend_url.trim_end_matches('/');
        let token = unsubscribe_tokens::issue(
            settings.notifications.unsubscribe_token_secret.expose(),
            input.user_pid,
            crate::models::email_notifications::TYPE_TOPIC_REQUEST_STATUS_CHANGED,
        );
        let status_label = match input.status {
            "accepted_for_cfp" => "Accepted for CFP",
            "scheduled" => "Scheduled for an Event",
            other => other,
        };
        let topic_url = format!("{frontend}/topic-bank/{}", input.topic_pid);
        let event_url = input
            .event_pid
            .map(|pid| format!("{frontend}/events/{pid}"));
        let (primary_cta_label, primary_cta_url) = match (input.status, input.event_pid) {
            ("accepted_for_cfp", Some(pid)) => (
                "Propose a talk for this topic",
                format!(
                    "{frontend}/events/{pid}/apply?topic_request_id={}",
                    input.topic_pid
                ),
            ),
            (_, Some(_)) => (
                "View linked event",
                event_url.clone().unwrap_or_else(|| topic_url.clone()),
            ),
            _ => ("View topic in Topic Bank", topic_url.clone()),
        };

        let mut context = Context::new();
        context.insert("contact_url", settings.mail.contact_url.as_str());
        context.insert("recipient_name", input.recipient_name);
        context.insert("topic_title", input.topic_title);
        context.insert("status_label", status_label);
        context.insert("event_title", &input.event_title);
        context.insert("event_url", &event_url);
        context.insert(
            "moderation_note",
            &input
                .moderation_note
                .map(str::trim)
                .filter(|s| !s.is_empty()),
        );
        context.insert("topic_url", &topic_url);
        context.insert("primary_cta_label", primary_cta_label);
        context.insert("primary_cta_url", &primary_cta_url);
        context.insert(
            "preferences_url",
            &format!("{frontend}/settings/notifications"),
        );
        context.insert(
            "unsubscribe_url",
            &format!("{frontend}/unsubscribe?token={token}"),
        );

        let email = render_from_dir(
            settings,
            &topic_request_status_changed,
            &context,
            input.to,
            input.email_pid,
        )?;
        Ok(OutboundEmail {
            email,
            extra_headers: ExtraMailHeaders {
                list_unsubscribe: Some(format!(
                    "<{frontend}/api/v1/notification-preferences/unsubscribe-one-click?token={token}>"
                )),
                list_unsubscribe_post: Some("List-Unsubscribe=One-Click".to_string()),
            },
            inline_resources: Vec::new(),
        })
    }
}

fn render_from_dir(
    settings: &AppSettings,
    dir: &EmbeddedTemplates,
    context: &Context,
    to: &str,
    email_pid: Uuid,
) -> Result<Email, AppError> {
    let tera = dir.get()?;
    let render = |file: &str| -> Result<String, AppError> {
        tera.render(file, context)
            .map_err(|e| AppError::Internal(format!("render {file}: {e}")))
    };

    Ok(Email {
        from: Some(settings.mail.from.clone()),
        to: to.to_string(),
        // A header must stay on one line, whatever the title contains.
        subject: render("subject.t")?
            .replace(['\r', '\n'], " ")
            .trim()
            .to_string(),
        text: render("text.t")?,
        html: render("html.t")?,
        headers: Some(EmailHeaders {
            message_id: Some(message_id(settings, email_pid)),
            ..Default::default()
        }),
        ..Default::default()
    })
}

fn insert_approval_qr_context(
    context: &mut Context,
    approved: bool,
    qr: Option<ApprovalQrDisplay<'_>>,
) -> Result<(), AppError> {
    if !approved && qr.is_some() {
        return Err(AppError::Internal(
            "QR ticket context must never be present in non-approved emails".into(),
        ));
    }
    match (approved, qr) {
        (
            true,
            Some(ApprovalQrDisplay::InlineCid {
                ticket_id_display,
                content_id,
                width_px,
                height_px,
            }),
        ) => {
            context.insert("qr_cid", content_id);
            context.insert("ticket_id", ticket_id_display);
            context.insert("qr_width_px", width_px);
            context.insert("qr_height_px", height_px);
            context.insert("preview_demo_qr", &false);
        }
        (
            true,
            Some(ApprovalQrDisplay::PreviewPlaceholder {
                ticket_id_display,
                demo_qr_payload,
            }),
        ) => {
            context.insert("qr_cid", &Option::<&str>::None);
            context.insert("ticket_id", ticket_id_display);
            context.insert("demo_qr_payload", demo_qr_payload);
            context.insert("preview_demo_qr", &true);
        }
        _ => {
            context.insert("qr_cid", &Option::<&str>::None);
            context.insert("ticket_id", &Option::<&str>::None);
            context.insert("demo_qr_payload", &Option::<&str>::None);
            context.insert("preview_demo_qr", &false);
        }
    }
    Ok(())
}

fn finalize_approval_outbound(
    email: Email,
    approved: bool,
    qr_display: Option<ApprovalQrDisplay<'_>>,
    inline_qr: Option<RenderedApprovalQr>,
) -> Result<OutboundEmail, AppError> {
    if !approved && inline_qr.is_some() {
        return Err(AppError::Internal(
            "inline QR binary resource cannot be attached to a non-approved email".into(),
        ));
    }
    let Some(qr) = inline_qr else {
        return Ok(OutboundEmail::plain(email));
    };
    let expected_cid = match qr_display {
        Some(ApprovalQrDisplay::InlineCid { content_id, .. }) => content_id,
        _ => {
            return Err(AppError::Internal(
                "inline QR asset requires ApprovalQrDisplay::InlineCid".into(),
            ));
        }
    };
    if expected_cid != qr.content_id {
        return Err(AppError::Internal(
            "inline QR asset content_id mismatch with template context".into(),
        ));
    }
    Ok(OutboundEmail::with_inline_resources(
        email,
        vec![InlineEmailResource::new(
            qr.content_id,
            QR_INLINE_CONTENT_TYPE,
            Some(QR_INLINE_FILENAME.to_string()),
            qr.png.into_png_bytes(),
        )],
    ))
}

fn sanitize_header_value(raw: &str) -> String {
    raw.chars()
        .filter(|&ch| !matches!(ch, '\r' | '\n' | '\0'))
        .collect()
}

/// Build a `lettre::Message` identically to Loco's `EmailSender::mail`, attaching RFC 8058
/// `List-Unsubscribe` and `List-Unsubscribe-Post` headers and any inline `multipart/related`
/// image parts.
///
/// MIME layout when `inline_resources` is non-empty:
/// `multipart/alternative` -> [`text/plain`, `multipart/related` -> (`text/html`, `image/png` inline CID...)].
///
/// # Errors
/// Propagates `lettre` address parsing, content-type parsing, or message construction errors.
pub fn build_lettre_outbound_message(outbound: &OutboundEmail) -> loco_rs::Result<Message> {
    let email = &outbound.email;
    let extra_headers = &outbound.extra_headers;
    let content = if outbound.inline_resources.is_empty() {
        MultiPart::alternative_plain_html(email.text.clone(), email.html.clone())
    } else {
        let mut related = MultiPart::related().singlepart(SinglePart::html(email.html.clone()));
        for resource in &outbound.inline_resources {
            let clean_cid = sanitize_header_value(&resource.content_id);
            let cid = clean_cid.trim_matches(|ch| ch == '<' || ch == '>').trim();
            if cid.is_empty() {
                return Err(loco_rs::Error::Message(
                    "inline email resource content_id cannot be empty".to_string(),
                ));
            }
            let content_type = ContentType::parse(&resource.content_type).map_err(|err| {
                loco_rs::Error::Message(format!("invalid inline resource content type: {err}"))
            })?;
            let body = Body::new(resource.bytes().to_vec());
            let attachment = match resource.filename.as_deref().map(sanitize_header_value) {
                Some(name) if !name.is_empty() => {
                    Attachment::new_inline_with_name(cid.to_string(), name)
                }
                _ => Attachment::new_inline(cid.to_string()),
            };
            related = related.singlepart(attachment.body(body, content_type));
        }
        MultiPart::alternative()
            .singlepart(SinglePart::plain(email.text.clone()))
            .multipart(related)
    };
    let mut builder = Message::builder()
        .from(
            email
                .from
                .as_deref()
                .unwrap_or(DEFAULT_FROM_SENDER)
                .parse()?,
        )
        .to(email.to.parse()?);

    if let Some(bcc) = &email.bcc {
        builder = builder.bcc(bcc.parse()?);
    }
    if let Some(cc) = &email.cc {
        builder = builder.cc(cc.parse()?);
    }
    if let Some(reply_to) = &email.reply_to {
        builder = builder.reply_to(reply_to.parse()?);
    }
    if let Some(headers) = &email.headers {
        if let Some(references) = &headers.references {
            builder = builder.header(header::References::from(references.clone()));
        }
        if let Some(in_reply_to) = &headers.in_reply_to {
            builder = builder.header(header::InReplyTo::from(in_reply_to.clone()));
        }
        if let Some(message_id) = &headers.message_id {
            builder = builder.header(header::MessageId::from(message_id.clone()));
        }
    }
    if let Some(value) = &extra_headers.list_unsubscribe {
        builder = builder.raw_header(HeaderValue::new(
            HEADER_LIST_UNSUBSCRIBE,
            sanitize_header_value(value),
        ));
    }
    if let Some(value) = &extra_headers.list_unsubscribe_post {
        builder = builder.raw_header(HeaderValue::new(
            HEADER_LIST_UNSUBSCRIBE_POST,
            sanitize_header_value(value),
        ));
    }

    Ok(builder.subject(email.subject.clone()).multipart(content)?)
}

/// Build a `lettre::Message` identically to Loco's `EmailSender::mail`, attaching RFC 8058
/// `List-Unsubscribe` and `List-Unsubscribe-Post` headers when present.
///
/// # Errors
/// Propagates `lettre` address parsing or message construction errors via `loco_rs::Error`.
pub fn build_lettre_message(
    email: &Email,
    extra_headers: &ExtraMailHeaders,
) -> loco_rs::Result<Message> {
    build_lettre_outbound_message(&OutboundEmail {
        email: email.clone(),
        extra_headers: extra_headers.clone(),
        inline_resources: Vec::new(),
    })
}

fn active_smtp_config(ctx: &AppContext) -> Option<&SmtpMailer> {
    let cfg = ctx.config.mailer.as_ref()?;
    if cfg.stub {
        return None;
    }
    cfg.smtp.as_ref().filter(|smtp| smtp.enable)
}

#[derive(Clone, PartialEq, Eq)]
struct SmtpTransportKey {
    host: String,
    port: u16,
    tls_mode: u8,
    user: Option<String>,
    password: Option<String>,
    hello_name: Option<String>,
}

impl SmtpTransportKey {
    fn from_config(config: &SmtpMailer) -> Self {
        let tls_mode = match config.tls_mode() {
            MailerTls::Starttls => 0,
            MailerTls::Implicit => 1,
            MailerTls::None => 2,
        };
        Self {
            host: config.host.clone(),
            port: config.port,
            tls_mode,
            user: config.auth.as_ref().map(|a| a.user.clone()),
            password: config.auth.as_ref().map(|a| a.password.clone()),
            hello_name: config.hello_name.clone(),
        }
    }
}

#[derive(Default)]
struct SmtpTransportCache(Mutex<Option<(SmtpTransportKey, AsyncSmtpTransport<Tokio1Executor>)>>);

fn cached_smtp_transport(
    ctx: &AppContext,
    config: &SmtpMailer,
) -> loco_rs::Result<AsyncSmtpTransport<Tokio1Executor>> {
    let key = SmtpTransportKey::from_config(config);
    let cache = if let Some(existing) = ctx.shared_store.get::<Arc<SmtpTransportCache>>() {
        existing
    } else {
        let created = Arc::new(SmtpTransportCache::default());
        ctx.shared_store.insert(created.clone());
        created
    };
    let mut guard = cache
        .0
        .lock()
        .map_err(|_| loco_rs::Error::Message("smtp transport cache lock poisoned".into()))?;
    if let Some((cached_key, transport)) = guard.as_ref() {
        if cached_key == &key {
            return Ok(transport.clone());
        }
    }
    let transport = build_smtp_transport(config)?;
    *guard = Some((key, transport.clone()));
    Ok(transport)
}

fn build_smtp_transport(
    config: &SmtpMailer,
) -> loco_rs::Result<AsyncSmtpTransport<Tokio1Executor>> {
    let host = &config.host;
    let mut builder = match config.tls_mode() {
        MailerTls::Starttls => {
            AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(host)?.port(config.port)
        }
        MailerTls::Implicit => AsyncSmtpTransport::<Tokio1Executor>::relay(host)?.port(config.port),
        MailerTls::None => {
            AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(host).port(config.port)
        }
    };
    if let Some(auth) = config.auth.as_ref() {
        builder = builder.credentials(Credentials::new(auth.user.clone(), auth.password.clone()));
    }
    if let Some(hello_name) = config.hello_name.as_ref() {
        builder = builder.hello_name(ClientId::Domain(hello_name.clone()));
    }
    Ok(builder.build())
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;
    use crate::settings::{
        AppSettings, AuthEmailSettings, AuthSettings, MailSettings, NotificationSettings,
    };

    const CONTACT: &str = "https://contact.example.test/group";
    /// 2026-12-14 12:00 UTC is 19:00 in Ho Chi Minh City.
    const START_LOCAL: &str = "Mon, Dec 14, 7:00 PM (GMT+07:00)";
    const END_LOCAL: &str = "Mon, Dec 14, 10:00 PM (GMT+07:00)";

    fn settings() -> AppSettings {
        let notifications = NotificationSettings {
            unsubscribe_token_secret: crate::settings::Secret::new("unit-test-secret-0123456789"),
            ..Default::default()
        };
        AppSettings {
            frontend_url: "https://app.example.test/".to_string(),
            mail: MailSettings {
                from: "Event Platform <no-reply@example.test>".to_string(),
                domain: "example.test".to_string(),
                webhook_enabled: false,
                webhook_secret: crate::settings::Secret::default(),
                webhook_replay_window_seconds: 300,
                contact_url: CONTACT.to_string(),
            },
            auth: AuthSettings {
                login_max_failed_attempts: 5,
                login_lockout_minutes: 15,
                email_verification_ttl_hours: 24,
                password_reset_ttl_minutes: 30,
                email_resend_cooldown_seconds: 60,
                auth_request_max_age_minutes: 60,
                mfa_encryption_key: crate::settings::Secret::new(
                    crate::settings::TEST_MFA_ENCRYPTION_KEY_PLACEHOLDER,
                ),
                mfa_issuer: "EventHub".to_string(),
                mfa_challenge_ttl_seconds: 300,
                mfa_setup_ttl_minutes: 30,
                unverified_reclaim_after_minutes: 1440,
            },
            auth_email: AuthEmailSettings {
                max_retries: 3,
                retry_backoff_seconds: 30,
                priority: 100,
            },
            notifications,
            submission_files: Default::default(),
            registration: Default::default(),
            participation: Default::default(),
            avatars: Default::default(),
            account_verification: Default::default(),
            feedback: Default::default(),
            event_banners: Default::default(),
            event_photos: Default::default(),
            sponsor_logos: Default::default(),
            admin_manual_email: Default::default(),
            auth_session: Default::default(),
            seo: Default::default(),
            announcements: Default::default(),
            metrics: Default::default(),
            event_staff: Default::default(),
            http_rate_limit: Default::default(),
            calendar_feeds: Default::default(),
            live_interaction: Default::default(),
            google_oauth: Default::default(),
            step_up: Default::default(),
            chatops: Default::default(),
            community_impact: Default::default(),
            realtime: Default::default(),
            theme: Default::default(),
            contributions: Default::default(),
        }
    }

    fn starts() -> DateTimeWithTimeZone {
        chrono::Utc
            .with_ymd_and_hms(2026, 12, 14, 12, 0, 0)
            .unwrap()
            .fixed_offset()
    }

    fn ends() -> DateTimeWithTimeZone {
        chrono::Utc
            .with_ymd_and_hms(2026, 12, 14, 15, 0, 0)
            .unwrap()
            .fixed_offset()
    }

    fn input<'a>(title: &'a str, name: &'a str) -> EventPublishedMail<'a> {
        EventPublishedMail {
            to: "lan@example.test",
            recipient_name: name,
            notification_type: "event_published",
            user_pid: Uuid::new_v4(),
            email_pid: Uuid::new_v4(),
            event_pid: Uuid::new_v4(),
            event_title: title,
            starts_at: starts(),
            timezone: "Asia/Ho_Chi_Minh",
            location_type: "in_person",
            venue_name: Some("Room 301"),
            venue_address: Some("100 Le Loi"),
        }
    }

    fn received<'a>(
        event_pid: Uuid,
        title: &'a str,
        name: &'a str,
    ) -> AttendeeApplicationReceivedMail<'a> {
        AttendeeApplicationReceivedMail {
            to: "lan@example.test",
            recipient_name: name,
            email_pid: Uuid::new_v4(),
            event_pid,
            event_title: title,
            starts_at: starts(),
            ends_at: ends(),
            timezone: "Asia/Ho_Chi_Minh",
            location_type: "hybrid",
            venue_name: Some("Hall A"),
            venue_address: Some("100 Le Loi"),
        }
    }

    fn reviewed<'a>(
        event_pid: Uuid,
        title: &'a str,
        decision: ApplicationDecision,
    ) -> AttendeeApplicationReviewedMail<'a> {
        AttendeeApplicationReviewedMail {
            to: "lan@example.test",
            recipient_name: "Lan",
            email_pid: Uuid::new_v4(),
            event_pid,
            event_title: title,
            starts_at: starts(),
            ends_at: ends(),
            timezone: "Asia/Ho_Chi_Minh",
            location_type: "hybrid",
            venue_name: Some("Hall A"),
            venue_address: Some("100 Le Loi"),
            decision,
            review_note: None,
            after_approval: false,
            qr: None,
        }
    }

    /// Every mail of this module with ASCII sample data: `(label, mail)`.
    fn all_mails(title: &str, name: &str) -> Vec<(&'static str, Email)> {
        all_mails_at(title, name, "Hall A")
    }

    fn all_mails_at(title: &str, name: &str, venue: &str) -> Vec<(&'static str, Email)> {
        let s = settings();
        let event_pid = Uuid::from_u128(0x3f2e_0000_0000_4000_8000_0000_0000_0001);
        let submission_pid = Uuid::from_u128(0x018f_0000_0000_7000_8000_0000_0000_009a);
        let email_pid = Uuid::from_u128(0x018f_0000_0000_7000_8000_0000_0000_0003);
        let topic = "Zero-Downtime Migrations";
        let qr_approved = Some(ApprovalQrDisplay::InlineCid {
            ticket_id_display: "0123-4567-89AB-CDEF-0123",
            content_id: "ticket-qr-sample@example.test",
            width_px: "330",
            height_px: "330",
        });
        let review = |approved: bool, note: Option<&'static str>| SpeakerSubmissionReviewedMail {
            to: "lan@example.test",
            recipient_name: name,
            email_pid,
            event_pid,
            event_title: title,
            topic_title: topic,
            decision: if approved {
                SpeakerReviewDecision::Approved
            } else {
                SpeakerReviewDecision::Rejected
            },
            review_note: note,
            after_approval: false,
            attendee_application_cancelled: approved,
            materials_closes_at: Some(ends()),
            timezone: "Asia/Ho_Chi_Minh",
            submission_pid,
            qr: if approved { qr_approved } else { None },
        };
        let mut published = input(title, name);
        published.venue_name = Some(venue);
        published.event_pid = event_pid;
        published.user_pid = Uuid::from_u128(0x018f_0000_0000_7000_8000_0000_0000_0002);
        published.email_pid = email_pid;
        vec![
            (
                "event_published",
                EventNotificationMailer::build_event_published(&s, &published).unwrap(),
            ),
            (
                "event_reminder_24h",
                EventNotificationMailer::build_event_reminder_24h(
                    &s,
                    &EventReminderMail {
                        to: "lan@example.test",
                        recipient_name: name,
                        email_pid,
                        event_pid,
                        event_title: title,
                        starts_at: starts(),
                        ends_at: ends(),
                        timezone: "Asia/Ho_Chi_Minh",
                        location_type: "hybrid",
                        venue_name: Some(venue),
                        venue_address: Some("100 Le Loi"),
                        reconfirmation_pending: false,
                        reconfirmation_confirmed: false,
                        reconfirmation_confirm_url: None,
                        reconfirmation_release_url: None,
                        auto_release_deadline_at: None,
                        lab_checklist: None,
                    },
                )
                .unwrap(),
            ),
            (
                "event_schedule_changed",
                EventNotificationMailer::build_event_schedule_changed(
                    &s,
                    &EventScheduleChangedMail {
                        to: "lan@example.test",
                        recipient_name: name,
                        email_pid,
                        event_pid,
                        event_title: title,
                        starts_at: starts(),
                        ends_at: ends(),
                        timezone: "Asia/Ho_Chi_Minh",
                        location_type: "hybrid",
                        venue_name: Some(venue),
                        venue_address: Some("100 Le Loi"),
                    },
                )
                .unwrap(),
            ),
            (
                "event_cancelled",
                EventNotificationMailer::build_event_cancelled(
                    &s,
                    &EventCancelledMail {
                        to: "lan@example.test",
                        recipient_name: name,
                        email_pid,
                        event_pid,
                        event_title: title,
                        starts_at: starts(),
                        timezone: "Asia/Ho_Chi_Minh",
                    },
                )
                .unwrap(),
            ),
            (
                "attendee_application_received",
                EventNotificationMailer::build_attendee_application_received(
                    &s,
                    &AttendeeApplicationReceivedMail {
                        venue_name: Some(venue),
                        venue_address: Some(venue),
                        ..received(event_pid, title, name)
                    },
                )
                .unwrap(),
            ),
            (
                "attendee_application_reviewed_approved",
                EventNotificationMailer::build_attendee_application_reviewed(
                    &s,
                    &AttendeeApplicationReviewedMail {
                        recipient_name: name,
                        venue_name: Some(venue),
                        venue_address: Some(venue),
                        qr: qr_approved,
                        ..reviewed(event_pid, title, ApplicationDecision::Approved)
                    },
                )
                .unwrap(),
            ),
            (
                "attendee_application_reviewed_rejected",
                EventNotificationMailer::build_attendee_application_reviewed(
                    &s,
                    &AttendeeApplicationReviewedMail {
                        recipient_name: name,
                        venue_name: Some(venue),
                        venue_address: Some(venue),
                        ..reviewed(event_pid, title, ApplicationDecision::Rejected)
                    },
                )
                .unwrap(),
            ),
            (
                "attendee_registration_revoked",
                EventNotificationMailer::build_attendee_registration_revoked(
                    &s,
                    &AttendeeRegistrationRevokedMail {
                        to: "lan@example.test",
                        recipient_name: name,
                        email_pid,
                        event_pid,
                        event_title: title,
                        revoke_note: Some("Policy breach on event guidelines."),
                        after_approval: true,
                    },
                )
                .unwrap(),
            ),
            (
                "speaker_submission_received",
                EventNotificationMailer::build_speaker_submission_received(
                    &s,
                    &SpeakerSubmissionReceivedMail {
                        to: "lan@example.test",
                        recipient_name: name,
                        email_pid,
                        event_title: title,
                        topic_title: topic,
                        submission_pid,
                    },
                )
                .unwrap(),
            ),
            (
                "speaker_submission_reviewed_approved",
                EventNotificationMailer::build_speaker_submission_reviewed(&s, &review(true, None))
                    .unwrap(),
            ),
            (
                "speaker_submission_reviewed_rejected",
                EventNotificationMailer::build_speaker_submission_reviewed(
                    &s,
                    &review(false, Some("Please narrow the scope.")),
                )
                .unwrap(),
            ),
            (
                "speaker_submission_revision_requested",
                EventNotificationMailer::build_speaker_submission_revision_requested(
                    &s,
                    &SpeakerSubmissionRevisionRequestedMail {
                        to: "lan@example.test",
                        recipient_name: name,
                        email_pid,
                        event_title: title,
                        topic_title: topic,
                        submission_pid,
                    },
                )
                .unwrap(),
            ),
            (
                "speaker_submission_revoked",
                EventNotificationMailer::build_speaker_submission_revoked(
                    &s,
                    &SpeakerSubmissionRevokedMail {
                        to: "lan@example.test",
                        recipient_name: name,
                        email_pid,
                        event_title: title,
                        topic_title: topic,
                        submission_pid,
                        revoke_note: Some("Unable to host speaker."),
                        after_approval: true,
                    },
                )
                .unwrap(),
            ),
            (
                "admin_finalize_reminder",
                EventNotificationMailer::build_admin_finalize_reminder(
                    &s,
                    &AdminFinalizeReminderMail {
                        to: "admin@example.test",
                        recipient_name: name,
                        email_pid,
                        event_pid,
                        event_title: title,
                        pending_count: 3,
                    },
                )
                .unwrap(),
            ),
            (
                "co_speaker_invited",
                EventNotificationMailer::build_co_speaker_invited(
                    &s,
                    &CoSpeakerInvitedMail {
                        to: "lan@example.test",
                        recipient_name: name,
                        email_pid,
                        event_title: title,
                        topic_title: topic,
                        inviter_name: "Minh",
                    },
                )
                .unwrap(),
            ),
            (
                "post_event_followup",
                EventNotificationMailer::build_post_event_followup_outbound(
                    &s,
                    &PostEventFollowupMail {
                        to: "lan@example.test",
                        recipient_name: name,
                        user_pid: published.user_pid,
                        email_pid,
                        event_pid,
                        event_title: title,
                        starts_at: starts(),
                        ends_at: ends(),
                        timezone: "Asia/Ho_Chi_Minh",
                        location_type: "hybrid",
                        venue_name: Some(venue),
                        venue_address: Some("100 Le Loi"),
                        attendee_checked_in: true,
                        attendee_participation_pid: Some(Uuid::from_u128(
                            0x018f_0000_0000_7000_8000_0000_0000_0101,
                        )),
                        speaker_participation_pid: None,
                        primary_submission_pid: None,
                        has_event_recap: true,
                        has_event_recording: true,
                        shared_slides_count: 2,
                        session_recordings_count: 1,
                        session_repos_count: 1,
                        has_personal_recap: false,
                        feedback_closes_at: ends() + chrono::Duration::days(30),
                        feedback_window_open: true,
                        sponsors: Vec::new(),
                    },
                )
                .unwrap()
                .email,
            ),
        ]
    }

    /// `body` without the value of every `href="..."` attribute.
    fn without_hrefs(body: &str) -> String {
        let mut out = String::new();
        let mut rest = body;
        while let Some(at) = rest.find("href=\"") {
            out.push_str(&rest[..at]);
            let value = &rest[at + 6..];
            rest = &value[value.find('"').map_or(value.len(), |end| end + 1)..];
        }
        out.push_str(rest);
        out
    }

    fn unescape(html: &str) -> String {
        html.replace("&#x2F;", "/").replace("&amp;", "&")
    }

    #[test]
    fn starts_at_is_formatted_in_english_in_the_event_timezone() {
        let mail = EventNotificationMailer::build_event_published(
            &settings(),
            &input("Rust night", "Lan"),
        )
        .unwrap();
        assert!(mail.text.contains(START_LOCAL), "{}", mail.text);
        assert!(mail.html.contains(START_LOCAL), "{}", mail.html);
        assert!(!mail.text.contains("14/12/2026"), "{}", mail.text);
        // No zero padding on day or hour, whatever the platform.
        let early = chrono::Utc
            .with_ymd_and_hms(2026, 11, 3, 1, 5, 0)
            .unwrap()
            .fixed_offset();
        assert_eq!(
            format_starts_at_local(early, "Asia/Ho_Chi_Minh").unwrap(),
            "Tue, Nov 3, 8:05 AM (GMT+07:00)"
        );
        assert_eq!(
            format_starts_at_local(early, "America/New_York").unwrap(),
            "Mon, Nov 2, 8:05 PM (GMT-05:00)"
        );
    }

    #[test]
    fn mail_has_urls_message_id_and_no_online_url() {
        let i = input("Rust night", "Lan");
        let mail = EventNotificationMailer::build_event_published(&settings(), &i).unwrap();
        assert!(mail
            .text
            .contains(&format!("https://app.example.test/events/{}", i.event_pid)));
        assert!(mail
            .text
            .contains("https://app.example.test/unsubscribe?token="));
        assert!(mail.text.contains(CONTACT), "{}", mail.text);
        assert_eq!(
            mail.headers.unwrap().message_id.unwrap(),
            format!("<en-{}@example.test>", i.email_pid)
        );
        assert_eq!(mail.subject, "[FCAJ] New event: Rust night");
        assert!(mail.text.contains("In person"), "{}", mail.text);
        assert!(mail.text.contains("Room 301"), "{}", mail.text);
        assert!(!mail.text.contains("online_url") && !mail.html.contains("online_url"));
    }

    #[test]
    fn user_values_are_escaped_in_html_only() {
        let mail = EventNotificationMailer::build_event_published(
            &settings(),
            &input("<script>alert(1)</script>", "<b>Lan</b>"),
        )
        .unwrap();
        assert!(!mail.html.contains("<script>"), "{}", mail.html);
        assert!(mail.html.contains("&lt;script&gt;"), "{}", mail.html);
        assert!(!mail.html.contains("<b>Lan"), "{}", mail.html);
        assert!(mail.text.contains("<script>alert(1)</script>"));
    }

    #[test]
    fn a_newline_in_the_title_cannot_split_the_subject() {
        let mail = EventNotificationMailer::build_event_published(
            &settings(),
            &input("Line one\r\nBcc: x@example.test", "Lan"),
        )
        .unwrap();
        assert!(!mail.subject.contains(['\r', '\n']), "{}", mail.subject);
        assert!(mail.subject.starts_with("[FCAJ] "), "{}", mail.subject);
    }

    #[test]
    fn unknown_timezone_is_an_error() {
        let mut i = input("t", "n");
        i.timezone = "Mars/Olympus";
        assert!(EventNotificationMailer::build_event_published(&settings(), &i).is_err());
    }

    #[test]
    fn location_labels_are_english() {
        assert_eq!(location_label("in_person"), "In person");
        assert_eq!(location_label("online"), "Online");
        assert_eq!(location_label("hybrid"), "Hybrid");
    }

    #[test]
    fn attendee_application_received_mail_renders_pending_notice_without_unsubscribe_or_online_url()
    {
        let event_pid = Uuid::new_v4();
        let mail_in = received(event_pid, "Rust Async Workshop", "Lan");
        let email_pid = mail_in.email_pid;
        let mail =
            EventNotificationMailer::build_attendee_application_received(&settings(), &mail_in)
                .unwrap();

        assert_eq!(
            mail.subject,
            "[FCAJ] We received your registration: Rust Async Workshop"
        );
        assert_eq!(
            mail.headers.unwrap().message_id.unwrap(),
            format!("<en-{email_pid}@example.test>")
        );
        for body in [&mail.text, &mail.html] {
            assert!(body.contains("Rust Async Workshop"), "{body}");
            assert!(body.contains(START_LOCAL), "{body}");
            assert!(body.contains("Hybrid"), "{body}");
            assert!(body.contains("Hall A"), "{body}");
            assert!(body.contains("Waiting for review"), "{body}");
            assert!(!body.contains("unsubscribe"), "{body}");
            assert!(!body.contains("online_url"), "{body}");
            assert!(!body.contains("/me/participations"), "{body}");
        }
        let link = format!("https://app.example.test/me/events/{event_pid}");
        assert!(mail.text.contains(&link), "{}", mail.text);
        assert!(unescape(&mail.html).contains(&link), "{}", mail.html);
        assert!(mail.text.contains(CONTACT));
        assert!(mail.html.contains(CONTACT));
        assert!(mail.html.contains("FCAJ Da Nang Facebook group"));
    }

    #[test]
    fn attendee_application_reviewed_mail_renders_approved_and_rejected() {
        let event_pid = Uuid::new_v4();
        let approved = EventNotificationMailer::build_attendee_application_reviewed(
            &settings(),
            &reviewed(
                event_pid,
                "Rust Async Workshop",
                ApplicationDecision::Approved,
            ),
        )
        .unwrap();
        assert_eq!(
            approved.subject,
            "[FCAJ] Your registration result: Rust Async Workshop"
        );
        let ticket = format!("https://app.example.test/me/events/{event_pid}#ticket");
        for body in [&approved.text, &approved.html] {
            assert!(body.contains("approved"), "{body}");
            assert!(body.contains("Your seat is confirmed"), "{body}");
            assert!(body.contains(START_LOCAL), "{body}");
            assert!(body.contains(END_LOCAL), "{body}");
            assert!(body.contains("Hall A"), "{body}");
            assert!(body.contains("100 Le Loi"), "{body}");
            assert!(!body.contains("unsubscribe"), "{body}");
            assert!(!body.contains("online_url"), "{body}");
        }
        assert!(approved.text.contains(&ticket), "{}", approved.text);
        assert!(
            unescape(&approved.html).contains(&ticket),
            "{}",
            approved.html
        );
        assert!(approved.html.contains("View your ticket"));

        let rejected = EventNotificationMailer::build_attendee_application_reviewed(
            &settings(),
            &reviewed(
                event_pid,
                "Rust Async Workshop",
                ApplicationDecision::Rejected,
            ),
        )
        .unwrap();
        let application = format!("https://app.example.test/me/events/{event_pid}");
        for body in [&rejected.text, &rejected.html] {
            assert!(body.contains("couldn't offer you a seat"), "{body}");
            assert!(!body.contains("Your seat is confirmed"), "{body}");
            assert!(!body.contains("#ticket"), "{body}");
            assert!(!body.contains("maps/search"), "{body}");
            assert!(!body.contains("unsubscribe"), "{body}");
        }
        assert!(rejected.text.contains(&application), "{}", rejected.text);
        assert!(unescape(&rejected.html).contains(&application));
    }

    #[test]
    fn revoked_mail_links_to_the_event_and_shows_no_note_unless_given() {
        let event_pid = Uuid::new_v4();
        let mail = EventNotificationMailer::build_attendee_registration_revoked(
            &settings(),
            &AttendeeRegistrationRevokedMail {
                to: "lan@example.test",
                recipient_name: "Lan",
                email_pid: Uuid::new_v4(),
                event_pid,
                event_title: "Rust Night",
                revoke_note: None,
                after_approval: true,
            },
        )
        .unwrap();
        assert_eq!(
            mail.subject,
            "[FCAJ] Your seat for Rust Night has been withdrawn"
        );
        let link = format!("https://app.example.test/me/events/{event_pid}");
        assert!(mail.text.contains(&link), "{}", mail.text);
        assert!(unescape(&mail.html).contains(&link), "{}", mail.html);
        for body in [&mail.text, &mail.html] {
            assert!(body.contains("Rust Night"), "{body}");
            assert!(!body.contains("revoke_note"), "{body}");
            assert!(!body.contains("{%"), "{body}");
        }
    }

    #[test]
    fn schedule_changed_mail_has_no_previous_details_block_while_unwired() {
        let mails = all_mails("Rust Night", "Lan");
        let (_, sched) = mails
            .iter()
            .find(|(label, _)| *label == "event_schedule_changed")
            .unwrap();
        assert_eq!(
            sched.subject,
            "[FCAJ] Updated: date or location changed for Rust Night"
        );
        for body in [&sched.text, &sched.html] {
            assert!(body.contains(START_LOCAL), "{body}");
            assert!(body.contains(END_LOCAL), "{body}");
            assert!(body.contains("Hybrid"), "{body}");
            assert!(body.contains("Hall A"), "{body}");
            assert!(body.contains("100 Le Loi"), "{body}");
            assert!(!body.contains("Was:"), "{body}");
            assert!(body.contains("#ticket"), "{body}");
        }
    }

    #[test]
    fn attendee_application_mails_escape_html_and_strip_subject_newlines() {
        let event_pid = Uuid::new_v4();
        let received = EventNotificationMailer::build_attendee_application_received(
            &settings(),
            &received(
                event_pid,
                "<script>alert(1)</script>\r\nBcc: evil@example.test",
                "<b>Lan</b>",
            ),
        )
        .unwrap();
        assert!(!received.subject.contains(['\r', '\n']));
        assert!(!received.html.contains("<script>"));
        assert!(received
            .html
            .contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
        assert!(!received.html.contains("<b>Lan"));
        assert!(received.html.contains("&lt;b&gt;Lan&lt;/b&gt;"));
        assert!(received.text.contains("<script>alert(1)</script>"));

        let mut reviewed_in = reviewed(
            event_pid,
            "<script>xss()</script>\nHeader: bad",
            ApplicationDecision::Rejected,
        );
        reviewed_in.recipient_name = "<img src=x>";
        let reviewed =
            EventNotificationMailer::build_attendee_application_reviewed(&settings(), &reviewed_in)
                .unwrap();
        assert!(!reviewed.subject.contains(['\r', '\n']));
        assert!(!reviewed.html.contains("<script>"));
        assert!(!reviewed.html.contains("<img"));
        assert!(reviewed.html.contains("&lt;script&gt;xss()&lt;/script&gt;"));
        assert!(reviewed.html.contains("&lt;img src=x&gt;"));
    }

    #[test]
    fn speaker_and_lifecycle_and_reminder_mails_render_without_leaks() {
        let s = settings();
        let email_pid = Uuid::new_v4();
        let submission_pid = Uuid::new_v4();
        let event_pid = Uuid::new_v4();
        let materials_at = chrono::Utc
            .with_ymd_and_hms(2026, 12, 18, 10, 0, 0)
            .unwrap()
            .fixed_offset();
        let submission_url = format!("https://app.example.test/me/submissions/{submission_pid}");

        let sub_received = EventNotificationMailer::build_speaker_submission_received(
            &s,
            &SpeakerSubmissionReceivedMail {
                to: "lan@example.test",
                recipient_name: "Lan",
                email_pid,
                event_title: "Rust Night",
                topic_title: "Zero-Downtime Migrations",
                submission_pid,
            },
        )
        .unwrap();
        assert_eq!(
            sub_received.subject,
            "[FCAJ] We received your talk proposal: Rust Night"
        );
        assert_eq!(
            sub_received.headers.as_ref().unwrap().message_id.as_deref(),
            Some(format!("<en-{email_pid}@example.test>").as_str())
        );
        for body in [&sub_received.text, &sub_received.html] {
            assert!(body.contains("Zero-Downtime Migrations"), "{body}");
            assert!(body.contains("Waiting for review"), "{body}");
            assert!(!body.contains("unsubscribe"), "{body}");
            assert!(!body.contains("online_url"), "{body}");
        }
        assert!(sub_received.text.contains(&submission_url));
        assert!(unescape(&sub_received.html).contains(&submission_url));

        let ticket_url = format!("https://app.example.test/me/events/{event_pid}#ticket");
        let demo_cid = "ticket-qr-speaker-test@example.test";
        let reviewed_in = |decision, note, cancelled, materials| SpeakerSubmissionReviewedMail {
            to: "lan@example.test",
            recipient_name: "Lan",
            email_pid,
            event_pid,
            event_title: "Rust Night",
            topic_title: "Zero-Downtime Migrations",
            decision,
            review_note: note,
            after_approval: false,
            attendee_application_cancelled: cancelled,
            materials_closes_at: materials,
            timezone: "Asia/Ho_Chi_Minh",
            submission_pid,
            qr: if matches!(decision, SpeakerReviewDecision::Approved) {
                Some(ApprovalQrDisplay::InlineCid {
                    ticket_id_display: "0123-4567-89AB-CDEF-0123",
                    content_id: demo_cid,
                    width_px: "330",
                    height_px: "330",
                })
            } else {
                None
            },
        };
        let approved = EventNotificationMailer::build_speaker_submission_reviewed(
            &s,
            &reviewed_in(
                SpeakerReviewDecision::Approved,
                None,
                true,
                Some(materials_at),
            ),
        )
        .unwrap();
        assert_eq!(
            approved.subject,
            "[FCAJ] Your talk proposal result: Rust Night"
        );
        for body in [&approved.text, &approved.html] {
            assert!(body.contains("approved"), "{body}");
            assert!(body.contains("Fri, Dec 18, 5:00 PM (GMT+07:00)"), "{body}");
            assert!(body.contains("registration was canceled"), "{body}");
            assert!(body.contains("0123-4567-89AB-CDEF-0123"), "{body}");
            assert!(!body.contains("unsubscribe"), "{body}");
        }
        assert!(approved.text.contains(&ticket_url), "{}", approved.text);
        assert!(
            unescape(&approved.html).contains(&ticket_url),
            "{}",
            approved.html
        );
        assert!(
            approved.html.contains(&format!("src=\"cid:{demo_cid}\"")),
            "{}",
            approved.html
        );
        let approved_plain = EventNotificationMailer::build_speaker_submission_reviewed(
            &s,
            &reviewed_in(SpeakerReviewDecision::Approved, None, false, None),
        )
        .unwrap();
        assert!(approved_plain
            .text
            .contains("upload your slides on the proposal page"));
        assert!(!approved_plain.text.contains("registration was canceled"));
        assert!(!approved_plain.text.contains("(GMT"));

        let rejected = EventNotificationMailer::build_speaker_submission_reviewed(
            &s,
            &reviewed_in(
                SpeakerReviewDecision::Rejected,
                Some("The topic does not fit the program."),
                false,
                Some(materials_at),
            ),
        )
        .unwrap();
        for body in [&rejected.text, &rejected.html] {
            assert!(body.contains("couldn't include your talk"), "{body}");
            assert!(
                body.contains("The topic does not fit the program."),
                "{body}"
            );
            assert!(!body.contains("0123-4567-89AB-CDEF-0123"), "{body}");
            assert!(!body.contains("cid:"), "{body}");
            assert!(!body.contains("(GMT"), "{body}");
        }

        let cancelled = EventNotificationMailer::build_event_cancelled(
            &s,
            &EventCancelledMail {
                to: "lan@example.test",
                recipient_name: "Lan",
                email_pid,
                event_pid,
                event_title: "Rust Night",
                starts_at: starts(),
                timezone: "Asia/Ho_Chi_Minh",
            },
        )
        .unwrap();
        assert_eq!(cancelled.subject, "[FCAJ] Canceled: Rust Night");
        for body in [&cancelled.text, &cancelled.html] {
            assert!(body.contains(START_LOCAL), "{body}");
            assert!(!body.contains("cancellation_reason"), "{body}");
            assert!(!body.contains("unsubscribe"), "{body}");
        }
        assert!(cancelled
            .text
            .contains(&format!("https://app.example.test/events/{event_pid}")));

        let mails = all_mails("Rust Night", "Lan");
        let reminder = &mails
            .iter()
            .find(|(label, _)| *label == "event_reminder_24h")
            .unwrap()
            .1;
        assert_eq!(reminder.subject, "[FCAJ] Reminder: Rust Night");
        let sample_pid = mails_event_pid();
        let ticket = format!("https://app.example.test/me/events/{sample_pid}#ticket");
        let event_page = format!("https://app.example.test/events/{sample_pid}");
        for body in [&reminder.text, &reminder.html] {
            assert!(body.contains(START_LOCAL), "{body}");
            assert!(body.contains(END_LOCAL), "{body}");
            assert!(body.contains("Hall A"), "{body}");
            assert!(!body.contains("unsubscribe"), "{body}");
            assert!(!body.contains("online_url"), "{body}");
            assert!(!body.contains("/me/participations"), "{body}");
        }
        assert!(reminder.text.contains(&ticket), "{}", reminder.text);
        assert!(reminder.text.contains(&event_page), "{}", reminder.text);
        assert!(unescape(&reminder.html).contains(&ticket));
    }

    fn mails_event_pid() -> Uuid {
        Uuid::from_u128(0x3f2e_0000_0000_4000_8000_0000_0000_0001)
    }

    #[test]
    fn venue_maps_query_matches_ticket_venue() {
        let base = "https://www.google.com/maps/search/?api=1&query=";
        for (name, address, query) in [
            (
                Some(" Hall A "),
                Some(" Hall A, 100 Lê Lợi #2 "),
                "Hall%20A%2C%20100%20L%C3%AA%20L%E1%BB%A3i%20%232",
            ),
            (Some(" "), Some("A & B"), "A%20%26%20B"),
            (
                Some("\u{feff}Hall A (South)\u{0085}"),
                None,
                "Hall%20A%20(South)%C2%85",
            ),
        ] {
            assert_eq!(
                venue_maps_url("in_person", name, address),
                Some(format!("{base}{query}"))
            );
        }
    }

    #[test]
    fn venue_emails_link_to_maps_in_html_and_text() {
        let venue = "Hội trường A & B #2";
        let encoded = "H%E1%BB%99i%20tr%C6%B0%E1%BB%9Dng%20A%20%26%20B%20%232";
        let base = "https://www.google.com/maps/search/?api=1";
        let mails = all_mails_at("Rust Night", "Lan", venue);
        for (label, address) in [
            ("event_published", "%2C%20100%20Le%20Loi"),
            ("event_reminder_24h", "%2C%20100%20Le%20Loi"),
            ("event_schedule_changed", "%2C%20100%20Le%20Loi"),
            ("post_event_followup", "%2C%20100%20Le%20Loi"),
            ("attendee_application_received", ""),
            ("attendee_application_reviewed_approved", ""),
        ] {
            let mail = &mails.iter().find(|(l, _)| *l == label).unwrap().1;
            let href = format!("href=\"{base}&amp;query={encoded}{address}\"");
            let map_line = format!("Map: {base}&query={encoded}{address}");
            assert!(mail.html.contains(&href), "{label}: {href}");
            assert_eq!(
                mail.html.matches("Open in Google Maps").count(),
                1,
                "{label}"
            );
            assert_eq!(
                mail.text.lines().filter(|line| *line == map_line).count(),
                1,
                "{label}"
            );
        }
    }

    #[test]
    fn venue_map_is_omitted_for_online_and_venue_less_events() {
        for (location_type, venue_name, venue_address) in [
            ("online", Some("Hall A"), Some("100 Le Loi")),
            ("in_person", None, None),
            ("hybrid", Some(" "), Some("\t")),
        ] {
            let mail = EventNotificationMailer::build_attendee_application_received(
                &settings(),
                &AttendeeApplicationReceivedMail {
                    location_type,
                    venue_name,
                    venue_address,
                    ..received(Uuid::new_v4(), "Rust Night", "Lan")
                },
            )
            .unwrap();
            assert!(
                !mail.html.contains("Open in Google Maps"),
                "{location_type}"
            );
            assert!(!mail.text.contains("maps/search"), "{location_type}");
        }
    }

    #[test]
    fn every_mail_is_clean_english_with_hyperlinked_phrases_only() {
        let mails = all_mails("Rust Night", "Lan");
        assert_eq!(mails.len(), 16);
        for (label, mail) in &mails {
            assert!(
                mail.subject.starts_with("[FCAJ] "),
                "{label}: {}",
                mail.subject
            );
            assert!(!mail.subject.contains(['\r', '\n']), "{label}");
            assert!(mail.html.contains("<html lang=\"en\">"), "{label}");
            for (kind, content) in [
                ("subject", &mail.subject),
                ("text", &mail.text),
                ("html", &mail.html),
            ] {
                assert!(content.is_ascii(), "{label} {kind} is not ASCII: {content}");
                assert!(!content.contains("{{"), "{label} {kind}: {content}");
                assert!(!content.contains("{%"), "{label} {kind}: {content}");
                assert!(!content.contains("}}"), "{label} {kind}: {content}");
                assert!(!content.contains("[EventHub]"), "{label} {kind}");
            }
            // No raw URL as visible text in HTML: hrefs only.
            let visible = without_hrefs(&mail.html);
            assert!(!visible.contains("http"), "{label}: {visible}");
            // The text version keeps the plain URL on its own line.
            assert!(mail.text.contains("https://app.example.test"), "{label}");
            // Text and HTML agree on the key facts.
            for fact in ["Rust Night", "Lan"] {
                assert!(mail.text.contains(fact), "{label} text lacks {fact}");
                assert!(mail.html.contains(fact), "{label} html lacks {fact}");
            }
            for url in mail
                .text
                .split_whitespace()
                .filter(|w| w.starts_with("https://app.example.test"))
            {
                assert!(
                    unescape(&mail.html).contains(url),
                    "{label}: {url} missing from html"
                );
            }
            if *label != "admin_finalize_reminder" {
                assert!(mail.text.contains(CONTACT), "{label}");
                assert!(
                    mail.html.contains(&format!("href=\"{CONTACT}\""))
                        || mail.html.contains(&CONTACT.replace('/', "&#x2F;")),
                    "{label}"
                );
            }
        }
        // Date facts appear in both bodies wherever a date is shown.
        for label in [
            "event_published",
            "event_reminder_24h",
            "event_schedule_changed",
            "event_cancelled",
            "post_event_followup",
            "attendee_application_received",
            "attendee_application_reviewed_approved",
        ] {
            let mail = &mails.iter().find(|(l, _)| *l == label).unwrap().1;
            assert!(mail.text.contains(START_LOCAL), "{label}");
            assert!(mail.html.contains(START_LOCAL), "{label}");
        }
    }

    #[test]
    fn admin_finalize_reminder_uses_singular_and_plural() {
        let s = settings();
        let build = |pending_count| {
            EventNotificationMailer::build_admin_finalize_reminder(
                &s,
                &AdminFinalizeReminderMail {
                    to: "admin@example.test",
                    recipient_name: "Admin",
                    email_pid: Uuid::new_v4(),
                    event_pid: Uuid::new_v4(),
                    event_title: "Rust Night",
                    pending_count,
                },
            )
            .unwrap()
        };
        let one = build(1);
        let many = build(3);
        assert_eq!(
            one.subject,
            "[FCAJ] Action needed: finalize the attendee list for Rust Night"
        );
        assert!(one.text.contains("1 application is"), "{}", one.text);
        assert!(
            one.html.contains("1 application</strong> is"),
            "{}",
            one.html
        );
        assert!(many.text.contains("3 applications are"), "{}", many.text);
        assert!(
            many.html.contains("3 applications</strong> are"),
            "{}",
            many.html
        );
        assert!(one
            .text
            .contains("https://app.example.test/admin/registrations?event_id="));
    }

    #[test]
    fn speaker_revoked_and_revision_requested_mails_render_without_private_notes() {
        let s = settings();
        let email_pid = Uuid::new_v4();
        let submission_pid = Uuid::new_v4();

        let revoked = EventNotificationMailer::build_speaker_submission_revoked(
            &s,
            &SpeakerSubmissionRevokedMail {
                to: "lan@example.test",
                recipient_name: "Lan",
                email_pid,
                event_title: "Rust Night",
                topic_title: "Lock-free Queues",
                submission_pid,
                revoke_note: None,
                after_approval: true,
            },
        )
        .unwrap();
        assert_eq!(
            revoked.subject,
            "[FCAJ] Your speaker slot at Rust Night has been withdrawn"
        );
        for body in [&revoked.text, &revoked.html] {
            assert!(body.contains("Lock-free Queues"), "{body}");
            assert!(!body.contains("unsubscribe"), "{body}");
            assert!(!body.contains("online_url"), "{body}");
            assert!(!body.contains("revoke_note"), "{body}");
        }
        let link = format!("https://app.example.test/me/submissions/{submission_pid}");
        assert!(revoked.text.contains(&link));
        assert!(unescape(&revoked.html).contains(&link));

        let revision = EventNotificationMailer::build_speaker_submission_revision_requested(
            &s,
            &SpeakerSubmissionRevisionRequestedMail {
                to: "lan@example.test",
                recipient_name: "Lan",
                email_pid,
                event_title: "Rust Night",
                topic_title: "Lock-free Queues",
                submission_pid,
            },
        )
        .unwrap();
        assert_eq!(
            revision.subject,
            "[FCAJ] Changes requested for your talk proposal: Rust Night"
        );
        for body in [&revision.text, &revision.html] {
            assert!(body.contains("Lock-free Queues"), "{body}");
            assert!(!body.contains("unsubscribe"), "{body}");
            assert!(!body.contains("online_url"), "{body}");
        }
        assert!(revision.text.contains(&link));
        assert!(unescape(&revision.html).contains(&link));
    }

    #[test]
    fn html_escapes_user_values_in_every_mail() {
        let xss_name = "<b>Lan</b>";
        let xss_title = "<script>alert(1)</script>\r\nBcc: evil@example.test";
        for (label, mail) in all_mails(xss_title, xss_name) {
            assert!(!mail.subject.contains(['\r', '\n']), "{label}");
            assert!(!mail.html.contains("<script>"), "{label}: {}", mail.html);
            assert!(!mail.html.contains("<b>Lan"), "{label}: {}", mail.html);
            assert!(
                mail.html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"),
                "{label}: {}",
                mail.html
            );
            assert!(mail.html.contains("&lt;b&gt;Lan&lt;/b&gt;"), "{label}");
        }
    }

    #[test]
    fn hostile_values_never_execute_or_break_out_in_any_mail() {
        let hostile = "{{ 7*7 }} {% if true %}x{% endif %} <script>alert(1)</script> \"><img src=x onerror=1>\r\nBcc: evil@example.test";
        for (label, mail) in all_mails_at(hostile, hostile, hostile) {
            assert!(!mail.subject.contains(['\r', '\n']), "{label}");
            assert!(!mail.html.contains("49"), "{label}: {}", mail.html);
            assert!(!mail.html.contains("<script>"), "{label}");
            assert!(!mail.html.contains("<img src=x"), "{label}");
            assert!(!mail.html.contains("\"><img"), "{label}");
            assert!(
                mail.html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"),
                "{label}"
            );
            assert!(mail.html.contains("{{ 7*7 }}"), "{label}");
            assert!(
                mail.html.contains("&quot;&gt;&lt;img src=x onerror=1&gt;"),
                "{label}: {}",
                mail.html
            );
            assert!(!mail.text.contains("49"), "{label}: {}", mail.text);
        }
    }

    #[test]
    fn every_variable_in_html_templates_is_escaped() {
        fn visit(dir: &std::path::Path, bad: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    visit(&path, bad);
                } else if path.file_name().is_some_and(|n| n == "html.t") {
                    let content = std::fs::read_to_string(&path).unwrap();
                    let mut rest = content.as_str();
                    while let Some(at) = rest.find("{{") {
                        let end = rest[at..].find("}}").unwrap() + at;
                        let expr = &rest[at + 2..end];
                        // Numbers cannot carry markup and `escape_html` rejects non-strings.
                        let numeric = [
                            "ttl_hours",
                            "ttl_minutes",
                            "pending_count",
                            "lab_checklist.required_items",
                            "lab_checklist.completed_required_items",
                            "lab_checklist.completed_items",
                            "lab_checklist.total_items",
                        ]
                        .contains(&expr.trim());
                        if !expr.contains("| escape_html") && !numeric {
                            bad.push(format!("{}: {{{{{expr}}}}}", path.display()));
                        }
                        rest = &rest[end + 2..];
                    }
                }
            }
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/mailers");
        let mut bad = Vec::new();
        visit(&root, &mut bad);
        assert!(bad.is_empty(), "unescaped variables: {bad:#?}");
    }

    #[test]
    fn event_published_outbound_emits_rfc_8058_headers_and_matching_token() {
        let s = settings();
        let mail_input = input("Hội thảo Rust", "Lan");
        let outbound = EventNotificationMailer::build_event_published_outbound(&s, &mail_input)
            .expect("outbound");

        assert!(!outbound.extra_headers.is_empty());
        let list_unsub = outbound
            .extra_headers
            .list_unsubscribe
            .as_deref()
            .expect("List-Unsubscribe");
        assert!(
            list_unsub.starts_with(
                "<https://app.example.test/api/v1/notification-preferences/unsubscribe-one-click?token="
            ),
            "{list_unsub}"
        );
        assert!(list_unsub.ends_with('>'), "{list_unsub}");
        assert_eq!(
            outbound.extra_headers.list_unsubscribe_post.as_deref(),
            Some("List-Unsubscribe=One-Click")
        );

        let token = list_unsub
            .split("token=")
            .nth(1)
            .and_then(|rest| rest.strip_suffix('>'))
            .expect("token query parameter");
        assert!(outbound.email.text.contains(&format!(
            "https://app.example.test/unsubscribe?token={token}"
        )));
        assert!(outbound.email.html.contains(&format!(
            "https://app.example.test/unsubscribe?token={token}"
        )));
        let (user_pid, notification_type) = crate::services::unsubscribe_tokens::verify(
            s.notifications.unsubscribe_token_secret.expose(),
            token,
        )
        .expect("token verifies");
        assert_eq!(user_pid, mail_input.user_pid);
        assert_eq!(notification_type, "event_published");

        let msg = build_lettre_message(&outbound.email, &outbound.extra_headers).expect("lettre");
        let raw = String::from_utf8(msg.formatted()).expect("utf8 mail");
        assert!(
            raw.contains(&format!("List-Unsubscribe: {list_unsub}\r\n")),
            "{raw}"
        );
        assert!(
            raw.contains("List-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n"),
            "{raw}"
        );
    }

    #[test]
    fn plain_outbound_has_no_extra_headers_and_sanitizes_crlf() {
        let s = settings();
        let event_pid = Uuid::new_v4();
        let email = EventNotificationMailer::build_attendee_application_received(
            &s,
            &AttendeeApplicationReceivedMail {
                to: "lan@example.test",
                recipient_name: "Lan",
                email_pid: Uuid::new_v4(),
                event_pid,
                event_title: "Rust Night",
                starts_at: starts(),
                ends_at: ends(),
                timezone: "Asia/Ho_Chi_Minh",
                location_type: "hybrid",
                venue_name: Some("Hall A"),
                venue_address: Some("100 Le Loi"),
            },
        )
        .expect("email");
        let plain = OutboundEmail::plain(email);
        assert!(plain.extra_headers.is_empty());

        let dirty = ExtraMailHeaders {
            list_unsubscribe: Some(
                "<https://app.example.test/ok>\r\nBcc: evil@example.test".into(),
            ),
            list_unsubscribe_post: Some("List-Unsubscribe=One-Click\nX-Evil: 1".into()),
        };
        let msg = build_lettre_message(&plain.email, &dirty).expect("sanitized");
        let raw = String::from_utf8(msg.formatted()).expect("utf8");
        assert!(!raw.contains("\r\nBcc: evil@example.test"), "{raw}");
        assert!(!raw.contains("\nX-Evil: 1"), "{raw}");
    }

    #[test]
    fn event_announcement_escapes_html_omits_online_url_and_links_tab() {
        let s = settings();
        let email_pid = Uuid::new_v4();
        let event_pid = Uuid::new_v4();
        let starts_at = chrono::Utc
            .with_ymd_and_hms(2026, 12, 14, 12, 0, 0)
            .unwrap()
            .fixed_offset();
        let ends_at = chrono::Utc
            .with_ymd_and_hms(2026, 12, 14, 15, 0, 0)
            .unwrap()
            .fixed_offset();
        let mail = EventNotificationMailer::build_event_announcement(
            &s,
            &EventAnnouncementMail {
                to: "lan@example.test",
                recipient_name: "Lan <script>",
                email_pid,
                event_pid,
                event_title: "Rust & AI <b>Night</b>",
                starts_at,
                ends_at,
                timezone: "Asia/Ho_Chi_Minh",
                location_type: "hybrid",
                venue_name: Some("Hall <A>"),
                venue_address: Some("123 Street"),
                audience: AnnouncementAudience::AllConfirmed,
                announcement_subject: "Lịch <check-in> mới",
                body_markdown: "Dòng 1 <script>alert(1)</script>\n\nDòng 2 **in đậm**",
            },
        )
        .unwrap();

        assert!(mail.subject.contains("Lịch <check-in> mới"));
        assert!(!mail.html.contains("<script>"), "{}", mail.html);
        assert!(mail.html.contains("&lt;script&gt;"), "{}", mail.html);
        assert!(!mail.html.contains("style="), "{}", mail.html);
        assert!(!mail.html.contains("online_url"), "{}", mail.html);
        assert!(!mail.text.contains("online_url"), "{}", mail.text);
        let tab_url = format!("https://app.example.test/events/{event_pid}?tab=announcements");
        assert!(mail.text.contains(&tab_url), "{}", mail.text);
        assert!(mail.html.contains(&tab_url), "{}", mail.html);
        let base = "https://www.google.com/maps/search/?api=1";
        let query = "Hall%20%3CA%3E%2C%20123%20Street";
        let href = format!("href=\"{base}&amp;query={query}\"");
        let map_line = format!("Map: {base}&query={query}");
        assert!(mail.html.contains(&href), "{}", mail.html);
        assert!(
            mail.text.lines().any(|line| line == map_line),
            "{}",
            mail.text
        );
    }

    #[test]
    fn approval_qr_mime_structure_embeds_inline_png_and_redacts_debug() {
        let s = settings();
        let event_pid = Uuid::new_v4();
        let email_pid = Uuid::new_v4();
        let code = "ABCDEF0123456789ABCD";
        let (ticket_id_display, png) =
            crate::services::ticket_qr::render_ticket_qr_png_from_code(code).expect("qr");
        let cid = crate::services::ticket_qr::make_qr_content_id(email_pid, &s.mail.domain);
        let w = png.width_px.to_string();
        let h = png.height_px.to_string();
        let expected_bytes = png.png_bytes().to_vec();

        let outbound = EventNotificationMailer::build_attendee_application_reviewed_outbound(
            &s,
            &AttendeeApplicationReviewedMail {
                qr: Some(ApprovalQrDisplay::InlineCid {
                    ticket_id_display: &ticket_id_display,
                    content_id: &cid,
                    width_px: &w,
                    height_px: &h,
                }),
                email_pid,
                ..reviewed(event_pid, "Rust Night", ApplicationDecision::Approved)
            },
            Some(RenderedApprovalQr {
                content_id: cid.clone(),
                ticket_id_display: ticket_id_display.clone(),
                png,
            }),
        )
        .expect("outbound");

        assert!(outbound.email.html.contains(&format!("src=\"cid:{cid}\"")));
        assert!(!outbound.email.html.contains("data:image/"));
        assert!(!outbound.email.html.contains("EH1:"));
        assert!(outbound.email.text.contains(&ticket_id_display));

        // Redacted Debug never dumps HTML/text or PNG bytes or ticket code.
        let dbg = format!("{outbound:?}");
        assert!(!dbg.contains(&ticket_id_display), "{dbg}");
        assert!(!dbg.contains(code), "{dbg}");
        assert!(dbg.contains("byte_len"), "{dbg}");

        let msg = build_lettre_outbound_message(&outbound).expect("lettre MIME build");
        let raw_bytes = msg.formatted();
        let parsed = mailparse::parse_mail(&raw_bytes).expect("parse MIME");
        assert_eq!(parsed.ctype.mimetype, "multipart/alternative");
        assert_eq!(parsed.subparts.len(), 2);
        assert_eq!(parsed.subparts[0].ctype.mimetype, "text/plain");
        assert_eq!(parsed.subparts[1].ctype.mimetype, "multipart/related");
        assert_eq!(parsed.subparts[1].subparts.len(), 2);
        let html_part = &parsed.subparts[1].subparts[0];
        let img_part = &parsed.subparts[1].subparts[1];
        assert_eq!(html_part.ctype.mimetype, "text/html");
        assert_eq!(img_part.ctype.mimetype, "image/png");
        let disp = img_part.get_content_disposition();
        assert_eq!(disp.disposition, mailparse::DispositionType::Inline);
        let cid_hdr = img_part
            .headers
            .iter()
            .find(|hdr| hdr.get_key().eq_ignore_ascii_case("Content-ID"))
            .map(|hdr| hdr.get_value())
            .expect("Content-ID header");
        assert_eq!(cid_hdr, format!("<{cid}>"));
        assert_eq!(img_part.get_body_raw().expect("png body"), expected_bytes);
    }

    #[test]
    fn rejected_approval_emails_never_accept_qr_or_inline_resources() {
        let s = settings();
        let event_pid = Uuid::new_v4();
        let email_pid = Uuid::new_v4();
        let (ticket_id_display, png) =
            crate::services::ticket_qr::render_ticket_qr_png_from_code("ABCDEF0123456789ABCD")
                .unwrap();
        let cid = crate::services::ticket_qr::make_qr_content_id(email_pid, &s.mail.domain);
        let w = png.width_px.to_string();
        let h = png.height_px.to_string();

        let err = EventNotificationMailer::build_attendee_application_reviewed(
            &s,
            &AttendeeApplicationReviewedMail {
                qr: Some(ApprovalQrDisplay::InlineCid {
                    ticket_id_display: &ticket_id_display,
                    content_id: &cid,
                    width_px: &w,
                    height_px: &h,
                }),
                email_pid,
                ..reviewed(event_pid, "Rust Night", ApplicationDecision::Rejected)
            },
        )
        .unwrap_err();
        assert!(err.to_string().contains("non-approved"));

        let err2 = EventNotificationMailer::build_speaker_submission_reviewed_outbound(
            &s,
            &SpeakerSubmissionReviewedMail {
                to: "lan@example.test",
                recipient_name: "Lan",
                email_pid,
                event_pid,
                event_title: "Rust Night",
                topic_title: "Async",
                decision: SpeakerReviewDecision::Rejected,
                review_note: None,
                after_approval: false,
                attendee_application_cancelled: false,
                materials_closes_at: None,
                timezone: "Asia/Ho_Chi_Minh",
                submission_pid: Uuid::new_v4(),
                qr: None,
            },
            Some(RenderedApprovalQr {
                content_id: cid,
                ticket_id_display,
                png,
            }),
        )
        .unwrap_err();
        assert!(err2.to_string().contains("non-approved"));
    }

    #[test]
    fn post_event_followup_outbound_includes_unsubscribe_headers_and_role_specific_links() {
        let s = settings();
        let user_pid = Uuid::new_v4();
        let email_pid = Uuid::new_v4();
        let event_pid = Uuid::new_v4();
        let att_part_pid = Uuid::new_v4();
        let spk_part_pid = Uuid::new_v4();
        let sub_pid = Uuid::new_v4();
        let starts_at = chrono::Utc
            .with_ymd_and_hms(2026, 6, 10, 2, 0, 0)
            .unwrap()
            .fixed_offset();
        let ends_at = chrono::Utc
            .with_ymd_and_hms(2026, 6, 10, 5, 0, 0)
            .unwrap()
            .fixed_offset();
        let closes_at = ends_at + chrono::Duration::days(30);

        // Dual role: checked-in attendee + accepted co-speaker, materials & recap available.
        let dual = EventNotificationMailer::build_post_event_followup_outbound(
            &s,
            &PostEventFollowupMail {
                to: "lan@example.test",
                recipient_name: "Lan",
                user_pid,
                email_pid,
                event_pid,
                event_title: "FCAJ Da Nang Summit <2026>",
                starts_at,
                ends_at,
                timezone: "Asia/Ho_Chi_Minh",
                location_type: "hybrid",
                venue_name: Some("Hall A"),
                venue_address: Some("100 Le Loi"),
                attendee_checked_in: true,
                attendee_participation_pid: Some(att_part_pid),
                speaker_participation_pid: Some(spk_part_pid),
                primary_submission_pid: None,
                has_event_recap: true,
                has_event_recording: true,
                shared_slides_count: 2,
                session_recordings_count: 1,
                session_repos_count: 1,
                has_personal_recap: true,
                feedback_closes_at: closes_at,
                feedback_window_open: true,
                sponsors: Vec::new(),
            },
        )
        .expect("build dual-role followup");

        let unsub_hdr = dual
            .extra_headers
            .list_unsubscribe
            .as_deref()
            .expect("RFC 8058 List-Unsubscribe header");
        assert_eq!(
            dual.extra_headers.list_unsubscribe_post.as_deref(),
            Some("List-Unsubscribe=One-Click")
        );
        let token = unsub_hdr
            .split("token=")
            .nth(1)
            .and_then(|rest| rest.strip_suffix('>'))
            .expect("unsubscribe token query param");
        let (verified_user_pid, verified_type) = crate::services::unsubscribe_tokens::verify(
            s.notifications.unsubscribe_token_secret.expose(),
            token,
        )
        .expect("unsubscribe token must verify");
        assert_eq!(verified_user_pid, user_pid);
        assert_eq!(verified_type, "post_event_followup");

        let dual_text = &dual.email.text;
        let dual_html = &dual.email.html;
        assert!(dual_text.contains(&format!("/events/{event_pid}#materials")));
        assert!(dual_text.contains(&format!("/events/{event_pid}#feedback")));
        assert!(dual_text.contains(&format!("/me/participations/{att_part_pid}/certificate")));
        assert!(dual_text.contains(&format!("/me/participations/{spk_part_pid}/certificate")));
        assert!(dual_text.contains(&format!("/events/{event_pid}#personal-recap")));
        assert!(dual_html.contains("FCAJ Da Nang Organizing Team"));
        assert!(!dual_html.contains("<script"));
        assert!(!dual_html.contains("https://meet.example.test"));
        assert!(!dual_text.contains("X-Amz-Signature"));

        // Speaker-only after feedback deadline, no materials/recap yet.
        let speaker_only = EventNotificationMailer::build_post_event_followup_outbound(
            &s,
            &PostEventFollowupMail {
                to: "speaker@example.test",
                recipient_name: "Minh",
                user_pid,
                email_pid,
                event_pid,
                event_title: "Rust Async Workshop",
                starts_at,
                ends_at,
                timezone: "Asia/Ho_Chi_Minh",
                location_type: "online",
                venue_name: None,
                venue_address: None,
                attendee_checked_in: false,
                attendee_participation_pid: None,
                speaker_participation_pid: Some(spk_part_pid),
                primary_submission_pid: Some(sub_pid),
                has_event_recap: false,
                has_event_recording: false,
                shared_slides_count: 0,
                session_recordings_count: 0,
                session_repos_count: 0,
                has_personal_recap: false,
                feedback_closes_at: closes_at,
                feedback_window_open: false,
                sponsors: Vec::new(),
            },
        )
        .expect("build speaker-only followup");

        assert!(speaker_only
            .email
            .text
            .contains(&format!("/me/submissions/{sub_pid}")));
        assert!(speaker_only
            .email
            .text
            .contains(&format!("/me/participations/{spk_part_pid}/certificate")));
        assert!(speaker_only.email.text.contains("have not been posted yet"));
        assert!(speaker_only
            .email
            .text
            .contains("Generate your Personal Recap"));
    }

    #[test]
    fn event_reminder_24h_includes_lab_checklist_only_when_items_exist() {
        let s = settings();
        let email_pid = Uuid::new_v4();
        let event_pid = Uuid::new_v4();

        let with_lab = EventNotificationMailer::build_event_reminder_24h(
            &s,
            &EventReminderMail {
                to: "att@example.test",
                recipient_name: "An",
                email_pid,
                event_pid,
                event_title: "AWS Serverless Lab",
                starts_at: starts(),
                ends_at: ends(),
                timezone: "Asia/Ho_Chi_Minh",
                location_type: "in_person",
                venue_name: Some("Room 101"),
                venue_address: Some("100 Le Loi"),
                reconfirmation_pending: false,
                reconfirmation_confirmed: false,
                reconfirmation_confirm_url: None,
                reconfirmation_release_url: None,
                auto_release_deadline_at: None,
                lab_checklist: Some(crate::models::lab_checklists::ReminderChecklistCounts {
                    total_items: 4,
                    required_items: 3,
                    completed_items: 1,
                    completed_required_items: 1,
                }),
            },
        )
        .expect("build reminder with lab checklist");

        let expected_url = format!("/me/events/{event_pid}#lab-checklist");
        assert!(with_lab.html.contains("1 of 3"));
        assert!(with_lab.text.contains("1 of 3"));
        assert!(with_lab.html.contains(&expected_url));
        assert!(with_lab.text.contains(&expected_url));

        let without_lab = EventNotificationMailer::build_event_reminder_24h(
            &s,
            &EventReminderMail {
                to: "att@example.test",
                recipient_name: "An",
                email_pid,
                event_pid,
                event_title: "Community Fireside",
                starts_at: starts(),
                ends_at: ends(),
                timezone: "Asia/Ho_Chi_Minh",
                location_type: "in_person",
                venue_name: Some("Room 101"),
                venue_address: Some("100 Le Loi"),
                reconfirmation_pending: false,
                reconfirmation_confirmed: false,
                reconfirmation_confirm_url: None,
                reconfirmation_release_url: None,
                auto_release_deadline_at: None,
                lab_checklist: None,
            },
        )
        .expect("build reminder without lab checklist");

        assert!(!without_lab.html.contains("#lab-checklist"));
        assert!(!without_lab.text.contains("#lab-checklist"));
    }

    #[test]
    fn post_event_followup_renders_and_escapes_sponsors_only_when_present() {
        let s = settings();
        let email_pid = Uuid::new_v4();
        let event_pid = Uuid::new_v4();
        let user_pid = Uuid::new_v4();
        let ends_at = ends();
        let closes_at = ends_at + chrono::Duration::days(30);

        let with_sponsors = EventNotificationMailer::build_post_event_followup_outbound(
            &s,
            &PostEventFollowupMail {
                to: "lan@example.test",
                recipient_name: "Lan",
                user_pid,
                email_pid,
                event_pid,
                event_title: "Summit 2026",
                starts_at: starts(),
                ends_at,
                timezone: "Asia/Ho_Chi_Minh",
                location_type: "in_person",
                venue_name: Some("Hall A"),
                venue_address: Some("100 Le Loi"),
                attendee_checked_in: true,
                attendee_participation_pid: Some(Uuid::new_v4()),
                speaker_participation_pid: None,
                primary_submission_pid: None,
                has_event_recap: true,
                has_event_recording: false,
                shared_slides_count: 1,
                session_recordings_count: 0,
                session_repos_count: 0,
                has_personal_recap: false,
                feedback_closes_at: closes_at,
                feedback_window_open: true,
                sponsors: vec![PostEventFollowupSponsor {
                    name: "Cloud <Acme> & Co",
                    tier_label: "Platinum",
                    custom_note: Some("Provided lunch & badges <script>"),
                    website_url: Some("https://acme.example.test"),
                    promo_url: Some("https://acme.example.test/careers"),
                    promo_label: Some("We're hiring"),
                }],
            },
        )
        .expect("build followup with sponsors");

        assert!(with_sponsors
            .email
            .html
            .contains("Thank you to our event sponsors"));
        assert!(with_sponsors
            .email
            .html
            .contains("Cloud &lt;Acme&gt; &amp; Co"));
        assert!(!with_sponsors.email.html.contains("<script>"));
        assert!(with_sponsors
            .email
            .html
            .contains("https://acme.example.test/careers"));
        assert!(with_sponsors
            .email
            .text
            .contains("Cloud <Acme> & Co (Platinum)"));

        let without_sponsors = EventNotificationMailer::build_post_event_followup_outbound(
            &s,
            &PostEventFollowupMail {
                to: "lan@example.test",
                recipient_name: "Lan",
                user_pid,
                email_pid,
                event_pid,
                event_title: "Summit 2026",
                starts_at: starts(),
                ends_at,
                timezone: "Asia/Ho_Chi_Minh",
                location_type: "in_person",
                venue_name: Some("Hall A"),
                venue_address: Some("100 Le Loi"),
                attendee_checked_in: true,
                attendee_participation_pid: Some(Uuid::new_v4()),
                speaker_participation_pid: None,
                primary_submission_pid: None,
                has_event_recap: false,
                has_event_recording: false,
                shared_slides_count: 0,
                session_recordings_count: 0,
                session_repos_count: 0,
                has_personal_recap: false,
                feedback_closes_at: closes_at,
                feedback_window_open: true,
                sponsors: Vec::new(),
            },
        )
        .expect("build followup without sponsors");

        assert!(!without_sponsors
            .email
            .html
            .contains("Thank you to our event sponsors"));
        assert!(!without_sponsors
            .email
            .text
            .contains("Thank you to our event sponsors"));
    }

    #[test]
    fn volunteer_mails_escape_html_and_respect_unsubscribe_headers() {
        let s = settings();
        let email_pid = Uuid::new_v4();
        let event_pid = Uuid::new_v4();
        let user_pid = Uuid::new_v4();

        let received = EventNotificationMailer::build_volunteer_application_received(
            &s,
            &VolunteerApplicationReceivedMail {
                to: "vol@example.test",
                recipient_name: "An <Volunteer>",
                email_pid,
                event_pid,
                event_title: "AWS Community Day <2026> & Summit",
                starts_at: starts(),
                ends_at: ends(),
                timezone: "Asia/Ho_Chi_Minh",
                location_type: "in_person",
                venue_name: Some("Main Hall"),
                venue_address: Some("100 Le Loi"),
                role_title: "Registration <Lead> & Check-In",
            },
        )
        .expect("build volunteer_application_received");
        assert!(received.html.contains("An &lt;Volunteer&gt;"));
        assert!(received
            .html
            .contains("Registration &lt;Lead&gt; &amp; Check-In"));
        assert!(!received.html.contains("<Volunteer>"));
        assert!(received.text.contains(&format!("/me/events/{event_pid}")));

        let reviewed = EventNotificationMailer::build_volunteer_assignment_reviewed(
            &s,
            &VolunteerAssignmentReviewedMail {
                to: "vol@example.test",
                recipient_name: "An",
                email_pid,
                event_pid,
                event_title: "AWS Community Day",
                starts_at: starts(),
                ends_at: ends(),
                timezone: "Asia/Ho_Chi_Minh",
                location_type: "in_person",
                venue_name: Some("Main Hall"),
                venue_address: Some("100 Le Loi"),
                role_title: "Stage Coordinator",
                decision:
                    crate::models::event_volunteer_assignments::VolunteerReviewDecision::Approve,
                briefing_note: Some("Arrive 30m early & check <script>alert(1)</script>"),
            },
        )
        .expect("build volunteer_assignment_reviewed");
        assert!(reviewed
            .html
            .contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
        assert!(!reviewed.html.contains("<script>alert(1)</script>"));
        assert!(reviewed.text.contains("Stage Coordinator"));

        let completed = EventNotificationMailer::build_volunteer_assignment_completed_outbound(
            &s,
            &VolunteerAssignmentCompletedMail {
                to: "vol@example.test",
                recipient_name: "An",
                user_pid,
                email_pid,
                event_title: "AWS Community Day",
                role_title: "Stage & <Mic> Runner",
            },
        )
        .expect("build volunteer_assignment_completed");
        assert!(completed
            .email
            .html
            .contains("Stage &amp; &lt;Mic&gt; Runner"));
        let unsub_completed = completed
            .extra_headers
            .list_unsubscribe
            .as_deref()
            .expect("completed email List-Unsubscribe");
        assert_eq!(
            completed.extra_headers.list_unsubscribe_post.as_deref(),
            Some("List-Unsubscribe=One-Click")
        );
        let tok_c = unsub_completed
            .split("token=")
            .nth(1)
            .and_then(|r| r.strip_suffix('>'))
            .expect("token param");
        let (uid_c, type_c) = crate::services::unsubscribe_tokens::verify(
            s.notifications.unsubscribe_token_secret.expose(),
            tok_c,
        )
        .expect("verify completed unsubscribe token");
        assert_eq!(uid_c, user_pid);
        assert_eq!(type_c, "volunteer_updates");

        let reminder = EventNotificationMailer::build_volunteer_reminder_outbound(
            &s,
            &VolunteerReminderMail {
                to: "vol@example.test",
                recipient_name: "An",
                user_pid,
                email_pid,
                event_pid,
                event_title: "AWS Community Day",
                starts_at: starts(),
                ends_at: ends(),
                timezone: "Asia/Ho_Chi_Minh",
                location_type: "in_person",
                venue_name: Some("Main Hall"),
                venue_address: Some("100 Le Loi"),
                role_title: "Stage Coordinator",
                briefing_note: Some("Gate <B> check-in"),
            },
        )
        .expect("build volunteer_reminder");
        assert!(reminder.email.html.contains("Gate &lt;B&gt; check-in"));
        let unsub_rem = reminder
            .extra_headers
            .list_unsubscribe
            .as_deref()
            .expect("reminder List-Unsubscribe");
        assert!(unsub_rem.contains("token="));
    }

    #[test]
    fn topic_request_status_changed_renders_escaped_and_sets_unsubscribe_headers() {
        let s = settings();
        let user_pid = Uuid::new_v4();
        let email_pid = Uuid::new_v4();
        let topic_pid = Uuid::new_v4();
        let event_pid = Uuid::new_v4();

        let with_event = EventNotificationMailer::build_topic_request_status_changed_outbound(
            &s,
            &TopicRequestStatusChangedMail {
                to: "topic@example.test",
                recipient_name: "Linh <script>",
                user_pid,
                email_pid,
                topic_pid,
                topic_title: "Bedrock Agents & Eval",
                status: "accepted_for_cfp",
                event_pid: Some(event_pid),
                event_title: Some("GenAI Meetup <Q4>"),
                moderation_note: Some("Great fit for <track 2>"),
            },
        )
        .expect("build topic update mail with linked event");

        assert!(with_event
            .email
            .subject
            .contains("Bedrock Agents & Eval (Accepted for CFP)"));
        assert!(with_event.email.html.contains("Linh &lt;script&gt;"));
        assert!(with_event.email.html.contains("GenAI Meetup &lt;Q4&gt;"));
        assert!(with_event
            .email
            .html
            .contains("Great fit for &lt;track 2&gt;"));
        assert!(!with_event.email.html.contains("<script>"));
        assert!(with_event.email.text.contains(&format!(
            "/events/{event_pid}/apply?topic_request_id={topic_pid}"
        )));
        assert!(with_event
            .extra_headers
            .list_unsubscribe
            .as_deref()
            .is_some_and(
                |v| v.contains("/api/v1/notification-preferences/unsubscribe-one-click?token=")
            ));
        assert_eq!(
            with_event.extra_headers.list_unsubscribe_post.as_deref(),
            Some("List-Unsubscribe=One-Click")
        );

        let without_event = EventNotificationMailer::build_topic_request_status_changed_outbound(
            &s,
            &TopicRequestStatusChangedMail {
                to: "topic@example.test",
                recipient_name: "Linh",
                user_pid,
                email_pid,
                topic_pid,
                topic_title: "Bedrock Agents & Eval",
                status: "scheduled",
                event_pid: None,
                event_title: None,
                moderation_note: None,
            },
        )
        .expect("build topic update mail without linked event");

        assert!(without_event
            .email
            .subject
            .contains("(Scheduled for an Event)"));
        assert!(without_event
            .email
            .text
            .contains(&format!("/topic-bank/{topic_pid}")));
        assert!(!without_event.email.html.contains("Linked event:"));
        assert!(!without_event.email.html.contains("Organizer note:"));
    }
}
