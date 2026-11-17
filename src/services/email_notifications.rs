//! Per-recipient notification email (design 10.4.5, 10.6, 10.8): rate-limit deferral, claim,
//! recheck and render, revalidate, SMTP, fenced result writes, sweep and admin retry. The SQL is
//! the design's reference SQL, statement for statement; every time comparison uses Postgres
//! `now()`. `SendEmailNotificationWorker` composes these functions, and tests call them one by
//! one to stop "in the middle" (design 15.4.1) without hooks in production code.
//!
//! Fencing: every write after the claim carries `lease_token = $token`; a write that matches no
//! row means the lease was lost. Every release (sent, skipped, transient, permanent, sweep close)
//! clears both `lease_token` and `lease_expires_at`.

use std::{future::Future, time::Duration};

use loco_rs::{
    app::AppContext,
    bgworker::BackgroundWorker,
    mailer::{Email, Mailer},
};
use sea_orm::{
    prelude::DateTimeWithTimeZone, ConnectionTrait, DbBackend, DbErr, EntityTrait, Statement, Value,
};
use uuid::Uuid;

use crate::{
    errors::AppError,
    mailers::event_notifications::{
        AttendeeApplicationReceivedMail, AttendeeApplicationReviewedMail, EventNotificationMailer,
        EventPublishedMail, SpeakerFallbackUnavailableMail, WaitlistJoinedMail,
        WaitlistPromotedMail,
    },
    models::{
        attendee_applications::SOURCE_TYPE_SPEAKER_FALLBACK,
        email_notifications::{
            parse_attendee_application_dedupe_key, parse_waitlist_dedupe_key, ApplicationDecision,
            EmailNotificationType, Entity, Model,
        },
        notification_preferences::NotificationType,
    },
    services::email_ownership_policies,
    settings::{AppSettings, NotificationSettings},
    workers::{
        auth_email::{classify_send, SendOutcome},
        send_email_notification::{SendEmailArgs, SendEmailNotificationWorker},
    },
};

fn stmt(sql: &str, values: Vec<Value>) -> Statement {
    Statement::from_sql_and_values(DbBackend::Postgres, sql, values)
}

/// Pauses between the tries of `write`: the first try, then retries after 200 ms, 1 s and 5 s
/// (6.2 s in total, inside `email_persist_margin_seconds`).
pub const WRITE_PAUSES: [Duration; 3] = [
    Duration::from_millis(200),
    Duration::from_secs(1),
    Duration::from_secs(5),
];

/// The `write()` wrapper of the pseudocode (10.4.5): run `statement` until it succeeds, pausing
/// as `WRITE_PAUSES` says between tries. The last error is returned.
///
/// # Errors
/// The database error of the last try.
pub async fn write<F, Fut>(statement: F) -> Result<u64, DbErr>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<u64, DbErr>>,
{
    write_with(&WRITE_PAUSES, statement).await
}

/// `write` with explicit pauses (one try more than there are pauses).
///
/// # Errors
/// The database error of the last try.
pub async fn write_with<F, Fut>(pauses: &[Duration], mut statement: F) -> Result<u64, DbErr>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<u64, DbErr>>,
{
    let mut tries = 0;
    loop {
        match statement().await {
            Ok(rows) => return Ok(rows),
            Err(err) => {
                if tries >= pauses.len() {
                    return Err(err);
                }
                tokio::time::sleep(pauses[tries]).await;
                tries += 1;
            }
        }
    }
}

/// `l***@example.com`: the first character of the local part and the whole domain. Used wherever
/// an address could reach a log or an admin list (design 10.10).
#[must_use]
pub fn mask_email(email: &str) -> String {
    match email.split_once('@') {
        Some((local, domain)) => {
            let first: String = local.chars().take(1).collect();
            format!("{first}***@{domain}")
        }
        None => "***".to_string(),
    }
}

/// A short, value-free description of a database error for `last_error` and logs.
#[must_use]
pub fn error_code(err: &DbErr) -> String {
    crate::services::outbox::error_code(err)
}

/// Queue key of an email job (`email:<id>`).
#[must_use]
pub fn unique_key(id: i64) -> String {
    SendEmailArgs {
        email_notification_id: id,
    }
    .unique_key()
}

// ---------------------------------------------------------------------------------------------
// (a0) defer, (a) claim
// ---------------------------------------------------------------------------------------------

