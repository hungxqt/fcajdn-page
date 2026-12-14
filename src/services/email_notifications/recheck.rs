use crate::{
    mailers::event_notifications::{
        AdminFinalizeReminderMail, ApprovalQrDisplay, AttendeeApplicationReceivedMail,
        AttendeeApplicationReviewedMail, AttendeeRegistrationRevokedMail, EventAnnouncementMail,
        EventCancelledMail, EventNotificationMailer, EventPublishedMail, EventReminderMail,
        EventScheduleChangedMail, OutboundEmail, PostEventFollowupMail, PostEventFollowupSponsor,
        RenderedApprovalQr, RsvpReconfirmationAutoReleasedMail, RsvpReconfirmationRequestMail,
        SpeakerSubmissionReceivedMail, SpeakerSubmissionReviewedMail,
        SpeakerSubmissionRevisionRequestedMail, SpeakerSubmissionRevokedMail,
        TopicRequestStatusChangedMail,
    },
    models::{
        email_notifications::{
            parse_attendee_application_dedupe_key, parse_event_announcement_dedupe_key,
            parse_event_schedule_changed_dedupe_key,
            parse_rsvp_reconfirmation_auto_released_dedupe_key,
            parse_rsvp_reconfirmation_dedupe_key, parse_speaker_submission_dedupe_key,
            ApplicationDecision, EmailNotificationType, SpeakerReviewDecision,
        },
        event_announcements::AnnouncementAudience,
        sponsors::EventSponsorTier,
    },
    services::{
        email_notifications::{stmt, Claimed},
        email_ownership_policies, rsvp_reconfirmation_tokens, ticket_qr,
    },
    settings::AppSettings,
};
use sea_orm::{ConnectionTrait, DbErr, EntityTrait};
use uuid::Uuid;

