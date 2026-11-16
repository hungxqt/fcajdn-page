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
    errors::AppError, models::email_notifications::ApplicationDecision,
    services::unsubscribe_tokens, settings::AppSettings,
};

static event_published: Dir<'_> =
    include_dir!("$CARGO_MANIFEST_DIR/src/mailers/event_notifications/event_published");
static attendee_application_received: Dir<'_> = include_dir!(
    "$CARGO_MANIFEST_DIR/src/mailers/event_notifications/attendee_application_received"
);
static attendee_application_reviewed: Dir<'_> = include_dir!(
    "$CARGO_MANIFEST_DIR/src/mailers/event_notifications/attendee_application_reviewed"
);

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
    pub event_title: &'a str,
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
        context.insert("recipient_name", input.recipient_name);
        context.insert("event", &json!({ "title": input.event_title }));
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
            avatars: Default::default(),
            account_verification: Default::default(),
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
}