/// (a0) Postpone a row whose send permit could not be had in time. No claim, no attempt counted.
/// Returns the rows written (0: the row has an owner or is finished; nothing to do).
///
/// # Errors
/// A database error.
pub async fn defer<C: ConnectionTrait>(
    db: &C,
    s: &NotificationSettings,
    id: i64,
) -> Result<u64, DbErr> {
    Ok(db
        .execute_raw(stmt(
            r"UPDATE email_notifications
   SET available_at = CASE WHEN status = 'pending'
                           THEN GREATEST(available_at,
                                         now() + make_interval(secs => $2::double precision))
                           ELSE available_at END,
       queued_at = NULL, updated_at = now()
 WHERE id = $1::bigint
   AND (status = 'pending' OR (status = 'sending' AND lease_expires_at <= now()))",
            vec![id.into(), (s.rate_limit_defer_seconds as f64).into()],
        ))
        .await?
        .rows_affected())
}

/// A claimed row (the `RETURNING` list of (a)).
#[derive(Debug, Clone)]
pub struct Claimed {
    pub id: i64,
    pub pid: Uuid,
    pub user_id: i64,
    pub event_id: Option<i64>,
    pub attempts: i32,
    pub message_id: Option<String>,
    /// Set when an earlier run started SMTP and never wrote the result: this send may be a
    /// duplicate.
    pub send_started_at: Option<DateTimeWithTimeZone>,
}

/// (a) Claim the row if it is due (or its lease expired) and has attempts left. `None`: not yet
/// due, a valid owner exists, already finished, or out of attempts.
///
/// # Errors
/// A database error.
pub async fn claim<C: ConnectionTrait>(
    db: &C,
    s: &NotificationSettings,
    id: i64,
    token: Uuid,
) -> Result<Option<Claimed>, DbErr> {
    let row = db
        .query_one_raw(stmt(
            r"UPDATE email_notifications
   SET status = 'sending', lease_token = $1::uuid,
       lease_expires_at = now() + make_interval(secs => $2::double precision),
       attempts = attempts + 1, queued_at = NULL, updated_at = now()
 WHERE id = $3::bigint
   AND attempts < $4::integer
   AND (   (status = 'pending' AND available_at     <= now())
        OR (status = 'sending' AND lease_expires_at <= now()))
RETURNING id, pid, user_id, event_id, attempts, message_id, send_started_at",
            vec![
                token.into(),
                (s.email_claim_lease_seconds as f64).into(),
                id.into(),
                s.email_max_attempts.into(),
            ],
        ))
        .await?;
    row.map(|r| {
        Ok(Claimed {
            id: r.try_get("", "id")?,
            pid: r.try_get("", "pid")?,
            user_id: r.try_get("", "user_id")?,
            event_id: r.try_get("", "event_id")?,
            attempts: r.try_get("", "attempts")?,
            message_id: r.try_get("", "message_id")?,
            send_started_at: r.try_get("", "send_started_at")?,
        })
    })
    .transpose()
}

// ---------------------------------------------------------------------------------------------
// recheck + render
// ---------------------------------------------------------------------------------------------

