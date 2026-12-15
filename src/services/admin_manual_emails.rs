//! Admin manual email preview, `[TEST]` test-send, operational dispatch, and row resend
//! (`API-103..106`, Finding 14, design `2026-11-18-admin-manual-email-dispatch.md`).

use std::{
    collections::HashMap,
    sync::OnceLock,
    time::{Duration, Instant},
};

use base64::{engine::general_purpose::STANDARD as BASE64_STANDARD, Engine as _};
use chrono::{TimeZone, Utc};
use loco_rs::{app::AppContext, mailer::Email as MailerEmail};
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ColumnTrait, ConnectionTrait, DatabaseTransaction,
    DbBackend, EntityTrait, FromQueryResult, IntoActiveModel, QueryFilter, QueryOrder, QuerySelect,
    Statement, Value,
};
use serde_json::json;
use tokio::sync::Mutex;
use uuid::Uuid;

use crate::{
    authz::{AccountStatus, Actor, Role},
    errors::AppError,
    mailers::{
        auth::AuthMailer,
        event_notifications::{
            AdminFinalizeReminderMail, ApprovalQrDisplay, AttendeeApplicationReceivedMail,
            AttendeeApplicationReviewedMail, AttendeeRegistrationRevokedMail, CoSpeakerInvitedMail,
            EventAnnouncementMail, EventCancelledMail, EventNotificationMailer, EventPublishedMail,
            EventReminderMail, EventScheduleChangedMail, OutboundEmail, PostEventFollowupMail,
            RenderedApprovalQr, RsvpReconfirmationAutoReleasedMail, RsvpReconfirmationRequestMail,
            SpeakerSubmissionReceivedMail, SpeakerSubmissionReviewedMail,
            SpeakerSubmissionRevisionRequestedMail, SpeakerSubmissionRevokedMail,
            TopicRequestStatusChangedMail,
        },
    },
    models::{
        _entities::{
            attendee_applications, email_notifications as email_entity, event_announcements,
            event_participations, events, notification_preferences, outbox_events as outbox_entity,
            speaker_submission_co_speakers, speaker_submissions, users,
        },
        email_notifications::{
            attendee_application_received_dedupe_key, attendee_application_reviewed_dedupe_key,
            event_cancelled_recipient_dedupe_key, event_reminder_24h_recipient_dedupe_key,
            event_schedule_changed_recipient_dedupe_key, parse_attendee_application_dedupe_key,
            parse_co_speaker_invited_dedupe_key, parse_event_announcement_dedupe_key,
            parse_event_schedule_changed_dedupe_key,
            parse_rsvp_reconfirmation_auto_released_dedupe_key,
            parse_rsvp_reconfirmation_dedupe_key, parse_speaker_submission_dedupe_key,
            recipient_dedupe_key, rsvp_reconfirmation_auto_released_recipient_dedupe_key,
            rsvp_reconfirmation_recipient_dedupe_key, speaker_submission_received_dedupe_key,
            speaker_submission_reviewed_dedupe_key,
            speaker_submission_revision_requested_dedupe_key,
            speaker_submission_revoked_dedupe_key, ApplicationDecision, EmailNotificationType,
            EmailStatus, SpeakerReviewDecision, TYPE_EVENT_PUBLISHED, TYPE_POST_EVENT_FOLLOWUP,
        },
        event_announcements::AnnouncementAudience,
        outbox_events::{
            event_cancelled_dedupe_key, event_post_event_followup_dedupe_key,
            event_published_dedupe_key, event_reminder_24h_dedupe_key,
            event_rsvp_reconfirmation_open_dedupe_key, event_schedule_changed_dedupe_key,
            AGGREGATE_EVENT, EVENT_CANCELLED, EVENT_POST_EVENT_FOLLOWUP, EVENT_PUBLISHED,
            EVENT_REMINDER_24H, EVENT_RSVP_RECONFIRMATION_OPEN, EVENT_SCHEDULE_CHANGED,
        },
        users::VerificationPurpose,
    },
    services::ticket_qr::{self, DEMO_PREVIEW_QR_PAYLOAD, DEMO_PREVIEW_TICKET_ID_DISPLAY},
    services::{
        begin_locking_tx,
        email_notifications::{self as email_svc, mask_email},
        email_ownership_policies, outbox as outbox_svc,
        rate_limiter::RateLimiter,
        realtime::{self, EventAudience, RealtimeModule},
    },
    settings::AppSettings,
    views::notifications::AdminEmailView,
    workers::auth_email::{enqueue_auth_email, AuthEmailArgs, AuthEmailKind},
};

pub const TEST_PREVIEW_TOKEN: &str = "TEST-PREVIEW-TOKEN-DO-NOT-USE";
const TEST_SUBJECT_PREFIX: &str = "[TEST] ";

static ADMIN_TEST_SEND_WINDOW: OnceLock<Mutex<HashMap<i64, Vec<Instant>>>> = OnceLock::new();

fn admin_test_window() -> &'static Mutex<HashMap<i64, Vec<Instant>>> {
    ADMIN_TEST_SEND_WINDOW.get_or_init(|| Mutex::new(HashMap::new()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ManualEmailKind {
    Auth(AuthEmailKind),
    Notification(EmailNotificationType),
}

impl ManualEmailKind {
    fn parse(raw: &str) -> Result<Self, AppError> {
        match raw.trim() {
            "verification" => Ok(Self::Auth(AuthEmailKind::Verification)),
            "password_reset" => Ok(Self::Auth(AuthEmailKind::PasswordReset)),
            "email_ownership" => Ok(Self::Auth(AuthEmailKind::EmailOwnership)),
            "email_change_confirm" => Ok(Self::Auth(AuthEmailKind::EmailChangeConfirm)),
            "email_change_notice" => Ok(Self::Auth(AuthEmailKind::EmailChangeNotice)),
            other => other
                .parse::<EmailNotificationType>()
                .map(Self::Notification)
                .map_err(|_| {
                    AppError::validation(
                        "email_type",
                        "invalid_email_type",
                        "The email type is invalid.",
                    )
                }),
        }
    }

    const fn family(self) -> &'static str {
        match self {
            Self::Auth(_) => "auth",
            Self::Notification(_) => "event_notification",
        }
    }
}

fn ensure_enabled(settings: &AppSettings) -> Result<(), AppError> {
    if !settings.admin_manual_email.enabled {
        return Err(AppError::ServiceUnavailable(
            "admin manual email is disabled by settings.admin_manual_email.enabled".to_string(),
        ));
    }
    Ok(())
}

fn stmt(sql: &str, values: Vec<Value>) -> Statement {
    Statement::from_sql_and_values(DbBackend::Postgres, sql, values)
}

fn prefix_test_subject(subject: &str) -> String {
    let trimmed = subject.trim();
    if trimmed.starts_with("[TEST]") {
        trimmed.to_string()
    } else {
        format!("{TEST_SUBJECT_PREFIX}{trimmed}")
    }
}

fn inject_test_banner(mut email: MailerEmail) -> MailerEmail {
    email.subject = prefix_test_subject(&email.subject);
    let text_banner =
        "[TEST EMAIL] This is a test e-mail from the admin area; no data was changed.\n\n";
    if !email.text.starts_with("[TEST EMAIL]") {
        email.text = format!("{text_banner}{}", email.text);
    }
    let html_banner = "<p><strong>[TEST EMAIL]</strong> This is a test e-mail from the admin area; no data was changed.</p>\n";
    if !email.html.contains("[TEST EMAIL]") {
        // The templates are full documents: the banner goes inside <body>, not before the doctype.
        let after_body_tag = email
            .html
            .find("<body")
            .and_then(|start| email.html[start..].find('>').map(|end| start + end + 1));
        email.html = match after_body_tag {
            Some(at) => format!("{}\n{html_banner}{}", &email.html[..at], &email.html[at..]),
            None => format!("{html_banner}{}", email.html),
        };
    }
    email
}

fn inject_test_banner_outbound(mut outbound: OutboundEmail) -> OutboundEmail {
    outbound.email = inject_test_banner(outbound.email);
    outbound
}

struct PreviewRenderedEmail {
    outbound: OutboundEmail,
    demo_qr_png_base64: Option<String>,
}

struct PreviewRenderRequest<'a> {
    kind: ManualEmailKind,
    to_address: &'a str,
    event_id: Option<Uuid>,
    recipient_name: Option<&'a str>,
    variant: Option<&'a serde_json::Value>,
    inline_cid_for_smtp: bool,
}

async fn render_preview_or_test_email(
    ctx: &AppContext,
    settings: &AppSettings,
    req: &PreviewRenderRequest<'_>,
) -> Result<PreviewRenderedEmail, AppError> {
    let event_row = match req.event_id {
        Some(pid) => Some(
            events::Entity::find()
                .filter(events::Column::Pid.eq(pid))
                .one(&ctx.db)
                .await?
                .ok_or(AppError::NotFound)?,
        ),
        None => None,
    };
    build_preview_email(
        settings,
        req.kind,
        req.to_address,
        event_row.as_ref(),
        req.recipient_name,
        req.variant,
        req.inline_cid_for_smtp,
    )
}

struct DemoQrState {
    cid: String,
    dims: Option<(String, String)>,
    preview_base64: Option<String>,
    inline_qr: Option<RenderedApprovalQr>,
}

impl DemoQrState {
    fn prepare(
        sample_email_pid: Uuid,
        mail_domain: &str,
        inline_cid_for_smtp: bool,
    ) -> Result<Self, AppError> {
        let cid = ticket_qr::make_qr_content_id(sample_email_pid, mail_domain);
        let demo_png = ticket_qr::render_demo_preview_qr_png().map_err(AppError::from)?;
        if inline_cid_for_smtp {
            let dims = (
                demo_png.width_px.to_string(),
                demo_png.height_px.to_string(),
            );
            let inline_qr = RenderedApprovalQr {
                content_id: cid.clone(),
                ticket_id_display: DEMO_PREVIEW_TICKET_ID_DISPLAY.to_string(),
                png: demo_png,
            };
            Ok(Self {
                cid,
                dims: Some(dims),
                preview_base64: None,
                inline_qr: Some(inline_qr),
            })
        } else {
            Ok(Self {
                cid,
                dims: None,
                preview_base64: Some(BASE64_STANDARD.encode(demo_png.png_bytes())),
                inline_qr: None,
            })
        }
    }

    fn display(&self) -> ApprovalQrDisplay<'_> {
        match self.dims.as_ref() {
            Some((w, h)) => ApprovalQrDisplay::InlineCid {
                ticket_id_display: DEMO_PREVIEW_TICKET_ID_DISPLAY,
                content_id: self.cid.as_str(),
                width_px: w.as_str(),
                height_px: h.as_str(),
            },
            None => ApprovalQrDisplay::PreviewPlaceholder {
                ticket_id_display: DEMO_PREVIEW_TICKET_ID_DISPLAY,
                demo_qr_payload: DEMO_PREVIEW_QR_PAYLOAD,
            },
        }
    }
}

