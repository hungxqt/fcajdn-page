//! Unified speaker feedback digest aggregator (`P2-F04`).
//!
//! Enforces strict BL-06 owner/accepted-co-speaker authorization (`can_view_speaker_submission_feedback`),
//! maintains strict separation between session-level and event-level metrics, enforces k-anonymity
//! before disclosing written comments, and strips all attendee PII and submission timestamps.

pub mod markdown;
pub mod pdf;

use chrono::{DateTime, FixedOffset, Utc};
use loco_rs::app::AppContext;
use sea_orm::{ColumnTrait, ConnectionTrait, DbBackend, EntityTrait, QueryFilter, Statement};
use uuid::Uuid;

use crate::{
    authz::{policies, AccountStatus, Actor},
    errors::AppError,
    models::{
        _entities::{event_participations, event_series, speaker_submissions, users},
        event_feedbacks,
        events::{self, EventStatus},
        speaker_session_feedbacks::{self, AnonymizedSpeakerCommentRow},
        speaker_submission_co_speakers,
    },
    settings::AppSettings,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DigestViewerRole {
    Speaker,
    CoSpeaker,
}

impl DigestViewerRole {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Speaker => "speaker",
            Self::CoSpeaker => "co_speaker",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpeakerDigestTalkContext {
    pub event_id: Uuid,
    pub event_title: String,
    pub event_starts_at: DateTime<FixedOffset>,
    pub event_ends_at: DateTime<FixedOffset>,
    pub event_timezone: String,
    pub series_title: Option<String>,
    pub location_display: Option<String>,
    pub topic_title: String,
    pub primary_speaker_name: String,
    pub co_speaker_names: Vec<String>,
    pub session_starts_at: Option<DateTime<FixedOffset>>,
    pub session_ends_at: Option<DateTime<FixedOffset>>,
    pub session_room: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SpeakerDigestSessionMetrics {
    pub rating_count: i64,
    pub average_rating: Option<f64>,
    pub distribution: event_feedbacks::RatingDistribution,
    pub qa_questions_count: i64,
    pub qa_answered_count: i64,
    pub response_rate_of_event_check_ins_pct: Option<f64>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SpeakerDigestEventMetrics {
    pub confirmed_attendee_count: i64,
    pub checked_in_attendee_count: Option<i64>,
    pub overall_rating_count: i64,
    pub overall_average_rating: Option<f64>,
    pub total_qa_questions_count: i64,
}

#[derive(Debug, Clone)]
pub struct SpeakerDigestData {
    pub submission_pid: Uuid,
    pub available: bool,
    pub unavailable_reason: Option<&'static str>,
    pub viewer_role: DigestViewerRole,
    pub min_responses_threshold: i64,
    pub comments_visible: bool,
    pub comments_suppressed_reason: Option<&'static str>,
    pub comments: Vec<AnonymizedSpeakerCommentRow>,
    pub talk_context: SpeakerDigestTalkContext,
    pub session_metrics: SpeakerDigestSessionMetrics,
    pub event_metrics: SpeakerDigestEventMetrics,
    pub generated_at: DateTime<FixedOffset>,
}

/// Assemble speaker feedback summary / digest (`API-81` & `P2-F04`).
///
/// When `require_available` is `true` (file exports), returns `409 feedback_digest_unavailable`
/// if the submission is unapproved or the event is cancelled or has not ended yet.
///
/// # Errors
/// Returns `AppError::NotFound` for BL-06 unauthorized callers (including non-member Admins and
/// pending/declined/revoked co-speakers), draft events, or missing submissions; returns
/// `AppError::FeedbackDigestUnavailable` when `require_available` is `true` and unavailable.
pub async fn assemble_speaker_digest(
    ctx: &AppContext,
    actor: &Actor,
    submission_pid_str: &str,
    require_available: bool,
) -> Result<SpeakerDigestData, AppError> {
    if actor.status != AccountStatus::Active {
        return Err(AppError::AccountSuspended);
    }
    let submission_pid = Uuid::parse_str(submission_pid_str).map_err(|_| AppError::NotFound)?;
    let settings = AppSettings::get(ctx)?;

    let (submission, part_opt) = speaker_submissions::Entity::find()
        .filter(speaker_submissions::Column::Pid.eq(submission_pid))
        .find_also_related(event_participations::Entity)
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;
    let part = part_opt.ok_or(AppError::NotFound)?;
    if part.participation_type != "speaker" {
        return Err(AppError::NotFound);
    }

    let is_accepted_co_speaker = if actor.id == part.user_id {
        false
    } else {
        speaker_submission_co_speakers::Model::is_accepted_active_for_submission(
            &ctx.db,
            submission.id,
            actor.id,
        )
        .await?
    };

    // BL-06 strict check: only primary speaker or accepted active co-speaker (`404` otherwise,
    // including global Admins not on the talk).
    if !policies::can_view_speaker_submission_feedback(
        actor.id,
        part.user_id,
        is_accepted_co_speaker,
    ) {
        return Err(AppError::NotFound);
    }

    let viewer_role = if actor.id == part.user_id {
        DigestViewerRole::Speaker
    } else {
        DigestViewerRole::CoSpeaker
    };

    let event = events::Entity::find_by_id(part.event_id)
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;
    let event_status = event.status_enum()?;
    if event_status == EventStatus::Draft {
        return Err(AppError::NotFound);
    }

    let series_title = match event.series_id {
        Some(sid) => event_series::Entity::find_by_id(sid)
            .one(&ctx.db)
            .await?
            .map(|s| s.title),
        None => None,
    };

    let primary_speaker_name = users::Entity::find_by_id(part.user_id)
        .one(&ctx.db)
        .await?
        .map_or_else(|| "Speaker".to_string(), |u| u.name);
    let co_speaker_names =
        speaker_submission_co_speakers::Model::accepted_display_names_for_submission(
            &ctx.db,
            submission.id,
        )
        .await?;

    let talk_context = SpeakerDigestTalkContext {
        event_id: event.pid,
        event_title: event.title.clone(),
        event_starts_at: event.starts_at,
        event_ends_at: event.ends_at,
        event_timezone: event.timezone.clone(),
        series_title,
        location_display: format_location_display(&event),
        topic_title: submission.topic_title.clone(),
        primary_speaker_name,
        co_speaker_names,
        session_starts_at: submission.session_starts_at,
        session_ends_at: submission.session_ends_at,
        session_room: submission.session_room.clone(),
    };

    let threshold = settings.feedback.min_responses_for_speaker_comments;
    let now_utc = Utc::now();
    let generated_at = now_utc.fixed_offset();

    let unavailable_reason = if part.status != "approved" {
        Some("submission_not_approved")
    } else if event_status == EventStatus::Cancelled {
        Some("event_cancelled")
    } else if now_utc < event.ends_at.to_utc() {
        Some("event_not_ended")
    } else {
        None
    };

    if let Some(reason) = unavailable_reason {
        if require_available {
            return Err(AppError::FeedbackDigestUnavailable { reason });
        }
        return Ok(SpeakerDigestData {
            submission_pid: submission.pid,
            available: false,
            unavailable_reason: Some(reason),
            viewer_role,
            min_responses_threshold: threshold,
            comments_visible: false,
            comments_suppressed_reason: None,
            comments: Vec::new(),
            talk_context,
            session_metrics: SpeakerDigestSessionMetrics::default(),
            event_metrics: SpeakerDigestEventMetrics::default(),
            generated_at,
        });
    }

    let session_agg =
        speaker_session_feedbacks::Model::aggregate_for_submission(&ctx.db, submission.id).await?;
    let event_agg = event_feedbacks::Model::aggregate_for_event(&ctx.db, event.id).await?;
    let qa = load_qa_counts(&ctx.db, event.id, submission.id).await?;
    let (confirmed_attendee_count, checked_in_attendee_count) =
        load_event_attendance_counts(&ctx.db, event.id).await?;

    let comments_visible = session_agg.rating_count >= threshold;
    let comments_suppressed_reason = (!comments_visible).then_some("below_anonymity_threshold");
    let comments = if comments_visible {
        speaker_session_feedbacks::Model::anonymized_comments_for_submission(
            &ctx.db,
            submission.id,
            submission.pid,
        )
        .await?
    } else {
        Vec::new()
    };

    let response_rate_of_event_check_ins_pct =
        compute_response_rate_pct(session_agg.rating_count, checked_in_attendee_count);

    Ok(SpeakerDigestData {
        submission_pid: submission.pid,
        available: true,
        unavailable_reason: None,
        viewer_role,
        min_responses_threshold: threshold,
        comments_visible,
        comments_suppressed_reason,
        comments,
        talk_context,
        session_metrics: SpeakerDigestSessionMetrics {
            rating_count: session_agg.rating_count,
            average_rating: session_agg.average_rating,
            distribution: session_agg.distribution,
            qa_questions_count: qa.session_total,
            qa_answered_count: qa.session_answered,
            response_rate_of_event_check_ins_pct,
        },
        event_metrics: SpeakerDigestEventMetrics {
            confirmed_attendee_count,
            checked_in_attendee_count,
            overall_rating_count: event_agg.rating_count,
            overall_average_rating: event_agg.average_rating,
            total_qa_questions_count: qa.event_total,
        },
        generated_at,
    })
}

/// Render digest PDF on Tokio's blocking thread pool so font parsing & PDF emission never stall
/// the async runtime (`P2-F04-T05`).
///
/// # Errors
/// Returns `AppError::Internal` if blocking execution or PDF assembly fails.
pub async fn render_pdf_blocking(digest: SpeakerDigestData) -> Result<Vec<u8>, AppError> {
    tokio::task::spawn_blocking(move || pdf::render_pdf(&digest))
        .await
        .map_err(|e| AppError::Internal(format!("feedback digest pdf task failed: {e}")))?
}

struct QaCounts {
    session_total: i64,
    session_answered: i64,
    event_total: i64,
}

async fn load_qa_counts<C: ConnectionTrait>(
    db: &C,
    event_id: i64,
    submission_id: i64,
) -> Result<QaCounts, AppError> {
    let row = db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT
               COUNT(*) FILTER (WHERE submission_id = $2) AS session_total,
               COUNT(*) FILTER (WHERE submission_id = $2 AND status = 'answered') AS session_answered,
               COUNT(*) AS event_total
             FROM event_questions
             WHERE event_id = $1
               AND status IN ('open', 'answered')",
            vec![event_id.into(), submission_id.into()],
        ))
        .await?;
    let Some(r) = row else {
        return Ok(QaCounts {
            session_total: 0,
            session_answered: 0,
            event_total: 0,
        });
    };
    Ok(QaCounts {
        session_total: r.try_get::<i64>("", "session_total")?.max(0),
        session_answered: r.try_get::<i64>("", "session_answered")?.max(0),
        event_total: r.try_get::<i64>("", "event_total")?.max(0),
    })
}

async fn load_event_attendance_counts<C: ConnectionTrait>(
    db: &C,
    event_id: i64,
) -> Result<(i64, Option<i64>), AppError> {
    let row = db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT
               COUNT(*) FILTER (
                 WHERE ep.participation_type = 'attendee' AND ep.status = 'registered'
               ) AS confirmed_attendee_count,
               COUNT(DISTINCT ci.id) FILTER (
                 WHERE ep.participation_type = 'attendee' AND ep.status = 'registered'
               ) AS checked_in_attendee_count
             FROM event_participations ep
             LEFT JOIN event_tickets t ON t.participation_id = ep.id
             LEFT JOIN event_check_ins ci ON ci.ticket_id = t.id AND ci.event_id = ep.event_id
             WHERE ep.event_id = $1",
            vec![event_id.into()],
        ))
        .await?;
    let Some(r) = row else {
        return Ok((0, None));
    };
    let confirmed = r.try_get::<i64>("", "confirmed_attendee_count")?.max(0);
    let checked_in = r.try_get::<i64>("", "checked_in_attendee_count")?.max(0);
    Ok((confirmed, (checked_in > 0).then_some(checked_in)))
}