/// Result of the recheck and render step.
#[derive(Debug)]
pub enum Prepared {
    /// Everything still holds: the mail to send (never log or store it).
    Ready(Box<Email>),
    /// The recipient is no longer eligible: `event_not_published`, `user_inactive`,
    /// `email_ownership_unproven`, `opted_out`, `application_status_changed`, or
    /// `fallback_status_changed`.
    Skip(&'static str),
    /// Retrying cannot help (`render_error`).
    Permanent(&'static str),
}

pub const SKIP_EVENT_NOT_PUBLISHED: &str = "event_not_published";
pub const SKIP_USER_INACTIVE: &str = "user_inactive";
pub const SKIP_EMAIL_OWNERSHIP_UNPROVEN: &str = "email_ownership_unproven";
pub const SKIP_OPTED_OUT: &str = "opted_out";
pub const SKIP_APPLICATION_STATUS_CHANGED: &str = "application_status_changed";
pub const SKIP_FALLBACK_STATUS_CHANGED: &str = "fallback_status_changed";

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
    if let Some(id) = parse_waitlist_dedupe_key(notif_type.as_str(), dedupe_key) {
        return Some((id, None));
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
        | EmailNotificationType::WaitlistJoined
        | EmailNotificationType::WaitlistPromoted
        | EmailNotificationType::SpeakerFallbackUnavailable => None,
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
        EmailNotificationType::EventPublished => None,
    };
    Some((app_id, decision))
}

/// Recheck the participation behind an application. On success returns
/// `attendee_applications.source_type`. `require_promoted`: the application must also carry
/// `promoted_at` (`waitlist_promoted`).
async fn check_application_status<C: ConnectionTrait>(
    db: &C,
    claimed_id: i64,
    application_id: i64,
    row_user_id: i64,
    row_event_id: Option<i64>,
    expected_status: &str,
    require_promoted: bool,
) -> Result<Result<String, Prepared>, DbErr> {
    let app_row = db
        .query_one_raw(stmt(
            r"SELECT p.user_id, p.event_id, p.status, a.source_type,
       (a.promoted_at IS NOT NULL) AS promoted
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
    let promoted: bool = app_row.try_get("", "promoted")?;
    if current_status != expected_status || (require_promoted && !promoted) {
        return Ok(Err(Prepared::Skip(SKIP_APPLICATION_STATUS_CHANGED)));
    }
    Ok(Ok(app_row.try_get("", "source_type")?))
}

/// What the `speaker_fallback_unavailable` mail needs from the fallback row.
struct FallbackTarget {
    outcome_reason: String,
    submission_pid: Uuid,
}

/// Recheck the fallback behind a `speaker_fallback_unavailable` row: it must still be
/// `unavailable` (else `fallback_status_changed`). The event status is deliberately not part of
/// this check (design 10.18: the fallback becomes unavailable exactly when the event started or
/// ended).
async fn check_fallback_status<C: ConnectionTrait>(
    db: &C,
    claimed_id: i64,
    fallback_id: i64,
    row_user_id: i64,
    row_event_id: Option<i64>,
) -> Result<Result<FallbackTarget, Prepared>, DbErr> {
    let fb_row = db
        .query_one_raw(stmt(
            r"SELECT p.user_id, p.event_id, f.intent_status, f.outcome_reason, s.pid AS submission_pid
  FROM speaker_submission_fallbacks f
  JOIN speaker_submissions s ON s.id = f.submission_id
  JOIN event_participations p ON p.id = s.participation_id
 WHERE f.id = $1::bigint",
            vec![fallback_id.into()],
        ))
        .await?;
    let Some(fb_row) = fb_row else {
        tracing::error!(
            email_notification_id = claimed_id,
            error_code = "render_error",
            "speaker fallback not found during recheck"
        );
        return Ok(Err(Prepared::Permanent("render_error")));
    };
    let p_user_id: i64 = fb_row.try_get("", "user_id")?;
    let p_event_id: i64 = fb_row.try_get("", "event_id")?;
    if p_user_id != row_user_id || row_event_id != Some(p_event_id) {
        tracing::error!(
            email_notification_id = claimed_id,
            error_code = "render_error",
            "speaker fallback user/event mismatch"
        );
        return Ok(Err(Prepared::Permanent("render_error")));
    }
    let intent_status: String = fb_row.try_get("", "intent_status")?;
    let outcome_reason: Option<String> = fb_row.try_get("", "outcome_reason")?;
    let (true, Some(outcome_reason)) = (intent_status == "unavailable", outcome_reason) else {
        return Ok(Err(Prepared::Skip(SKIP_FALLBACK_STATUS_CHANGED)));
    };
    Ok(Ok(FallbackTarget {
        outcome_reason,
        submission_pid: fb_row.try_get("", "submission_pid")?,
    }))
}

/// Recheck the row against the current data and render the mail. Read-only autocommit selects,
/// no locks. The recipient address is the user's **current** one, not `recipient_email`.
///
/// Order of the skip reasons: event, then account, then preference (`event_published`) or
/// application status (`attendee_application_*`).
///
/// # Errors
/// A database error (the caller leaves the lease to expire).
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
       e.pid AS event_pid, e.title AS event_title, e.starts_at AS event_starts_at,
       e.timezone AS event_timezone, e.location_type AS event_location_type,
       e.venue_name AS event_venue_name, e.status AS event_status,
       u.pid AS user_pid, u.name AS user_name, u.email AS user_email,
       u.status AS user_status, (u.email_verified_at IS NOT NULL) AS user_verified,
       (u.email_ownership_verified_at IS NOT NULL) AS user_ownership_verified,
       COALESCE(p.email_enabled, false) AS pref_enabled
  FROM email_notifications n
  JOIN users u ON u.id = n.user_id
  LEFT JOIN events e ON e.id = n.event_id
  LEFT JOIN outbox_events o ON o.id = n.outbox_event_id
  LEFT JOIN notification_preferences p
         ON p.user_id = n.user_id AND p.notification_type = n.notification_type
 WHERE n.id = $1::bigint",
            vec![claimed.id.into()],
        ))
        .await?;
    let Some(r) = row else {
        // The row or its user is gone: unreachable today (the FK is RESTRICT and users are never
        // deleted, 6.12). Reported with the 6.10 code, never an invented one.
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
    // A fallback becomes `unavailable` exactly when the event started, was cancelled or ended, so
    // that mail is never skipped on the event's status (design 10.18).
    if notif_type != EmailNotificationType::SpeakerFallbackUnavailable
        && event_status.as_deref() != Some("published")
    {
        return Ok(Prepared::Skip(SKIP_EVENT_NOT_PUBLISHED));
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
    let user_pid: Uuid = r.try_get("", "user_pid")?;
    let Some(event_title) = r.try_get::<Option<String>>("", "event_title")? else {
        return Ok(Prepared::Permanent("render_error"));
    };

    let built = match notif_type {
        EmailNotificationType::EventPublished => {
            if !r.try_get::<bool>("", "pref_enabled")? {
                return Ok(Prepared::Skip(SKIP_OPTED_OUT));
            }
            let (Some(event_pid), Some(starts_at), Some(timezone), Some(location)) = (
                r.try_get::<Option<Uuid>>("", "event_pid")?,
                r.try_get::<Option<DateTimeWithTimeZone>>("", "event_starts_at")?,
                r.try_get::<Option<String>>("", "event_timezone")?,
                r.try_get::<Option<String>>("", "event_location_type")?,
            ) else {
                // The event is published (checked above), so its columns exist.
                return Ok(Prepared::Permanent("render_error"));
            };
            let venue_name: Option<String> = r.try_get("", "event_venue_name")?;
            notification_type_str
                .parse::<NotificationType>()
                .and_then(|t| {
                    EventNotificationMailer::build_event_published(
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
        }
        EmailNotificationType::AttendeeApplicationReceived
        | EmailNotificationType::AttendeeApplicationReviewed
        | EmailNotificationType::WaitlistJoined
        | EmailNotificationType::WaitlistPromoted => {
            let dedupe_key: String = r.try_get("", "dedupe_key")?;
            let row_user_id: i64 = r.try_get("", "user_id")?;
            let row_event_id: Option<i64> = r.try_get("", "event_id")?;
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
                (EmailNotificationType::WaitlistJoined, None) => "waitlisted",
                (EmailNotificationType::WaitlistPromoted, None) => "pending",
                _ => return Ok(Prepared::Permanent("render_error")),
            };

            let source_type = match check_application_status(
                db,
                claimed.id,
                application_id,
                row_user_id,
                row_event_id,
                expected_status,
                notif_type == EmailNotificationType::WaitlistPromoted,
            )
            .await?
            {
                Ok(source_type) => source_type,
                Err(skip_or_perm) => return Ok(skip_or_perm),
            };
            let fallback_source = source_type == SOURCE_TYPE_SPEAKER_FALLBACK;

            match (notif_type, decision_opt) {
                (EmailNotificationType::AttendeeApplicationReceived, None) => {
                    EventNotificationMailer::build_attendee_application_received(
                        settings,
                        &AttendeeApplicationReceivedMail {
                            to: &user_email,
                            recipient_name: &user_name,
                            email_pid: claimed.pid,
                            event_title: &event_title,
                            fallback_source,
                        },
                    )
                }
                (EmailNotificationType::WaitlistJoined, None) => {
                    EventNotificationMailer::build_waitlist_joined(
                        settings,
                        &WaitlistJoinedMail {
                            to: &user_email,
                            recipient_name: &user_name,
                            email_pid: claimed.pid,
                            event_title: &event_title,
                            fallback_source,
                        },
                    )
                }
                (EmailNotificationType::WaitlistPromoted, None) => {
                    EventNotificationMailer::build_waitlist_promoted(
                        settings,
                        &WaitlistPromotedMail {
                            to: &user_email,
                            recipient_name: &user_name,
                            email_pid: claimed.pid,
                            event_title: &event_title,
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
                            event_title: &event_title,
                            decision,
                        },
                    )
                }
                _ => return Ok(Prepared::Permanent("render_error")),
            }
        }
        EmailNotificationType::SpeakerFallbackUnavailable => {
            let dedupe_key: String = r.try_get("", "dedupe_key")?;
            let row_user_id: i64 = r.try_get("", "user_id")?;
            let row_event_id: Option<i64> = r.try_get("", "event_id")?;
            let outbox_aggregate_id: Option<i64> = r.try_get("", "outbox_aggregate_id")?;
            let Some(fallback_id) = parse_waitlist_dedupe_key(&notification_type_str, &dedupe_key)
                .or(outbox_aggregate_id)
            else {
                tracing::error!(
                    email_notification_id = claimed.id,
                    error_code = "render_error",
                    "fallback email missing fallback_id in dedupe_key and outbox_events"
                );
                return Ok(Prepared::Permanent("render_error"));
            };
            let target =
                match check_fallback_status(db, claimed.id, fallback_id, row_user_id, row_event_id)
                    .await?
                {
                    Ok(target) => target,
                    Err(skip_or_perm) => return Ok(skip_or_perm),
                };
            EventNotificationMailer::build_speaker_fallback_unavailable(
                settings,
                &SpeakerFallbackUnavailableMail {
                    to: &user_email,
                    recipient_name: &user_name,
                    email_pid: claimed.pid,
                    event_title: &event_title,
                    outcome_reason: &target.outcome_reason,
                    submission_pid: target.submission_pid,
                },
            )
        }
    };

    Ok(match built {
        Ok(mut email) => {
            // The stored Message-ID wins over a freshly built one, so a changed `mail.domain`
            // cannot give a later attempt another id (providers dedupe on it).
            if let (Some(stored), Some(headers)) =
                (claimed.message_id.as_ref(), email.headers.as_mut())
            {
                headers.message_id = Some(stored.clone());
            }
            Prepared::Ready(Box::new(email))
        }
        Err(err) => {
            tracing::error!(
                email_notification_id = claimed.id,
                error_code = err.code(),
                "notification mail could not be rendered"
            );
            Prepared::Permanent("render_error")
        }
    })
}

// ---------------------------------------------------------------------------------------------
// (b) revalidate, SMTP, (c)-(f) results
// ---------------------------------------------------------------------------------------------

/// (b) Confirm the lease right before SMTP and extend it to cover the send and the result write
/// (`send_timeout + email_persist_margin`). `message_id` (the same on every attempt) is stored
/// in the same statement. `false`: the lease is lost, **do not send**.
///
/// # Errors
/// A database error.
pub async fn revalidate<C: ConnectionTrait>(
    db: &C,
    s: &NotificationSettings,
    id: i64,
    token: Uuid,
    message_id: &str,
) -> Result<bool, DbErr> {
    let window = (s.send_timeout_seconds + s.email_persist_margin_seconds) as f64;
    Ok(db
        .query_one_raw(stmt(
            r"UPDATE email_notifications
   SET lease_expires_at = now() + make_interval(secs => $1::double precision),
       send_started_at = now(), message_id = $4::text, updated_at = now()
 WHERE id = $2::bigint AND status = 'sending' AND lease_token = $3::uuid
RETURNING lease_expires_at",
            vec![window.into(), id.into(), token.into(), message_id.into()],
        ))
        .await?
        .is_some())
}

/// What SMTP said, classified per design 10.8.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendResult {
    /// SMTP 250.
    Sent,
    /// Worth retrying. `outcome_unknown`: the provider may have accepted the message (timeout).
    Transient {
        code: &'static str,
        outcome_unknown: bool,
    },
    /// Retrying cannot help (SMTP 5xx, bad address, message build error, no mailer).
    Permanent(&'static str),
}

/// Send the mail through `Mailer::deliver_now`, bounded by `send_timeout`. Starts SMTP: call it
/// only after `revalidate` returned `true`. `email_notification_id` is for logs only. There is no way to cancel once `DATA` went out.
pub async fn send(
    ctx: &AppContext,
    s: &NotificationSettings,
    email_notification_id: i64,
    email: &Email,
) -> SendResult {
    let timeout = Duration::from_secs(s.send_timeout_seconds);
    let result =
        tokio::time::timeout(timeout, EventNotificationMailer::deliver_now(ctx, email)).await;
    to_send_result(email_notification_id, classify_send(result))
}

/// Map the shared classification onto the notification vocabulary (6.10 / 10.8).
fn to_send_result(email_notification_id: i64, outcome: SendOutcome) -> SendResult {
    match outcome {
        SendOutcome::Sent => SendResult::Sent,
        SendOutcome::Transient(code) => {
            let code = notification_error_code(code);
            SendResult::Transient {
                code,
                outcome_unknown: code == "timeout",
            }
        }
        SendOutcome::Permanent("message_build_error" | "mailer_not_configured") => {
            tracing::error!(
                email_notification_id,
                error_code = "render_error",
                "notification mail could not be built or sent by the mailer"
            );
            SendResult::Permanent("render_error")
        }
        SendOutcome::Permanent(code) => SendResult::Permanent(code),
    }
}

/// Map the shared SMTP classification (auth emails keep the finer codes) onto the vocabulary of
/// 6.10 / 10.8: a lettre `smtp_timeout` is a `timeout` (outcome unknown); connection, TLS and
/// other mailer errors are `smtp_transient`.
fn notification_error_code(code: &'static str) -> &'static str {
    match code {
        "timeout" | "smtp_timeout" => "timeout",
        _ => "smtp_transient",
    }
}

/// (c) SMTP accepted. Returns the rows written (0: lease lost, `email_lease_lost_after_send`).
///
/// # Errors
/// A database error.
pub async fn mark_sent<C: ConnectionTrait>(db: &C, id: i64, token: Uuid) -> Result<u64, DbErr> {
    Ok(db
        .execute_raw(stmt(
            r"UPDATE email_notifications
   SET status = 'sent', sent_at = now(), lease_token = NULL, lease_expires_at = NULL,
       last_error_code = NULL, last_error = NULL, updated_at = now()
 WHERE id = $1::bigint AND lease_token = $2::uuid",
            vec![id.into(), token.into()],
        ))
        .await?
        .rows_affected())
}

/// (d) No longer eligible (before SMTP). Returns the rows written (0: lease lost).
///
/// # Errors
/// A database error.
pub async fn skip<C: ConnectionTrait>(
    db: &C,
    id: i64,
    token: Uuid,
    reason: &str,
) -> Result<u64, DbErr> {
    Ok(db
        .execute_raw(stmt(
            r"UPDATE email_notifications
   SET status = 'skipped', skipped_reason = $1::text, lease_token = NULL,
       lease_expires_at = NULL, updated_at = now()
 WHERE id = $2::bigint AND lease_token = $3::uuid",
            vec![reason.into(), id.into(), token.into()],
        ))
        .await?
        .rows_affected())
}

/// (e) Transient failure: back to `pending` with backoff, or `failed` when out of attempts.
/// `outcome_unknown` keeps `send_started_at` (the provider may have accepted the message).
/// Returns the rows written (0: lease lost).
///
/// # Errors
/// A database error.
pub async fn fail_transient<C: ConnectionTrait>(
    db: &C,
    s: &NotificationSettings,
    id: i64,
    token: Uuid,
    code: &str,
    error: &str,
    outcome_unknown: bool,
) -> Result<u64, DbErr> {
    Ok(db
        .execute_raw(stmt(
            r"UPDATE email_notifications
   SET status          = CASE WHEN attempts >= $1::integer THEN 'failed' ELSE 'pending' END,
       failed_at       = CASE WHEN attempts >= $1::integer THEN now() END,
       available_at    = now() + make_interval(
                             secs => LEAST($2::double precision * power(2, attempts - 1),
                                           $3::double precision)),
       send_started_at = CASE WHEN $4::boolean THEN send_started_at ELSE NULL END,
       lease_token = NULL, lease_expires_at = NULL, queued_at = NULL,
       last_error_code = $5::text, last_error = $6::text, updated_at = now()
 WHERE id = $7::bigint AND lease_token = $8::uuid",
            vec![
                s.email_max_attempts.into(),
                (s.email_retry_base_seconds as f64).into(),
                (s.email_retry_max_seconds as f64).into(),
                outcome_unknown.into(),
                code.into(),
                error.into(),
                id.into(),
                token.into(),
            ],
        ))
        .await?
        .rows_affected())
}

/// (f) Permanent failure (SMTP 5xx, bad address, render error): the outcome is known. Returns
/// the rows written (0: lease lost).
///
/// # Errors
/// A database error.
pub async fn fail_permanent<C: ConnectionTrait>(
    db: &C,
    id: i64,
    token: Uuid,
    code: &str,
    error: &str,
) -> Result<u64, DbErr> {
    Ok(db
        .execute_raw(stmt(
            r"UPDATE email_notifications
   SET status = 'failed', failed_at = now(), send_started_at = NULL,
       lease_token = NULL, lease_expires_at = NULL,
       last_error_code = $1::text, last_error = $2::text, updated_at = now()
 WHERE id = $3::bigint AND lease_token = $4::uuid",
            vec![code.into(), error.into(), id.into(), token.into()],
        ))
        .await?
        .rows_affected())
}

// ---------------------------------------------------------------------------------------------
// sweep (g), (h)
// ---------------------------------------------------------------------------------------------

/// (g) close abandoned rows that are out of attempts, then (h) mark and return the rows to
/// enqueue (ids, ascending).
///
/// # Errors
/// A database error.
pub async fn sweep<C: ConnectionTrait>(
    db: &C,
    s: &NotificationSettings,
) -> Result<Vec<i64>, DbErr> {
    // (g)
    db.execute_raw(stmt(
        r"UPDATE email_notifications
   SET status = 'failed', failed_at = now(), lease_token = NULL, lease_expires_at = NULL,
       last_error_code = CASE WHEN send_started_at IS NOT NULL THEN 'outcome_unknown'
                              ELSE 'lease_expired' END,
       last_error = 'lease expired after max attempts', updated_at = now()
 WHERE status = 'sending' AND lease_expires_at <= now() AND attempts >= $1::integer",
        vec![s.email_max_attempts.into()],
    ))
    .await?;
    // (h)
    let rows = db
        .query_all_raw(stmt(
            r"UPDATE email_notifications SET queued_at = now(), updated_at = now()
 WHERE id IN (
     SELECT id FROM email_notifications
      WHERE attempts < $1::integer
        AND (   (status = 'pending' AND available_at     <= now())
             OR (status = 'sending' AND lease_expires_at <= now()))
        AND (queued_at IS NULL
             OR queued_at <= now() - make_interval(secs => $2::double precision))
      ORDER BY id
      LIMIT $3::bigint
      FOR UPDATE SKIP LOCKED)
RETURNING id",
            vec![
                s.email_max_attempts.into(),
                (s.requeue_after_seconds as f64).into(),
                s.sweep_batch_size.into(),
            ],
        ))
        .await?;
    let mut ids = rows
        .iter()
        .map(|r| r.try_get::<i64>("", "id"))
        .collect::<Result<Vec<_>, _>>()?;
    ids.sort_unstable();
    Ok(ids)
}

/// Enqueue `SendEmailNotificationWorker` for one row (unique key `email:<id>`).
///
/// # Errors
/// The queue's error (in `ForegroundBlocking`, also the job's own error).
pub async fn enqueue(ctx: &AppContext, id: i64) -> loco_rs::Result<()> {
    let args = SendEmailArgs {
        email_notification_id: id,
    };
    let key = args.unique_key();
    SendEmailNotificationWorker::perform_later_unique(ctx, args, key).await?;
    Ok(())
}

/// Outcome of one sweep run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SweepReport {
    /// Ids returned by (h).
    pub marked: Vec<i64>,
    /// How many of them could not be enqueued (logged; they carry `queued_at`, so they come back
    /// after `requeue_after_seconds`).
    pub enqueue_failures: usize,
}

/// Steps (g), (h) and the enqueue of the `email_notification_sweep` task.
///
/// # Errors
/// A database error from (g) or (h). Enqueue failures are counted, not raised.
pub async fn sweep_and_enqueue(
    ctx: &AppContext,
    s: &NotificationSettings,
) -> Result<SweepReport, DbErr> {
    let marked = sweep(&ctx.db, s).await?;
    let mut enqueue_failures = 0;
    for id in &marked {
        if let Err(err) = enqueue(ctx, *id).await {
            enqueue_failures += 1;
            tracing::warn!(
                email_notification_id = *id,
                error = %err,
                "email_notification_sweep: enqueue failed"
            );
        }
    }
    tracing::info!(
        task = "email_notification_sweep",
        marked = marked.len(),
        enqueue_failures,
        "email_notification_sweep finished"
    );
    Ok(SweepReport {
        marked,
        enqueue_failures,
    })
}

// ---------------------------------------------------------------------------------------------
// admin retry (N10, #45)
// ---------------------------------------------------------------------------------------------

/// Admin retry of a `failed` row (design 10.9): one `UPDATE ... WHERE status = 'failed'` that
/// resets the attempts, makes the row due now and clears the error; after it commits the job is
/// enqueued (a failure is logged and left to the sweep, since the row carries `queued_at`).
///
/// `send_started_at` is kept on purpose: when the failure was `outcome_unknown`, the retried
/// send logs `email_outcome_unknown_resend`.
///
/// # Errors
/// `NotFound` (no row with this pid), `InvalidStateTransition` (`from` = the current status,
/// `to` = `pending`), or a database error.
pub async fn admin_retry(ctx: &AppContext, pid: Uuid) -> Result<Model, AppError> {
    let updated = Entity::find()
        .from_raw_sql(stmt(
            r"UPDATE email_notifications
   SET status = 'pending', attempts = 0, available_at = now(), queued_at = now(),
       failed_at = NULL, last_error_code = NULL, last_error = NULL,
       lease_token = NULL, lease_expires_at = NULL, updated_at = now()
 WHERE pid = $1::uuid AND status = 'failed'
RETURNING *",
            vec![pid.into()],
        ))
        .one(&ctx.db)
        .await?;
    let Some(row) = updated else {
        return match Model::find_by_pid(&ctx.db, pid).await? {
            None => Err(AppError::NotFound),
            Some(current) => Err(AppError::InvalidStateTransition {
                from: current.status,
                to: "pending".to_string(),
            }),
        };
    };
    if let Err(err) = enqueue(ctx, row.id).await {
        tracing::warn!(
            email_notification_id = row.id,
            error = %err,
            "enqueue after admin retry failed; email_notification_sweep will pick the row up"
        );
    }
    // The row as `UPDATE ... RETURNING` left it (`pending`), whatever the worker does next.
    Ok(row)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    const TEST_PAUSES: [Duration; 3] = [Duration::from_millis(1); 3];

    #[test]
    fn masks_all_but_the_first_character_of_the_local_part() {
        assert_eq!(mask_email("lan@example.com"), "l***@example.com");
        assert_eq!(mask_email("x@example.com"), "x***@example.com");
        assert_eq!(mask_email("not-an-address"), "***");
        assert_eq!(mask_email(""), "***");
    }

    #[test]
    fn write_pauses_are_200ms_1s_5s() {
        assert_eq!(
            WRITE_PAUSES,
            [
                Duration::from_millis(200),
                Duration::from_secs(1),
                Duration::from_secs(5)
            ]
        );
    }

    #[test]
    fn send_outcomes_use_the_design_vocabulary() {
        let t = |c| to_send_result(1, SendOutcome::Transient(c));
        let timeout = SendResult::Transient {
            code: "timeout",
            outcome_unknown: true,
        };
        assert_eq!(t("timeout"), timeout);
        assert_eq!(t("smtp_timeout"), timeout);
        for code in [
            "smtp_transient",
            "smtp_connection",
            "smtp_tls",
            "mailer_error",
        ] {
            assert_eq!(
                t(code),
                SendResult::Transient {
                    code: "smtp_transient",
                    outcome_unknown: false
                },
                "{code}"
            );
        }
        let p = |c| to_send_result(1, SendOutcome::Permanent(c));
        assert_eq!(
            p("message_build_error"),
            SendResult::Permanent("render_error")
        );
        assert_eq!(
            p("mailer_not_configured"),
            SendResult::Permanent("render_error")
        );
        assert_eq!(p("smtp_permanent"), SendResult::Permanent("smtp_permanent"));
        assert_eq!(
            p("invalid_address"),
            SendResult::Permanent("invalid_address")
        );
        assert_eq!(to_send_result(1, SendOutcome::Sent), SendResult::Sent);
    }

    #[test]
    fn unique_key_is_email_id() {
        assert_eq!(unique_key(12), "email:12");
    }

    #[tokio::test]
    async fn write_makes_one_try_plus_one_per_pause_then_gives_up() {
        let calls = AtomicUsize::new(0);
        let r = write_with(&TEST_PAUSES, || {
            calls.fetch_add(1, Ordering::SeqCst);
            async { Err::<u64, _>(DbErr::Custom("down".into())) }
        })
        .await;
        assert!(r.is_err());
        assert_eq!(calls.load(Ordering::SeqCst), 4);
    }

    #[tokio::test]
    async fn write_stops_at_the_first_success() {
        let calls = AtomicUsize::new(0);
        let r = write_with(&TEST_PAUSES, || {
            let n = calls.fetch_add(1, Ordering::SeqCst);
            async move {
                if n < 2 {
                    Err(DbErr::Custom("blip".into()))
                } else {
                    Ok(1)
                }
            }
        })
        .await;
        assert_eq!(r.unwrap(), 1);
        assert_eq!(calls.load(Ordering::SeqCst), 3);
    }
}
