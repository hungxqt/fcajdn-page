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

use std::sync::{Arc, Mutex};

use chrono::DateTime;
use include_dir::{include_dir, Dir};
use lettre::{
    message::{
        header::{self, HeaderName, HeaderValue},
        MultiPart,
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
use tera::{Context, Tera};
use uuid::Uuid;

use crate::{
    errors::AppError,
    models::{
        email_notifications::{ApplicationDecision, SpeakerReviewDecision},
        event_announcements::AnnouncementAudience,
    },
    services::unsubscribe_tokens,
    settings::AppSettings,
};

const HEADER_LIST_UNSUBSCRIBE: HeaderName = HeaderName::new_from_ascii_str("List-Unsubscribe");
const HEADER_LIST_UNSUBSCRIBE_POST: HeaderName =
    HeaderName::new_from_ascii_str("List-Unsubscribe-Post");

static event_published: Dir<'_> =
    include_dir!("$CARGO_MANIFEST_DIR/src/mailers/event_notifications/event_published");
static attendee_application_received: Dir<'_> = include_dir!(
    "$CARGO_MANIFEST_DIR/src/mailers/event_notifications/attendee_application_received"
);
static attendee_application_reviewed: Dir<'_> = include_dir!(
    "$CARGO_MANIFEST_DIR/src/mailers/event_notifications/attendee_application_reviewed"
);
static waitlist_joined: Dir<'_> =
    include_dir!("$CARGO_MANIFEST_DIR/src/mailers/event_notifications/waitlist_joined");
static waitlist_promoted: Dir<'_> =
    include_dir!("$CARGO_MANIFEST_DIR/src/mailers/event_notifications/waitlist_promoted");
static speaker_fallback_unavailable: Dir<'_> = include_dir!(
    "$CARGO_MANIFEST_DIR/src/mailers/event_notifications/speaker_fallback_unavailable"
);
static speaker_submission_received: Dir<'_> =
    include_dir!("$CARGO_MANIFEST_DIR/src/mailers/event_notifications/speaker_submission_received");
static speaker_submission_reviewed: Dir<'_> =
    include_dir!("$CARGO_MANIFEST_DIR/src/mailers/event_notifications/speaker_submission_reviewed");
static speaker_submission_revoked: Dir<'_> =
    include_dir!("$CARGO_MANIFEST_DIR/src/mailers/event_notifications/speaker_submission_revoked");
static speaker_submission_revision_requested: Dir<'_> = include_dir!(
    "$CARGO_MANIFEST_DIR/src/mailers/event_notifications/speaker_submission_revision_requested"
);
static event_cancelled: Dir<'_> =
    include_dir!("$CARGO_MANIFEST_DIR/src/mailers/event_notifications/event_cancelled");
static event_schedule_changed: Dir<'_> =
    include_dir!("$CARGO_MANIFEST_DIR/src/mailers/event_notifications/event_schedule_changed");
static event_reminder_24h: Dir<'_> =
    include_dir!("$CARGO_MANIFEST_DIR/src/mailers/event_notifications/event_reminder_24h");
static extra_slot_allocated: Dir<'_> =
    include_dir!("$CARGO_MANIFEST_DIR/src/mailers/event_notifications/extra_slot_allocated");
static admin_stalled_pending_alert: Dir<'_> =
    include_dir!("$CARGO_MANIFEST_DIR/src/mailers/event_notifications/admin_stalled_pending_alert");
static event_announcement: Dir<'_> =
    include_dir!("$CARGO_MANIFEST_DIR/src/mailers/event_notifications/event_announcement");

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

/// Rendered email plus optional RFC 8058 extra transport headers.
#[derive(Debug, Clone)]
pub struct OutboundEmail {
    pub email: Email,
    pub extra_headers: ExtraMailHeaders,
}

impl OutboundEmail {
    /// Wrap a transactional or operational email with no RFC 8058 extra headers.
    #[must_use]
    pub fn plain(email: Email) -> Self {
        Self {
            email,
            extra_headers: ExtraMailHeaders::default(),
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
}

/// Transactional "application received" email (design 10.15, FR-NOTI-10).
/// Never includes `reason`, `online_url`, or unsubscribe links.
#[derive(Debug)]
pub struct AttendeeApplicationReceivedMail<'a> {
    pub to: &'a str,
    pub recipient_name: &'a str,
    pub email_pid: Uuid,
    pub event_title: &'a str,
    /// `attendee_applications.source_type = 'speaker_fallback'` (v1.7): adds one sentence saying
    /// the application came from the fallback choice of a rejected speaker submission.
    pub fallback_source: bool,
}

/// Transactional "joined the waiting list" email (design 10.18, FR-NOTI-13).
/// Never includes `reason`, `online_url`, a rank, or unsubscribe links.
#[derive(Debug)]
pub struct WaitlistJoinedMail<'a> {
    pub to: &'a str,
    pub recipient_name: &'a str,
    pub email_pid: Uuid,
    pub event_title: &'a str,
    /// The application came from the fallback choice of a speaker submission.
    pub fallback_source: bool,
}

/// Transactional "promoted to pending" email (design 10.18). The mail says the application is
/// awaiting Admin review, is not a seat and reserves nothing (D17). Never includes `reason`,
/// `review_note`, an override reason, `online_url`, or unsubscribe links.
#[derive(Debug)]
pub struct WaitlistPromotedMail<'a> {
    pub to: &'a str,
    pub recipient_name: &'a str,
    pub email_pid: Uuid,
    pub event_title: &'a str,
}