fn build_preview_email(
    settings: &AppSettings,
    kind: ManualEmailKind,
    to_address: &str,
    event_row: Option<&events::Model>,
    recipient_name: Option<&str>,
    variant: Option<&serde_json::Value>,
    inline_cid_for_smtp: bool,
) -> Result<PreviewRenderedEmail, AppError> {
    let recipient_name = recipient_name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("An Nguyen")
        .to_string();

    let variant_obj = variant.and_then(|v| v.as_object());
    let decision_str = variant_obj
        .and_then(|m| m.get("decision"))
        .and_then(|v| v.as_str())
        .unwrap_or("approved");
    let variant_location = variant_obj
        .and_then(|m| m.get("location_type"))
        .and_then(|v| v.as_str());
    let topic_title = variant_obj
        .and_then(|m| m.get("topic_title"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Async Rust architecture with Tokio");

    let sample_starts_at = Utc
        .with_ymd_and_hms(2026, 12, 14, 12, 0, 0)
        .single()
        .unwrap_or_else(Utc::now)
        .fixed_offset();
    let sample_ends_at = Utc
        .with_ymd_and_hms(2026, 12, 14, 15, 0, 0)
        .single()
        .unwrap_or_else(Utc::now)
        .fixed_offset();

    let event_pid = event_row.map_or_else(
        || Uuid::from_u128(0x3f2e_0000_0000_4000_8000_0000_0000_0001),
        |e| e.pid,
    );
    let event_title = event_row.map_or("Distributed Systems Architecture Summit 2026", |e| {
        e.title.as_str()
    });
    let starts_at = event_row.map_or(sample_starts_at, |e| e.starts_at);
    let ends_at = event_row.map_or(sample_ends_at, |e| e.ends_at);
    let timezone = event_row.map_or("Asia/Ho_Chi_Minh", |e| e.timezone.as_str());
    let location_type = variant_location
        .unwrap_or_else(|| event_row.map_or("in_person", |e| e.location_type.as_str()));
    let (venue_name, venue_address) = match (location_type, event_row) {
        ("online", _) => (None, None),
        (_, Some(event)) => (event.venue_name.as_deref(), event.venue_address.as_deref()),
        (_, None) => (
            Some("Hall A, Ho Chi Minh City Convention Center"),
            Some("123 Nguyen Hue, District 1, Ho Chi Minh City"),
        ),
    };
    let materials_closes_at = event_row
        .and_then(|e| e.speaker_materials_closes_at)
        .or(Some(sample_starts_at));

    let sample_email_pid = Uuid::from_u128(0x018f_0000_0000_7000_8000_0000_0000_0098);
    let sample_user_pid = Uuid::from_u128(0x018f_0000_0000_7000_8000_0000_0000_0099);
    let sample_submission_pid = Uuid::from_u128(0x018f_0000_0000_7000_8000_0000_0000_009a);

    let mut demo_qr_png_base64: Option<String> = None;
    let mut inline_qr: Option<RenderedApprovalQr> = None;

    let email = match kind {
        ManualEmailKind::Auth(auth_kind) => {
            let tok = if auth_kind == AuthEmailKind::EmailChangeNotice {
                None
            } else {
                Some(TEST_PREVIEW_TOKEN)
            };
            AuthMailer::build_email(settings, auth_kind, to_address, &recipient_name, tok)
        }
        ManualEmailKind::Notification(notif_type) => match notif_type {
            EmailNotificationType::EventPublished => {
                EventNotificationMailer::build_event_published(
                    settings,
                    &EventPublishedMail {
                        to: to_address,
                        recipient_name: &recipient_name,
                        notification_type: TYPE_EVENT_PUBLISHED,
                        user_pid: sample_user_pid,
                        email_pid: sample_email_pid,
                        event_pid,
                        event_title,
                        starts_at,
                        timezone,
                        location_type,
                        venue_name,
                        venue_address,
                    },
                )
            }
            EmailNotificationType::EventCancelled => {
                EventNotificationMailer::build_event_cancelled(
                    settings,
                    &EventCancelledMail {
                        to: to_address,
                        recipient_name: &recipient_name,
                        email_pid: sample_email_pid,
                        event_pid,
                        event_title,
                        starts_at,
                        timezone,
                    },
                )
            }
            EmailNotificationType::EventScheduleChanged => {
                EventNotificationMailer::build_event_schedule_changed(
                    settings,
                    &EventScheduleChangedMail {
                        to: to_address,
                        recipient_name: &recipient_name,
                        email_pid: sample_email_pid,
                        event_pid,
                        event_title,
                        starts_at,
                        ends_at,
                        timezone,
                        location_type,
                        venue_name,
                        venue_address,
                    },
                )
            }
            EmailNotificationType::EventReminder24h => {
                EventNotificationMailer::build_event_reminder_24h(
                    settings,
                    &EventReminderMail {
                        to: to_address,
                        recipient_name: &recipient_name,
                        email_pid: sample_email_pid,
                        event_pid,
                        event_title,
                        starts_at,
                        ends_at,
                        timezone,
                        location_type,
                        venue_name,
                        venue_address,
                        reconfirmation_pending: false,
                        reconfirmation_confirmed: false,
                        reconfirmation_confirm_url: None,
                        reconfirmation_release_url: None,
                        auto_release_deadline_at: None,
                        lab_checklist: None,
                    },
                )
            }
            EmailNotificationType::RsvpReconfirmationRequest => {
                let sample_confirm_url = format!(
                    "{}/rsvp/reconfirm?token=preview-token&intent=confirm",
                    settings.frontend_url.trim_end_matches('/')
                );
                let sample_release_url = format!(
                    "{}/rsvp/reconfirm?token=preview-token&intent=release",
                    settings.frontend_url.trim_end_matches('/')
                );
                EventNotificationMailer::build_rsvp_reconfirmation_request(
                    settings,
                    &RsvpReconfirmationRequestMail {
                        to: to_address,
                        recipient_name: &recipient_name,
                        email_pid: sample_email_pid,
                        event_pid,
                        event_title,
                        starts_at,
                        ends_at,
                        timezone,
                        location_type,
                        venue_name,
                        venue_address,
                        confirm_url: &sample_confirm_url,
                        release_url: &sample_release_url,
                        auto_release_deadline_at: None,
                    },
                )
            }
            EmailNotificationType::RsvpReconfirmationAutoReleased => {
                EventNotificationMailer::build_rsvp_reconfirmation_auto_released(
                    settings,
                    &RsvpReconfirmationAutoReleasedMail {
                        to: to_address,
                        recipient_name: &recipient_name,
                        email_pid: sample_email_pid,
                        event_pid,
                        event_title,
                        deadline_hours: 12,
                    },
                )
            }
            EmailNotificationType::AttendeeApplicationReceived => {
                EventNotificationMailer::build_attendee_application_received(
                    settings,
                    &AttendeeApplicationReceivedMail {
                        to: to_address,
                        recipient_name: &recipient_name,
                        email_pid: sample_email_pid,
                        event_pid,
                        event_title,
                        starts_at,
                        ends_at,
                        timezone,
                        location_type,
                        venue_name,
                        venue_address,
                    },
                )
            }
            EmailNotificationType::AttendeeApplicationReviewed => {
                let decision = match decision_str {
                    "rejected" => ApplicationDecision::Rejected,
                    _ => ApplicationDecision::Approved,
                };
                let demo_qr = if matches!(decision, ApplicationDecision::Approved) {
                    Some(DemoQrState::prepare(
                        sample_email_pid,
                        &settings.mail.domain,
                        inline_cid_for_smtp,
                    )?)
                } else {
                    None
                };
                if let Some(ref state) = demo_qr {
                    demo_qr_png_base64 = state.preview_base64.clone();
                    inline_qr = state.inline_qr.clone();
                }
                let after_approval = matches!(decision, ApplicationDecision::Rejected)
                    && variant_obj
                        .and_then(|v| v.get("after_approval"))
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                let review_note = if matches!(decision, ApplicationDecision::Rejected) {
                    variant_obj
                        .and_then(|v| v.get("review_note"))
                        .and_then(|v| v.as_str())
                        .or(Some("Sample feedback from the organizing team."))
                } else {
                    None
                };
                EventNotificationMailer::build_attendee_application_reviewed(
                    settings,
                    &AttendeeApplicationReviewedMail {
                        to: to_address,
                        recipient_name: &recipient_name,
                        email_pid: sample_email_pid,
                        event_pid,
                        event_title,
                        starts_at,
                        ends_at,
                        timezone,
                        location_type,
                        venue_name,
                        venue_address,
                        decision,
                        review_note,
                        after_approval,
                        qr: demo_qr.as_ref().map(DemoQrState::display),
                    },
                )
            }
            EmailNotificationType::SpeakerSubmissionReceived => {
                EventNotificationMailer::build_speaker_submission_received(
                    settings,
                    &SpeakerSubmissionReceivedMail {
                        to: to_address,
                        recipient_name: &recipient_name,
                        email_pid: sample_email_pid,
                        event_title,
                        topic_title,
                        submission_pid: sample_submission_pid,
                    },
                )
            }
            EmailNotificationType::SpeakerSubmissionReviewed => {
                let decision = match decision_str {
                    "rejected" => SpeakerReviewDecision::Rejected,
                    _ => SpeakerReviewDecision::Approved,
                };
                let demo_qr = if matches!(decision, SpeakerReviewDecision::Approved) {
                    Some(DemoQrState::prepare(
                        sample_email_pid,
                        &settings.mail.domain,
                        inline_cid_for_smtp,
                    )?)
                } else {
                    None
                };
                if let Some(ref state) = demo_qr {
                    demo_qr_png_base64 = state.preview_base64.clone();
                    inline_qr = state.inline_qr.clone();
                }
                let after_approval = matches!(decision, SpeakerReviewDecision::Rejected)
                    && variant_obj
                        .and_then(|v| v.get("after_approval"))
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                let review_note = if matches!(decision, SpeakerReviewDecision::Rejected) {
                    variant_obj
                        .and_then(|v| v.get("review_note"))
                        .and_then(|v| v.as_str())
                        .or(Some("Sample feedback from the organizing team."))
                } else {
                    None
                };
                EventNotificationMailer::build_speaker_submission_reviewed(
                    settings,
                    &SpeakerSubmissionReviewedMail {
                        to: to_address,
                        recipient_name: &recipient_name,
                        email_pid: sample_email_pid,
                        event_pid,
                        event_title,
                        topic_title,
                        decision,
                        review_note,
                        after_approval,
                        attendee_application_cancelled: false,
                        materials_closes_at,
                        timezone,
                        submission_pid: sample_submission_pid,
                        qr: demo_qr.as_ref().map(DemoQrState::display),
                    },
                )
            }
            EmailNotificationType::SpeakerSubmissionRevoked => {
                let after_approval = variant_obj
                    .and_then(|v| v.get("after_approval"))
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let revoke_note = variant_obj
                    .and_then(|v| v.get("revoke_note"))
                    .and_then(|v| v.as_str())
                    .or(Some("Sample reason from the organizing team."));
                EventNotificationMailer::build_speaker_submission_revoked(
                    settings,
                    &SpeakerSubmissionRevokedMail {
                        to: to_address,
                        recipient_name: &recipient_name,
                        email_pid: sample_email_pid,
                        event_title,
                        topic_title,
                        submission_pid: sample_submission_pid,
                        revoke_note,
                        after_approval,
                    },
                )
            }
            EmailNotificationType::SpeakerSubmissionRevisionRequested => {
                EventNotificationMailer::build_speaker_submission_revision_requested(
                    settings,
                    &SpeakerSubmissionRevisionRequestedMail {
                        to: to_address,
                        recipient_name: &recipient_name,
                        email_pid: sample_email_pid,
                        event_title,
                        topic_title,
                        submission_pid: sample_submission_pid,
                    },
                )
            }
            EmailNotificationType::AdminFinalizeReminder => {
                EventNotificationMailer::build_admin_finalize_reminder(
                    settings,
                    &AdminFinalizeReminderMail {
                        to: to_address,
                        recipient_name: &recipient_name,
                        email_pid: sample_email_pid,
                        event_pid,
                        event_title,
                        pending_count: 3,
                    },
                )
            }
            EmailNotificationType::AttendeeRegistrationRevoked => {
                let after_approval = variant_obj
                    .and_then(|v| v.get("after_approval"))
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let revoke_note = variant_obj
                    .and_then(|v| v.get("revoke_note"))
                    .and_then(|v| v.as_str())
                    .or(Some("Sample reason from the organizing team."));
                EventNotificationMailer::build_attendee_registration_revoked(
                    settings,
                    &AttendeeRegistrationRevokedMail {
                        to: to_address,
                        recipient_name: &recipient_name,
                        email_pid: sample_email_pid,
                        event_pid,
                        event_title,
                        revoke_note,
                        after_approval,
                    },
                )
            }
            EmailNotificationType::EventAnnouncement => {
                EventNotificationMailer::build_event_announcement(
                    settings,
                    &EventAnnouncementMail {
                        to: to_address,
                        recipient_name: &recipient_name,
                        email_pid: sample_email_pid,
                        event_pid,
                        event_title,
                        starts_at,
                        ends_at,
                        timezone,
                        location_type,
                        venue_name,
                        venue_address,
                        audience: AnnouncementAudience::AllConfirmed,
                        announcement_subject: "Cập nhật hướng dẫn check-in và lịch trình",
                        body_markdown: "Cửa check-in mở từ 08:30.\n\nVui lòng mang theo mã QR vé tham dự trong ứng dụng.",
                    },
                )
            }
            EmailNotificationType::CoSpeakerInvited => {
                EventNotificationMailer::build_co_speaker_invited(
                    settings,
                    &CoSpeakerInvitedMail {
                        to: to_address,
                        recipient_name: &recipient_name,
                        email_pid: sample_email_pid,
                        event_title,
                        topic_title: "Zero-Downtime Postgres Migrations",
                        inviter_name: "Minh",
                    },
                )
            }
            EmailNotificationType::PostEventFollowup => {
                let sample_part_pid = Uuid::from_u128(0x018f_0000_0000_7000_8000_0000_0000_009b);
                let role_variant = variant_obj
                    .and_then(|v| v.get("role"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("attendee");
                let has_materials = variant_obj
                    .and_then(|v| v.get("has_materials"))
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let feedback_window_open = variant_obj
                    .and_then(|v| v.get("feedback_window_open"))
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let has_personal_recap = variant_obj
                    .and_then(|v| v.get("has_personal_recap"))
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let attendee_participation_pid =
                    matches!(role_variant, "attendee" | "dual").then_some(sample_part_pid);
                let speaker_participation_pid =
                    matches!(role_variant, "speaker" | "dual").then_some(sample_submission_pid);
                let feedback_closes_at = ends_at + chrono::Duration::days(settings.feedback.window_days);
                EventNotificationMailer::build_post_event_followup_outbound(
                    settings,
                    &PostEventFollowupMail {
                        to: to_address,
                        recipient_name: &recipient_name,
                        user_pid: sample_user_pid,
                        email_pid: sample_email_pid,
                        event_pid,
                        event_title,
                        starts_at,
                        ends_at,
                        timezone,
                        location_type,
                        venue_name,
                        venue_address,
                        attendee_checked_in: attendee_participation_pid.is_some(),
                        attendee_participation_pid,
                        speaker_participation_pid,
                        primary_submission_pid: (role_variant == "speaker")
                            .then_some(sample_submission_pid),
                        has_event_recap: has_materials,
                        has_event_recording: has_materials,
                        shared_slides_count: if has_materials { 2 } else { 0 },
                        session_recordings_count: if has_materials { 1 } else { 0 },
                        session_repos_count: if has_materials { 1 } else { 0 },
                        has_personal_recap,
                        feedback_closes_at,
                        feedback_window_open,
                        sponsors: Vec::new(),
                    },
                )
                .map(|o| o.email)
            }
            EmailNotificationType::VolunteerApplicationReceived => {
                EventNotificationMailer::build_volunteer_application_received(
                    settings,
                    &crate::mailers::event_notifications::VolunteerApplicationReceivedMail {
                        to: to_address,
                        recipient_name: &recipient_name,
                        email_pid: sample_email_pid,
                        event_pid,
                        event_title,
                        starts_at,
                        ends_at,
                        timezone,
                        location_type,
                        venue_name,
                        venue_address,
                        role_title: "Check-in Desk",
                    },
                )
            }
            EmailNotificationType::VolunteerAssignmentReviewed => {
                let decision = if variant_obj
                    .and_then(|v| v.get("decision"))
                    .and_then(|v| v.as_str())
                    == Some("decline")
                {
                    crate::models::event_volunteer_assignments::VolunteerReviewDecision::Decline
                } else {
                    crate::models::event_volunteer_assignments::VolunteerReviewDecision::Approve
                };
                EventNotificationMailer::build_volunteer_assignment_reviewed(
                    settings,
                    &crate::mailers::event_notifications::VolunteerAssignmentReviewedMail {
                        to: to_address,
                        recipient_name: &recipient_name,
                        email_pid: sample_email_pid,
                        event_pid,
                        event_title,
                        starts_at,
                        ends_at,
                        timezone,
                        location_type,
                        venue_name,
                        venue_address,
                        role_title: "Check-in Desk",
                        decision,
                        briefing_note: Some("Please arrive 30 minutes early for desk setup."),
                    },
                )
            }
            EmailNotificationType::VolunteerAssignmentCompleted => {
                EventNotificationMailer::build_volunteer_assignment_completed_outbound(
                    settings,
                    &crate::mailers::event_notifications::VolunteerAssignmentCompletedMail {
                        to: to_address,
                        recipient_name: &recipient_name,
                        user_pid: sample_user_pid,
                        email_pid: sample_email_pid,
                        event_title,
                        role_title: "Check-in Desk",
                    },
                )
                .map(|o| o.email)
            }
            EmailNotificationType::VolunteerReminder => {
                EventNotificationMailer::build_volunteer_reminder_outbound(
                    settings,
                    &crate::mailers::event_notifications::VolunteerReminderMail {
                        to: to_address,
                        recipient_name: &recipient_name,
                        user_pid: sample_user_pid,
                        email_pid: sample_email_pid,
                        event_pid,
                        event_title,
                        starts_at,
                        ends_at,
                        timezone,
                        location_type,
                        venue_name,
                        venue_address,
                        role_title: "Check-in Desk",
                        briefing_note: Some("Bring your volunteer lanyard to the main lobby."),
                    },
                )
                .map(|o| o.email)
            }
            EmailNotificationType::TopicRequestStatusChanged => {
                let status_variant = variant_obj
                    .and_then(|v| v.get("status"))
                    .and_then(|v| v.as_str())
                    .filter(|s| matches!(*s, "accepted_for_cfp" | "scheduled"))
                    .unwrap_or("accepted_for_cfp");
                let sample_topic_pid = Uuid::from_u128(0x018f_0000_0000_7000_8000_0000_0000_009c);
                EventNotificationMailer::build_topic_request_status_changed_outbound(
                    settings,
                    &TopicRequestStatusChangedMail {
                        to: to_address,
                        recipient_name: &recipient_name,
                        user_pid: sample_user_pid,
                        email_pid: sample_email_pid,
                        topic_pid: sample_topic_pid,
                        topic_title: "Zero-Downtime Postgres Schema Migrations",
                        status: status_variant,
                        event_pid: Some(event_pid),
                        event_title: Some(event_title),
                        moderation_note: Some("High community demand — ready for CFP proposals!"),
                    },
                )
                .map(|o| o.email)
            }
        },
    }?;

    let outbound = if let Some(qr) = inline_qr {
        OutboundEmail::with_inline_resources(
            email,
            vec![
                crate::mailers::event_notifications::InlineEmailResource::new(
                    qr.content_id,
                    ticket_qr::QR_INLINE_CONTENT_TYPE,
                    Some(ticket_qr::QR_INLINE_FILENAME.to_string()),
                    qr.png.into_png_bytes(),
                ),
            ],
        )
    } else {
        OutboundEmail::plain(email)
    };
    Ok(PreviewRenderedEmail {
        outbound,
        demo_qr_png_base64,
    })
}

/// `POST /api/v1/admin/emails/preview` (`API-103`, Finding 14 §3.1).
pub async fn preview_template(
    ctx: &AppContext,
    email_type: &str,
    event_id: Option<Uuid>,
    recipient_name: Option<String>,
    variant: Option<serde_json::Value>,
) -> Result<serde_json::Value, AppError> {
    let settings = AppSettings::get(ctx)?;
    ensure_enabled(&settings)?;
    let kind = ManualEmailKind::parse(email_type)?;
    let rendered = render_preview_or_test_email(
        ctx,
        &settings,
        &PreviewRenderRequest {
            kind,
            to_address: "preview@example.test",
            event_id,
            recipient_name: recipient_name.as_deref(),
            variant: variant.as_ref(),
            inline_cid_for_smtp: false,
        },
    )
    .await?;
    let email = inject_test_banner(rendered.outbound.email);
    let mut payload = json!({
        "email_type": email_type.trim(),
        "family": kind.family(),
        "subject": email.subject,
        "text": email.text,
        "html": email.html,
    });
    if let (Some(obj), Some(qr_b64)) = (payload.as_object_mut(), rendered.demo_qr_png_base64) {
        obj.insert(
            "preview_qr_ticket_id".to_string(),
            json!(DEMO_PREVIEW_TICKET_ID_DISPLAY),
        );
        obj.insert(
            "preview_qr_payload".to_string(),
            json!(DEMO_PREVIEW_QR_PAYLOAD),
        );
        obj.insert("preview_qr_png_base64".to_string(), json!(qr_b64));
    }
    Ok(payload)
}

async fn check_admin_test_rate_limit(
    admin_user_id: i64,
    max_per_window: u32,
    window_secs: u64,
) -> Result<(), AppError> {
    let window = Duration::from_secs(window_secs.max(1));
    let max_count = usize::try_from(max_per_window.max(1)).unwrap_or(10);
    let now = Instant::now();
    let mut guard = admin_test_window().lock().await;
    let entries = guard.entry(admin_user_id).or_default();
    entries.retain(|ts| now.saturating_duration_since(*ts) < window);
    if entries.len() >= max_count {
        let retry_after = entries
            .first()
            .map(|oldest| {
                window
                    .saturating_sub(now.saturating_duration_since(*oldest))
                    .as_secs()
                    .max(1)
            })
            .unwrap_or(60);
        return Err(AppError::TooManyRequests {
            retry_after_seconds: retry_after,
        });
    }
    entries.push(now);
    Ok(())
}

/// `POST /api/v1/admin/emails/send-test` (`API-104`, Finding 14 §3.2).
pub async fn send_test_email(
    ctx: &AppContext,
    admin_user_id: i64,
    email_type: &str,
    to_email: Option<String>,
    variant: Option<serde_json::Value>,
) -> Result<serde_json::Value, AppError> {
    send_test_email_with_options(
        ctx,
        admin_user_id,
        email_type,
        None,
        None,
        to_email,
        variant,
    )
    .await
}

/// Full `API-104` handler supporting optional `event_id` and `recipient_name`.
pub async fn send_test_email_with_options(
    ctx: &AppContext,
    admin_user_id: i64,
    email_type: &str,
    event_id: Option<Uuid>,
    recipient_name: Option<String>,
    to_email: Option<String>,
    variant: Option<serde_json::Value>,
) -> Result<serde_json::Value, AppError> {
    let settings = AppSettings::get(ctx)?;
    ensure_enabled(&settings)?;
    let kind = ManualEmailKind::parse(email_type)?;

    let admin_user = users::Entity::find_by_id(admin_user_id)
        .one(&ctx.db)
        .await?
        .ok_or(AppError::Unauthorized)?;
    if admin_user.account_status()? != AccountStatus::Active || admin_user.role()? != Role::Admin {
        return Err(AppError::Forbidden);
    }

    let target_email = match to_email.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(addr) => {
            if !addr.contains('@')
                || addr.len() > 254
                || addr.chars().any(char::is_control)
                || addr.contains(char::is_whitespace)
            {
                return Err(AppError::validation(
                    "to_email",
                    "invalid_email",
                    "The test recipient email address is invalid.",
                ));
            }
            addr.to_lowercase()
        }
        None => admin_user.email.clone(),
    };

    if !settings.admin_manual_email.test_allow_any_recipient {
        let allowed_admin = ctx
            .db
            .query_one_raw(stmt(
                r"SELECT 1 FROM users
                  WHERE lower(email) = lower($1::text)
                    AND role = 'admin'
                    AND status = 'active'
                  LIMIT 1",
                vec![target_email.clone().into()],
            ))
            .await?;
        if allowed_admin.is_none() {
            return Err(AppError::TestRecipientRestricted);
        }
    }

    check_admin_test_rate_limit(
        admin_user_id,
        settings.admin_manual_email.test_max_per_window,
        settings.admin_manual_email.test_window_seconds,
    )
    .await?;

    if let Ok(limiter) = RateLimiter::get(ctx) {
        let wait = Duration::from_secs(settings.notifications.rate_limit_max_wait_seconds);
        if !limiter.acquire_within(&ctx.db, wait).await? {
            return Err(AppError::TooManyRequests {
                retry_after_seconds: 1,
            });
        }
    }

    let default_name = recipient_name.or_else(|| Some(admin_user.name.clone()));
    let rendered = render_preview_or_test_email(
        ctx,
        &settings,
        &PreviewRenderRequest {
            kind,
            to_address: &target_email,
            event_id,
            recipient_name: default_name.as_deref(),
            variant: variant.as_ref(),
            inline_cid_for_smtp: true,
        },
    )
    .await?;
    let mut outbound = inject_test_banner_outbound(rendered.outbound);
    outbound.email.to = target_email.clone();

    let send_timeout = Duration::from_secs(settings.notifications.send_timeout_seconds);
    match tokio::time::timeout(
        send_timeout,
        EventNotificationMailer::deliver_outbound(ctx, &outbound),
    )
    .await
    {
        Ok(Ok(())) => {}
        Ok(Err(err)) => {
            return Err(AppError::ServiceUnavailable(format!(
                "test email SMTP delivery failed: {err}"
            )));
        }
        Err(_) => {
            return Err(AppError::ServiceUnavailable(
                "test email SMTP delivery timed out".to_string(),
            ));
        }
    }

    Ok(json!({
        "sent": true,
        "email_type": email_type.trim(),
        "to_email_masked": mask_email(&target_email),
        "subject": outbound.email.subject,
    }))
}

/// `POST /api/v1/admin/emails/dispatch` (`API-105`, Finding 14 §3.3).
pub async fn dispatch_operational(
    ctx: &AppContext,
    email_type: &str,
    scope: &str,
    user_id: Option<Uuid>,
    event_id: Option<Uuid>,
) -> Result<serde_json::Value, AppError> {
    dispatch_operational_with_submission(ctx, email_type, scope, user_id, event_id, None).await
}

/// Full `API-105` operational dispatch supporting optional `submission_id` disambiguator.
pub async fn dispatch_operational_with_submission(
    ctx: &AppContext,
    email_type: &str,
    scope: &str,
    user_id: Option<Uuid>,
    event_id: Option<Uuid>,
    submission_id: Option<Uuid>,
) -> Result<serde_json::Value, AppError> {
    let settings = AppSettings::get(ctx)?;
    ensure_enabled(&settings)?;
    let kind = ManualEmailKind::parse(email_type)?;
    let scope = match scope.trim() {
        "" | "single_user" => "single_user",
        "event_audience" => "event_audience",
        _ => {
            return Err(AppError::validation(
                "scope",
                "invalid_scope",
                "The scope must be single_user or event_audience.",
            ));
        }
    };

    match kind {
        ManualEmailKind::Auth(auth_kind) => {
            if scope != "single_user" {
                return Err(AppError::validation(
                    "scope",
                    "invalid_scope",
                    "Verification emails only support the single_user scope.",
                ));
            }
            if event_id.is_some() {
                return Err(AppError::validation(
                    "event_id",
                    "unexpected_field",
                    "Verification emails do not accept event_id.",
                ));
            }
            let Some(user_pid) = user_id else {
                return Err(AppError::validation(
                    "user_id",
                    "required",
                    "Select a user to receive the verification email.",
                ));
            };
            dispatch_auth_operational(ctx, &settings, email_type.trim(), auth_kind, user_pid).await
        }
        ManualEmailKind::Notification(notif_type) => {
            let Some(event_pid) = event_id else {
                return Err(AppError::validation(
                    "event_id",
                    "required",
                    "Select an event.",
                ));
            };
            if scope == "event_audience" {
                if user_id.is_some() {
                    return Err(AppError::validation(
                        "user_id",
                        "unexpected_field",
                        "The event_audience scope does not accept user_id.",
                    ));
                }
                dispatch_event_audience_fanout(ctx, email_type.trim(), notif_type, event_pid).await
            } else {
                let Some(user_pid) = user_id else {
                    return Err(AppError::validation(
                        "user_id",
                        "required",
                        "Select a recipient.",
                    ));
                };
                dispatch_single_recipient_notification(
                    ctx,
                    &settings,
                    notif_type,
                    event_pid,
                    user_pid,
                    submission_id,
                )
                .await
            }
        }
    }
}

async fn dispatch_auth_operational(
    ctx: &AppContext,
    settings: &AppSettings,
    email_type: &str,
    auth_kind: AuthEmailKind,
    user_pid: Uuid,
) -> Result<serde_json::Value, AppError> {
    let tx = begin_locking_tx(&ctx.db).await?;
    let user = users::Model::find_by_pid_for_update(&tx, user_pid)
        .await?
        .ok_or(AppError::NotFound)?;

    if user.account_status()? != AccountStatus::Active {
        return Err(AppError::UserNotActive);
    }

    let now = Utc::now().fixed_offset();
    let cooldown_secs = settings.auth.email_resend_cooldown_seconds.max(0);
    let check_cooldown = |last_requested: Option<chrono::DateTime<chrono::FixedOffset>>| {
        if cooldown_secs > 0 {
            if let Some(prev) = last_requested {
                let elapsed = (now - prev).num_seconds();
                if elapsed < cooldown_secs {
                    let retry_after = u64::try_from((cooldown_secs - elapsed).max(1)).unwrap_or(1);
                    return Err(AppError::TooManyRequests {
                        retry_after_seconds: retry_after,
                    });
                }
            }
        }
        Ok(())
    };

    let recipient_email = user.email.clone();
    let user_id_num = user.id;
    let suppression_target = match auth_kind {
        AuthEmailKind::EmailChangeConfirm => user.pending_email.as_deref().unwrap_or(&user.email),
        _ => &user.email,
    };
    if crate::models::email_suppressions::Model::is_suppressed(&tx, suppression_target).await? {
        return Err(AppError::RecipientEmailSuppressed);
    }

    let generation = match auth_kind {
        AuthEmailKind::Verification => {
            if user.email_verified_at.is_some() {
                return Err(AppError::AlreadyVerified);
            }
            check_cooldown(user.email_verification_requested_at)?;
            let next_gen = user.email_verification_generation.saturating_add(1);
            let mut am = user.into_active_model();
            am.email_verification_generation = Set(next_gen);
            am.email_verification_requested_at = Set(Some(now));
            am.email_verification_sent_at = Set(None);
            am.email_verification_purpose = Set(Some(
                VerificationPurpose::AccountVerification
                    .as_str()
                    .to_string(),
            ));
            am.update(&tx).await?;
            next_gen
        }
        AuthEmailKind::PasswordReset => {
            if user.email_verified_at.is_none() {
                return Err(AppError::UserEmailNotVerified);
            }
            let policy = email_ownership_policies::load_effective_policy(&tx).await?;
            if policy.require_email_ownership_for_password_reset
                && user.email_ownership_verified_at.is_none()
            {
                return Err(AppError::EmailOwnershipUnproven);
            }
            check_cooldown(user.reset_requested_at)?;
            let next_gen = user.password_reset_generation.saturating_add(1);
            let mut am = user.into_active_model();
            am.password_reset_generation = Set(next_gen);
            am.reset_requested_at = Set(Some(now));
            am.reset_sent_at = Set(None);
            am.update(&tx).await?;
            next_gen
        }
        AuthEmailKind::EmailOwnership => {
            if user.email_verified_at.is_none() {
                return Err(AppError::UserEmailNotVerified);
            }
            if user.email_ownership_verified_at.is_some() {
                return Err(AppError::EmailOwnershipAlreadyProven);
            }
            check_cooldown(user.email_verification_requested_at)?;
            let next_gen = user.email_verification_generation.saturating_add(1);
            let token_version = user.token_version;
            let mut am = user.into_active_model();
            am.email_verification_generation = Set(next_gen);
            am.email_verification_requested_at = Set(Some(now));
            am.email_verification_sent_at = Set(None);
            am.email_verification_purpose = Set(Some(
                VerificationPurpose::EmailOwnership.as_str().to_string(),
            ));
            am.email_ownership_request_tv = Set(Some(token_version));
            am.update(&tx).await?;
            next_gen
        }
        AuthEmailKind::EmailChangeConfirm | AuthEmailKind::EmailChangeNotice => {
            if user.email_verified_at.is_none() {
                return Err(AppError::UserEmailNotVerified);
            }
            if user.pending_email.is_none() {
                return Err(AppError::InvalidStateTransition {
                    from: "no_pending_email_change".to_string(),
                    to: email_type.to_string(),
                });
            }
            check_cooldown(user.email_change_requested_at)?;
            let next_gen = user.email_change_generation.saturating_add(1);
            let token_version = user.token_version;
            let mut am = user.into_active_model();
            am.email_change_generation = Set(next_gen);
            am.email_change_requested_at = Set(Some(now));
            if auth_kind == AuthEmailKind::EmailChangeConfirm {
                am.email_change_sent_at = Set(None);
            } else {
                am.email_change_notice_sent_at = Set(None);
            }
            am.email_change_request_tv = Set(Some(token_version));
            am.update(&tx).await?;
            next_gen
        }
    };

    tx.commit().await?;
    realtime::publish(
        ctx,
        RealtimeModule::Announcements,
        "admin:notifications",
        EventAudience::AdminOnly,
    );

    let args = AuthEmailArgs {
        user_id: user_id_num,
        kind: auth_kind,
        generation,
    };
    if let Err(err) = enqueue_auth_email(ctx, args).await {
        tracing::warn!(
            user_pid = %user_pid,
            kind = auth_kind.as_str(),
            generation,
            error = %err,
            "manual auth email post-commit enqueue failed; auth_email_sweep will recover"
        );
    }

    Ok(json!({
        "kind": "auth_queued",
        "email_type": email_type,
        "user_id": user_pid,
        "recipient_email_masked": mask_email(&recipient_email),
    }))
}

async fn dispatch_event_audience_fanout(
    ctx: &AppContext,
    email_type: &str,
    notif_type: EmailNotificationType,
    event_pid: Uuid,
) -> Result<serde_json::Value, AppError> {
    let tx = begin_locking_tx(&ctx.db).await?;
    let event = events::Model::find_by_pid_for_update(&tx, event_pid)
        .await?
        .ok_or(AppError::NotFound)?;

    let now = Utc::now();
    let (outbox_event_type, dedupe_key, payload, bound_sql) = match notif_type {
        EmailNotificationType::EventPublished => {
            if event.status != "published" {
                return Err(AppError::EventStatusMismatch);
            }
            (
                EVENT_PUBLISHED,
                event_published_dedupe_key(event.id),
                json!({ "event_pid": event.pid }),
                "SELECT COALESCE(max(id), 0) FROM users".to_string(),
            )
        }
        EmailNotificationType::EventCancelled => {
            if event.status != "cancelled" {
                return Err(AppError::EventStatusMismatch);
            }
            (
                EVENT_CANCELLED,
                event_cancelled_dedupe_key(event.id),
                json!({ "event_pid": event.pid }),
                format!(
                    "SELECT COALESCE(max(id), 0) FROM event_participations WHERE event_id = {}",
                    event.id
                ),
            )
        }
        EmailNotificationType::EventScheduleChanged => {
            if event.status != "published" {
                return Err(AppError::EventStatusMismatch);
            }
            if event.starts_at <= now {
                return Err(AppError::EventAlreadyStarted);
            }
            (
                EVENT_SCHEDULE_CHANGED,
                event_schedule_changed_dedupe_key(event.id, event.schedule_revision),
                json!({
                    "event_pid": event.pid,
                    "schedule_revision": event.schedule_revision,
                }),
                format!(
                    "SELECT COALESCE(max(id), 0) FROM event_participations WHERE event_id = {}",
                    event.id
                ),
            )
        }
        EmailNotificationType::EventReminder24h => {
            if event.status != "published" {
                return Err(AppError::EventStatusMismatch);
            }
            if event.starts_at <= now {
                return Err(AppError::EventAlreadyStarted);
            }
            (
                EVENT_REMINDER_24H,
                event_reminder_24h_dedupe_key(event.id),
                json!({ "event_pid": event.pid }),
                format!(
                    "SELECT COALESCE(max(id), 0) FROM event_participations WHERE event_id = {}",
                    event.id
                ),
            )
        }
        EmailNotificationType::PostEventFollowup => {
            if event.status != "completed" {
                return Err(AppError::EventStatusMismatch);
            }
            (
                EVENT_POST_EVENT_FOLLOWUP,
                event_post_event_followup_dedupe_key(event.id),
                json!({ "event_pid": event.pid }),
                format!(
                    "SELECT COALESCE(max(id), 0) FROM event_participations WHERE event_id = {}",
                    event.id
                ),
            )
        }
        EmailNotificationType::RsvpReconfirmationRequest => {
            if event.status != "published" {
                return Err(AppError::EventStatusMismatch);
            }
            if event.starts_at <= now {
                return Err(AppError::EventAlreadyStarted);
            }
            (
                EVENT_RSVP_RECONFIRMATION_OPEN,
                event_rsvp_reconfirmation_open_dedupe_key(event.id, event.schedule_revision),
                json!({ "event_pid": event.pid, "schedule_revision": event.schedule_revision }),
                format!(
                    "SELECT COALESCE(max(id), 0) FROM event_participations WHERE event_id = {}",
                    event.id
                ),
            )
        }
        _ => {
            return Err(AppError::validation(
                "scope",
                "invalid_scope",
                "This email type only supports single-recipient delivery (single_user).",
            ));
        }
    };

    let existing = outbox_entity::Entity::find()
        .filter(outbox_entity::Column::DedupeKey.eq(&dedupe_key))
        .lock_exclusive()
        .one(&tx)
        .await?;
    if let Some(ref row) = existing {
        if row.status == "pending" || row.status == "processing" {
            return Err(AppError::OutboxAlreadyInFlight);
        }
    }

    let sql = format!(
        "INSERT INTO outbox_events \
           (event_type, aggregate_type, aggregate_id, dedupe_key, payload, \
            status, attempts, fanout_cursor, fanout_upper_bound, \
            available_at, queued_at, created_at, updated_at) \
         VALUES ($1::text, $2::text, $3::bigint, $4::text, $5::jsonb, \
                 'pending', 0, 0, ({bound_sql}), now(), now(), now(), now()) \
         ON CONFLICT (dedupe_key) DO UPDATE \
            SET status = 'pending', \
                attempts = 0, \
                fanout_cursor = 0, \
                fanout_upper_bound = ({bound_sql}), \
                payload = EXCLUDED.payload, \
                available_at = now(), \
                queued_at = now(), \
                processed_at = NULL, \
                failed_at = NULL, \
                last_error = NULL, \
                lease_token = NULL, \
                lease_expires_at = NULL, \
                updated_at = now() \
          WHERE outbox_events.status IN ('processed', 'failed') \
         RETURNING id"
    );
    let row = tx
        .query_one_raw(stmt(
            &sql,
            vec![
                outbox_event_type.into(),
                AGGREGATE_EVENT.into(),
                event.id.into(),
                dedupe_key.into(),
                payload.into(),
            ],
        ))
        .await?
        .ok_or(AppError::OutboxAlreadyInFlight)?;
    let outbox_id: i64 = row.try_get("", "id")?;

    tx.commit().await?;
    outbox_svc::enqueue_after_commit(ctx, outbox_id).await;
    realtime::publish(
        ctx,
        RealtimeModule::Announcements,
        "admin:notifications",
        EventAudience::AdminOnly,
    );

    Ok(json!({
        "kind": "fanout_queued",
        "email_type": email_type,
        "event_id": event.pid,
        "outbox_status": "pending",
    }))
}

async fn check_recipient_base_eligibility<C: ConnectionTrait>(
    db: &C,
    user: &users::Model,
) -> Result<(), AppError> {
    if user.account_status()? != AccountStatus::Active {
        return Err(AppError::UserNotActive);
    }
    if user.email_verified_at.is_none() {
        return Err(AppError::UserEmailNotVerified);
    }
    let policy = email_ownership_policies::load_effective_policy(db).await?;
    if policy.require_email_ownership_for_event_emails && user.email_ownership_verified_at.is_none()
    {
        return Err(AppError::EmailOwnershipUnproven);
    }
    if crate::models::email_suppressions::Model::is_suppressed(db, &user.email).await? {
        return Err(AppError::RecipientEmailSuppressed);
    }
    Ok(())
}

async fn resolve_and_validate_single_recipient_dedupe_key<C: ConnectionTrait>(
    db: &C,
    notif_type: EmailNotificationType,
    event: &events::Model,
    user: &users::Model,
    submission_pid: Option<Uuid>,
) -> Result<String, AppError> {
    check_recipient_base_eligibility(db, user).await?;
    let now = Utc::now();

    match notif_type {
        EmailNotificationType::EventCancelled => {
            if event.status != "cancelled" {
                return Err(AppError::EventStatusMismatch);
            }
        }
        EmailNotificationType::PostEventFollowup => {
            if event.status != "completed" {
                return Err(AppError::EventStatusMismatch);
            }
        }
        EmailNotificationType::RsvpReconfirmationAutoReleased => {
            if !matches!(event.status.as_str(), "published" | "completed") {
                return Err(AppError::EventStatusMismatch);
            }
        }
        _ => {
            if event.status != "published" {
                return Err(AppError::EventStatusMismatch);
            }
        }
    }

    match notif_type {
        EmailNotificationType::EventPublished => {
            let pref = notification_preferences::Entity::find()
                .filter(notification_preferences::Column::UserId.eq(user.id))
                .filter(notification_preferences::Column::NotificationType.eq(TYPE_EVENT_PUBLISHED))
                .filter(notification_preferences::Column::SeriesId.is_null())
                .filter(notification_preferences::Column::TopicTag.is_null())
                .one(db)
                .await?;
            let scoped_match = if let Some(sid) = event.series_id {
                notification_preferences::Entity::find()
                    .filter(notification_preferences::Column::UserId.eq(user.id))
                    .filter(
                        notification_preferences::Column::NotificationType.eq(TYPE_EVENT_PUBLISHED),
                    )
                    .filter(notification_preferences::Column::SeriesId.eq(sid))
                    .filter(notification_preferences::Column::EmailEnabled.eq(true))
                    .one(db)
                    .await?
                    .is_some()
            } else {
                false
            } || if !event.topic_tags.is_empty() {
                notification_preferences::Entity::find()
                    .filter(notification_preferences::Column::UserId.eq(user.id))
                    .filter(
                        notification_preferences::Column::NotificationType.eq(TYPE_EVENT_PUBLISHED),
                    )
                    .filter(
                        notification_preferences::Column::TopicTag.is_in(event.topic_tags.clone()),
                    )
                    .filter(notification_preferences::Column::EmailEnabled.eq(true))
                    .one(db)
                    .await?
                    .is_some()
            } else {
                false
            };
            if !(pref.is_some_and(|p| p.email_enabled) || scoped_match) {
                return Err(AppError::RecipientOptedOut);
            }
            Ok(recipient_dedupe_key(
                TYPE_EVENT_PUBLISHED,
                event.id,
                user.id,
            ))
        }
        EmailNotificationType::EventCancelled => {
            let parts = event_participations::Entity::find()
                .filter(event_participations::Column::EventId.eq(event.id))
                .filter(event_participations::Column::UserId.eq(user.id))
                .all(db)
                .await?;
            if parts.is_empty() {
                return Err(AppError::ParticipationNotFound);
            }
            let eligible = parts.iter().any(|p| {
                matches!(
                    (p.participation_type.as_str(), p.status.as_str()),
                    ("attendee", "registered" | "pending") | ("speaker", "approved" | "pending")
                )
            });
            if !eligible {
                return Err(AppError::ParticipationStatusMismatch);
            }
            Ok(event_cancelled_recipient_dedupe_key(event.id, user.id))
        }
        EmailNotificationType::EventScheduleChanged => {
            if event.starts_at <= now {
                return Err(AppError::EventAlreadyStarted);
            }
            ensure_confirmed_participant(db, event.id, user.id).await?;
            Ok(event_schedule_changed_recipient_dedupe_key(
                event.id,
                event.schedule_revision,
                user.id,
            ))
        }
        EmailNotificationType::EventReminder24h => {
            if event.starts_at <= now {
                return Err(AppError::EventAlreadyStarted);
            }
            ensure_confirmed_participant(db, event.id, user.id).await?;
            Ok(event_reminder_24h_recipient_dedupe_key(event.id, user.id))
        }
        EmailNotificationType::PostEventFollowup => {
            validate_post_event_followup_recipient(db, event.id, user.id).await?;
            Ok(recipient_dedupe_key(
                TYPE_POST_EVENT_FOLLOWUP,
                event.id,
                user.id,
            ))
        }
        EmailNotificationType::RsvpReconfirmationRequest => {
            if event.starts_at <= now {
                return Err(AppError::EventAlreadyStarted);
            }
            let part = event_participations::Entity::find()
                .filter(event_participations::Column::EventId.eq(event.id))
                .filter(event_participations::Column::UserId.eq(user.id))
                .filter(event_participations::Column::ParticipationType.eq("attendee"))
                .filter(event_participations::Column::Status.eq("registered"))
                .one(db)
                .await?
                .ok_or(AppError::ParticipationStatusMismatch)?;
            if !matches!(
                part.reconfirmation_status.as_str(),
                "pending" | "not_requested"
            ) {
                return Err(AppError::ParticipationStatusMismatch);
            }
            Ok(rsvp_reconfirmation_recipient_dedupe_key(
                event.id,
                event.schedule_revision,
                user.id,
            ))
        }
        EmailNotificationType::RsvpReconfirmationAutoReleased => {
            let part = event_participations::Entity::find()
                .filter(event_participations::Column::EventId.eq(event.id))
                .filter(event_participations::Column::UserId.eq(user.id))
                .filter(event_participations::Column::ParticipationType.eq("attendee"))
                .filter(event_participations::Column::Status.eq("cancelled"))
                .filter(event_participations::Column::ReconfirmationStatus.eq("auto_released"))
                .one(db)
                .await?
                .ok_or(AppError::ParticipationStatusMismatch)?;
            let _ = part;
            Ok(rsvp_reconfirmation_auto_released_recipient_dedupe_key(
                event.id,
                event.schedule_revision,
                user.id,
            ))
        }
        EmailNotificationType::AttendeeApplicationReceived => {
            let (part, app) = find_latest_attendee_with_app(db, event.id, user.id).await?;
            if part.status != "pending" {
                return Err(AppError::ParticipationStatusMismatch);
            }
            Ok(attendee_application_received_dedupe_key(app.id))
        }
        EmailNotificationType::AttendeeApplicationReviewed => {
            let (part, app) = find_latest_attendee_with_app(db, event.id, user.id).await?;
            let decision = match part.status.as_str() {
                "registered" => ApplicationDecision::Approved,
                "rejected" => ApplicationDecision::Rejected,
                _ => return Err(AppError::ParticipationStatusMismatch),
            };
            Ok(attendee_application_reviewed_dedupe_key(app.id, decision))
        }
        EmailNotificationType::AttendeeRegistrationRevoked => {
            let (part, app) = find_latest_attendee_with_app(db, event.id, user.id).await?;
            if part.status != "revoked"
                || part.cancelled_by.as_deref() != Some("admin")
                || !matches!(
                    part.cancelled_from_status.as_deref(),
                    Some("pending" | "registered")
                )
            {
                return Err(AppError::ParticipationStatusMismatch);
            }
            Ok(format!("attendee_registration_revoked:{}", app.id))
        }
        EmailNotificationType::SpeakerSubmissionReceived => {
            let (part, sub) =
                find_latest_speaker_submission(db, event.id, user.id, submission_pid).await?;
            if part.status != "pending" {
                return Err(AppError::ParticipationStatusMismatch);
            }
            Ok(speaker_submission_received_dedupe_key(sub.id))
        }
        EmailNotificationType::SpeakerSubmissionReviewed => {
            let (part, sub) =
                find_latest_speaker_submission(db, event.id, user.id, submission_pid).await?;
            let decision = match part.status.as_str() {
                "approved" => SpeakerReviewDecision::Approved,
                "rejected" => SpeakerReviewDecision::Rejected,
                _ => return Err(AppError::ParticipationStatusMismatch),
            };
            Ok(speaker_submission_reviewed_dedupe_key(sub.id, decision))
        }
        EmailNotificationType::SpeakerSubmissionRevoked => {
            let (part, sub) =
                find_latest_speaker_submission(db, event.id, user.id, submission_pid).await?;
            if part.status != "revoked" {
                return Err(AppError::ParticipationStatusMismatch);
            }
            Ok(speaker_submission_revoked_dedupe_key(sub.id))
        }
        EmailNotificationType::SpeakerSubmissionRevisionRequested => {
            let (part, sub) =
                find_latest_speaker_submission(db, event.id, user.id, submission_pid).await?;
            if part.status != "revision_requested" {
                return Err(AppError::ParticipationStatusMismatch);
            }
            Ok(speaker_submission_revision_requested_dedupe_key(
                sub.id,
                sub.revision_count.max(1),
            ))
        }
        EmailNotificationType::AdminFinalizeReminder
        | EmailNotificationType::EventAnnouncement
        | EmailNotificationType::CoSpeakerInvited
        | EmailNotificationType::VolunteerApplicationReceived
        | EmailNotificationType::VolunteerAssignmentReviewed
        | EmailNotificationType::VolunteerAssignmentCompleted
        | EmailNotificationType::VolunteerReminder
        | EmailNotificationType::TopicRequestStatusChanged => Err(AppError::validation(
            "email_type",
            "invalid_email_type",
            "This email type is managed automatically by the system.",
        )),
    }
}

async fn ensure_confirmed_participant<C: ConnectionTrait>(
    db: &C,
    event_id: i64,
    user_id: i64,
) -> Result<(), AppError> {
    let parts = event_participations::Entity::find()
        .filter(event_participations::Column::EventId.eq(event_id))
        .filter(event_participations::Column::UserId.eq(user_id))
        .all(db)
        .await?;
    if parts.is_empty() {
        return Err(AppError::ParticipationNotFound);
    }
    let confirmed = parts.iter().any(|p| {
        matches!(
            (p.participation_type.as_str(), p.status.as_str()),
            ("attendee", "registered") | ("speaker", "approved") | ("co_speaker", "approved")
        )
    });
    if !confirmed {
        return Err(AppError::ParticipationStatusMismatch);
    }
    Ok(())
}

async fn validate_post_event_followup_recipient<C: ConnectionTrait>(
    db: &C,
    event_id: i64,
    user_id: i64,
) -> Result<(), AppError> {
    let opted_out = notification_preferences::Entity::find()
        .filter(notification_preferences::Column::UserId.eq(user_id))
        .filter(notification_preferences::Column::NotificationType.eq(TYPE_POST_EVENT_FOLLOWUP))
        .filter(notification_preferences::Column::SeriesId.is_null())
        .filter(notification_preferences::Column::TopicTag.is_null())
        .one(db)
        .await?
        .is_some_and(|p| !p.email_enabled);
    if opted_out {
        return Err(AppError::RecipientOptedOut);
    }
    if email_svc::recheck::resolve_post_event_followup_role(db, event_id, user_id)
        .await?
        .is_none()
    {
        let has_any_part = event_participations::Entity::find()
            .filter(event_participations::Column::EventId.eq(event_id))
            .filter(event_participations::Column::UserId.eq(user_id))
            .one(db)
            .await?
            .is_some();
        return Err(if has_any_part {
            AppError::ParticipationStatusMismatch
        } else {
            AppError::ParticipationNotFound
        });
    }
    Ok(())
}

async fn find_latest_attendee_with_app<C: ConnectionTrait>(
    db: &C,
    event_id: i64,
    user_id: i64,
) -> Result<(event_participations::Model, attendee_applications::Model), AppError> {
    let part = event_participations::Entity::find()
        .filter(event_participations::Column::EventId.eq(event_id))
        .filter(event_participations::Column::UserId.eq(user_id))
        .filter(event_participations::Column::ParticipationType.eq("attendee"))
        .order_by_desc(event_participations::Column::Id)
        .one(db)
        .await?
        .ok_or(AppError::ParticipationNotFound)?;
    let app = attendee_applications::Entity::find()
        .filter(attendee_applications::Column::ParticipationId.eq(part.id))
        .one(db)
        .await?
        .ok_or(AppError::ParticipationNotFound)?;
    Ok((part, app))
}

async fn find_latest_speaker_submission<C: ConnectionTrait>(
    db: &C,
    event_id: i64,
    user_id: i64,
    submission_pid: Option<Uuid>,
) -> Result<(event_participations::Model, speaker_submissions::Model), AppError> {
    let parts = event_participations::Entity::find()
        .filter(event_participations::Column::EventId.eq(event_id))
        .filter(event_participations::Column::UserId.eq(user_id))
        .filter(event_participations::Column::ParticipationType.eq("speaker"))
        .order_by_desc(event_participations::Column::Id)
        .all(db)
        .await?;
    if parts.is_empty() {
        return Err(AppError::ParticipationNotFound);
    }
    for part in parts {
        let mut query = speaker_submissions::Entity::find()
            .filter(speaker_submissions::Column::ParticipationId.eq(part.id));
        if let Some(pid) = submission_pid {
            query = query.filter(speaker_submissions::Column::Pid.eq(pid));
        }
        if let Some(sub) = query.one(db).await? {
            return Ok((part, sub));
        }
    }
    Err(AppError::ParticipationNotFound)
}

async fn upsert_or_reset_email_row_in_tx(
    tx: &DatabaseTransaction,
    settings: &AppSettings,
    notif_type: EmailNotificationType,
    user: &users::Model,
    event_id: Option<i64>,
    dedupe_key: &str,
) -> Result<email_entity::Model, AppError> {
    let existing = email_entity::Entity::find()
        .filter(email_entity::Column::DedupeKey.eq(dedupe_key))
        .lock_exclusive()
        .one(tx)
        .await?;

    if let Some(row) = existing {
        return reset_locked_email_row_in_tx(tx, settings, row, &user.email).await;
    }

    let now = Utc::now();
    let inserted = email_entity::ActiveModel {
        pid: Set(Uuid::new_v4()),
        notification_type: Set(notif_type.as_str().to_string()),
        user_id: Set(user.id),
        event_id: Set(event_id),
        outbox_event_id: Set(None),
        recipient_email: Set(user.email.clone()),
        dedupe_key: Set(dedupe_key.to_string()),
        status: Set(EmailStatus::Pending.as_str().to_string()),
        attempts: Set(0),
        available_at: Set(now.into()),
        queued_at: Set(Some(now.into())),
        lease_token: Set(None),
        lease_expires_at: Set(None),
        send_started_at: Set(None),
        sent_at: Set(None),
        failed_at: Set(None),
        skipped_reason: Set(None),
        last_error_code: Set(None),
        last_error: Set(None),
        message_id: Set(None),
        ..Default::default()
    }
    .insert(tx)
    .await?;
    Ok(inserted)
}

async fn reset_locked_email_row_in_tx(
    tx: &DatabaseTransaction,
    settings: &AppSettings,
    row: email_entity::Model,
    recipient_email: &str,
) -> Result<email_entity::Model, AppError> {
    match row.status.as_str() {
        "pending" | "sending" => return Err(AppError::EmailAlreadyInFlight),
        "sent" | "failed" | "skipped" => {}
        other => {
            return Err(AppError::Internal(format!(
                "unexpected email_notifications.status: {other}"
            )))
        }
    }

    let next_message_id: Option<String> = if row.status == "sent" {
        Some(format!(
            "<en-{}-m{}@{}>",
            row.pid,
            Uuid::new_v4().simple(),
            settings.mail.domain
        ))
    } else {
        row.message_id.clone()
    };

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
    let updated = tx
        .query_one_raw(stmt(
            sql,
            vec![
                row.id.into(),
                recipient_email.to_string().into(),
                next_message_id.into(),
            ],
        ))
        .await?
        .ok_or(AppError::EmailAlreadyInFlight)?;
    Ok(email_entity::Model::from_query_result(&updated, "")?)
}

async fn dispatch_single_recipient_notification(
    ctx: &AppContext,
    settings: &AppSettings,
    notif_type: EmailNotificationType,
    event_pid: Uuid,
    user_pid: Uuid,
    submission_pid: Option<Uuid>,
) -> Result<serde_json::Value, AppError> {
    let tx = begin_locking_tx(&ctx.db).await?;
    let event = events::Model::find_by_pid_for_update(&tx, event_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let user = users::Entity::find()
        .filter(users::Column::Pid.eq(user_pid))
        .one(&tx)
        .await?
        .ok_or(AppError::NotFound)?;

    let dedupe_key = resolve_and_validate_single_recipient_dedupe_key(
        &tx,
        notif_type,
        &event,
        &user,
        submission_pid,
    )
    .await?;

    let email_row = upsert_or_reset_email_row_in_tx(
        &tx,
        settings,
        notif_type,
        &user,
        Some(event.id),
        &dedupe_key,
    )
    .await?;

    tx.commit().await?;
    realtime::publish(
        ctx,
        RealtimeModule::Announcements,
        "admin:notifications",
        EventAudience::AdminOnly,
    );
    if let Err(err) = email_svc::enqueue(ctx, email_row.id).await {
        tracing::warn!(
            email_notification_id = email_row.id,
            error = %err,
            "manual notification post-commit enqueue failed; email_notification_sweep will recover"
        );
    }

    let view = AdminEmailView::new(&email_row, Some((event.pid, event.title)));
    Ok(json!({
        "kind": "notification_queued",
        "email": view,
    }))
}

fn unsupported_email_type() -> AppError {
    AppError::validation(
        "email_type",
        "invalid_email_type",
        "This email type is no longer supported.",
    )
}

async fn validate_existing_row_eligibility(
    tx: &DatabaseTransaction,
    row: &email_entity::Model,
    user: &users::Model,
    event_opt: Option<&events::Model>,
) -> Result<(), AppError> {
    check_recipient_base_eligibility(tx, user).await?;
    let notif_type = row
        .notification_type
        .parse::<EmailNotificationType>()
        .map_err(|_| unsupported_email_type())?;
    let now = Utc::now();

    match notif_type {
        EmailNotificationType::EventCancelled => {
            let Some(ev) = event_opt else {
                return Err(AppError::EventStatusMismatch);
            };
            if ev.status != "cancelled" {
                return Err(AppError::EventStatusMismatch);
            }
        }
        EmailNotificationType::EventAnnouncement => {
            let Some(ev) = event_opt else {
                return Err(AppError::EventStatusMismatch);
            };
            if !matches!(ev.status.as_str(), "published" | "completed") {
                return Err(AppError::EventStatusMismatch);
            }
        }
        EmailNotificationType::PostEventFollowup => {
            let Some(ev) = event_opt else {
                return Err(AppError::EventStatusMismatch);
            };
            if ev.status != "completed" {
                return Err(AppError::EventStatusMismatch);
            }
        }
        EmailNotificationType::RsvpReconfirmationAutoReleased => {
            let Some(ev) = event_opt else {
                return Err(AppError::EventStatusMismatch);
            };
            if !matches!(ev.status.as_str(), "published" | "completed") {
                return Err(AppError::EventStatusMismatch);
            }
        }
        EmailNotificationType::VolunteerAssignmentReviewed
        | EmailNotificationType::VolunteerAssignmentCompleted => {
            let Some(ev) = event_opt else {
                return Err(AppError::EventStatusMismatch);
            };
            if !matches!(ev.status.as_str(), "published" | "completed") {
                return Err(AppError::EventStatusMismatch);
            }
        }
        EmailNotificationType::TopicRequestStatusChanged => {}
        _ => {
            let Some(ev) = event_opt else {
                return Err(AppError::EventStatusMismatch);
            };
            if ev.status != "published" {
                return Err(AppError::EventStatusMismatch);
            }
        }
    }

    match notif_type {
        EmailNotificationType::EventPublished => {
            let ev = event_opt.ok_or(AppError::EventStatusMismatch)?;
            let pref = notification_preferences::Entity::find()
                .filter(notification_preferences::Column::UserId.eq(user.id))
                .filter(notification_preferences::Column::NotificationType.eq(TYPE_EVENT_PUBLISHED))
                .filter(notification_preferences::Column::SeriesId.is_null())
                .filter(notification_preferences::Column::TopicTag.is_null())
                .one(tx)
                .await?;
            let scoped_match = if let Some(sid) = ev.series_id {
                notification_preferences::Entity::find()
                    .filter(notification_preferences::Column::UserId.eq(user.id))
                    .filter(
                        notification_preferences::Column::NotificationType.eq(TYPE_EVENT_PUBLISHED),
                    )
                    .filter(notification_preferences::Column::SeriesId.eq(sid))
                    .filter(notification_preferences::Column::EmailEnabled.eq(true))
                    .one(tx)
                    .await?
                    .is_some()
            } else {
                false
            } || if !ev.topic_tags.is_empty() {
                notification_preferences::Entity::find()
                    .filter(notification_preferences::Column::UserId.eq(user.id))
                    .filter(
                        notification_preferences::Column::NotificationType.eq(TYPE_EVENT_PUBLISHED),
                    )
                    .filter(notification_preferences::Column::TopicTag.is_in(ev.topic_tags.clone()))
                    .filter(notification_preferences::Column::EmailEnabled.eq(true))
                    .one(tx)
                    .await?
                    .is_some()
            } else {
                false
            };
            if !(pref.is_some_and(|p| p.email_enabled) || scoped_match) {
                return Err(AppError::RecipientOptedOut);
            }
        }
        EmailNotificationType::EventCancelled => {
            let event_id = event_opt.map(|e| e.id).unwrap_or_default();
            let parts = event_participations::Entity::find()
                .filter(event_participations::Column::EventId.eq(event_id))
                .filter(event_participations::Column::UserId.eq(user.id))
                .all(tx)
                .await?;
            if parts.is_empty() {
                return Err(AppError::ParticipationNotFound);
            }
            let eligible = parts.iter().any(|p| {
                matches!(
                    (p.participation_type.as_str(), p.status.as_str()),
                    ("attendee", "registered" | "pending")
                        | ("speaker", "approved" | "pending")
                        | ("co_speaker", "approved")
                )
            });
            if !eligible {
                return Err(AppError::ParticipationStatusMismatch);
            }
        }
        EmailNotificationType::EventScheduleChanged => {
            let ev = event_opt.ok_or(AppError::EventStatusMismatch)?;
            if ev.starts_at <= now {
                return Err(AppError::EventAlreadyStarted);
            }
            if let Some((_, rev, _)) = parse_event_schedule_changed_dedupe_key(&row.dedupe_key) {
                if rev != ev.schedule_revision {
                    return Err(AppError::EventStatusMismatch);
                }
            }
            ensure_confirmed_participant(tx, ev.id, user.id).await?;
        }
        EmailNotificationType::EventReminder24h => {
            let ev = event_opt.ok_or(AppError::EventStatusMismatch)?;
            if ev.starts_at <= now {
                return Err(AppError::EventAlreadyStarted);
            }
            ensure_confirmed_participant(tx, ev.id, user.id).await?;
        }
        EmailNotificationType::PostEventFollowup => {
            let ev = event_opt.ok_or(AppError::EventStatusMismatch)?;
            validate_post_event_followup_recipient(tx, ev.id, user.id).await?;
        }
        EmailNotificationType::RsvpReconfirmationRequest => {
            let ev = event_opt.ok_or(AppError::EventStatusMismatch)?;
            if ev.starts_at <= now {
                return Err(AppError::EventAlreadyStarted);
            }
            if let Some((_, rev, _)) = parse_rsvp_reconfirmation_dedupe_key(&row.dedupe_key) {
                if rev != ev.schedule_revision {
                    return Err(AppError::EventStatusMismatch);
                }
            }
            let part = event_participations::Entity::find()
                .filter(event_participations::Column::EventId.eq(ev.id))
                .filter(event_participations::Column::UserId.eq(user.id))
                .filter(event_participations::Column::ParticipationType.eq("attendee"))
                .filter(event_participations::Column::Status.eq("registered"))
                .one(tx)
                .await?
                .ok_or(AppError::ParticipationStatusMismatch)?;
            if !matches!(
                part.reconfirmation_status.as_str(),
                "pending" | "not_requested"
            ) {
                return Err(AppError::ParticipationStatusMismatch);
            }
        }
        EmailNotificationType::RsvpReconfirmationAutoReleased => {
            let ev = event_opt.ok_or(AppError::EventStatusMismatch)?;
            if let Some((_, rev, _)) =
                parse_rsvp_reconfirmation_auto_released_dedupe_key(&row.dedupe_key)
            {
                if rev != ev.schedule_revision {
                    return Err(AppError::EventStatusMismatch);
                }
            }
            let _part = event_participations::Entity::find()
                .filter(event_participations::Column::EventId.eq(ev.id))
                .filter(event_participations::Column::UserId.eq(user.id))
                .filter(event_participations::Column::ParticipationType.eq("attendee"))
                .filter(event_participations::Column::Status.eq("cancelled"))
                .filter(event_participations::Column::ReconfirmationStatus.eq("auto_released"))
                .one(tx)
                .await?
                .ok_or(AppError::ParticipationStatusMismatch)?;
        }
        EmailNotificationType::AttendeeApplicationReceived
        | EmailNotificationType::AttendeeApplicationReviewed
        | EmailNotificationType::AttendeeRegistrationRevoked => {
            let app_id_and_dec =
                parse_attendee_application_dedupe_key(&row.notification_type, &row.dedupe_key);
            let Some((app_id, dec_opt)) = app_id_and_dec else {
                let ev = event_opt.ok_or(AppError::ParticipationNotFound)?;
                let _ = resolve_and_validate_single_recipient_dedupe_key(
                    tx, notif_type, ev, user, None,
                )
                .await?;
                return Ok(());
            };
            let app = attendee_applications::Entity::find_by_id(app_id)
                .one(tx)
                .await?
                .ok_or(AppError::ParticipationNotFound)?;
            let part = event_participations::Entity::find_by_id(app.participation_id)
                .one(tx)
                .await?
                .ok_or(AppError::ParticipationNotFound)?;
            match (notif_type, dec_opt) {
                (EmailNotificationType::AttendeeApplicationReceived, _) => {
                    if part.status != "pending" {
                        return Err(AppError::ParticipationStatusMismatch);
                    }
                }
                (EmailNotificationType::AttendeeApplicationReviewed, Some(dec)) => {
                    if part.status != dec.expected_participation_status() {
                        return Err(AppError::ParticipationStatusMismatch);
                    }
                }
                (EmailNotificationType::AttendeeRegistrationRevoked, None) => {
                    if part.status != "revoked"
                        || part.cancelled_by.as_deref() != Some("admin")
                        || !matches!(
                            part.cancelled_from_status.as_deref(),
                            Some("pending" | "registered")
                        )
                    {
                        return Err(AppError::ParticipationStatusMismatch);
                    }
                }
                _ => return Err(AppError::ParticipationStatusMismatch),
            }
        }
        EmailNotificationType::SpeakerSubmissionReceived
        | EmailNotificationType::SpeakerSubmissionReviewed
        | EmailNotificationType::SpeakerSubmissionRevoked
        | EmailNotificationType::SpeakerSubmissionRevisionRequested => {
            let Some((sub_id, dec_opt)) =
                parse_speaker_submission_dedupe_key(&row.notification_type, &row.dedupe_key)
            else {
                let ev = event_opt.ok_or(AppError::ParticipationNotFound)?;
                let _ = resolve_and_validate_single_recipient_dedupe_key(
                    tx, notif_type, ev, user, None,
                )
                .await?;
                return Ok(());
            };
            let sub = speaker_submissions::Entity::find_by_id(sub_id)
                .one(tx)
                .await?
                .ok_or(AppError::ParticipationNotFound)?;
            let part = event_participations::Entity::find_by_id(sub.participation_id)
                .one(tx)
                .await?
                .ok_or(AppError::ParticipationNotFound)?;
            match (notif_type, dec_opt) {
                (EmailNotificationType::SpeakerSubmissionReceived, None) => {
                    if part.status != "pending" {
                        return Err(AppError::ParticipationStatusMismatch);
                    }
                }
                (EmailNotificationType::SpeakerSubmissionReviewed, Some(dec)) => {
                    if part.status != dec.expected_participation_status() {
                        return Err(AppError::ParticipationStatusMismatch);
                    }
                }
                (EmailNotificationType::SpeakerSubmissionRevoked, None) => {
                    if part.status != "revoked" {
                        return Err(AppError::ParticipationStatusMismatch);
                    }
                }
                (EmailNotificationType::SpeakerSubmissionRevisionRequested, None) => {
                    if part.status != "revision_requested" {
                        return Err(AppError::ParticipationStatusMismatch);
                    }
                }
                _ => return Err(AppError::ParticipationStatusMismatch),
            }
        }
        EmailNotificationType::AdminFinalizeReminder => {
            let ev = event_opt.ok_or(AppError::EventStatusMismatch)?;
            if ev.finalized_at.is_some() || ev.registration_closes_at.is_none_or(|at| at > now) {
                return Err(AppError::EventStatusMismatch);
            }
            if user.role()? != Role::Admin {
                return Err(AppError::UserNotActive);
            }
            let pending = tx.query_one_raw(Statement::from_sql_and_values(DbBackend::Postgres,
                "SELECT count(*) AS n FROM event_participations WHERE event_id = $1::bigint AND participation_type = 'attendee' AND status = 'pending'",
                vec![ev.id.into()])).await?.ok_or(AppError::EventStatusMismatch)?;
            if pending.try_get::<i64>("", "n")? == 0 {
                return Err(AppError::ParticipationStatusMismatch);
            }
        }
        EmailNotificationType::EventAnnouncement => {
            let ev = event_opt.ok_or(AppError::EventStatusMismatch)?;
            let Some((ann_id, dedupe_uid)) = parse_event_announcement_dedupe_key(&row.dedupe_key)
            else {
                return Err(AppError::ParticipationNotFound);
            };
            if dedupe_uid != user.id {
                return Err(AppError::ParticipationNotFound);
            }
            let ann = event_announcements::Entity::find_by_id(ann_id)
                .one(tx)
                .await?
                .ok_or(AppError::NotFound)?;
            if ann.event_id != ev.id {
                return Err(AppError::ParticipationNotFound);
            }
            let audience = ann
                .audience
                .parse::<AnnouncementAudience>()
                .map_err(|()| AppError::Internal("invalid announcement audience".into()))?;
            let eligible = crate::services::email_notifications::recheck::has_announcement_audience_eligibility(
                tx, ev.id, user.id, audience,
            )
            .await?;
            if !eligible {
                return Err(AppError::ParticipationStatusMismatch);
            }
        }
        EmailNotificationType::CoSpeakerInvited => {
            let ev = event_opt.ok_or(AppError::EventStatusMismatch)?;
            let Some(co_speaker_id) = parse_co_speaker_invited_dedupe_key(&row.dedupe_key) else {
                return Err(AppError::ParticipationNotFound);
            };
            let invite = speaker_submission_co_speakers::Entity::find_by_id(co_speaker_id)
                .one(tx)
                .await?
                .ok_or(AppError::ParticipationNotFound)?;
            if invite.event_id != ev.id || invite.user_id != user.id {
                return Err(AppError::ParticipationNotFound);
            }
            if invite.status != "pending" {
                return Err(AppError::ParticipationStatusMismatch);
            }
            let sub = speaker_submissions::Entity::find_by_id(invite.submission_id)
                .one(tx)
                .await?
                .ok_or(AppError::ParticipationNotFound)?;
            let primary_part = event_participations::Entity::find_by_id(sub.participation_id)
                .one(tx)
                .await?
                .ok_or(AppError::ParticipationNotFound)?;
            if !matches!(
                primary_part.status.as_str(),
                "pending" | "revision_requested" | "approved"
            ) {
                return Err(AppError::ParticipationStatusMismatch);
            }
        }
        EmailNotificationType::VolunteerReminder => {
            let ev = event_opt.ok_or(AppError::EventStatusMismatch)?;
            let exists = tx
                .query_one_raw(Statement::from_sql_and_values(
                    DbBackend::Postgres,
                    "SELECT 1 FROM event_volunteer_assignments WHERE event_id = $1::bigint AND user_id = $2::bigint AND status = 'approved' LIMIT 1",
                    vec![ev.id.into(), user.id.into()],
                ))
                .await?;
            if exists.is_none() {
                return Err(AppError::ParticipationStatusMismatch);
            }
        }
        EmailNotificationType::VolunteerApplicationReceived
        | EmailNotificationType::VolunteerAssignmentReviewed
        | EmailNotificationType::VolunteerAssignmentCompleted => {
            let ev = event_opt.ok_or(AppError::EventStatusMismatch)?;
            let Some((assignment_id, dec_opt)) =
                crate::models::email_notifications::parse_volunteer_assignment_dedupe_key(
                    &row.notification_type,
                    &row.dedupe_key,
                )
            else {
                return Err(AppError::ParticipationNotFound);
            };
            let eva = tx
                .query_one_raw(Statement::from_sql_and_values(
                    DbBackend::Postgres,
                    "SELECT status FROM event_volunteer_assignments WHERE id = $1::bigint AND event_id = $2::bigint AND user_id = $3::bigint",
                    vec![assignment_id.into(), ev.id.into(), user.id.into()],
                ))
                .await?
                .ok_or(AppError::ParticipationNotFound)?;
            let status: String = eva.try_get("", "status")?;
            let ok = match (notif_type, dec_opt) {
                (EmailNotificationType::VolunteerApplicationReceived, _) => status == "pending",
                (EmailNotificationType::VolunteerAssignmentReviewed, Some(dec)) => {
                    status == dec.target_status().as_str()
                }
                (EmailNotificationType::VolunteerAssignmentCompleted, _) => status == "completed",
                _ => false,
            };
            if !ok {
                return Err(AppError::ParticipationStatusMismatch);
            }
        }
        EmailNotificationType::TopicRequestStatusChanged => {
            if let Some(outbox_id) = row.outbox_event_id {
                let eligible = tx
                    .query_one_raw(Statement::from_sql_and_values(
                        DbBackend::Postgres,
                        "SELECT 1 FROM outbox_events o JOIN community_topic_requests ctr ON ctr.id = o.aggregate_id WHERE o.id = $1::bigint AND ctr.status IN ('accepted_for_cfp', 'scheduled') LIMIT 1",
                        vec![outbox_id.into()],
                    ))
                    .await?;
                if eligible.is_none() {
                    return Err(AppError::ParticipationStatusMismatch);
                }
            }
        }
    }
    Ok(())
}

/// `POST /api/v1/admin/email-notifications/{notification_id}/resend` (`API-106`, Finding 14 §3.4).
pub async fn resend_notification(
    ctx: &AppContext,
    notification_id: Uuid,
) -> Result<serde_json::Value, AppError> {
    let settings = AppSettings::get(ctx)?;
    ensure_enabled(&settings)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let row = email_entity::Entity::find()
        .filter(email_entity::Column::Pid.eq(notification_id))
        .lock_exclusive()
        .one(&tx)
        .await?
        .ok_or(AppError::NotFound)?;

    if row.status == "pending" || row.status == "sending" {
        return Err(AppError::EmailAlreadyInFlight);
    }

    let user = users::Entity::find_by_id(row.user_id)
        .one(&tx)
        .await?
        .ok_or(AppError::NotFound)?;
    let event_opt = match row.event_id {
        Some(eid) => events::Entity::find_by_id(eid).one(&tx).await?,
        None => None,
    };

    validate_existing_row_eligibility(&tx, &row, &user, event_opt.as_ref()).await?;
    let updated = reset_locked_email_row_in_tx(&tx, &settings, row, &user.email).await?;
    tx.commit().await?;
    realtime::publish(
        ctx,
        RealtimeModule::Announcements,
        "admin:notifications",
        EventAudience::AdminOnly,
    );

    if let Err(err) = email_svc::enqueue(ctx, updated.id).await {
        tracing::warn!(
            email_notification_id = updated.id,
            error = %err,
            "manual resend post-commit enqueue failed; email_notification_sweep will recover"
        );
    }

    let event_ref = event_opt.map(|e| (e.pid, e.title));
    let view = AdminEmailView::new(&updated, event_ref);
    serde_json::to_value(view).map_err(|e| AppError::Internal(e.to_string()))
}

#[allow(dead_code)]
fn _keep_audit_helper_ref(_: &Actor) {}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_settings() -> AppSettings {
        serde_json::from_value(json!({
            "frontend_url": "https://app.example.test",
            "mail": {
                "from": "Event Platform <no-reply@example.test>",
                "domain": "example.test"
            },
            "auth": {
                "login_max_failed_attempts": 5,
                "login_lockout_minutes": 15,
                "email_verification_ttl_hours": 24,
                "password_reset_ttl_minutes": 30,
                "email_resend_cooldown_seconds": 60,
                "auth_request_max_age_minutes": 60
            },
            "auth_email": {
                "max_retries": 3,
                "retry_backoff_seconds": 30,
                "priority": 100
            },
            "notifications": {
                "unsubscribe_token_secret": "test-unsubscribe-secret-0123456789"
            }
        }))
        .expect("deserialize test AppSettings")
    }

    #[test]
    fn preview_renders_every_notification_type_including_revoked_and_revision_requested() {
        let settings = test_settings();
        assert_eq!(EmailNotificationType::ALL.len(), 22);
        for retired in [
            "waitlist_joined",
            "waitlist_promoted",
            "speaker_fallback_unavailable",
            "extra_slot_allocated",
            "admin_stalled_pending_alert",
        ] {
            assert!(
                ManualEmailKind::parse(retired).is_err(),
                "{retired} must not be a manual email type"
            );
        }

        for notif_type in EmailNotificationType::ALL {
            let parsed = ManualEmailKind::parse(notif_type.as_str())
                .expect("EmailNotificationType::ALL variant must parse");
            assert_eq!(parsed, ManualEmailKind::Notification(notif_type));

            let rendered = build_preview_email(
                &settings,
                parsed,
                "speaker@example.test",
                None,
                Some("Lan"),
                None,
                false,
            )
            .expect("build preview email");
            assert!(
                !rendered.outbound.email.subject.is_empty(),
                "empty subject for {notif_type:?}"
            );
            assert!(
                !rendered.outbound.email.html.contains("online_url"),
                "{notif_type:?}"
            );
            assert!(
                !rendered.outbound.email.html.contains("cid:"),
                "preview HTML must never reference unresolved cid: {notif_type:?}"
            );
            assert!(
                !rendered.outbound.email.html.contains("data:image/"),
                "preview HTML must never embed data:image URIs {notif_type:?}"
            );
        }

        // Approved attendee/speaker previews include demo PNG bytes (non-ticket) & non-cid placeholder;
        // SMTP test-send (`inline_cid_for_smtp = true`) attaches real inline MIME resource instead.
        for notif_type in [
            EmailNotificationType::AttendeeApplicationReviewed,
            EmailNotificationType::SpeakerSubmissionReviewed,
        ] {
            let preview_only = build_preview_email(
                &settings,
                ManualEmailKind::Notification(notif_type),
                "speaker@example.test",
                None,
                Some("Lan"),
                None,
                false,
            )
            .unwrap();
            let b64 = preview_only
                .demo_qr_png_base64
                .expect("approved preview renders demo png");
            let png = BASE64_STANDARD.decode(b64).expect("valid base64");
            assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
            assert!(preview_only.outbound.inline_resources.is_empty());
            assert!(preview_only
                .outbound
                .email
                .html
                .contains(DEMO_PREVIEW_TICKET_ID_DISPLAY));
            assert!(!preview_only.outbound.email.html.contains("cid:"));

            let smtp_test = build_preview_email(
                &settings,
                ManualEmailKind::Notification(notif_type),
                "speaker@example.test",
                None,
                Some("Lan"),
                None,
                true,
            )
            .unwrap();
            assert!(smtp_test.demo_qr_png_base64.is_none());
            assert_eq!(smtp_test.outbound.inline_resources.len(), 1);
            let msg = crate::mailers::event_notifications::build_lettre_outbound_message(
                &inject_test_banner_outbound(smtp_test.outbound),
            )
            .expect("test email builds valid multipart MIME");
            assert!(!msg.formatted().is_empty());

            let rejected_preview = build_preview_email(
                &settings,
                ManualEmailKind::Notification(notif_type),
                "speaker@example.test",
                None,
                Some("Lan"),
                Some(&json!({ "decision": "rejected" })),
                true,
            )
            .unwrap();
            assert!(rejected_preview.demo_qr_png_base64.is_none());
            assert!(rejected_preview.outbound.inline_resources.is_empty());
            assert!(!rejected_preview.outbound.email.html.contains("cid:"));
        }

        let revoked = build_preview_email(
            &settings,
            ManualEmailKind::Notification(EmailNotificationType::SpeakerSubmissionRevoked),
            "speaker@example.test",
            None,
            Some("Lan"),
            None,
            false,
        )
        .unwrap();
        assert!(
            revoked.outbound.email.subject.contains("withdrawn"),
            "{}",
            revoked.outbound.email.subject
        );
        assert!(
            !revoked.outbound.email.html.contains("unsubscribe"),
            "{}",
            revoked.outbound.email.html
        );

        let rev_req = build_preview_email(
            &settings,
            ManualEmailKind::Notification(
                EmailNotificationType::SpeakerSubmissionRevisionRequested,
            ),
            "speaker@example.test",
            None,
            Some("Lan"),
            None,
            false,
        )
        .unwrap();
        assert!(
            rev_req.outbound.email.subject.contains("Changes requested"),
            "{}",
            rev_req.outbound.email.subject
        );
        assert!(
            !rev_req.outbound.email.html.contains("unsubscribe"),
            "{}",
            rev_req.outbound.email.html
        );
    }
}