/// Result of the recheck and render step.
#[derive(Debug)]
pub enum Prepared {
    /// Everything still holds: the mail to send (never log or store it).
    Ready(Box<OutboundEmail>),
    /// The recipient is no longer eligible.
    Skip(&'static str),
    /// Retrying cannot help (`render_error`).
    Permanent(&'static str),
}

pub const SKIP_EVENT_NOT_PUBLISHED: &str = "event_not_published";
pub const SKIP_EVENT_STATUS_CHANGED: &str = "event_status_changed";
pub const SKIP_EVENT_ALREADY_STARTED: &str = "event_already_started";
pub const SKIP_EVENT_ENDED: &str = "event_ended";
pub const SKIP_SUPERSEDED_SCHEDULE_REVISION: &str = "superseded_schedule_revision";
pub const SKIP_PARTICIPATION_STATUS_CHANGED: &str = "participation_status_changed";
pub const SKIP_FINALIZE_BACKLOG_CLEARED: &str = "finalize_backlog_cleared";
pub const SKIP_USER_INACTIVE: &str = "user_inactive";
pub const SKIP_EMAIL_OWNERSHIP_UNPROVEN: &str = "email_ownership_unproven";
pub const SKIP_EMAIL_SUPPRESSED: &str = "email_suppressed";
pub const SKIP_OPTED_OUT: &str = "opted_out";
pub const SKIP_APPLICATION_STATUS_CHANGED: &str = "application_status_changed";
pub const SKIP_SUBMISSION_STATUS_CHANGED: &str = "submission_status_changed";

fn resolve_application_target(
    claimed_id: i64,
    notif_type: EmailNotificationType,
    dedupe_key: &str,
    outbox_aggregate_id: Option<i64>,
    outbox_decision: Option<&str>,
) -> Option<(i64, Option<ApplicationDecision>)> {
    if let Some(parsed) = parse_attendee_application_dedupe_key(notif_type.as_str(), dedupe_key) {
        return Some(parsed);
    }
    let Some(app_id) = outbox_aggregate_id else {
        tracing::error!(
            email_notification_id = claimed_id,
            error_code = "render_error",
            "transactional email missing application_id in dedupe_key and outbox_events"
        );
        return None;
    };
    let decision = match notif_type {
        EmailNotificationType::AttendeeApplicationReceived
        | EmailNotificationType::AttendeeRegistrationRevoked => None,
        EmailNotificationType::AttendeeApplicationReviewed => {
            let Some(dec) = outbox_decision.and_then(|d| d.parse::<ApplicationDecision>().ok())
            else {
                tracing::error!(
                    email_notification_id = claimed_id,
                    error_code = "render_error",
                    "reviewed email missing valid decision in dedupe_key and outbox_events"
                );
                return None;
            };
            Some(dec)
        }
        EmailNotificationType::EventPublished
        | EmailNotificationType::PostEventFollowup
        | EmailNotificationType::SpeakerSubmissionReceived
        | EmailNotificationType::SpeakerSubmissionReviewed
        | EmailNotificationType::SpeakerSubmissionRevoked
        | EmailNotificationType::SpeakerSubmissionRevisionRequested
        | EmailNotificationType::EventCancelled
        | EmailNotificationType::EventScheduleChanged
        | EmailNotificationType::EventReminder24h
        | EmailNotificationType::RsvpReconfirmationRequest
        | EmailNotificationType::RsvpReconfirmationAutoReleased
        | EmailNotificationType::AdminFinalizeReminder
        | EmailNotificationType::EventAnnouncement
        | EmailNotificationType::CoSpeakerInvited
        | EmailNotificationType::VolunteerApplicationReceived
        | EmailNotificationType::VolunteerAssignmentReviewed
        | EmailNotificationType::VolunteerAssignmentCompleted
        | EmailNotificationType::VolunteerReminder
        | EmailNotificationType::TopicRequestStatusChanged => None,
    };
    Some((app_id, decision))
}

fn resolve_submission_target(
    claimed_id: i64,
    notif_type: EmailNotificationType,
    dedupe_key: &str,
    outbox_aggregate_id: Option<i64>,
    outbox_decision: Option<&str>,
) -> Option<(i64, Option<SpeakerReviewDecision>)> {
    if let Some(parsed) = parse_speaker_submission_dedupe_key(notif_type.as_str(), dedupe_key) {
        return Some(parsed);
    }
    let Some(sub_id) = outbox_aggregate_id else {
        tracing::error!(
            email_notification_id = claimed_id,
            error_code = "render_error",
            "speaker submission email missing submission_id in dedupe_key and outbox_events"
        );
        return None;
    };
    let decision = match notif_type {
        EmailNotificationType::SpeakerSubmissionReceived
        | EmailNotificationType::SpeakerSubmissionRevoked
        | EmailNotificationType::SpeakerSubmissionRevisionRequested => None,
        EmailNotificationType::SpeakerSubmissionReviewed => {
            let Some(dec) = outbox_decision.and_then(|d| d.parse::<SpeakerReviewDecision>().ok())
            else {
                tracing::error!(
                    email_notification_id = claimed_id,
                    error_code = "render_error",
                    "speaker reviewed email missing valid decision in dedupe_key and outbox_events"
                );
                return None;
            };
            Some(dec)
        }
        _ => return None,
    };
    Some((sub_id, decision))
}

struct PreparedInlineQr {
    content_id: String,
    ticket_id_display: String,
    width_px: String,
    height_px: String,
    qr: Option<RenderedApprovalQr>,
}

impl PreparedInlineQr {
    fn from_optional(
        claimed_id: i64,
        email_pid: Uuid,
        mail_domain: &str,
        ticket_code: Option<&str>,
    ) -> Result<Option<Self>, Prepared> {
        let Some(code) = ticket_code else {
            return Ok(None);
        };
        let (ticket_id_display, png) = match ticket_qr::render_ticket_qr_png_from_code(code) {
            Ok(pair) => pair,
            Err(err) => {
                tracing::error!(
                    email_notification_id = claimed_id,
                    error_code = "render_error",
                    reason = %err,
                    "failed to render inline QR PNG for approved participation"
                );
                return Err(Prepared::Permanent("render_error"));
            }
        };
        let width_px = png.width_px.to_string();
        let height_px = png.height_px.to_string();
        let content_id = ticket_qr::make_qr_content_id(email_pid, mail_domain);
        Ok(Some(Self {
            content_id: content_id.clone(),
            ticket_id_display: ticket_id_display.clone(),
            width_px,
            height_px,
            qr: Some(RenderedApprovalQr {
                content_id,
                ticket_id_display,
                png,
            }),
        }))
    }

    fn take_qr(&mut self) -> Option<RenderedApprovalQr> {
        self.qr.take()
    }

    fn display(&self) -> ApprovalQrDisplay<'_> {
        ApprovalQrDisplay::InlineCid {
            ticket_id_display: self.ticket_id_display.as_str(),
            content_id: self.content_id.as_str(),
            width_px: self.width_px.as_str(),
            height_px: self.height_px.as_str(),
        }
    }
}

fn resolve_approved_ticket_code(
    claimed_id: i64,
    participation_id: i64,
    expected_participation_type: &str,
    row: &sea_orm::QueryResult,
) -> Result<Result<String, Prepared>, DbErr> {
    let p_participation_type: String = row.try_get("", "participation_type")?;
    if p_participation_type != expected_participation_type {
        return Ok(Err(Prepared::Skip(SKIP_PARTICIPATION_STATUS_CHANGED)));
    }
    let p_status: String = row.try_get("", "status")?;
    let event_status: String = row.try_get("", "event_status")?;
    let event_ends_at: sea_orm::prelude::DateTimeWithTimeZone = row.try_get("", "event_ends_at")?;
    let user_status: String = row.try_get("", "user_status")?;

    match crate::models::event_tickets::Model::evaluate_live_eligibility_parts(
        &p_participation_type,
        &p_status,
        &event_status,
        event_ends_at,
        &user_status,
        chrono::Utc::now(),
    ) {
        Ok(crate::models::event_tickets::TicketEligibility::Eligible) => {}
        Ok(crate::models::event_tickets::TicketEligibility::Ineligible(reason)) => {
            let skip_reason = match reason {
                crate::models::event_tickets::TicketBlockedReason::ParticipantSuspended => {
                    SKIP_USER_INACTIVE
                }
                crate::models::event_tickets::TicketBlockedReason::ParticipationIneligible => {
                    SKIP_PARTICIPATION_STATUS_CHANGED
                }
                crate::models::event_tickets::TicketBlockedReason::EventEnded => SKIP_EVENT_ENDED,
                crate::models::event_tickets::TicketBlockedReason::EventCancelled
                | crate::models::event_tickets::TicketBlockedReason::EventCompleted
                | crate::models::event_tickets::TicketBlockedReason::EventNotPublished => {
                    SKIP_EVENT_NOT_PUBLISHED
                }
            };
            return Ok(Err(Prepared::Skip(skip_reason)));
        }
        Err(_) => return Ok(Err(Prepared::Permanent("render_error"))),
    }

    let ticket_id: Option<i64> = row.try_get("", "ticket_id")?;
    let ticket_participation_id: Option<i64> = row.try_get("", "ticket_participation_id")?;
    let ticket_code: Option<String> = row.try_get("", "ticket_code")?;
    if ticket_id.is_none() || ticket_participation_id != Some(participation_id) {
        tracing::error!(
            email_notification_id = claimed_id,
            participation_id,
            error_code = "missing_event_ticket",
            "approved participation is missing its event ticket; refusing to send approval email without QR"
        );
        return Ok(Err(Prepared::Permanent("missing_event_ticket")));
    }
    let Some(ticket_code) = ticket_code else {
        tracing::error!(
            email_notification_id = claimed_id,
            participation_id,
            error_code = "missing_event_ticket",
            "approved participation ticket row has null ticket_code"
        );
        return Ok(Err(Prepared::Permanent("missing_event_ticket")));
    };
    Ok(Ok(ticket_code))
}

async fn check_submission_status<C: ConnectionTrait>(
    db: &C,
    claimed_id: i64,
    submission_id: i64,
    row_user_id: i64,
    row_event_id: Option<i64>,
    expected_status: &str,
    require_ticket: bool,
) -> Result<Result<SubmissionTarget, Prepared>, DbErr> {
    let sub_row = db
        .query_one_raw(stmt(
            r"SELECT p.id AS participation_id, p.participation_type, p.user_id, p.event_id, p.status,
       p.cancel_reason,
       e.status AS event_status, e.ends_at AS event_ends_at, u.status AS user_status,
       t.id AS ticket_id, t.participation_id AS ticket_participation_id, t.ticket_code AS ticket_code,
       s.pid AS submission_pid, s.topic_title, s.review_note, s.reviewed_from_status
  FROM speaker_submissions s
  JOIN event_participations p ON p.id = s.participation_id
  JOIN events e ON e.id = p.event_id
  JOIN users u ON u.id = p.user_id
  LEFT JOIN event_tickets t ON t.participation_id = p.id AND t.status = 'active'
 WHERE s.id = $1::bigint",
            vec![submission_id.into()],
        ))
        .await?;
    let Some(sub_row) = sub_row else {
        tracing::error!(
            email_notification_id = claimed_id,
            error_code = "render_error",
            "speaker submission not found during recheck"
        );
        return Ok(Err(Prepared::Permanent("render_error")));
    };
    let participation_id: i64 = sub_row.try_get("", "participation_id")?;
    let p_user_id: i64 = sub_row.try_get("", "user_id")?;
    let p_event_id: i64 = sub_row.try_get("", "event_id")?;
    if p_user_id != row_user_id || row_event_id != Some(p_event_id) {
        tracing::error!(
            email_notification_id = claimed_id,
            error_code = "render_error",
            "speaker submission user/event mismatch"
        );
        return Ok(Err(Prepared::Permanent("render_error")));
    }
    let current_status: String = sub_row.try_get("", "status")?;
    if current_status != expected_status {
        return Ok(Err(Prepared::Skip(SKIP_SUBMISSION_STATUS_CHANGED)));
    }
    let ticket_code = if require_ticket {
        match resolve_approved_ticket_code(claimed_id, participation_id, "speaker", &sub_row)? {
            Ok(code) => Some(code),
            Err(skip_or_perm) => return Ok(Err(skip_or_perm)),
        }
    } else {
        None
    };
    Ok(Ok(SubmissionTarget {
        topic_title: sub_row.try_get("", "topic_title")?,
        submission_pid: sub_row.try_get("", "submission_pid")?,
        review_note: sub_row.try_get("", "review_note")?,
        reviewed_from_status: sub_row.try_get("", "reviewed_from_status")?,
        cancel_reason: sub_row.try_get("", "cancel_reason")?,
        ticket_code,
    }))
}

struct SubmissionTarget {
    pub topic_title: String,
    pub submission_pid: Uuid,
    pub review_note: Option<String>,
    pub reviewed_from_status: Option<String>,
    pub cancel_reason: Option<String>,
    pub ticket_code: Option<String>,
}

struct ApplicationTarget {
    pub ticket_code: Option<String>,
    pub review_note: Option<String>,
    pub reviewed_from_status: Option<String>,
    pub cancel_reason: Option<String>,
    pub cancelled_from_status: Option<String>,
}

async fn check_application_status<C: ConnectionTrait>(
    db: &C,
    claimed_id: i64,
    application_id: i64,
    row_user_id: i64,
    row_event_id: Option<i64>,
    expected_status: &str,
    require_ticket: bool,
) -> Result<Result<ApplicationTarget, Prepared>, DbErr> {
    let app_row = db
        .query_one_raw(stmt(
            r"SELECT p.id AS participation_id, p.participation_type, p.user_id, p.event_id, p.status,
       p.cancel_reason, p.cancelled_from_status,
       e.status AS event_status, e.ends_at AS event_ends_at, u.status AS user_status,
       t.id AS ticket_id, t.participation_id AS ticket_participation_id, t.ticket_code AS ticket_code,
       a.rejection_notified_at, a.review_note, a.reviewed_from_status,
       EXISTS (SELECT 1 FROM event_participations live
                WHERE live.event_id = p.event_id AND live.user_id = p.user_id
                  AND live.participation_type = 'attendee' AND live.status = 'registered') AS readmitted
  FROM attendee_applications a
  JOIN event_participations p ON p.id = a.participation_id
  JOIN events e ON e.id = p.event_id
  JOIN users u ON u.id = p.user_id
  LEFT JOIN event_tickets t ON t.participation_id = p.id AND t.status = 'active'
 WHERE a.id = $1::bigint",
            vec![application_id.into()],
        ))
        .await?;
    let Some(app_row) = app_row else {
        tracing::error!(
            email_notification_id = claimed_id,
            error_code = "render_error",
            "attendee application not found during recheck"
        );
        return Ok(Err(Prepared::Permanent("render_error")));
    };
    let participation_id: i64 = app_row.try_get("", "participation_id")?;
    let p_user_id: i64 = app_row.try_get("", "user_id")?;
    let p_event_id: i64 = app_row.try_get("", "event_id")?;
    if p_user_id != row_user_id || row_event_id != Some(p_event_id) {
        tracing::error!(
            email_notification_id = claimed_id,
            error_code = "render_error",
            "attendee application user/event mismatch"
        );
        return Ok(Err(Prepared::Permanent("render_error")));
    }
    let current_status: String = app_row.try_get("", "status")?;
    if current_status != expected_status {
        return Ok(Err(Prepared::Skip(SKIP_APPLICATION_STATUS_CHANGED)));
    }
    if expected_status == "rejected"
        && (app_row
            .try_get::<Option<sea_orm::prelude::DateTimeWithTimeZone>>("", "rejection_notified_at")?
            .is_none()
            || app_row.try_get::<bool>("", "readmitted")?)
    {
        return Ok(Err(Prepared::Skip(SKIP_APPLICATION_STATUS_CHANGED)));
    }
    let ticket_code = if require_ticket {
        match resolve_approved_ticket_code(claimed_id, participation_id, "attendee", &app_row)? {
            Ok(code) => Some(code),
            Err(skip_or_perm) => return Ok(Err(skip_or_perm)),
        }
    } else {
        None
    };
    Ok(Ok(ApplicationTarget {
        ticket_code,
        review_note: app_row.try_get("", "review_note")?,
        reviewed_from_status: app_row.try_get("", "reviewed_from_status")?,
        cancel_reason: app_row.try_get("", "cancel_reason")?,
        cancelled_from_status: app_row.try_get("", "cancelled_from_status")?,
    }))
}

pub async fn recheck_and_render<C: ConnectionTrait>(
    db: &C,
    settings: &AppSettings,
    claimed: &Claimed,
) -> Result<Prepared, DbErr> {
    let policy = email_ownership_policies::load_effective_policy(db).await?;
    let row = db
        .query_one_raw(stmt(
            r"SELECT n.notification_type, n.dedupe_key, n.user_id, n.event_id,
       o.aggregate_id AS outbox_aggregate_id,
       o.payload ->> 'decision' AS outbox_decision,
       COALESCE((o.payload ->> 'attendee_application_cancelled')::boolean, false) AS attendee_application_cancelled,
       (o.payload ->> 'schedule_revision')::integer AS outbox_schedule_revision,
       o.payload ->> 'to_status' AS outbox_to_status,
       o.payload ->> 'moderation_note' AS outbox_moderation_note,
       e.pid AS event_pid, e.title AS event_title, e.starts_at AS event_starts_at,
       e.ends_at AS event_ends_at, e.timezone AS event_timezone,
       e.location_type AS event_location_type, e.venue_name AS event_venue_name,
       e.venue_address AS event_venue_address,
       e.recap_markdown AS event_recap_markdown,
       e.recording_url AS event_recording_url,
       e.speaker_materials_closes_at AS event_materials_closes_at,
       e.schedule_revision AS event_schedule_revision,
       e.rsvp_reconfirmation_auto_release_enabled AS event_rsvp_auto_release_enabled,
       e.rsvp_reconfirmation_deadline_hours AS event_rsvp_deadline_hours,
       COALESCE(e.starts_at <= now(), false) AS event_already_started,
       e.status AS event_status,
       ctr.pid AS topic_pid,
       ctr.title AS topic_title,
       ctr.status AS topic_status,
       ctr.moderation_note AS topic_moderation_note,
       u.pid AS user_pid, u.name AS user_name, u.email AS user_email, u.role AS user_role,
       u.status AS user_status, (u.email_verified_at IS NOT NULL) AS user_verified,
       (u.email_ownership_verified_at IS NOT NULL) AS user_ownership_verified,
       EXISTS (
           SELECT 1
             FROM notification_preferences p
            WHERE p.user_id = n.user_id
              AND p.notification_type = 'post_event_followup'
              AND p.series_id IS NULL
              AND p.topic_tag IS NULL
              AND p.email_enabled = false
       ) AS post_event_opted_out,
       EXISTS (
           SELECT 1
             FROM notification_preferences p
            WHERE p.user_id = n.user_id
              AND p.notification_type = 'volunteer_updates'
              AND p.series_id IS NULL
              AND p.topic_tag IS NULL
              AND p.email_enabled = false
       ) AS volunteer_updates_opted_out,
       EXISTS (
           SELECT 1
             FROM notification_preferences p
            WHERE p.user_id = n.user_id
              AND p.notification_type = n.notification_type
              AND p.email_enabled = true
              AND (
                  n.notification_type <> 'event_published'
                  OR (p.series_id IS NULL AND p.topic_tag IS NULL)
                  OR (e.series_id IS NOT NULL AND p.series_id = e.series_id)
                  OR (p.topic_tag IS NOT NULL AND p.topic_tag = ANY(COALESCE(e.topic_tags, '{}'::text[])))
              )
       ) AS pref_enabled,
       EXISTS (
           SELECT 1
             FROM notification_preferences p
            WHERE p.user_id = n.user_id
              AND p.notification_type = 'topic_request_status_changed'
              AND p.series_id IS NULL
              AND p.topic_tag IS NULL
              AND p.email_enabled = false
       ) AS topic_opted_out
  FROM email_notifications n
  JOIN users u ON u.id = n.user_id
  LEFT JOIN events e ON e.id = n.event_id
  LEFT JOIN outbox_events o ON o.id = n.outbox_event_id
  LEFT JOIN community_topic_requests ctr
         ON n.notification_type = 'topic_request_status_changed'
        AND o.aggregate_type = 'topic_request'
        AND ctr.id = o.aggregate_id
 WHERE n.id = $1::bigint",
            vec![claimed.id.into()],
        ))
        .await?;
    let Some(r) = row else {
        tracing::error!(
            email_notification_id = claimed.id,
            error_code = "render_error",
            "notification recipient row not found"
        );
        return Ok(Prepared::Permanent("render_error"));
    };
    let notification_type_str: String = r.try_get("", "notification_type")?;
    let Ok(notif_type) = notification_type_str.parse::<EmailNotificationType>() else {
        tracing::error!(
            email_notification_id = claimed.id,
            error_code = "render_error",
            "unknown notification_type"
        );
        return Ok(Prepared::Permanent("render_error"));
    };

    let event_status: Option<String> = r.try_get("", "event_status")?;
    match notif_type {
        EmailNotificationType::EventCancelled => {
            if event_status.as_deref() != Some("cancelled") {
                return Ok(Prepared::Skip(SKIP_EVENT_STATUS_CHANGED));
            }
        }
        EmailNotificationType::EventAnnouncement => {
            if !matches!(event_status.as_deref(), Some("published" | "completed")) {
                return Ok(Prepared::Skip(SKIP_EVENT_NOT_PUBLISHED));
            }
        }
        EmailNotificationType::PostEventFollowup => {
            if event_status.as_deref() != Some("completed") {
                return Ok(Prepared::Skip(SKIP_EVENT_STATUS_CHANGED));
            }
        }
        EmailNotificationType::RsvpReconfirmationAutoReleased => {
            if !matches!(event_status.as_deref(), Some("published" | "completed")) {
                return Ok(Prepared::Skip(SKIP_EVENT_STATUS_CHANGED));
            }
        }
        EmailNotificationType::VolunteerAssignmentReviewed
        | EmailNotificationType::VolunteerAssignmentCompleted => {
            if !matches!(event_status.as_deref(), Some("published" | "completed")) {
                return Ok(Prepared::Skip(SKIP_EVENT_STATUS_CHANGED));
            }
        }
        EmailNotificationType::TopicRequestStatusChanged => {
            let topic_status: Option<String> = r.try_get("", "topic_status")?;
            if !matches!(
                topic_status.as_deref(),
                Some("accepted_for_cfp" | "scheduled")
            ) {
                return Ok(Prepared::Skip(SKIP_EVENT_STATUS_CHANGED));
            }
        }
        _ => {
            if event_status.as_deref() != Some("published") {
                return Ok(Prepared::Skip(SKIP_EVENT_NOT_PUBLISHED));
            }
        }
    }
    let user_status: String = r.try_get("", "user_status")?;
    let verified: bool = r.try_get("", "user_verified")?;
    if user_status != "active" || !verified {
        return Ok(Prepared::Skip(SKIP_USER_INACTIVE));
    }
    let ownership_verified: bool = r.try_get("", "user_ownership_verified")?;
    if policy.require_email_ownership_for_event_emails && !ownership_verified {
        return Ok(Prepared::Skip(SKIP_EMAIL_OWNERSHIP_UNPROVEN));
    }

    let user_name: String = r.try_get("", "user_name")?;
    let user_email: String = r.try_get("", "user_email")?;
    if crate::models::email_suppressions::Model::is_suppressed(db, &user_email).await? {
        return Ok(Prepared::Skip(SKIP_EMAIL_SUPPRESSED));
    }
    let user_pid: Uuid = r.try_get("", "user_pid")?;
    let user_role: String = r.try_get("", "user_role")?;
    let row_user_id: i64 = r.try_get("", "user_id")?;
    let row_event_id: Option<i64> = r.try_get("", "event_id")?;
    let event_already_started: bool = r.try_get("", "event_already_started")?;

    let built = if notif_type == EmailNotificationType::TopicRequestStatusChanged {
        if r.try_get::<bool>("", "topic_opted_out")? {
            return Ok(Prepared::Skip(SKIP_OPTED_OUT));
        }
        let (Some(topic_pid), Some(topic_title), Some(topic_status)) = (
            r.try_get::<Option<Uuid>>("", "topic_pid")?,
            r.try_get::<Option<String>>("", "topic_title")?,
            r.try_get::<Option<String>>("", "topic_status")?,
        ) else {
            return Ok(Prepared::Permanent("render_error"));
        };
        let to_status = r
            .try_get::<Option<String>>("", "outbox_to_status")?
            .unwrap_or(topic_status);
        let moderation_note = r
            .try_get::<Option<String>>("", "topic_moderation_note")?
            .or(r.try_get::<Option<String>>("", "outbox_moderation_note")?);
        let event_visible = matches!(event_status.as_deref(), Some("published" | "completed"));
        let linked_event_pid = if event_visible {
            r.try_get::<Option<Uuid>>("", "event_pid")?
        } else {
            None
        };
        let linked_event_title = if event_visible {
            r.try_get::<Option<String>>("", "event_title")?
        } else {
            None
        };
        EventNotificationMailer::build_topic_request_status_changed_outbound(
            settings,
            &TopicRequestStatusChangedMail {
                to: &user_email,
                recipient_name: &user_name,
                user_pid,
                email_pid: claimed.pid,
                topic_pid,
                topic_title: &topic_title,
                status: &to_status,
                event_pid: linked_event_pid,
                event_title: linked_event_title.as_deref(),
                moderation_note: moderation_note.as_deref(),
            },
        )
    } else {
        let Some(event_title) = r.try_get::<Option<String>>("", "event_title")? else {
            return Ok(Prepared::Permanent("render_error"));
        };

        if notif_type == EmailNotificationType::EventPublished {
            if !r.try_get::<bool>("", "pref_enabled")? {
                return Ok(Prepared::Skip(SKIP_OPTED_OUT));
            }
            let (Some(event_pid), Some(starts_at), Some(timezone), Some(location)) = (
                r.try_get::<Option<Uuid>>("", "event_pid")?,
                r.try_get::<Option<sea_orm::prelude::DateTimeWithTimeZone>>("", "event_starts_at")?,
                r.try_get::<Option<String>>("", "event_timezone")?,
                r.try_get::<Option<String>>("", "event_location_type")?,
            ) else {
                return Ok(Prepared::Permanent("render_error"));
            };
            let venue_name: Option<String> = r.try_get("", "event_venue_name")?;
            let venue_address: Option<String> = r.try_get("", "event_venue_address")?;
            notification_type_str
                .parse::<crate::models::notification_preferences::NotificationType>()
                .and_then(|t| {
                    EventNotificationMailer::build_event_published_outbound(
                        settings,
                        &EventPublishedMail {
                            to: &user_email,
                            recipient_name: &user_name,
                            notification_type: t.as_str(),
                            user_pid,
                            email_pid: claimed.pid,
                            event_pid,
                            event_title: &event_title,
                            starts_at,
                            timezone: &timezone,
                            location_type: &location,
                            venue_name: venue_name.as_deref(),
                            venue_address: venue_address.as_deref(),
                        },
                    )
                })
        } else if notif_type == EmailNotificationType::PostEventFollowup {
            if r.try_get::<bool>("", "post_event_opted_out")? {
                return Ok(Prepared::Skip(SKIP_OPTED_OUT));
            }
            let (
                Some(event_id),
                Some(event_pid),
                Some(starts_at),
                Some(ends_at),
                Some(timezone),
                Some(location_type),
            ) = (
                row_event_id,
                r.try_get::<Option<Uuid>>("", "event_pid")?,
                r.try_get::<Option<sea_orm::prelude::DateTimeWithTimeZone>>("", "event_starts_at")?,
                r.try_get::<Option<sea_orm::prelude::DateTimeWithTimeZone>>("", "event_ends_at")?,
                r.try_get::<Option<String>>("", "event_timezone")?,
                r.try_get::<Option<String>>("", "event_location_type")?,
            )
            else {
                return Ok(Prepared::Permanent("render_error"));
            };
            let Some(role_info) =
                resolve_post_event_followup_role(db, event_id, row_user_id).await?
            else {
                return Ok(Prepared::Skip(SKIP_PARTICIPATION_STATUS_CHANGED));
            };
            let venue_name: Option<String> = r.try_get("", "event_venue_name")?;
            let venue_address: Option<String> = r.try_get("", "event_venue_address")?;
            let recap_markdown: Option<String> = r.try_get("", "event_recap_markdown")?;
            let recording_url: Option<String> = r.try_get("", "event_recording_url")?;
            let stats = load_post_event_followup_stats(db, event_id, row_user_id).await?;
            let visible_sponsors =
                crate::models::event_sponsors::load_for_event(db, event_id, true)
                    .await
                    .map_err(|err| DbErr::Custom(err.to_string()))?;
            let followup_sponsors: Vec<PostEventFollowupSponsor<'_>> = visible_sponsors
                .iter()
                .map(|row| {
                    let tier_label = match row.attachment.tier.parse::<EventSponsorTier>() {
                        Ok(tier) => tier.display_label(),
                        Err(_) => row.attachment.tier.as_str(),
                    };
                    PostEventFollowupSponsor {
                        name: row.sponsor.name.as_str(),
                        tier_label,
                        custom_note: row.attachment.custom_note.as_deref(),
                        website_url: row.sponsor.website_url.as_deref(),
                        promo_url: row.effective_promo_url.as_deref(),
                        promo_label: row.effective_promo_label.as_deref(),
                    }
                })
                .collect();
            let feedback_closes_at =
                ends_at + chrono::Duration::days(settings.feedback.window_days);
            let feedback_window_open = chrono::Utc::now() < feedback_closes_at.to_utc();
            let built_followup = EventNotificationMailer::build_post_event_followup_outbound(
                settings,
                &PostEventFollowupMail {
                    to: &user_email,
                    recipient_name: &user_name,
                    user_pid,
                    email_pid: claimed.pid,
                    event_pid,
                    event_title: &event_title,
                    starts_at,
                    ends_at,
                    timezone: &timezone,
                    location_type: &location_type,
                    venue_name: venue_name.as_deref(),
                    venue_address: venue_address.as_deref(),
                    attendee_checked_in: role_info.attendee_participation_pid.is_some(),
                    attendee_participation_pid: role_info.attendee_participation_pid,
                    speaker_participation_pid: role_info.speaker_participation_pid,
                    primary_submission_pid: role_info.primary_submission_pid,
                    has_event_recap: recap_markdown
                        .as_deref()
                        .is_some_and(|s| !s.trim().is_empty()),
                    has_event_recording: recording_url
                        .as_deref()
                        .is_some_and(|s| !s.trim().is_empty()),
                    shared_slides_count: stats.shared_slides_count,
                    session_recordings_count: stats.session_recordings_count,
                    session_repos_count: stats.session_repos_count,
                    has_personal_recap: stats.has_personal_recap,
                    feedback_closes_at,
                    feedback_window_open,
                    sponsors: followup_sponsors,
                },
            );
            built_followup
        } else if matches!(
            notif_type,
            EmailNotificationType::VolunteerApplicationReceived
                | EmailNotificationType::VolunteerAssignmentReviewed
                | EmailNotificationType::VolunteerAssignmentCompleted
                | EmailNotificationType::VolunteerReminder
        ) {
            if matches!(
                notif_type,
                EmailNotificationType::VolunteerAssignmentCompleted
                    | EmailNotificationType::VolunteerReminder
            ) && r.try_get::<bool>("", "volunteer_updates_opted_out")?
            {
                return Ok(Prepared::Skip(SKIP_OPTED_OUT));
            }

            let (
                Some(event_id),
                Some(event_pid),
                Some(starts_at),
                Some(ends_at),
                Some(timezone),
                Some(location_type),
            ) = (
                row_event_id,
                r.try_get::<Option<Uuid>>("", "event_pid")?,
                r.try_get::<Option<sea_orm::prelude::DateTimeWithTimeZone>>("", "event_starts_at")?,
                r.try_get::<Option<sea_orm::prelude::DateTimeWithTimeZone>>("", "event_ends_at")?,
                r.try_get::<Option<String>>("", "event_timezone")?,
                r.try_get::<Option<String>>("", "event_location_type")?,
            )
            else {
                return Ok(Prepared::Permanent("render_error"));
            };
            let venue_name: Option<String> = r.try_get("", "event_venue_name")?;
            let venue_address: Option<String> = r.try_get("", "event_venue_address")?;
            let dedupe_key: String = r.try_get("", "dedupe_key")?;

            if notif_type == EmailNotificationType::VolunteerReminder {
                if event_already_started {
                    return Ok(Prepared::Skip(SKIP_EVENT_ALREADY_STARTED));
                }
                if let Some((dk_ev, dk_user)) =
                    crate::models::email_notifications::parse_volunteer_reminder_dedupe_key(
                        &dedupe_key,
                    )
                {
                    if dk_ev != event_id || dk_user != row_user_id {
                        return Ok(Prepared::Permanent("render_error"));
                    }
                }
                let rem_row = db
                    .query_one_raw(stmt(
                        r"SELECT eva.briefing_note, evr.title AS role_title
                        FROM event_volunteer_assignments eva
                        JOIN event_volunteer_roles evr ON evr.id = eva.role_id
                       WHERE eva.event_id = $1::bigint
                         AND eva.user_id = $2::bigint
                         AND eva.status = 'approved'
                       ORDER BY eva.id DESC
                       LIMIT 1",
                        vec![event_id.into(), row_user_id.into()],
                    ))
                    .await?;
                let Some(rem_row) = rem_row else {
                    return Ok(Prepared::Skip(SKIP_PARTICIPATION_STATUS_CHANGED));
                };
                let role_title: String = rem_row.try_get("", "role_title")?;
                let briefing_note: Option<String> = rem_row.try_get("", "briefing_note")?;
                EventNotificationMailer::build_volunteer_reminder_outbound(
                    settings,
                    &crate::mailers::event_notifications::VolunteerReminderMail {
                        to: &user_email,
                        recipient_name: &user_name,
                        user_pid,
                        email_pid: claimed.pid,
                        event_pid,
                        event_title: &event_title,
                        starts_at,
                        ends_at,
                        timezone: &timezone,
                        location_type: &location_type,
                        venue_name: venue_name.as_deref(),
                        venue_address: venue_address.as_deref(),
                        role_title: &role_title,
                        briefing_note: briefing_note.as_deref(),
                    },
                )
            } else {
                let outbox_aggregate_id: Option<i64> = r.try_get("", "outbox_aggregate_id")?;
                let outbox_decision: Option<String> = r.try_get("", "outbox_decision")?;
                let parsed =
                    crate::models::email_notifications::parse_volunteer_assignment_dedupe_key(
                        &notification_type_str,
                        &dedupe_key,
                    );
                let assignment_id = parsed.map(|(id, _)| id).or(outbox_aggregate_id);
                let decision_opt = parsed.and_then(|(_, d)| d).or_else(|| {
                outbox_decision
                    .as_deref()
                    .and_then(crate::models::event_volunteer_assignments::VolunteerReviewDecision::parse_token)
            });

                let Some(assignment_id) = assignment_id else {
                    return Ok(Prepared::Permanent("render_error"));
                };
                if notif_type == EmailNotificationType::VolunteerAssignmentReviewed
                    && decision_opt.is_none()
                {
                    return Ok(Prepared::Permanent("render_error"));
                }

                let eva_row = db
                    .query_one_raw(stmt(
                        r"SELECT eva.user_id, eva.event_id, eva.status, eva.briefing_note,
                             evr.title AS role_title
                        FROM event_volunteer_assignments eva
                        JOIN event_volunteer_roles evr ON evr.id = eva.role_id
                       WHERE eva.id = $1::bigint",
                        vec![assignment_id.into()],
                    ))
                    .await?;
                let Some(eva_row) = eva_row else {
                    return Ok(Prepared::Permanent("render_error"));
                };
                let eva_user_id: i64 = eva_row.try_get("", "user_id")?;
                let eva_event_id: i64 = eva_row.try_get("", "event_id")?;
                if eva_user_id != row_user_id || eva_event_id != event_id {
                    return Ok(Prepared::Permanent("render_error"));
                }
                let eva_status: String = eva_row.try_get("", "status")?;
                let role_title: String = eva_row.try_get("", "role_title")?;
                let briefing_note: Option<String> = eva_row.try_get("", "briefing_note")?;

                match notif_type {
                    EmailNotificationType::VolunteerApplicationReceived => {
                        if eva_status != "pending" {
                            return Ok(Prepared::Skip(SKIP_APPLICATION_STATUS_CHANGED));
                        }
                        EventNotificationMailer::build_volunteer_application_received(
                        settings,
                        &crate::mailers::event_notifications::VolunteerApplicationReceivedMail {
                            to: &user_email,
                            recipient_name: &user_name,
                            email_pid: claimed.pid,
                            event_pid,
                            event_title: &event_title,
                            starts_at,
                            ends_at,
                            timezone: &timezone,
                            location_type: &location_type,
                            venue_name: venue_name.as_deref(),
                            venue_address: venue_address.as_deref(),
                            role_title: &role_title,
                        },
                    )
                    .map(OutboundEmail::plain)
                    }
                    EmailNotificationType::VolunteerAssignmentReviewed => {
                        let Some(decision) = decision_opt else {
                            return Ok(Prepared::Permanent("render_error"));
                        };
                        if eva_status != decision.target_status().as_str() {
                            return Ok(Prepared::Skip(SKIP_APPLICATION_STATUS_CHANGED));
                        }
                        EventNotificationMailer::build_volunteer_assignment_reviewed(
                            settings,
                            &crate::mailers::event_notifications::VolunteerAssignmentReviewedMail {
                                to: &user_email,
                                recipient_name: &user_name,
                                email_pid: claimed.pid,
                                event_pid,
                                event_title: &event_title,
                                starts_at,
                                ends_at,
                                timezone: &timezone,
                                location_type: &location_type,
                                venue_name: venue_name.as_deref(),
                                venue_address: venue_address.as_deref(),
                                role_title: &role_title,
                                decision,
                                briefing_note: briefing_note.as_deref(),
                            },
                        )
                        .map(OutboundEmail::plain)
                    }
                    EmailNotificationType::VolunteerAssignmentCompleted => {
                        if eva_status != "completed" {
                            return Ok(Prepared::Skip(SKIP_PARTICIPATION_STATUS_CHANGED));
                        }
                        EventNotificationMailer::build_volunteer_assignment_completed_outbound(
                        settings,
                        &crate::mailers::event_notifications::VolunteerAssignmentCompletedMail {
                            to: &user_email,
                            recipient_name: &user_name,
                            user_pid,
                            email_pid: claimed.pid,
                            event_title: &event_title,
                            role_title: &role_title,
                        },
                    )
                    }
                    _ => Err(crate::errors::AppError::Internal("unreachable".into())),
                }
            }
        } else {
            match notif_type {
            EmailNotificationType::EventPublished => {
                Err(crate::errors::AppError::Internal("unreachable".into()))
            }
            EmailNotificationType::AttendeeApplicationReceived
            | EmailNotificationType::AttendeeApplicationReviewed
            | EmailNotificationType::AttendeeRegistrationRevoked => {
                let dedupe_key: String = r.try_get("", "dedupe_key")?;
                let outbox_aggregate_id: Option<i64> = r.try_get("", "outbox_aggregate_id")?;
                let outbox_decision: Option<String> = r.try_get("", "outbox_decision")?;
                let Some((application_id, decision_opt)) = resolve_application_target(
                    claimed.id,
                    notif_type,
                    &dedupe_key,
                    outbox_aggregate_id,
                    outbox_decision.as_deref(),
                ) else {
                    return Ok(Prepared::Permanent("render_error"));
                };

                let expected_status = match (notif_type, decision_opt) {
                    (EmailNotificationType::AttendeeApplicationReceived, None) => "pending",
                    (EmailNotificationType::AttendeeApplicationReviewed, Some(dec)) => {
                        dec.expected_participation_status()
                    }
                    (EmailNotificationType::AttendeeRegistrationRevoked, None) => "revoked",
                    _ => return Ok(Prepared::Permanent("render_error")),
                };
                let require_ticket = matches!(
                    (notif_type, decision_opt),
                    (
                        EmailNotificationType::AttendeeApplicationReviewed,
                        Some(ApplicationDecision::Approved)
                    )
                );

                let app_target = match check_application_status(
                    db,
                    claimed.id,
                    application_id,
                    row_user_id,
                    row_event_id,
                    expected_status,
                    require_ticket,
                )
                .await?
                {
                    Ok(target) => target,
                    Err(skip_or_perm) => return Ok(skip_or_perm),
                };

                let (
                    Some(event_pid),
                    Some(starts_at),
                    Some(ends_at),
                    Some(timezone),
                    Some(location_type),
                ) = (
                    r.try_get::<Option<Uuid>>("", "event_pid")?,
                    r.try_get::<Option<sea_orm::prelude::DateTimeWithTimeZone>>(
                        "",
                        "event_starts_at",
                    )?,
                    r.try_get::<Option<sea_orm::prelude::DateTimeWithTimeZone>>(
                        "",
                        "event_ends_at",
                    )?,
                    r.try_get::<Option<String>>("", "event_timezone")?,
                    r.try_get::<Option<String>>("", "event_location_type")?,
                )
                else {
                    return Ok(Prepared::Permanent("render_error"));
                };
                let venue_name: Option<String> = r.try_get("", "event_venue_name")?;
                let venue_address: Option<String> = r.try_get("", "event_venue_address")?;

                match (notif_type, decision_opt) {
                    (EmailNotificationType::AttendeeApplicationReceived, None) => {
                        EventNotificationMailer::build_attendee_application_received(
                            settings,
                            &AttendeeApplicationReceivedMail {
                                to: &user_email,
                                recipient_name: &user_name,
                                email_pid: claimed.pid,
                                event_pid,
                                event_title: &event_title,
                                starts_at,
                                ends_at,
                                timezone: &timezone,
                                location_type: &location_type,
                                venue_name: venue_name.as_deref(),
                                venue_address: venue_address.as_deref(),
                            },
                        )
                        .map(OutboundEmail::plain)
                    }
                    (EmailNotificationType::AttendeeApplicationReviewed, Some(decision)) => {
                        let mut inline_bundle = match PreparedInlineQr::from_optional(
                            claimed.id,
                            claimed.pid,
                            &settings.mail.domain,
                            app_target.ticket_code.as_deref(),
                        ) {
                            Ok(bundle) => bundle,
                            Err(perm) => return Ok(perm),
                        };
                        let qr_asset = inline_bundle.as_mut().and_then(PreparedInlineQr::take_qr);
                        let qr_display = inline_bundle.as_ref().map(PreparedInlineQr::display);
                        let after_approval = matches!(decision, ApplicationDecision::Rejected)
                            && app_target.reviewed_from_status.as_deref() == Some("registered");
                        let review_note = matches!(decision, ApplicationDecision::Rejected)
                            .then_some(app_target.review_note.as_deref())
                            .flatten();
                        EventNotificationMailer::build_attendee_application_reviewed_outbound(
                            settings,
                            &AttendeeApplicationReviewedMail {
                                to: &user_email,
                                recipient_name: &user_name,
                                email_pid: claimed.pid,
                                event_pid,
                                event_title: &event_title,
                                starts_at,
                                ends_at,
                                timezone: &timezone,
                                location_type: &location_type,
                                venue_name: venue_name.as_deref(),
                                venue_address: venue_address.as_deref(),
                                decision,
                                review_note,
                                after_approval,
                                qr: qr_display,
                            },
                            qr_asset,
                        )
                    }
                    (EmailNotificationType::AttendeeRegistrationRevoked, None) => {
                        let after_approval = app_target.cancelled_from_status.as_deref()
                            == Some("registered")
                            || app_target.reviewed_from_status.as_deref() == Some("registered");
                        let revoke_note = app_target
                            .review_note
                            .as_deref()
                            .or(app_target.cancel_reason.as_deref());
                        EventNotificationMailer::build_attendee_registration_revoked(
                            settings,
                            &AttendeeRegistrationRevokedMail {
                                to: &user_email,
                                recipient_name: &user_name,
                                email_pid: claimed.pid,
                                event_pid,
                                event_title: &event_title,
                                revoke_note,
                                after_approval,
                            },
                        )
                        .map(OutboundEmail::plain)
                    }
                    _ => return Ok(Prepared::Permanent("render_error")),
                }
            }
            EmailNotificationType::SpeakerSubmissionReceived
            | EmailNotificationType::SpeakerSubmissionReviewed
            | EmailNotificationType::SpeakerSubmissionRevoked
            | EmailNotificationType::SpeakerSubmissionRevisionRequested
            | EmailNotificationType::VolunteerApplicationReceived
            | EmailNotificationType::VolunteerAssignmentReviewed
            | EmailNotificationType::VolunteerAssignmentCompleted
            | EmailNotificationType::VolunteerReminder => {
                let dedupe_key: String = r.try_get("", "dedupe_key")?;
                let outbox_aggregate_id: Option<i64> = r.try_get("", "outbox_aggregate_id")?;
                let outbox_decision: Option<String> = r.try_get("", "outbox_decision")?;
                let Some((submission_id, decision_opt)) = resolve_submission_target(
                    claimed.id,
                    notif_type,
                    &dedupe_key,
                    outbox_aggregate_id,
                    outbox_decision.as_deref(),
                ) else {
                    return Ok(Prepared::Permanent("render_error"));
                };
                let expected_status = match (notif_type, decision_opt) {
                    (EmailNotificationType::SpeakerSubmissionReceived, None) => "pending",
                    (EmailNotificationType::SpeakerSubmissionReviewed, Some(dec)) => {
                        dec.expected_participation_status()
                    }
                    (EmailNotificationType::SpeakerSubmissionRevoked, None) => "revoked",
                    (EmailNotificationType::SpeakerSubmissionRevisionRequested, None) => {
                        "revision_requested"
                    }
                    _ => return Ok(Prepared::Permanent("render_error")),
                };
                let require_ticket = matches!(
                    (notif_type, decision_opt),
                    (
                        EmailNotificationType::SpeakerSubmissionReviewed,
                        Some(SpeakerReviewDecision::Approved)
                    )
                );
                let target = match check_submission_status(
                    db,
                    claimed.id,
                    submission_id,
                    row_user_id,
                    row_event_id,
                    expected_status,
                    require_ticket,
                )
                .await?
                {
                    Ok(target) => target,
                    Err(skip_or_perm) => return Ok(skip_or_perm),
                };
                match (notif_type, decision_opt) {
                    (EmailNotificationType::SpeakerSubmissionReceived, None) => {
                        EventNotificationMailer::build_speaker_submission_received(
                            settings,
                            &SpeakerSubmissionReceivedMail {
                                to: &user_email,
                                recipient_name: &user_name,
                                email_pid: claimed.pid,
                                event_title: &event_title,
                                topic_title: &target.topic_title,
                                submission_pid: target.submission_pid,
                            },
                        )
                        .map(OutboundEmail::plain)
                    }
                    (EmailNotificationType::SpeakerSubmissionReviewed, Some(decision)) => {
                        let (Some(event_pid), Some(timezone)) = (
                            r.try_get::<Option<Uuid>>("", "event_pid")?,
                            r.try_get::<Option<String>>("", "event_timezone")?,
                        ) else {
                            return Ok(Prepared::Permanent("render_error"));
                        };
                        let materials_closes_at: Option<sea_orm::prelude::DateTimeWithTimeZone> =
                            r.try_get("", "event_materials_closes_at")?;
                        let mut inline_bundle = match PreparedInlineQr::from_optional(
                            claimed.id,
                            claimed.pid,
                            &settings.mail.domain,
                            target.ticket_code.as_deref(),
                        ) {
                            Ok(bundle) => bundle,
                            Err(perm) => return Ok(perm),
                        };
                        let qr_asset = inline_bundle.as_mut().and_then(PreparedInlineQr::take_qr);
                        let qr_display = inline_bundle.as_ref().map(PreparedInlineQr::display);
                        EventNotificationMailer::build_speaker_submission_reviewed_outbound(
                            settings,
                            &SpeakerSubmissionReviewedMail {
                                to: &user_email,
                                recipient_name: &user_name,
                                email_pid: claimed.pid,
                                event_pid,
                                event_title: &event_title,
                                topic_title: &target.topic_title,
                                decision,
                                review_note: target.review_note.as_deref(),
                                after_approval: matches!(
                                    decision,
                                    SpeakerReviewDecision::Rejected
                                ) && target.reviewed_from_status.as_deref() == Some("approved"),
                                attendee_application_cancelled: r
                                    .try_get("", "attendee_application_cancelled")?,
                                materials_closes_at,
                                timezone: &timezone,
                                submission_pid: target.submission_pid,
                                qr: qr_display,
                            },
                            qr_asset,
                        )
                    }
                    (EmailNotificationType::SpeakerSubmissionRevoked, None) => {
                        let revoke_note = target
                            .review_note
                            .as_deref()
                            .or(target.cancel_reason.as_deref());
                        EventNotificationMailer::build_speaker_submission_revoked(
                            settings,
                            &SpeakerSubmissionRevokedMail {
                                to: &user_email,
                                recipient_name: &user_name,
                                email_pid: claimed.pid,
                                event_title: &event_title,
                                topic_title: &target.topic_title,
                                submission_pid: target.submission_pid,
                                revoke_note,
                                after_approval: target.reviewed_from_status.as_deref()
                                    == Some("approved"),
                            },
                        )
                        .map(OutboundEmail::plain)
                    }
                    (EmailNotificationType::SpeakerSubmissionRevisionRequested, None) => {
                        EventNotificationMailer::build_speaker_submission_revision_requested(
                            settings,
                            &SpeakerSubmissionRevisionRequestedMail {
                                to: &user_email,
                                recipient_name: &user_name,
                                email_pid: claimed.pid,
                                event_title: &event_title,
                                topic_title: &target.topic_title,
                                submission_pid: target.submission_pid,
                            },
                        )
                        .map(OutboundEmail::plain)
                    }
                    _ => return Ok(Prepared::Permanent("render_error")),
                }
            }
            other => match other {
                EmailNotificationType::EventCancelled => {
                let (Some(event_pid), Some(starts_at), Some(timezone)) = (
                    r.try_get::<Option<Uuid>>("", "event_pid")?,
                    r.try_get::<Option<sea_orm::prelude::DateTimeWithTimeZone>>(
                        "",
                        "event_starts_at",
                    )?,
                    r.try_get::<Option<String>>("", "event_timezone")?,
                ) else {
                    return Ok(Prepared::Permanent("render_error"));
                };
                EventNotificationMailer::build_event_cancelled(
                    settings,
                    &EventCancelledMail {
                        to: &user_email,
                        recipient_name: &user_name,
                        email_pid: claimed.pid,
                        event_pid,
                        event_title: &event_title,
                        starts_at,
                        timezone: &timezone,
                    },
                )
            }
            EmailNotificationType::EventScheduleChanged => {
                if event_already_started {
                    return Ok(Prepared::Skip(SKIP_EVENT_ALREADY_STARTED));
                }
                let dedupe_key: String = r.try_get("", "dedupe_key")?;
                let outbox_rev: Option<i32> = r.try_get("", "outbox_schedule_revision")?;
                let expected_rev = parse_event_schedule_changed_dedupe_key(&dedupe_key)
                    .map(|(_, rev, _)| rev)
                    .or(outbox_rev);
                let event_schedule_revision: Option<i32> =
                    r.try_get("", "event_schedule_revision")?;
                if expected_rev.is_none() || expected_rev != event_schedule_revision {
                    return Ok(Prepared::Skip(SKIP_SUPERSEDED_SCHEDULE_REVISION));
                }
                let Some(event_id) = row_event_id else {
                    return Ok(Prepared::Permanent("render_error"));
                };
                if !has_confirmed_participation(db, event_id, row_user_id).await? {
                    return Ok(Prepared::Skip(SKIP_PARTICIPATION_STATUS_CHANGED));
                }
                let (
                    Some(event_pid),
                    Some(starts_at),
                    Some(ends_at),
                    Some(timezone),
                    Some(location_type),
                ) = (
                    r.try_get::<Option<Uuid>>("", "event_pid")?,
                    r.try_get::<Option<sea_orm::prelude::DateTimeWithTimeZone>>(
                        "",
                        "event_starts_at",
                    )?,
                    r.try_get::<Option<sea_orm::prelude::DateTimeWithTimeZone>>(
                        "",
                        "event_ends_at",
                    )?,
                    r.try_get::<Option<String>>("", "event_timezone")?,
                    r.try_get::<Option<String>>("", "event_location_type")?,
                )
                else {
                    return Ok(Prepared::Permanent("render_error"));
                };
                let venue_name: Option<String> = r.try_get("", "event_venue_name")?;
                let venue_address: Option<String> = r.try_get("", "event_venue_address")?;
                EventNotificationMailer::build_event_schedule_changed(
                    settings,
                    &EventScheduleChangedMail {
                        to: &user_email,
                        recipient_name: &user_name,
                        email_pid: claimed.pid,
                        event_pid,
                        event_title: &event_title,
                        starts_at,
                        ends_at,
                        timezone: &timezone,
                        location_type: &location_type,
                        venue_name: venue_name.as_deref(),
                        venue_address: venue_address.as_deref(),
                    },
                )
            }
            EmailNotificationType::EventReminder24h => {
                if event_already_started {
                    return Ok(Prepared::Skip(SKIP_EVENT_ALREADY_STARTED));
                }
                let Some(event_id) = row_event_id else {
                    return Ok(Prepared::Permanent("render_error"));
                };
                if !has_confirmed_participation(db, event_id, row_user_id).await? {
                    return Ok(Prepared::Skip(SKIP_PARTICIPATION_STATUS_CHANGED));
                }
                let (
                    Some(event_pid),
                    Some(starts_at),
                    Some(ends_at),
                    Some(timezone),
                    Some(location_type),
                ) = (
                    r.try_get::<Option<Uuid>>("", "event_pid")?,
                    r.try_get::<Option<sea_orm::prelude::DateTimeWithTimeZone>>(
                        "",
                        "event_starts_at",
                    )?,
                    r.try_get::<Option<sea_orm::prelude::DateTimeWithTimeZone>>(
                        "",
                        "event_ends_at",
                    )?,
                    r.try_get::<Option<String>>("", "event_timezone")?,
                    r.try_get::<Option<String>>("", "event_location_type")?,
                )
                else {
                    return Ok(Prepared::Permanent("render_error"));
                };
                let venue_name: Option<String> = r.try_get("", "event_venue_name")?;
                let venue_address: Option<String> = r.try_get("", "event_venue_address")?;
                let event_schedule_revision: Option<i32> =
                    r.try_get("", "event_schedule_revision")?;
                let auto_release_enabled: bool = r
                    .try_get::<Option<bool>>("", "event_rsvp_auto_release_enabled")?
                    .unwrap_or(false);
                let deadline_hours: Option<i32> =
                    r.try_get("", "event_rsvp_deadline_hours")?;

                let attendee_row = db
                    .query_one_raw(stmt(
                        r"SELECT ep.pid, ep.reconfirmation_status
  FROM event_participations ep
 WHERE ep.event_id = $1::bigint
   AND ep.user_id = $2::bigint
   AND ep.participation_type = 'attendee'
   AND ep.status = 'registered'
 LIMIT 1",
                        vec![event_id.into(), row_user_id.into()],
                    ))
                    .await?;
                let mut reconfirmation_pending = false;
                let mut reconfirmation_confirmed = false;
                let mut confirm_url: Option<String> = None;
                let mut release_url: Option<String> = None;
                let mut auto_release_deadline_at = None;
                if let Some(att) = attendee_row {
                    let part_pid: Uuid = att.try_get("", "pid")?;
                    let reconf_status: String = att.try_get("", "reconfirmation_status")?;
                    if reconf_status == "pending" {
                        reconfirmation_pending = true;
                        let rev = event_schedule_revision.unwrap_or(0);
                        let now_unix = chrono::Utc::now().timestamp();
                        let exp_unix = rsvp_reconfirmation_tokens::bounded_expiration_unix(
                            starts_at.to_utc().timestamp(),
                            now_unix,
                        );
                        let token = rsvp_reconfirmation_tokens::issue(
                            settings.notifications.unsubscribe_token_secret.expose(),
                            event_pid,
                            part_pid,
                            rev,
                            exp_unix,
                        );
                        let frontend = settings.frontend_url.trim_end_matches('/');
                        confirm_url =
                            Some(format!("{frontend}/rsvp/reconfirm?token={token}&intent=confirm"));
                        release_url =
                            Some(format!("{frontend}/rsvp/reconfirm?token={token}&intent=release"));
                        if auto_release_enabled {
                            auto_release_deadline_at = deadline_hours.map(|h| {
                                (starts_at.to_utc() - chrono::Duration::hours(i64::from(h)))
                                    .fixed_offset()
                            });
                        }
                    } else if reconf_status == "confirmed" {
                        reconfirmation_confirmed = true;
                    }
                }
                let lab_checklist = crate::models::lab_checklists::load_reminder_checklist_counts(
                    db,
                    event_id,
                    row_user_id,
                )
                .await?;
                EventNotificationMailer::build_event_reminder_24h(
                    settings,
                    &EventReminderMail {
                        to: &user_email,
                        recipient_name: &user_name,
                        email_pid: claimed.pid,
                        event_pid,
                        event_title: &event_title,
                        starts_at,
                        ends_at,
                        timezone: &timezone,
                        location_type: &location_type,
                        venue_name: venue_name.as_deref(),
                        venue_address: venue_address.as_deref(),
                        reconfirmation_pending,
                        reconfirmation_confirmed,
                        reconfirmation_confirm_url: confirm_url.as_deref(),
                        reconfirmation_release_url: release_url.as_deref(),
                        auto_release_deadline_at,
                        lab_checklist,
                    },
                )
            }
            EmailNotificationType::RsvpReconfirmationRequest => {
                if event_already_started {
                    return Ok(Prepared::Skip(SKIP_EVENT_ALREADY_STARTED));
                }
                let Some(event_id) = row_event_id else {
                    return Ok(Prepared::Permanent("render_error"));
                };
                let event_schedule_revision =
                    r.try_get::<Option<i32>>("", "event_schedule_revision")?.unwrap_or(0);
                let dedupe_key: String = r.try_get("", "dedupe_key")?;
                if let Some((dk_ev, dk_rev, dk_user)) =
                    parse_rsvp_reconfirmation_dedupe_key(&dedupe_key)
                {
                    if dk_ev != event_id || dk_user != row_user_id {
                        return Ok(Prepared::Permanent("render_error"));
                    }
                    if dk_rev != event_schedule_revision {
                        return Ok(Prepared::Skip(SKIP_SUPERSEDED_SCHEDULE_REVISION));
                    }
                }
                let part_row = db
                    .query_one_raw(stmt(
                        r"SELECT ep.pid, ep.reconfirmation_status
  FROM event_participations ep
 WHERE ep.event_id = $1::bigint
   AND ep.user_id = $2::bigint
   AND ep.participation_type = 'attendee'
   AND ep.status = 'registered'
   AND NOT EXISTS (
       SELECT 1
         FROM event_check_ins ci
        WHERE ci.event_id = $1::bigint
          AND ci.user_id = $2::bigint
   )
 LIMIT 1",
                        vec![event_id.into(), row_user_id.into()],
                    ))
                    .await?;
                let Some(part_row) = part_row else {
                    return Ok(Prepared::Skip(SKIP_PARTICIPATION_STATUS_CHANGED));
                };
                let part_pid: Uuid = part_row.try_get("", "pid")?;
                let reconf_status: String = part_row.try_get("", "reconfirmation_status")?;
                if !matches!(reconf_status.as_str(), "pending" | "not_requested") {
                    return Ok(Prepared::Skip(SKIP_PARTICIPATION_STATUS_CHANGED));
                }

                let (
                    Some(event_pid),
                    Some(starts_at),
                    Some(ends_at),
                    Some(timezone),
                    Some(location_type),
                ) = (
                    r.try_get::<Option<Uuid>>("", "event_pid")?,
                    r.try_get::<Option<sea_orm::prelude::DateTimeWithTimeZone>>(
                        "",
                        "event_starts_at",
                    )?,
                    r.try_get::<Option<sea_orm::prelude::DateTimeWithTimeZone>>(
                        "",
                        "event_ends_at",
                    )?,
                    r.try_get::<Option<String>>("", "event_timezone")?,
                    r.try_get::<Option<String>>("", "event_location_type")?,
                )
                else {
                    return Ok(Prepared::Permanent("render_error"));
                };
                let venue_name: Option<String> = r.try_get("", "event_venue_name")?;
                let venue_address: Option<String> = r.try_get("", "event_venue_address")?;
                let auto_release_enabled: bool = r
                    .try_get::<Option<bool>>("", "event_rsvp_auto_release_enabled")?
                    .unwrap_or(false);
                let deadline_hours: Option<i32> =
                    r.try_get("", "event_rsvp_deadline_hours")?;
                let auto_release_deadline_at = if auto_release_enabled {
                    deadline_hours.map(|h| {
                        (starts_at.to_utc() - chrono::Duration::hours(i64::from(h)))
                            .fixed_offset()
                    })
                } else {
                    None
                };

                let now_unix = chrono::Utc::now().timestamp();
                let exp_unix = rsvp_reconfirmation_tokens::bounded_expiration_unix(
                    starts_at.to_utc().timestamp(),
                    now_unix,
                );
                let token = rsvp_reconfirmation_tokens::issue(
                    settings.notifications.unsubscribe_token_secret.expose(),
                    event_pid,
                    part_pid,
                    event_schedule_revision,
                    exp_unix,
                );
                let frontend = settings.frontend_url.trim_end_matches('/');
                let confirm_url =
                    format!("{frontend}/rsvp/reconfirm?token={token}&intent=confirm");
                let release_url =
                    format!("{frontend}/rsvp/reconfirm?token={token}&intent=release");
                EventNotificationMailer::build_rsvp_reconfirmation_request(
                    settings,
                    &RsvpReconfirmationRequestMail {
                        to: &user_email,
                        recipient_name: &user_name,
                        email_pid: claimed.pid,
                        event_pid,
                        event_title: &event_title,
                        starts_at,
                        ends_at,
                        timezone: &timezone,
                        location_type: &location_type,
                        venue_name: venue_name.as_deref(),
                        venue_address: venue_address.as_deref(),
                        confirm_url: &confirm_url,
                        release_url: &release_url,
                        auto_release_deadline_at,
                    },
                )
            }
            EmailNotificationType::RsvpReconfirmationAutoReleased => {
                let Some(event_id) = row_event_id else {
                    return Ok(Prepared::Permanent("render_error"));
                };
                let event_schedule_revision =
                    r.try_get::<Option<i32>>("", "event_schedule_revision")?.unwrap_or(0);
                let dedupe_key: String = r.try_get("", "dedupe_key")?;
                if let Some((dk_ev, dk_rev, dk_user)) =
                    parse_rsvp_reconfirmation_auto_released_dedupe_key(&dedupe_key)
                {
                    if dk_ev != event_id || dk_user != row_user_id {
                        return Ok(Prepared::Permanent("render_error"));
                    }
                    if dk_rev != event_schedule_revision {
                        return Ok(Prepared::Skip(SKIP_SUPERSEDED_SCHEDULE_REVISION));
                    }
                }
                let released_row = db
                    .query_one_raw(stmt(
                        r"SELECT 1
  FROM event_participations ep
 WHERE ep.event_id = $1::bigint
   AND ep.user_id = $2::bigint
   AND ep.participation_type = 'attendee'
   AND ep.status = 'cancelled'
   AND ep.reconfirmation_status = 'auto_released'
 LIMIT 1",
                        vec![event_id.into(), row_user_id.into()],
                    ))
                    .await?;
                if released_row.is_none() {
                    return Ok(Prepared::Skip(SKIP_PARTICIPATION_STATUS_CHANGED));
                }
                let Some(event_pid) = r.try_get::<Option<Uuid>>("", "event_pid")? else {
                    return Ok(Prepared::Permanent("render_error"));
                };
                let deadline_hours = r
                    .try_get::<Option<i32>>("", "event_rsvp_deadline_hours")?
                    .unwrap_or(12);
                EventNotificationMailer::build_rsvp_reconfirmation_auto_released(
                    settings,
                    &RsvpReconfirmationAutoReleasedMail {
                        to: &user_email,
                        recipient_name: &user_name,
                        email_pid: claimed.pid,
                        event_pid,
                        event_title: &event_title,
                        deadline_hours,
                    },
                )
            }
            EmailNotificationType::AdminFinalizeReminder => {
                if user_role != "admin" {
                    return Ok(Prepared::Skip(SKIP_USER_INACTIVE));
                }
                let (Some(event_id), Some(event_pid)) =
                    (row_event_id, r.try_get::<Option<Uuid>>("", "event_pid")?)
                else {
                    return Ok(Prepared::Permanent("render_error"));
                };
                let row = db.query_one_raw(stmt("SELECT count(*) AS pending_count FROM event_participations p JOIN events e ON e.id = p.event_id WHERE e.id = $1::bigint AND e.status = 'published' AND e.finalized_at IS NULL AND e.registration_closes_at <= now() AND p.participation_type = 'attendee' AND p.status = 'pending'", vec![event_id.into()])).await?;
                let pending_count = row
                    .map(|r| r.try_get::<i64>("", "pending_count"))
                    .transpose()?
                    .unwrap_or(0);
                if pending_count == 0 {
                    return Ok(Prepared::Skip(SKIP_FINALIZE_BACKLOG_CLEARED));
                }
                EventNotificationMailer::build_admin_finalize_reminder(
                    settings,
                    &AdminFinalizeReminderMail {
                        to: &user_email,
                        recipient_name: &user_name,
                        email_pid: claimed.pid,
                        event_pid,
                        event_title: &event_title,
                        pending_count,
                    },
                )
            }
            EmailNotificationType::EventAnnouncement => {
                let dedupe_key: String = r.try_get("", "dedupe_key")?;
                let Some((announcement_id, dedupe_user_id)) =
                    parse_event_announcement_dedupe_key(&dedupe_key)
                else {
                    return Ok(Prepared::Permanent("render_error"));
                };
                if dedupe_user_id != row_user_id {
                    return Ok(Prepared::Permanent("render_error"));
                }
                let Some(event_id) = row_event_id else {
                    return Ok(Prepared::Permanent("render_error"));
                };
                let Some(ann) =
                    crate::models::event_announcements::Entity::find_by_id(announcement_id)
                        .one(db)
                        .await?
                else {
                    return Ok(Prepared::Permanent("render_error"));
                };
                if ann.event_id != event_id {
                    return Ok(Prepared::Permanent("render_error"));
                }
                let audience: AnnouncementAudience = match ann.audience.parse() {
                    Ok(a) => a,
                    Err(()) => return Ok(Prepared::Permanent("render_error")),
                };
                if !has_announcement_audience_eligibility(db, event_id, row_user_id, audience)
                    .await?
                {
                    return Ok(Prepared::Skip(SKIP_PARTICIPATION_STATUS_CHANGED));
                }
                let (
                    Some(event_pid),
                    Some(starts_at),
                    Some(ends_at),
                    Some(timezone),
                    Some(location_type),
                ) = (
                    r.try_get::<Option<Uuid>>("", "event_pid")?,
                    r.try_get::<Option<sea_orm::prelude::DateTimeWithTimeZone>>(
                        "",
                        "event_starts_at",
                    )?,
                    r.try_get::<Option<sea_orm::prelude::DateTimeWithTimeZone>>(
                        "",
                        "event_ends_at",
                    )?,
                    r.try_get::<Option<String>>("", "event_timezone")?,
                    r.try_get::<Option<String>>("", "event_location_type")?,
                )
                else {
                    return Ok(Prepared::Permanent("render_error"));
                };
                let venue_name: Option<String> = r.try_get("", "event_venue_name")?;
                let venue_address: Option<String> = r.try_get("", "event_venue_address")?;
                EventNotificationMailer::build_event_announcement(
                    settings,
                    &EventAnnouncementMail {
                        to: &user_email,
                        recipient_name: &user_name,
                        email_pid: claimed.pid,
                        event_pid,
                        event_title: &event_title,
                        starts_at,
                        ends_at,
                        timezone: &timezone,
                        location_type: &location_type,
                        venue_name: venue_name.as_deref(),
                        venue_address: venue_address.as_deref(),
                        audience,
                        announcement_subject: &ann.subject,
                        body_markdown: &ann.body_markdown,
                    },
                )
            }
            EmailNotificationType::CoSpeakerInvited => {
                let dedupe_key: String = r.try_get("", "dedupe_key")?;
                let outbox_aggregate_id: Option<i64> = r.try_get("", "outbox_aggregate_id")?;
                let co_speaker_id = crate::models::email_notifications::parse_co_speaker_invited_dedupe_key(&dedupe_key)
                    .or(outbox_aggregate_id);
                let Some(co_speaker_id) = co_speaker_id else {
                    return Ok(Prepared::Permanent("render_error"));
                };
                if event_already_started {
                    return Ok(Prepared::Skip(SKIP_EVENT_ALREADY_STARTED));
                }
                let cs_row = db
                    .query_one_raw(stmt(
                        r"SELECT cs.user_id, cs.event_id, cs.status AS invite_status,
                                 ep.status AS submission_status,
                                 ss.topic_title, inv.name AS inviter_name
                            FROM speaker_submission_co_speakers cs
                            JOIN speaker_submissions ss ON ss.id = cs.submission_id
                            JOIN event_participations ep ON ep.id = ss.participation_id
                            JOIN users inv ON inv.id = cs.invited_by
                           WHERE cs.id = $1::bigint",
                        vec![co_speaker_id.into()],
                    ))
                    .await?;
                let Some(cs_row) = cs_row else {
                    return Ok(Prepared::Permanent("render_error"));
                };
                let cs_user_id: i64 = cs_row.try_get("", "user_id")?;
                let cs_event_id: i64 = cs_row.try_get("", "event_id")?;
                if cs_user_id != row_user_id || row_event_id != Some(cs_event_id) {
                    return Ok(Prepared::Permanent("render_error"));
                }
                let invite_status: String = cs_row.try_get("", "invite_status")?;
                let sub_status: String = cs_row.try_get("", "submission_status")?;
                if !matches!(invite_status.as_str(), "pending" | "accepted")
                    || !matches!(
                        sub_status.as_str(),
                        "pending" | "revision_requested" | "approved"
                    )
                {
                    return Ok(Prepared::Skip(SKIP_SUBMISSION_STATUS_CHANGED));
                }
                let topic_title: String = cs_row.try_get("", "topic_title")?;
                let inviter_name: String = cs_row.try_get("", "inviter_name")?;
                EventNotificationMailer::build_co_speaker_invited(
                    settings,
                    &crate::mailers::event_notifications::CoSpeakerInvitedMail {
                        to: &user_email,
                        recipient_name: &user_name,
                        email_pid: claimed.pid,
                        event_title: &event_title,
                        topic_title: &topic_title,
                        inviter_name: &inviter_name,
                    },
                )
            }
            EmailNotificationType::EventPublished
            | EmailNotificationType::PostEventFollowup
            | EmailNotificationType::TopicRequestStatusChanged
            | EmailNotificationType::AttendeeApplicationReceived
            | EmailNotificationType::AttendeeApplicationReviewed
            | EmailNotificationType::AttendeeRegistrationRevoked
            | EmailNotificationType::SpeakerSubmissionReceived
            | EmailNotificationType::SpeakerSubmissionReviewed
            | EmailNotificationType::SpeakerSubmissionRevoked
            | EmailNotificationType::SpeakerSubmissionRevisionRequested
            | EmailNotificationType::VolunteerApplicationReceived
            | EmailNotificationType::VolunteerAssignmentReviewed
            | EmailNotificationType::VolunteerAssignmentCompleted
            | EmailNotificationType::VolunteerReminder => {
                Err(crate::errors::AppError::Internal("unreachable".into()))
            }
        }
        .map(OutboundEmail::plain)
        }
        }
    };
    match built {
        Ok(mut outbound) => {
            if let (Some(stored), Some(headers)) =
                (claimed.message_id.as_ref(), outbound.email.headers.as_mut())
            {
                headers.message_id = Some(stored.clone());
            }
            Ok(Prepared::Ready(Box::new(outbound)))
        }
        Err(err) => {
            tracing::error!(
                email_notification_id = claimed.id,
                error_code = "render_error",
                error = %err,
                "email render failed"
            );
            Ok(Prepared::Permanent("render_error"))
        }
    }
}

async fn has_confirmed_participation<C: ConnectionTrait>(
    db: &C,
    event_id: i64,
    user_id: i64,
) -> Result<bool, DbErr> {
    let row = db
        .query_one_raw(stmt(
            r"SELECT 1 FROM event_participations
 WHERE event_id = $1::bigint
   AND user_id = $2::bigint
   AND ((participation_type = 'attendee' AND status = 'registered')
     OR (participation_type IN ('speaker', 'co_speaker') AND status = 'approved'))
 LIMIT 1",
            vec![event_id.into(), user_id.into()],
        ))
        .await?;
    Ok(row.is_some())
}

#[derive(Debug, Clone)]
pub(crate) struct PostEventFollowupRole {
    pub attendee_participation_pid: Option<Uuid>,
    pub speaker_participation_pid: Option<Uuid>,
    pub primary_submission_pid: Option<Uuid>,
}

#[derive(Debug, Clone, Default)]
struct PostEventFollowupStats {
    shared_slides_count: i64,
    session_recordings_count: i64,
    session_repos_count: i64,
    has_personal_recap: bool,
}

/// Shared eligibility & role lookup for `post_event_followup`: requires unrestricted access on
/// `event_id` AND at least one of:
/// - `attendee`/`registered` with an `event_check_ins` row for `(event_id, user_id)`, or
/// - `speaker`/`approved` with a `speaker_submissions` row, or
/// - `co_speaker`/`approved` backed by an `accepted` invite on an approved submission.
pub(crate) async fn resolve_post_event_followup_role<C: ConnectionTrait>(
    db: &C,
    event_id: i64,
    user_id: i64,
) -> Result<Option<PostEventFollowupRole>, DbErr> {
    let row = db
        .query_one_raw(stmt(
            r"SELECT
  NOT EXISTS (
    SELECT 1 FROM event_participation_restrictions epr
     WHERE epr.event_id = $1::bigint
       AND epr.user_id = $2::bigint
       AND epr.status = 'active'
  ) AS unrestricted,
  (
    SELECT ep.pid
      FROM event_participations ep
      JOIN event_check_ins ci ON ci.event_id = ep.event_id AND ci.user_id = ep.user_id
     WHERE ep.event_id = $1::bigint
       AND ep.user_id = $2::bigint
       AND ep.participation_type = 'attendee'
       AND ep.status = 'registered'
     ORDER BY ep.id ASC
     LIMIT 1
  ) AS attendee_part_pid,
  (
    SELECT ep.pid
      FROM event_participations ep
      JOIN speaker_submissions ss ON ss.participation_id = ep.id
     WHERE ep.event_id = $1::bigint
       AND ep.user_id = $2::bigint
       AND ep.participation_type = 'speaker'
       AND ep.status = 'approved'
     ORDER BY ep.id ASC
     LIMIT 1
  ) AS primary_speaker_part_pid,
  (
    SELECT ss.pid
      FROM event_participations ep
      JOIN speaker_submissions ss ON ss.participation_id = ep.id
     WHERE ep.event_id = $1::bigint
       AND ep.user_id = $2::bigint
       AND ep.participation_type = 'speaker'
       AND ep.status = 'approved'
     ORDER BY ep.id ASC
     LIMIT 1
  ) AS primary_submission_pid,
  (
    SELECT ep.pid
      FROM event_participations ep
      JOIN speaker_submission_co_speakers cs
        ON cs.event_id = ep.event_id AND cs.user_id = ep.user_id AND cs.status = 'accepted'
      JOIN speaker_submissions ss ON ss.id = cs.submission_id
      JOIN event_participations sp ON sp.id = ss.participation_id
     WHERE ep.event_id = $1::bigint
       AND ep.user_id = $2::bigint
       AND ep.participation_type = 'co_speaker'
       AND ep.status = 'approved'
       AND sp.event_id = $1::bigint
       AND sp.participation_type = 'speaker'
       AND sp.status = 'approved'
     ORDER BY ep.id ASC
     LIMIT 1
  ) AS co_speaker_part_pid",
            vec![event_id.into(), user_id.into()],
        ))
        .await?;

    let Some(row) = row else {
        return Ok(None);
    };
    let unrestricted: bool = row.try_get("", "unrestricted")?;
    if !unrestricted {
        return Ok(None);
    }
    let attendee_participation_pid: Option<Uuid> = row.try_get("", "attendee_part_pid")?;
    let primary_speaker_part_pid: Option<Uuid> = row.try_get("", "primary_speaker_part_pid")?;
    let co_speaker_part_pid: Option<Uuid> = row.try_get("", "co_speaker_part_pid")?;
    let primary_submission_pid: Option<Uuid> = row.try_get("", "primary_submission_pid")?;
    let speaker_participation_pid = primary_speaker_part_pid.or(co_speaker_part_pid);
    if attendee_participation_pid.is_none() && speaker_participation_pid.is_none() {
        return Ok(None);
    }

    Ok(Some(PostEventFollowupRole {
        attendee_participation_pid,
        speaker_participation_pid,
        primary_submission_pid,
    }))
}

async fn load_post_event_followup_stats<C: ConnectionTrait>(
    db: &C,
    event_id: i64,
    user_id: i64,
) -> Result<PostEventFollowupStats, DbErr> {
    let row = db
        .query_one_raw(stmt(
            r"SELECT
  COALESCE((
    SELECT count(*)
      FROM speaker_submissions ss
      JOIN event_participations ep ON ep.id = ss.participation_id
     WHERE ep.event_id = $1::bigint
       AND ep.participation_type = 'speaker'
       AND ep.status = 'approved'
       AND ss.speaker_share_slides = true
       AND ss.admin_share_slides_approved = true
       AND EXISTS (
         SELECT 1 FROM speaker_submission_files ssf
          WHERE ssf.submission_id = ss.id
            AND ssf.status = 'active'
       )
  ), 0) AS shared_slides_count,
  COALESCE((
    SELECT count(*)
      FROM speaker_submissions ss
      JOIN event_participations ep ON ep.id = ss.participation_id
     WHERE ep.event_id = $1::bigint
       AND ep.participation_type = 'speaker'
       AND ep.status = 'approved'
       AND ss.recording_url IS NOT NULL
       AND btrim(ss.recording_url) <> ''
  ), 0) AS session_recordings_count,
  COALESCE((
    SELECT count(*)
      FROM speaker_submissions ss
      JOIN event_participations ep ON ep.id = ss.participation_id
     WHERE ep.event_id = $1::bigint
       AND ep.participation_type = 'speaker'
       AND ep.status = 'approved'
       AND ss.repo_url IS NOT NULL
       AND btrim(ss.repo_url) <> ''
  ), 0) AS session_repos_count,
  EXISTS (
    SELECT 1 FROM user_event_recaps uer
     WHERE uer.event_id = $1::bigint
       AND uer.user_id = $2::bigint
  ) AS has_personal_recap",
            vec![event_id.into(), user_id.into()],
        ))
        .await?;

    let Some(row) = row else {
        return Ok(PostEventFollowupStats::default());
    };
    Ok(PostEventFollowupStats {
        shared_slides_count: row.try_get("", "shared_slides_count")?,
        session_recordings_count: row.try_get("", "session_recordings_count")?,
        session_repos_count: row.try_get("", "session_repos_count")?,
        has_personal_recap: row.try_get("", "has_personal_recap")?,
    })
}
pub(crate) async fn has_announcement_audience_eligibility<C: ConnectionTrait>(
    db: &C,
    event_id: i64,
    user_id: i64,
    audience: AnnouncementAudience,
) -> Result<bool, DbErr> {
    let row = db
        .query_one_raw(stmt(
            r"SELECT 1 FROM event_participations
 WHERE event_id = $1::bigint
   AND user_id = $2::bigint
   AND (
       ($3 = 'all_confirmed' AND (
           (participation_type = 'attendee' AND status = 'registered')
           OR (participation_type IN ('speaker', 'co_speaker') AND status = 'approved')
       ))
       OR ($3 = 'confirmed_attendees' AND participation_type = 'attendee' AND status = 'registered')
       OR ($3 = 'approved_speakers' AND participation_type IN ('speaker', 'co_speaker') AND status = 'approved')
   )
 LIMIT 1",
            vec![event_id.into(), user_id.into(), audience.as_str().into()],
        ))
        .await?;
    Ok(row.is_some())
}