/// Transactional "speaker fallback unavailable" email (design 10.18). Never includes
/// `attendee_reason`, `online_url`, or unsubscribe links.
#[derive(Debug)]
pub struct SpeakerFallbackUnavailableMail<'a> {
    pub to: &'a str,
    pub recipient_name: &'a str,
    pub email_pid: Uuid,
    pub event_title: &'a str,
    /// `speaker_submission_fallbacks.outcome_reason` of an `unavailable` row.
    pub outcome_reason: &'a str,
    /// `speaker_submissions.pid`, for the link to the submission page.
    pub submission_pid: Uuid,
}

/// The Vietnamese reason shown for a fallback `outcome_reason` of an `unavailable` row.
#[must_use]
pub fn fallback_outcome_label(outcome_reason: &str) -> &'static str {
    match outcome_reason {
        "event_started" => "sự kiện đã bắt đầu",
        "event_cancelled" => "sự kiện đã bị hủy",
        "event_completed" => "sự kiện đã kết thúc",
        "applicant_not_active" => "tài khoản của bạn hiện không ở trạng thái hoạt động",
        "application_limit_reached" => "bạn đã đạt giới hạn số đơn đăng ký tham dự cho sự kiện này",
        "active_conflict" => "bạn đã có một đăng ký tham dự đang hoạt động cho sự kiện này",
        _ => "điều kiện đăng ký tham dự không còn được đáp ứng",
    }
}

/// Transactional "application reviewed" email (design 10.15, FR-NOTI-11).
/// Never includes `reason`, `review_note`, `online_url`, or unsubscribe links.
#[derive(Debug)]
pub struct AttendeeApplicationReviewedMail<'a> {
    pub to: &'a str,
    pub recipient_name: &'a str,
    pub email_pid: Uuid,
    pub event_title: &'a str,
    pub decision: ApplicationDecision,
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
/// Never includes `review_note`, `notes_to_admin`, `online_url`, or unsubscribe links.
#[derive(Debug)]
pub struct SpeakerSubmissionReviewedMail<'a> {
    pub to: &'a str,
    pub recipient_name: &'a str,
    pub email_pid: Uuid,
    pub event_title: &'a str,
    pub topic_title: &'a str,
    pub decision: SpeakerReviewDecision,
    pub materials_closes_at: Option<DateTimeWithTimeZone>,
    pub timezone: &'a str,
    pub submission_pid: Uuid,
}

/// Transactional "speaker submission revoked" email (Wave 2 Finding 10, `API-98`).
/// Never includes `review_note`, `notes_to_admin`, `online_url`, or unsubscribe links.
#[derive(Debug)]
pub struct SpeakerSubmissionRevokedMail<'a> {
    pub to: &'a str,
    pub recipient_name: &'a str,
    pub email_pid: Uuid,
    pub event_title: &'a str,
    pub topic_title: &'a str,
    pub submission_pid: Uuid,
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

/// Transactional 24-hour pre-event reminder email (Wave 1 Feature 3).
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
}

/// Transactional targeted extra-slot allocation email (v1.10 `10.20.2`).
/// States clearly that the application is awaiting final Admin review (`pending`), NOT a confirmed
/// seat or ticket. Never includes `grant_reason`, `fifo_override_reason`, `reason`, `online_url`,
/// or unsubscribe links.
#[derive(Debug)]
pub struct ExtraSlotAllocatedMail<'a> {
    pub to: &'a str,
    pub recipient_name: &'a str,
    pub email_pid: Uuid,
    pub event_title: &'a str,
}

/// Operational admin alert for stalled pending applications (v1.10 `10.20.2`).
/// Zero applicant PII: carries only aggregate counts, event title/start time, and queue URL.
#[derive(Debug)]
pub struct AdminStalledPendingAlertMail<'a> {
    pub to: &'a str,
    pub recipient_name: &'a str,
    pub email_pid: Uuid,
    pub event_pid: Uuid,
    pub event_title: &'a str,
    pub starts_at: DateTimeWithTimeZone,
    pub timezone: &'a str,
    pub stalled_pending_count: i64,
    pub oldest_pending_hours: i64,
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

/// `starts_at` in the event's own timezone: `14/12/2026 19:00 Asia/Ho_Chi_Minh`.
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
    Ok(format!(
        "{} {timezone}",
        starts_at.with_timezone(&tz).format("%d/%m/%Y %H:%M")
    ))
}

