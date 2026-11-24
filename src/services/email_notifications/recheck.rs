use crate::{
    mailers::event_notifications::{
        AdminFinalizeReminderMail, AttendeeApplicationReceivedMail,
        AttendeeApplicationReviewedMail, AttendeeRegistrationRevokedMail, EventAnnouncementMail,
        EventCancelledMail, EventNotificationMailer, EventPublishedMail, EventReminderMail,
        EventScheduleChangedMail, OutboundEmail, SpeakerSubmissionReceivedMail,
        SpeakerSubmissionReviewedMail, SpeakerSubmissionRevisionRequestedMail,
        SpeakerSubmissionRevokedMail,
    },
    models::{
        email_notifications::{
            parse_attendee_application_dedupe_key, parse_event_announcement_dedupe_key,
            parse_event_schedule_changed_dedupe_key, parse_speaker_submission_dedupe_key,
            ApplicationDecision, EmailNotificationType, SpeakerReviewDecision,
        },
        event_announcements::AnnouncementAudience,
    },
    services::{
        email_notifications::{stmt, Claimed},
        email_ownership_policies,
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
        | EmailNotificationType::SpeakerSubmissionReceived
        | EmailNotificationType::SpeakerSubmissionReviewed
        | EmailNotificationType::SpeakerSubmissionRevoked
        | EmailNotificationType::SpeakerSubmissionRevisionRequested
        | EmailNotificationType::EventCancelled
        | EmailNotificationType::EventScheduleChanged
        | EmailNotificationType::EventReminder24h
        | EmailNotificationType::AdminFinalizeReminder
        | EmailNotificationType::EventAnnouncement
        | EmailNotificationType::CoSpeakerInvited => None,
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

async fn check_submission_status<C: ConnectionTrait>(
    db: &C,
    claimed_id: i64,
    submission_id: i64,
    row_user_id: i64,
    row_event_id: Option<i64>,
    expected_status: &str,
) -> Result<Result<SubmissionTarget, Prepared>, DbErr> {
    let sub_row = db
        .query_one_raw(stmt(
            r"SELECT p.user_id, p.event_id, p.status, s.pid AS submission_pid, s.topic_title, s.review_note
  FROM speaker_submissions s
  JOIN event_participations p ON p.id = s.participation_id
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
    Ok(Ok(SubmissionTarget {
        topic_title: sub_row.try_get("", "topic_title")?,
        submission_pid: sub_row.try_get("", "submission_pid")?,
        review_note: sub_row.try_get("", "review_note")?,
    }))
}

struct SubmissionTarget {
    pub topic_title: String,
    pub submission_pid: Uuid,
    pub review_note: Option<String>,
}

async fn check_application_status<C: ConnectionTrait>(
    db: &C,
    claimed_id: i64,
    application_id: i64,
    row_user_id: i64,
    row_event_id: Option<i64>,
    expected_status: &str,
) -> Result<Result<(), Prepared>, DbErr> {
    let app_row = db
        .query_one_raw(stmt(
            r"SELECT p.user_id, p.event_id, p.status, a.rejection_notified_at,
       EXISTS (SELECT 1 FROM event_participations live
                WHERE live.event_id = p.event_id AND live.user_id = p.user_id
                  AND live.participation_type = 'attendee' AND live.status = 'registered') AS readmitted
  FROM attendee_applications a
  JOIN event_participations p ON p.id = a.participation_id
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
    Ok(Ok(()))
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
       e.pid AS event_pid, e.title AS event_title, e.starts_at AS event_starts_at,
       e.ends_at AS event_ends_at, e.timezone AS event_timezone,
       e.location_type AS event_location_type, e.venue_name AS event_venue_name,
       e.venue_address AS event_venue_address,
       e.speaker_materials_closes_at AS event_materials_closes_at,
       e.schedule_revision AS event_schedule_revision,
       (e.starts_at <= now()) AS event_already_started,
       e.status AS event_status,
       u.pid AS user_pid, u.name AS user_name, u.email AS user_email, u.role AS user_role,
       u.status AS user_status, (u.email_verified_at IS NOT NULL) AS user_verified,
       (u.email_ownership_verified_at IS NOT NULL) AS user_ownership_verified,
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
       ) AS pref_enabled
  FROM email_notifications n
  JOIN users u ON u.id = n.user_id
  LEFT JOIN events e ON e.id = n.event_id
  LEFT JOIN outbox_events o ON o.id = n.outbox_event_id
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
    let Some(event_title) = r.try_get::<Option<String>>("", "event_title")? else {
        return Ok(Prepared::Permanent("render_error"));
    };

    let built = if notif_type == EmailNotificationType::EventPublished {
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
                    },
                )
            })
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

                if let Err(skip_or_perm) = check_application_status(
                    db,
                    claimed.id,
                    application_id,
                    row_user_id,
                    row_event_id,
                    expected_status,
                )
                .await?
                {
                    return Ok(skip_or_perm);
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
                    }
                    (EmailNotificationType::AttendeeApplicationReviewed, Some(decision)) => {
                        EventNotificationMailer::build_attendee_application_reviewed(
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
                            },
                        )
                    }
                    (EmailNotificationType::AttendeeRegistrationRevoked, None) => {
                        EventNotificationMailer::build_attendee_registration_revoked(
                            settings,
                            &AttendeeRegistrationRevokedMail {
                                to: &user_email,
                                recipient_name: &user_name,
                                email_pid: claimed.pid,
                                event_pid,
                                event_title: &event_title,
                            },
                        )
                    }
                    _ => return Ok(Prepared::Permanent("render_error")),
                }
            }
            EmailNotificationType::SpeakerSubmissionReceived
            | EmailNotificationType::SpeakerSubmissionReviewed
            | EmailNotificationType::SpeakerSubmissionRevoked
            | EmailNotificationType::SpeakerSubmissionRevisionRequested => {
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
                let target = match check_submission_status(
                    db,
                    claimed.id,
                    submission_id,
                    row_user_id,
                    row_event_id,
                    expected_status,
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
                    }
                    (EmailNotificationType::SpeakerSubmissionReviewed, Some(decision)) => {
                        let Some(timezone) = r.try_get::<Option<String>>("", "event_timezone")?
                        else {
                            return Ok(Prepared::Permanent("render_error"));
                        };
                        let materials_closes_at: Option<sea_orm::prelude::DateTimeWithTimeZone> =
                            r.try_get("", "event_materials_closes_at")?;
                        EventNotificationMailer::build_speaker_submission_reviewed(
                            settings,
                            &SpeakerSubmissionReviewedMail {
                                to: &user_email,
                                recipient_name: &user_name,
                                email_pid: claimed.pid,
                                event_title: &event_title,
                                topic_title: &target.topic_title,
                                decision,
                                review_note: target.review_note.as_deref(),
                                attendee_application_cancelled: r
                                    .try_get("", "attendee_application_cancelled")?,
                                materials_closes_at,
                                timezone: &timezone,
                                submission_pid: target.submission_pid,
                            },
                        )
                    }
                    (EmailNotificationType::SpeakerSubmissionRevoked, None) => {
                        EventNotificationMailer::build_speaker_submission_revoked(
                            settings,
                            &SpeakerSubmissionRevokedMail {
                                to: &user_email,
                                recipient_name: &user_name,
                                email_pid: claimed.pid,
                                event_title: &event_title,
                                topic_title: &target.topic_title,
                                submission_pid: target.submission_pid,
                            },
                        )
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
                    }
                    _ => return Ok(Prepared::Permanent("render_error")),
                }
            }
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
        }
        .map(OutboundEmail::plain)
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