fn format_location_display(event: &events::Model) -> Option<String> {
    let name = event
        .venue_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let addr = event
        .venue_address
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    match (event.location_type.as_str(), name, addr) {
        ("online", _, _) => Some("Online".to_string()),
        (_, Some(n), Some(a)) => Some(format!("{n} ({a})")),
        (_, Some(n), None) => Some(n.to_string()),
        (_, None, Some(a)) => Some(a.to_string()),
        _ => None,
    }
}

#[must_use]
pub(crate) fn compute_response_rate_pct(
    session_rating_count: i64,
    checked_in_attendee_count: Option<i64>,
) -> Option<f64> {
    let checked_in = checked_in_attendee_count.filter(|&c| c > 0)?;
    if session_rating_count <= 0 {
        return Some(0.0);
    }
    #[allow(clippy::cast_precision_loss)]
    let raw = (session_rating_count as f64 / checked_in as f64) * 100.0;
    let clamped = raw.clamp(0.0, 100.0);
    Some((clamped * 10.0).round() / 10.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compute_response_rate_handles_none_zero_clamping_and_rounding() {
        assert_eq!(compute_response_rate_pct(4, None), None);
        assert_eq!(compute_response_rate_pct(4, Some(0)), None);
        assert_eq!(compute_response_rate_pct(0, Some(10)), Some(0.0));
        assert_eq!(compute_response_rate_pct(1, Some(3)), Some(33.3));
        assert_eq!(compute_response_rate_pct(15, Some(10)), Some(100.0));
    }
}
