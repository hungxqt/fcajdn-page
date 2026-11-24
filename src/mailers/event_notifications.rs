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

use chrono::DateTime;
use include_dir::{include_dir, Dir};
use loco_rs::mailer::{Email, EmailHeaders, Mailer};
use sea_orm::prelude::DateTimeWithTimeZone;
use serde_json::json;
use tera::{Context, Tera};
use uuid::Uuid;

use crate::{
    errors::AppError,
    models::email_notifications::{ApplicationDecision, SpeakerReviewDecision},
    services::unsubscribe_tokens,
    settings::AppSettings,
};

static event_published: Dir<'_> =
    include_dir!("$CARGO_MANIFEST_DIR/src/mailers/event_notifications/event_published");
static attendee_application_received: Dir<'_> = include_dir!(
    "$CARGO_MANIFEST_DIR/src/mailers/event_notifications/attendee_application_received"
);
static attendee_application_reviewed: Dir<'_> = include_dir!(
    "$CARGO_MANIFEST_DIR/src/mailers/event_notifications/attendee_application_reviewed"
);
static attendee_registration_revoked: Dir<'_> = include_dir!(
    "$CARGO_MANIFEST_DIR/src/mailers/event_notifications/attendee_registration_revoked"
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
static admin_finalize_reminder: Dir<'_> =
    include_dir!("$CARGO_MANIFEST_DIR/src/mailers/event_notifications/admin_finalize_reminder");

pub struct EventNotificationMailer {}

impl Mailer for EventNotificationMailer {}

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

/// Transactional "registration revoked" email: a seat an admin withdrew.
/// Never includes the admin's note (not wired yet), `online_url`, or unsubscribe links.
#[derive(Debug)]
pub struct AttendeeRegistrationRevokedMail<'a> {
    pub to: &'a str,
    pub recipient_name: &'a str,
    pub email_pid: Uuid,
    pub event_pid: Uuid,
    pub event_title: &'a str,
}

/// Transactional "application reviewed" email (design 10.15, FR-NOTI-11).
/// Never includes `reason`, `review_note`, `online_url`, or unsubscribe links.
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
    pub event_title: &'a str,
    pub topic_title: &'a str,
    pub decision: SpeakerReviewDecision,
    pub review_note: Option<&'a str>,
    pub attendee_application_cancelled: bool,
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

#[derive(Debug)]
pub struct AdminFinalizeReminderMail<'a> {
    pub to: &'a str,
    pub recipient_name: &'a str,
    pub email_pid: Uuid,
    pub event_pid: Uuid,
    pub event_title: &'a str,
    pub pending_count: i64,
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
    /// Render the `event_published` mail.
    ///
    /// # Errors
    /// `AppError::Internal` when the timezone is unknown or a template fails to render.
    pub fn build_event_published(
        settings: &AppSettings,
        input: &EventPublishedMail<'_>,
    ) -> Result<Email, AppError> {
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

        render_from_dir(
            settings,
            &event_published,
            &context,
            input.to,
            input.email_pid,
        )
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
    /// `AppError::Internal` when a template fails to render.
    pub fn build_attendee_application_reviewed(
        settings: &AppSettings,
        input: &AttendeeApplicationReviewedMail<'_>,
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
            "approved",
            &matches!(input.decision, ApplicationDecision::Approved),
        );
        insert_my_event_urls(&mut context, frontend, input.event_pid);

        render_from_dir(
            settings,
            &attendee_application_reviewed,
            &context,
            input.to,
            input.email_pid,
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
        let mut context = Context::new();
        context.insert("contact_url", settings.mail.contact_url.as_str());
        context.insert("recipient_name", input.recipient_name);
        context.insert("event", &json!({ "title": input.event_title }));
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
        context.insert("contact_url", settings.mail.contact_url.as_str());
        context.insert("recipient_name", input.recipient_name);
        context.insert("event", &json!({ "title": input.event_title }));
        context.insert("topic_title", input.topic_title);
        context.insert("approved", &approved);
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
        insert_my_event_urls(&mut context, frontend, input.event_pid);

        render_from_dir(
            settings,
            &event_reminder_24h,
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
                contact_url: CONTACT.to_string(),
            },
            auth: AuthSettings {
                login_max_failed_attempts: 5,
                login_lockout_minutes: 15,
                email_verification_ttl_hours: 24,
                password_reset_ttl_minutes: 30,
                email_resend_cooldown_seconds: 60,
                auth_request_max_age_minutes: 60,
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
            admin_manual_email: Default::default(),
            auth_session: Default::default(),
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
        let email_pid = Uuid::new_v4();
        let topic = "Zero-Downtime Migrations";
        let review = |approved: bool, note: Option<&'static str>| SpeakerSubmissionReviewedMail {
            to: "lan@example.test",
            recipient_name: name,
            email_pid,
            event_title: title,
            topic_title: topic,
            decision: if approved {
                SpeakerReviewDecision::Approved
            } else {
                SpeakerReviewDecision::Rejected
            },
            review_note: note,
            attendee_application_cancelled: approved,
            materials_closes_at: Some(ends()),
            timezone: "Asia/Ho_Chi_Minh",
            submission_pid,
        };
        let mut published = input(title, name);
        published.venue_name = Some(venue);
        published.event_pid = event_pid;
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

        let reviewed_in = |decision, note, cancelled, materials| SpeakerSubmissionReviewedMail {
            to: "lan@example.test",
            recipient_name: "Lan",
            email_pid,
            event_title: "Rust Night",
            topic_title: "Zero-Downtime Migrations",
            decision,
            review_note: note,
            attendee_application_cancelled: cancelled,
            materials_closes_at: materials,
            timezone: "Asia/Ho_Chi_Minh",
            submission_pid,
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
            assert!(!body.contains("unsubscribe"), "{body}");
        }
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
    fn every_mail_is_clean_english_with_hyperlinked_phrases_only() {
        let mails = all_mails("Rust Night", "Lan");
        assert_eq!(mails.len(), 14);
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
                        let numeric =
                            ["ttl_hours", "ttl_minutes", "pending_count"].contains(&expr.trim());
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
}