fn location_label(location_type: &str) -> &'static str {
    match location_type {
        "online" => "Trực tuyến",
        "hybrid" => "Kết hợp (trực tiếp và trực tuyến)",
        _ => "Trực tiếp",
    }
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

    /// Deliver a prepared notification email, preserving RFC 8058 headers over SMTP.
    ///
    /// # Errors
    /// Propagates Loco mailer / `lettre` address, message build, or SMTP transport errors.
    pub async fn deliver_outbound(
        ctx: &AppContext,
        outbound: &OutboundEmail,
    ) -> loco_rs::Result<()> {
        if outbound.extra_headers.is_empty() {
            return Self::deliver_now(ctx, &outbound.email).await;
        }
        if ctx.mailer.is_none() {
            return Self::deliver_now(ctx, &outbound.email).await;
        }
        let msg = build_lettre_message(&outbound.email, &outbound.extra_headers)?;
        if let Some(smtp_cfg) = active_smtp_config(ctx) {
            let transport = cached_smtp_transport(ctx, smtp_cfg)?;
            transport.send(msg).await?;
            return Ok(());
        }
        // Loco 1.3.1 keeps `EmailTransport` inside a private module, so stub deliveries go through
        // `Mailer::deliver_now` after validating `build_lettre_message` with RFC 8058 headers.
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
        context.insert("recipient_name", input.recipient_name);
        context.insert("event", &json!({ "title": input.event_title }));
        context.insert("fallback_source", &input.fallback_source);
        context.insert("registration_url", &format!("{frontend}/me/participations"));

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
    /// `AppError::Internal` when a template fails to render.
    pub fn build_attendee_application_reviewed(
        settings: &AppSettings,
        input: &AttendeeApplicationReviewedMail<'_>,
    ) -> Result<Email, AppError> {
        let frontend = settings.frontend_url.trim_end_matches('/');
        let mut context = Context::new();
        context.insert("recipient_name", input.recipient_name);
        context.insert("event", &json!({ "title": input.event_title }));
        context.insert("status_label", input.decision.status_label());
        context.insert(
            "approved",
            &matches!(input.decision, ApplicationDecision::Approved),
        );
        context.insert("registration_url", &format!("{frontend}/me/participations"));

        render_from_dir(
            settings,
            &attendee_application_reviewed,
            &context,
            input.to,
            input.email_pid,
        )
    }

    /// Render the transactional `waitlist_joined` mail (design 10.18).
    ///
    /// # Errors
    /// `AppError::Internal` when a template fails to render.
    pub fn build_waitlist_joined(
        settings: &AppSettings,
        input: &WaitlistJoinedMail<'_>,
    ) -> Result<Email, AppError> {
        let frontend = settings.frontend_url.trim_end_matches('/');
        let mut context = Context::new();
        context.insert("recipient_name", input.recipient_name);
        context.insert("event", &json!({ "title": input.event_title }));
        context.insert("fallback_source", &input.fallback_source);
        context.insert("registration_url", &format!("{frontend}/me/participations"));

        render_from_dir(
            settings,
            &waitlist_joined,
            &context,
            input.to,
            input.email_pid,
        )
    }

    /// Render the transactional `waitlist_promoted` mail (design 10.18).
    ///
    /// # Errors
    /// `AppError::Internal` when a template fails to render.
    pub fn build_waitlist_promoted(
        settings: &AppSettings,
        input: &WaitlistPromotedMail<'_>,
    ) -> Result<Email, AppError> {
        let frontend = settings.frontend_url.trim_end_matches('/');
        let mut context = Context::new();
        context.insert("recipient_name", input.recipient_name);
        context.insert("event", &json!({ "title": input.event_title }));
        context.insert("registration_url", &format!("{frontend}/me/participations"));

        render_from_dir(
            settings,
            &waitlist_promoted,
            &context,
            input.to,
            input.email_pid,
        )
    }

    /// Render the transactional `speaker_fallback_unavailable` mail (design 10.18).
    ///
    /// # Errors
    /// `AppError::Internal` when a template fails to render.
    pub fn build_speaker_fallback_unavailable(
        settings: &AppSettings,
        input: &SpeakerFallbackUnavailableMail<'_>,
    ) -> Result<Email, AppError> {
        let frontend = settings.frontend_url.trim_end_matches('/');
        let mut context = Context::new();
        context.insert("recipient_name", input.recipient_name);
        context.insert("event", &json!({ "title": input.event_title }));
        context.insert(
            "outcome_label",
            fallback_outcome_label(input.outcome_reason),
        );
        context.insert(
            "submission_url",
            &format!("{frontend}/me/submissions/{}", input.submission_pid),
        );

        render_from_dir(
            settings,
            &speaker_fallback_unavailable,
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
    /// `AppError::Internal` when the timezone is unknown or a template fails to render.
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
        context.insert("recipient_name", input.recipient_name);
        context.insert("event", &json!({ "title": input.event_title }));
        context.insert("topic_title", input.topic_title);
        context.insert("approved", &approved);
        context.insert("status_label", input.decision.status_label());
        context.insert("materials_closes_at_local", &materials_closes_at_local);
        context.insert(
            "submission_url",
            &format!("{frontend}/me/submissions/{}", input.submission_pid),
        );

        render_from_dir(
            settings,
            &speaker_submission_reviewed,
            &context,
            input.to,
            input.email_pid,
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
        let mut context = Context::new();
        context.insert("recipient_name", input.recipient_name);
        context.insert("event", &json!({ "title": input.event_title }));
        context.insert("topic_title", input.topic_title);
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
        context.insert("recipient_name", input.recipient_name);
        context.insert(
            "event",
            &json!({
                "title": input.event_title,
                "starts_at_local": format_starts_at_local(input.starts_at, input.timezone)?,
                "ends_at_local": format_starts_at_local(input.ends_at, input.timezone)?,
                "location_type": input.location_type,
                "location_label": location_label(input.location_type),
                "venue_name": input.venue_name,
                "venue_address": input.venue_address,
            }),
        );
        context.insert(
            "event_url",
            &format!("{frontend}/events/{}", input.event_pid),
        );
        context.insert(
            "participations_url",
            &format!("{frontend}/me/participations"),
        );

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
        context.insert("recipient_name", input.recipient_name);
        context.insert(
            "event",
            &json!({
                "title": input.event_title,
                "starts_at_local": format_starts_at_local(input.starts_at, input.timezone)?,
                "ends_at_local": format_starts_at_local(input.ends_at, input.timezone)?,
                "location_type": input.location_type,
                "location_label": location_label(input.location_type),
                "venue_name": input.venue_name,
                "venue_address": input.venue_address,
            }),
        );
        context.insert(
            "event_url",
            &format!("{frontend}/events/{}", input.event_pid),
        );
        context.insert(
            "participations_url",
            &format!("{frontend}/me/participations"),
        );

        render_from_dir(
            settings,
            &event_reminder_24h,
            &context,
            input.to,
            input.email_pid,
        )
    }

    /// Render the transactional `extra_slot_allocated` mail (v1.10 `10.20.2`).
    ///
    /// # Errors
    /// `AppError::Internal` when a template fails to render.
    pub fn build_extra_slot_allocated(
        settings: &AppSettings,
        input: &ExtraSlotAllocatedMail<'_>,
    ) -> Result<Email, AppError> {
        let frontend = settings.frontend_url.trim_end_matches('/');
        let mut context = Context::new();
        context.insert("recipient_name", input.recipient_name);
        context.insert("event_title", input.event_title);
        context.insert("event", &json!({ "title": input.event_title }));
        context.insert("registration_url", &format!("{frontend}/me/participations"));

        render_from_dir(
            settings,
            &extra_slot_allocated,
            &context,
            input.to,
            input.email_pid,
        )
    }

    /// Render the operational `admin_stalled_pending_alert` mail (v1.10 `10.20.2`).
    ///
    /// # Errors
    /// `AppError::Internal` when the timezone is unknown or a template fails to render.
    pub fn build_admin_stalled_pending_alert(
        settings: &AppSettings,
        input: &AdminStalledPendingAlertMail<'_>,
    ) -> Result<Email, AppError> {
        let frontend = settings.frontend_url.trim_end_matches('/');
        let starts_at_local = format_starts_at_local(input.starts_at, input.timezone)?;
        let mut context = Context::new();
        context.insert("recipient_name", input.recipient_name);
        context.insert("event_title", input.event_title);
        context.insert("starts_at_local", &starts_at_local);
        context.insert(
            "event",
            &json!({
                "title": input.event_title,
                "starts_at_local": starts_at_local,
            }),
        );
        context.insert("stalled_pending_count", &input.stalled_pending_count);
        context.insert("oldest_pending_hours", &input.oldest_pending_hours);
        context.insert(
            "review_queue_url",
            &format!(
                "{frontend}/admin/registrations?event_id={}&status=pending&stalled=true",
                input.event_pid
            ),
        );

        render_from_dir(
            settings,
            &admin_stalled_pending_alert,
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
            &json!({
                "title": input.event_title,
                "starts_at_local": format_starts_at_local(input.starts_at, input.timezone)?,
                "ends_at_local": format_starts_at_local(input.ends_at, input.timezone)?,
                "location_type": input.location_type,
                "location_label": location_label(input.location_type),
                "venue_name": input.venue_name,
                "venue_address": input.venue_address,
            }),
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
}

fn render_from_dir(
    settings: &AppSettings,
    dir: &Dir<'_>,
    context: &Context,
    to: &str,
    email_pid: Uuid,
) -> Result<Email, AppError> {
    let tera = load_templates(dir)?;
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

fn sanitize_header_value(raw: &str) -> String {
    raw.chars()
        .filter(|&ch| !matches!(ch, '\r' | '\n' | '\0'))
        .collect()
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
    let content = MultiPart::alternative_plain_html(email.text.clone(), email.html.clone());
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

fn load_templates(dir: &Dir<'_>) -> Result<Tera, AppError> {
    let mut tera = Tera::default();
    for file in dir.files() {
        let name = file
            .path()
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| AppError::Internal("invalid mail template path".to_string()))?;
        let content = std::str::from_utf8(file.contents())
            .map_err(|e| AppError::Internal(format!("mail template {name} is not UTF-8: {e}")))?;
        tera.add_raw_template(name, content)
            .map_err(|e| AppError::Internal(format!("mail template {name}: {e}")))?;
    }
    Ok(tera)
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;
    use crate::settings::{
        AppSettings, AuthEmailSettings, AuthSettings, MailSettings, NotificationSettings,
    };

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
            },
            auth_email: AuthEmailSettings {
                max_retries: 3,
                retry_backoff_seconds: 30,
                priority: 100,
            },
            notifications,
            submission_files: Default::default(),
            registration: Default::default(),
            waitlist: Default::default(),
            avatars: Default::default(),
            account_verification: Default::default(),
            feedback: Default::default(),
            event_banners: Default::default(),
            admin_manual_email: Default::default(),
            seo: Default::default(),
            announcements: Default::default(),
            metrics: Default::default(),
            event_staff: Default::default(),
        }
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
            starts_at: chrono::Utc
                .with_ymd_and_hms(2026, 12, 14, 12, 0, 0)
                .unwrap()
                .fixed_offset(),
            timezone: "Asia/Ho_Chi_Minh",
            location_type: "in_person",
            venue_name: Some("Room 301"),
        }
    }

    #[test]
    fn starts_at_is_formatted_in_the_event_timezone() {
        let mail = EventNotificationMailer::build_event_published(
            &settings(),
            &input("Rust night", "Lan"),
        )
        .unwrap();
        assert!(
            mail.text.contains("14/12/2026 19:00 Asia/Ho_Chi_Minh"),
            "{}",
            mail.text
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
        assert_eq!(
            mail.headers.unwrap().message_id.unwrap(),
            format!("<en-{}@example.test>", i.email_pid)
        );
        assert_eq!(mail.subject, "Sự kiện mới: Rust night");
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
    }

    #[test]
    fn unknown_timezone_is_an_error() {
        let mut i = input("t", "n");
        i.timezone = "Mars/Olympus";
        assert!(EventNotificationMailer::build_event_published(&settings(), &i).is_err());
    }

    #[test]
    fn attendee_application_received_mail_renders_pending_notice_without_unsubscribe_or_online_url()
    {
        let email_pid = Uuid::new_v4();
        let mail = EventNotificationMailer::build_attendee_application_received(
            &settings(),
            &AttendeeApplicationReceivedMail {
                to: "lan@example.test",
                recipient_name: "Lan",
                email_pid,
                event_title: "Rust Async Workshop",
                fallback_source: false,
            },
        )
        .unwrap();

        assert_eq!(
            mail.subject,
            "Đã nhận đơn đăng ký tham dự: Rust Async Workshop"
        );
        assert_eq!(
            mail.headers.unwrap().message_id.unwrap(),
            format!("<en-{email_pid}@example.test>")
        );
        for body in [&mail.text, &mail.html] {
            assert!(body.contains("Rust Async Workshop"), "{body}");
            assert!(
                body.contains("https://app.example.test/me/participations"),
                "{body}"
            );
            assert!(body.contains("chưa được giữ"), "{body}");
            assert!(!body.contains("unsubscribe"), "{body}");
            assert!(!body.contains("online_url"), "{body}");
        }
    }

    #[test]
    fn attendee_application_reviewed_mail_renders_approved_and_rejected() {
        let email_pid = Uuid::new_v4();
        let approved = EventNotificationMailer::build_attendee_application_reviewed(
            &settings(),
            &AttendeeApplicationReviewedMail {
                to: "lan@example.test",
                recipient_name: "Lan",
                email_pid,
                event_title: "Rust Async Workshop",
                decision: ApplicationDecision::Approved,
            },
        )
        .unwrap();
        assert_eq!(
            approved.subject,
            "Kết quả đơn đăng ký tham dự: Rust Async Workshop"
        );
        for body in [&approved.text, &approved.html] {
            assert!(body.contains("đã được duyệt"), "{body}");
            assert!(body.contains("đã được xác nhận"), "{body}");
            assert!(
                body.contains("https://app.example.test/me/participations"),
                "{body}"
            );
            assert!(!body.contains("unsubscribe"), "{body}");
            assert!(!body.contains("online_url"), "{body}");
        }

        let rejected = EventNotificationMailer::build_attendee_application_reviewed(
            &settings(),
            &AttendeeApplicationReviewedMail {
                to: "lan@example.test",
                recipient_name: "Lan",
                email_pid: Uuid::new_v4(),
                event_title: "Rust Async Workshop",
                decision: ApplicationDecision::Rejected,
            },
        )
        .unwrap();
        for body in [&rejected.text, &rejected.html] {
            assert!(body.contains("bị từ chối"), "{body}");
            assert!(!body.contains("đã được xác nhận"), "{body}");
            assert!(!body.contains("unsubscribe"), "{body}");
        }
    }

    #[test]
    fn attendee_application_mails_escape_html_and_strip_subject_newlines() {
        let received = EventNotificationMailer::build_attendee_application_received(
            &settings(),
            &AttendeeApplicationReceivedMail {
                to: "lan@example.test",
                recipient_name: "<b>Lan</b>",
                email_pid: Uuid::new_v4(),
                event_title: "<script>alert(1)</script>\r\nBcc: evil@example.test",
                fallback_source: false,
            },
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

        let reviewed = EventNotificationMailer::build_attendee_application_reviewed(
            &settings(),
            &AttendeeApplicationReviewedMail {
                to: "lan@example.test",
                recipient_name: "<img src=x>",
                email_pid: Uuid::new_v4(),
                event_title: "<script>xss()</script>\nHeader: bad",
                decision: ApplicationDecision::Rejected,
            },
        )
        .unwrap();
        assert!(!reviewed.subject.contains(['\r', '\n']));
        assert!(!reviewed.html.contains("<script>"));
        assert!(!reviewed.html.contains("<img"));
        assert!(reviewed.html.contains("&lt;script&gt;xss()&lt;/script&gt;"));
        assert!(reviewed.html.contains("&lt;img src=x&gt;"));
    }

    const FALLBACK_SENTENCE: &str = "Đơn này được tạo tự động từ lựa chọn dự phòng trong đơn trình bày của bạn sau khi đơn trình bày không được chọn.";

    #[test]
    fn received_mail_has_the_fallback_sentence_only_for_a_fallback_source() {
        let build = |fallback_source| {
            EventNotificationMailer::build_attendee_application_received(
                &settings(),
                &AttendeeApplicationReceivedMail {
                    to: "lan@example.test",
                    recipient_name: "Lan",
                    email_pid: Uuid::new_v4(),
                    event_title: "Rust Async Workshop",
                    fallback_source,
                },
            )
            .unwrap()
        };
        let direct = build(false);
        let fallback = build(true);
        for body in [&direct.text, &direct.html] {
            assert!(!body.contains(FALLBACK_SENTENCE), "{body}");
        }
        for body in [&fallback.text, &fallback.html] {
            assert!(body.contains(FALLBACK_SENTENCE), "{body}");
        }
    }

    #[test]
    fn waitlist_mails_render_without_private_text_or_unsubscribe() {
        let joined = EventNotificationMailer::build_waitlist_joined(
            &settings(),
            &WaitlistJoinedMail {
                to: "lan@example.test",
                recipient_name: "Lan",
                email_pid: Uuid::new_v4(),
                event_title: "Rust Async Workshop",
                fallback_source: false,
            },
        )
        .unwrap();
        assert_eq!(joined.subject, "Đã vào danh sách chờ: Rust Async Workshop");
        for body in [&joined.text, &joined.html] {
            assert!(body.contains("không đảm bảo"), "{body}");
            assert!(body.contains("chưa có suất nào được giữ"), "{body}");
            assert!(
                body.contains("https://app.example.test/me/participations"),
                "{body}"
            );
            assert!(!body.contains("unsubscribe"), "{body}");
            assert!(!body.contains("online_url"), "{body}");
        }

        let promoted = EventNotificationMailer::build_waitlist_promoted(
            &settings(),
            &WaitlistPromotedMail {
                to: "lan@example.test",
                recipient_name: "Lan",
                email_pid: Uuid::new_v4(),
                event_title: "Rust Async Workshop",
            },
        )
        .unwrap();
        for body in [&promoted.text, &promoted.html] {
            assert!(
                body.contains("đang chờ Admin xét duyệt, chưa phải vé/suất chính thức"),
                "{body}"
            );
            assert!(body.contains("không giữ chỗ"), "{body}");
            assert!(!body.contains("unsubscribe"), "{body}");
        }
    }

    #[test]
    fn fallback_unavailable_mail_maps_every_outcome_and_links_the_submission() {
        let submission_pid = Uuid::new_v4();
        for reason in [
            "event_started",
            "event_cancelled",
            "event_completed",
            "applicant_not_active",
            "application_limit_reached",
            "active_conflict",
        ] {
            let mail = EventNotificationMailer::build_speaker_fallback_unavailable(
                &settings(),
                &SpeakerFallbackUnavailableMail {
                    to: "lan@example.test",
                    recipient_name: "Lan",
                    email_pid: Uuid::new_v4(),
                    event_title: "Rust Async Workshop",
                    outcome_reason: reason,
                    submission_pid,
                },
            )
            .unwrap();
            let label = fallback_outcome_label(reason);
            assert_ne!(label, fallback_outcome_label("unknown"), "{reason}");
            for body in [&mail.text, &mail.html] {
                assert!(body.contains(label), "{reason}: {body}");
                assert!(
                    body.contains(&format!(
                        "https://app.example.test/me/submissions/{submission_pid}"
                    )),
                    "{body}"
                );
                assert!(!body.contains(reason), "{body}");
                assert!(!body.contains("unsubscribe"), "{body}");
            }
        }
    }

    #[test]
    fn v17_mails_escape_html_and_strip_subject_newlines() {
        let title = "<script>alert(1)</script>\r\nBcc: evil@example.test";
        let name = "<b>Lan</b>";
        let joined = EventNotificationMailer::build_waitlist_joined(
            &settings(),
            &WaitlistJoinedMail {
                to: "lan@example.test",
                recipient_name: name,
                email_pid: Uuid::new_v4(),
                event_title: title,
                fallback_source: true,
            },
        )
        .unwrap();
        let promoted = EventNotificationMailer::build_waitlist_promoted(
            &settings(),
            &WaitlistPromotedMail {
                to: "lan@example.test",
                recipient_name: name,
                email_pid: Uuid::new_v4(),
                event_title: title,
            },
        )
        .unwrap();
        let unavailable = EventNotificationMailer::build_speaker_fallback_unavailable(
            &settings(),
            &SpeakerFallbackUnavailableMail {
                to: "lan@example.test",
                recipient_name: name,
                email_pid: Uuid::new_v4(),
                event_title: title,
                outcome_reason: "event_started",
                submission_pid: Uuid::new_v4(),
            },
        )
        .unwrap();
        for mail in [&joined, &promoted, &unavailable] {
            assert!(!mail.subject.contains(['\r', '\n']), "{}", mail.subject);
            assert!(!mail.html.contains("<script>"), "{}", mail.html);
            assert!(!mail.html.contains("<b>Lan"), "{}", mail.html);
            assert!(
                mail.html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"),
                "{}",
                mail.html
            );
            assert!(
                mail.html.contains("&lt;b&gt;Lan&lt;/b&gt;"),
                "{}",
                mail.html
            );
        }
    }

    #[test]
    fn speaker_and_lifecycle_and_reminder_mails_render_without_leaks_and_escape_html() {
        let s = settings();
        let email_pid = Uuid::new_v4();
        let submission_pid = Uuid::new_v4();
        let event_pid = Uuid::new_v4();
        let starts_at = chrono::Utc
            .with_ymd_and_hms(2026, 12, 20, 2, 0, 0)
            .unwrap()
            .fixed_offset();
        let ends_at = chrono::Utc
            .with_ymd_and_hms(2026, 12, 20, 5, 0, 0)
            .unwrap()
            .fixed_offset();
        let materials_at = chrono::Utc
            .with_ymd_and_hms(2026, 12, 18, 10, 0, 0)
            .unwrap()
            .fixed_offset();

        // 1. speaker_submission_received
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
            "Đã nhận đề xuất trình bày: Rust Night"
        );
        assert_eq!(
            sub_received.headers.as_ref().unwrap().message_id.as_deref(),
            Some(format!("<en-{email_pid}@example.test>").as_str())
        );
        for body in [&sub_received.text, &sub_received.html] {
            assert!(body.contains("Zero-Downtime Migrations"), "{body}");
            assert!(body.contains("Đang chờ duyệt"), "{body}");
            assert!(
                body.contains(&format!(
                    "https://app.example.test/me/submissions/{submission_pid}"
                )),
                "{body}"
            );
            assert!(!body.contains("unsubscribe"), "{body}");
            assert!(!body.contains("online_url"), "{body}");
        }

        // 2. speaker_submission_reviewed (approved with & without materials deadline, and rejected)
        let sub_approved = EventNotificationMailer::build_speaker_submission_reviewed(
            &s,
            &SpeakerSubmissionReviewedMail {
                to: "lan@example.test",
                recipient_name: "Lan",
                email_pid,
                event_title: "Rust Night",
                topic_title: "Zero-Downtime Migrations",
                decision: SpeakerReviewDecision::Approved,
                materials_closes_at: Some(materials_at),
                timezone: "Asia/Ho_Chi_Minh",
                submission_pid,
            },
        )
        .unwrap();
        assert_eq!(
            sub_approved.subject,
            "Kết quả đề xuất trình bày: Rust Night"
        );
        for body in [&sub_approved.text, &sub_approved.html] {
            assert!(body.contains("đã được duyệt"), "{body}");
            assert!(body.contains("18/12/2026 17:00 Asia/Ho_Chi_Minh"), "{body}");
            assert!(!body.contains("unsubscribe"), "{body}");
        }

        let sub_approved_no_deadline = EventNotificationMailer::build_speaker_submission_reviewed(
            &s,
            &SpeakerSubmissionReviewedMail {
                to: "lan@example.test",
                recipient_name: "Lan",
                email_pid,
                event_title: "Rust Night",
                topic_title: "Zero-Downtime Migrations",
                decision: SpeakerReviewDecision::Approved,
                materials_closes_at: None,
                timezone: "Asia/Ho_Chi_Minh",
                submission_pid,
            },
        )
        .unwrap();
        assert!(!sub_approved_no_deadline.text.contains("Hạn nộp tài liệu"));

        let sub_rejected = EventNotificationMailer::build_speaker_submission_reviewed(
            &s,
            &SpeakerSubmissionReviewedMail {
                to: "lan@example.test",
                recipient_name: "Lan",
                email_pid,
                event_title: "Rust Night",
                topic_title: "Zero-Downtime Migrations",
                decision: SpeakerReviewDecision::Rejected,
                materials_closes_at: Some(materials_at),
                timezone: "Asia/Ho_Chi_Minh",
                submission_pid,
            },
        )
        .unwrap();
        for body in [&sub_rejected.text, &sub_rejected.html] {
            assert!(body.contains("không được chọn"), "{body}");
            assert!(!body.contains("Hạn nộp tài liệu"), "{body}");
            assert!(!body.contains("review_note"), "{body}");
        }

        // 3. event_cancelled
        let ev_cancelled = EventNotificationMailer::build_event_cancelled(
            &s,
            &EventCancelledMail {
                to: "lan@example.test",
                recipient_name: "Lan",
                email_pid,
                event_pid,
                event_title: "Rust Night",
                starts_at,
                timezone: "Asia/Ho_Chi_Minh",
            },
        )
        .unwrap();
        assert_eq!(ev_cancelled.subject, "Sự kiện đã hủy: Rust Night");
        for body in [&ev_cancelled.text, &ev_cancelled.html] {
            assert!(body.contains("20/12/2026 09:00 Asia/Ho_Chi_Minh"), "{body}");
            assert!(
                body.contains(&format!("https://app.example.test/events/{event_pid}")),
                "{body}"
            );
            assert!(!body.contains("cancellation_reason"), "{body}");
            assert!(!body.contains("unsubscribe"), "{body}");
        }

        // 4. event_schedule_changed & 5. event_reminder_24h
        let sched = EventNotificationMailer::build_event_schedule_changed(
            &s,
            &EventScheduleChangedMail {
                to: "lan@example.test",
                recipient_name: "Lan",
                email_pid,
                event_pid,
                event_title: "Rust Night",
                starts_at,
                ends_at,
                timezone: "Asia/Ho_Chi_Minh",
                location_type: "hybrid",
                venue_name: Some("Hội trường A"),
                venue_address: Some("100 Lê Lợi"),
            },
        )
        .unwrap();
        assert_eq!(sched.subject, "Cập nhật lịch/địa điểm sự kiện: Rust Night");
        for body in [&sched.text, &sched.html] {
            assert!(body.contains("20/12/2026 09:00 Asia/Ho_Chi_Minh"), "{body}");
            assert!(body.contains("20/12/2026 12:00 Asia/Ho_Chi_Minh"), "{body}");
            assert!(body.contains("Kết hợp"), "{body}");
            assert!(body.contains("Hội trường A"), "{body}");
            assert!(body.contains("100 Lê Lợi"), "{body}");
            assert!(!body.contains("unsubscribe"), "{body}");
            assert!(!body.contains("online_url"), "{body}");
        }

        let reminder = EventNotificationMailer::build_event_reminder_24h(
            &s,
            &EventReminderMail {
                to: "lan@example.test",
                recipient_name: "Lan",
                email_pid,
                event_pid,
                event_title: "Rust Night",
                starts_at,
                ends_at,
                timezone: "Asia/Ho_Chi_Minh",
                location_type: "hybrid",
                venue_name: Some("Hội trường A"),
                venue_address: Some("100 Lê Lợi"),
            },
        )
        .unwrap();
        assert_eq!(
            reminder.subject,
            "Nhắc lịch sự kiện sắp diễn ra: Rust Night"
        );
        for body in [&reminder.text, &reminder.html] {
            assert!(body.contains("20/12/2026 09:00 Asia/Ho_Chi_Minh"), "{body}");
            assert!(body.contains("20/12/2026 12:00 Asia/Ho_Chi_Minh"), "{body}");
            assert!(
                body.contains("https://app.example.test/me/participations"),
                "{body}"
            );
            assert!(!body.contains("unsubscribe"), "{body}");
            assert!(!body.contains("online_url"), "{body}");
        }

        // HTML escaping & header-injection safety across all 5 new builders
        let xss_name = "<b>Lan</b>";
        let xss_title = "<script>alert(1)</script>\r\nBcc: evil@example.test";
        let xss_topic = "<img src=x onerror=alert(1)>";
        let xss_venue = Some("<a>Hall</a>");
        let mails = [
            EventNotificationMailer::build_speaker_submission_received(
                &s,
                &SpeakerSubmissionReceivedMail {
                    to: "lan@example.test",
                    recipient_name: xss_name,
                    email_pid,
                    event_title: xss_title,
                    topic_title: xss_topic,
                    submission_pid,
                },
            )
            .unwrap(),
            EventNotificationMailer::build_speaker_submission_reviewed(
                &s,
                &SpeakerSubmissionReviewedMail {
                    to: "lan@example.test",
                    recipient_name: xss_name,
                    email_pid,
                    event_title: xss_title,
                    topic_title: xss_topic,
                    decision: SpeakerReviewDecision::Approved,
                    materials_closes_at: Some(materials_at),
                    timezone: "UTC",
                    submission_pid,
                },
            )
            .unwrap(),
            EventNotificationMailer::build_speaker_submission_revoked(
                &s,
                &SpeakerSubmissionRevokedMail {
                    to: "lan@example.test",
                    recipient_name: xss_name,
                    email_pid,
                    event_title: xss_title,
                    topic_title: xss_topic,
                    submission_pid,
                },
            )
            .unwrap(),
            EventNotificationMailer::build_speaker_submission_revision_requested(
                &s,
                &SpeakerSubmissionRevisionRequestedMail {
                    to: "lan@example.test",
                    recipient_name: xss_name,
                    email_pid,
                    event_title: xss_title,
                    topic_title: xss_topic,
                    submission_pid,
                },
            )
            .unwrap(),
            EventNotificationMailer::build_event_cancelled(
                &s,
                &EventCancelledMail {
                    to: "lan@example.test",
                    recipient_name: xss_name,
                    email_pid,
                    event_pid,
                    event_title: xss_title,
                    starts_at,
                    timezone: "UTC",
                },
            )
            .unwrap(),
            EventNotificationMailer::build_event_schedule_changed(
                &s,
                &EventScheduleChangedMail {
                    to: "lan@example.test",
                    recipient_name: xss_name,
                    email_pid,
                    event_pid,
                    event_title: xss_title,
                    starts_at,
                    ends_at,
                    timezone: "UTC",
                    location_type: "in_person",
                    venue_name: xss_venue,
                    venue_address: xss_venue,
                },
            )
            .unwrap(),
            EventNotificationMailer::build_event_reminder_24h(
                &s,
                &EventReminderMail {
                    to: "lan@example.test",
                    recipient_name: xss_name,
                    email_pid,
                    event_pid,
                    event_title: xss_title,
                    starts_at,
                    ends_at,
                    timezone: "UTC",
                    location_type: "in_person",
                    venue_name: xss_venue,
                    venue_address: xss_venue,
                },
            )
            .unwrap(),
            EventNotificationMailer::build_extra_slot_allocated(
                &s,
                &ExtraSlotAllocatedMail {
                    to: "lan@example.test",
                    recipient_name: xss_name,
                    email_pid,
                    event_title: xss_title,
                },
            )
            .unwrap(),
            EventNotificationMailer::build_admin_stalled_pending_alert(
                &s,
                &AdminStalledPendingAlertMail {
                    to: "admin@example.test",
                    recipient_name: xss_name,
                    email_pid,
                    event_pid,
                    event_title: xss_title,
                    starts_at,
                    timezone: "UTC",
                    stalled_pending_count: 4,
                    oldest_pending_hours: 52,
                },
            )
            .unwrap(),
        ];

        for mail in &mails {
            assert!(!mail.subject.contains(['\r', '\n']), "{}", mail.subject);
            assert!(!mail.html.contains("<script>"), "{}", mail.html);
            assert!(!mail.html.contains("<b>Lan"), "{}", mail.html);
            assert!(!mail.html.contains("<img src=x"), "{}", mail.html);
            assert!(!mail.html.contains("<a>Hall</a>"), "{}", mail.html);
            assert!(
                mail.html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"),
                "{}",
                mail.html
            );
            assert!(
                mail.html.contains("&lt;b&gt;Lan&lt;/b&gt;"),
                "{}",
                mail.html
            );
        }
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
            },
        )
        .unwrap();
        assert_eq!(
            revoked.subject,
            "Bài trình bày tại sự kiện đã bị thu hồi: Rust Night"
        );
        for body in [&revoked.text, &revoked.html] {
            assert!(body.contains("Lock-free Queues"), "{body}");
            assert!(
                body.contains(&format!(
                    "https://app.example.test/me/submissions/{submission_pid}"
                )),
                "{body}"
            );
            assert!(!body.contains("unsubscribe"), "{body}");
            assert!(!body.contains("online_url"), "{body}");
        }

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
            "Đề xuất trình bày cần chỉnh sửa: Rust Night"
        );
        for body in [&revision.text, &revision.html] {
            assert!(body.contains("Lock-free Queues"), "{body}");
            assert!(
                body.contains(&format!(
                    "https://app.example.test/me/submissions/{submission_pid}"
                )),
                "{body}"
            );
            assert!(!body.contains("unsubscribe"), "{body}");
            assert!(!body.contains("online_url"), "{body}");
        }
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
        let email = EventNotificationMailer::build_attendee_application_received(
            &s,
            &AttendeeApplicationReceivedMail {
                to: "lan@example.test",
                recipient_name: "Lan",
                email_pid: Uuid::new_v4(),
                event_title: "Rust Night",
                fallback_source: false,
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
    }
}
