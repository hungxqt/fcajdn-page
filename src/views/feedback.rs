//! HTTP response DTOs for Post-Event Feedback & Speaker Session Ratings (`API-78..83`).
//!
//! Strict privacy contract (`API-81`): `SpeakerOwnFeedbackSummaryView` and
//! `AnonymizedSpeakerCommentView` carry ZERO user identifiers, `pid`s, or timestamps.

use std::collections::BTreeMap;

use sea_orm::{
    ColumnTrait, DatabaseConnection, DbErr, EntityTrait, JoinType, QueryFilter, QuerySelect,
    RelationTrait,
};
use serde::Serialize;
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    models::{
        _entities::{event_participations, speaker_submissions, users},
        event_feedbacks::{self, RatingAggregate, RatingDistribution},
        speaker_session_feedbacks::{self, AnonymizedSpeakerCommentRow},
    },
    services::{
        feedback::{
            AdminEventFeedbackSummary, AdminFeedbackRow, MyEventFeedbackState,
            SpeakerOwnFeedbackSummary,
        },
        feedback_digest::{
            SpeakerDigestEventMetrics, SpeakerDigestSessionMetrics, SpeakerDigestTalkContext,
        },
    },
    views::common::rfc3339,
};

/// 1..=5 star distribution object (`{ "1": n1, "2": n2, "3": n3, "4": n4, "5": n5 }`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
pub struct FeedbackDistributionView {
    #[serde(rename = "1")]
    #[ts(type = "number")]
    pub one: i64,
    #[serde(rename = "2")]
    #[ts(type = "number")]
    pub two: i64,
    #[serde(rename = "3")]
    #[ts(type = "number")]
    pub three: i64,
    #[serde(rename = "4")]
    #[ts(type = "number")]
    pub four: i64,
    #[serde(rename = "5")]
    #[ts(type = "number")]
    pub five: i64,
}

impl From<RatingDistribution> for FeedbackDistributionView {
    fn from(d: RatingDistribution) -> Self {
        Self {
            one: d.one,
            two: d.two,
            three: d.three,
            four: d.four,
            five: d.five,
        }
    }
}

/// Caller's own overall event feedback (`API-78`, `API-79`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct OwnEventFeedbackView {
    pub id: Uuid,
    pub overall_rating: i16,
    pub comment: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl OwnEventFeedbackView {
    #[must_use]
    pub fn from_model(m: &event_feedbacks::Model) -> Self {
        Self {
            id: m.pid,
            overall_rating: m.overall_rating,
            comment: m.comment.clone(),
            created_at: rfc3339(m.created_at),
            updated_at: rfc3339(m.updated_at),
        }
    }
}

/// Caller's own session feedback (`API-78`, `API-80`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct OwnSessionFeedbackView {
    pub id: Uuid,
    pub submission_id: Uuid,
    pub rating: i16,
    pub comment: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl OwnSessionFeedbackView {
    #[must_use]
    pub fn from_model(m: &speaker_session_feedbacks::Model, submission_pid: Uuid) -> Self {
        Self {
            id: m.pid,
            submission_id: submission_pid,
            rating: m.rating,
            comment: m.comment.clone(),
            created_at: rfc3339(m.created_at),
            updated_at: rfc3339(m.updated_at),
        }
    }
}

/// Response of `GET /api/v1/events/{event_id}/my-feedback` (`API-78`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct MyEventFeedbackStateView {
    pub event_id: Uuid,
    pub can_submit: bool,
    pub unavailable_reason: Option<&'static str>,
    pub opens_at: String,
    pub closes_at: String,
    pub event_feedback: Option<OwnEventFeedbackView>,
    pub session_feedbacks: BTreeMap<Uuid, OwnSessionFeedbackView>,
}

impl MyEventFeedbackStateView {
    #[must_use]
    pub fn from_state(state: MyEventFeedbackState) -> Self {
        let session_feedbacks = state
            .session_feedbacks
            .into_iter()
            .map(|(sub_pid, fb)| (sub_pid, OwnSessionFeedbackView::from_model(&fb, sub_pid)))
            .collect();
        Self {
            event_id: state.event_pid,
            can_submit: state.can_submit,
            unavailable_reason: state.unavailable_reason,
            opens_at: rfc3339(state.opens_at),
            closes_at: rfc3339(state.closes_at),
            event_feedback: state
                .event_feedback
                .as_ref()
                .map(OwnEventFeedbackView::from_model),
            session_feedbacks,
        }
    }
}

/// Strictly anonymized speaker comment item (`API-81`): ONLY `rating` and `comment`!
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct AnonymizedSpeakerCommentView {
    pub rating: i16,
    pub comment: String,
}

impl From<AnonymizedSpeakerCommentRow> for AnonymizedSpeakerCommentView {
    fn from(r: AnonymizedSpeakerCommentRow) -> Self {
        Self {
            rating: r.rating,
            comment: r.comment,
        }
    }
}

/// Talk and event context header inside a speaker feedback digest (`P2-F04`).
///
/// Strictly omits attendee PII, internal notes, and private event URLs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct SpeakerDigestTalkContextView {
    pub event_id: Uuid,
    pub event_title: String,
    pub event_starts_at: String,
    pub event_ends_at: String,
    pub event_timezone: String,
    pub series_title: Option<String>,
    pub location_display: Option<String>,
    pub topic_title: String,
    pub primary_speaker_name: String,
    pub co_speaker_names: Vec<String>,
    pub session_starts_at: Option<String>,
    pub session_ends_at: Option<String>,
    pub session_room: Option<String>,
}

impl From<SpeakerDigestTalkContext> for SpeakerDigestTalkContextView {
    fn from(c: SpeakerDigestTalkContext) -> Self {
        Self {
            event_id: c.event_id,
            event_title: c.event_title,
            event_starts_at: rfc3339(c.event_starts_at),
            event_ends_at: rfc3339(c.event_ends_at),
            event_timezone: c.event_timezone,
            series_title: c.series_title,
            location_display: c.location_display,
            topic_title: c.topic_title,
            primary_speaker_name: c.primary_speaker_name,
            co_speaker_names: c.co_speaker_names,
            session_starts_at: c.session_starts_at.map(rfc3339),
            session_ends_at: c.session_ends_at.map(rfc3339),
            session_room: c.session_room,
        }
    }
}

/// Session-scoped feedback and Q&A metrics inside a speaker feedback digest (`P2-F04`).
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
pub struct SpeakerDigestSessionMetricsView {
    #[ts(type = "number")]
    pub rating_count: i64,
    pub average_rating: Option<f64>,
    pub distribution: FeedbackDistributionView,
    #[ts(type = "number")]
    pub qa_questions_count: i64,
    #[ts(type = "number")]
    pub qa_answered_count: i64,
    pub response_rate_of_event_check_ins_pct: Option<f64>,
}

impl From<SpeakerDigestSessionMetrics> for SpeakerDigestSessionMetricsView {
    fn from(m: SpeakerDigestSessionMetrics) -> Self {
        Self {
            rating_count: m.rating_count,
            average_rating: m.average_rating,
            distribution: m.distribution.into(),
            qa_questions_count: m.qa_questions_count,
            qa_answered_count: m.qa_answered_count,
            response_rate_of_event_check_ins_pct: m.response_rate_of_event_check_ins_pct,
        }
    }
}

/// Event-wide attendance and overall aggregate metrics inside a speaker feedback digest (`P2-F04`).
///
/// Always presented separately from `session_metrics` and omits `event_feedbacks.comment`.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
pub struct SpeakerDigestEventMetricsView {
    #[ts(type = "number")]
    pub confirmed_attendee_count: i64,
    #[ts(type = "number | null")]
    pub checked_in_attendee_count: Option<i64>,
    #[ts(type = "number")]
    pub overall_rating_count: i64,
    pub overall_average_rating: Option<f64>,
    #[ts(type = "number")]
    pub total_qa_questions_count: i64,
}

impl From<SpeakerDigestEventMetrics> for SpeakerDigestEventMetricsView {
    fn from(m: SpeakerDigestEventMetrics) -> Self {
        Self {
            confirmed_attendee_count: m.confirmed_attendee_count,
            checked_in_attendee_count: m.checked_in_attendee_count,
            overall_rating_count: m.overall_rating_count,
            overall_average_rating: m.overall_average_rating,
            total_qa_questions_count: m.total_qa_questions_count,
        }
    }
}

/// Response of `GET /api/v1/me/speaker-submissions/{id}/feedback-summary` (`API-81`, `P2-F04`).
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
pub struct SpeakerOwnFeedbackSummaryView {
    pub submission_id: Uuid,
    pub available: bool,
    #[ts(type = "'speaker' | 'co_speaker'")]
    pub viewer_role: &'static str,
    #[ts(type = "number")]
    pub rating_count: i64,
    pub average_rating: Option<f64>,
    pub distribution: FeedbackDistributionView,
    #[ts(type = "number")]
    pub min_responses_threshold: i64,
    pub comments_visible: bool,
    #[ts(type = "'below_anonymity_threshold' | null")]
    pub comments_suppressed_reason: Option<&'static str>,
    pub comments: Vec<AnonymizedSpeakerCommentView>,
    pub talk_context: SpeakerDigestTalkContextView,
    pub session_metrics: SpeakerDigestSessionMetricsView,
    pub event_metrics: SpeakerDigestEventMetricsView,
    pub generated_at: String,
}

impl From<SpeakerOwnFeedbackSummary> for SpeakerOwnFeedbackSummaryView {
    fn from(s: SpeakerOwnFeedbackSummary) -> Self {
        let rating_count = s.session_metrics.rating_count;
        let average_rating = s.session_metrics.average_rating;
        let distribution: FeedbackDistributionView = s.session_metrics.distribution.into();
        Self {
            submission_id: s.submission_pid,
            available: s.available,
            viewer_role: s.viewer_role.as_str(),
            rating_count,
            average_rating,
            distribution,
            min_responses_threshold: s.min_responses_threshold,
            comments_visible: s.comments_visible,
            comments_suppressed_reason: s.comments_suppressed_reason,
            comments: s.comments.into_iter().map(Into::into).collect(),
            talk_context: s.talk_context.into(),
            session_metrics: s.session_metrics.into(),
            event_metrics: s.event_metrics.into(),
            generated_at: rfc3339(s.generated_at),
        }
    }
}

/// Overall event rating block inside `AdminEventFeedbackSummaryView` (`API-82`).
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
pub struct AdminOverallFeedbackStatsView {
    #[ts(type = "number")]
    pub rating_count: i64,
    pub average_rating: Option<f64>,
    pub distribution: FeedbackDistributionView,
}

impl From<RatingAggregate> for AdminOverallFeedbackStatsView {
    fn from(a: RatingAggregate) -> Self {
        Self {
            rating_count: a.rating_count,
            average_rating: a.average_rating,
            distribution: a.distribution.into(),
        }
    }
}

/// Resolve public profile IDs only for the submission IDs already present in an authorized response.
pub(crate) async fn feedback_speaker_profile_ids(
    db: &DatabaseConnection,
    is_global_admin: bool,
    submission_ids: Vec<Uuid>,
) -> Result<BTreeMap<Uuid, Uuid>, DbErr> {
    if !is_global_admin || submission_ids.is_empty() {
        return Ok(BTreeMap::new());
    }
    let rows = speaker_submissions::Entity::find()
        .select_only()
        .column_as(speaker_submissions::Column::Pid, "submission_pid")
        .column_as(users::Column::Pid, "speaker_pid")
        .inner_join(event_participations::Entity)
        .join(
            JoinType::InnerJoin,
            event_participations::Relation::Users.def(),
        )
        .filter(speaker_submissions::Column::Pid.is_in(submission_ids))
        .into_tuple::<(Uuid, Uuid)>()
        .all(db)
        .await?;
    Ok(rows.into_iter().collect())
}

/// Per-session rating breakdown inside `AdminEventFeedbackSummaryView` (`API-82`).
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
pub struct AdminSessionFeedbackStatsView {
    pub submission_id: Uuid,
    pub topic_title: String,
    pub speaker_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub speaker_profile_id: Option<Uuid>,
    #[ts(type = "number")]
    pub rating_count: i64,
    pub average_rating: Option<f64>,
}

/// Response of `GET /api/v1/admin/events/{event_id}/feedback-summary` (`API-82`).
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
pub struct AdminEventFeedbackSummaryView {
    pub event_id: Uuid,
    pub registered_attendee_count: i32,
    pub overall: AdminOverallFeedbackStatsView,
    pub sessions: Vec<AdminSessionFeedbackStatsView>,
}

impl From<AdminEventFeedbackSummary> for AdminEventFeedbackSummaryView {
    fn from(s: AdminEventFeedbackSummary) -> Self {
        Self {
            event_id: s.event_pid,
            registered_attendee_count: s.registered_attendee_count,
            overall: s.overall.into(),
            sessions: s
                .sessions
                .into_iter()
                .map(|item| AdminSessionFeedbackStatsView {
                    submission_id: item.submission_pid,
                    topic_title: item.topic_title,
                    speaker_name: item.speaker_name,
                    speaker_profile_id: None,
                    rating_count: item.rating_count,
                    average_rating: item.average_rating,
                })
                .collect(),
        }
    }
}

/// Submission brief inside `AdminFeedbackItemView` (`API-83`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct AdminFeedbackSubmissionBriefView {
    pub id: Uuid,
    pub topic_title: String,
    pub speaker_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub speaker_profile_id: Option<Uuid>,
}

/// Attendee brief inside `AdminFeedbackItemView` (`API-83` — never exposes `email`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct AdminFeedbackAttendeeBriefView {
    pub id: Uuid,
    pub name: String,
}

/// One item of `GET /api/v1/admin/events/{event_id}/feedback` (`API-83`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct AdminFeedbackItemView {
    pub id: Uuid,
    #[ts(type = "'event' | 'sessions'")]
    pub scope: &'static str,
    pub rating: i16,
    pub comment: Option<String>,
    pub submission: Option<AdminFeedbackSubmissionBriefView>,
    pub attendee: AdminFeedbackAttendeeBriefView,
    pub created_at: String,
    pub updated_at: String,
}

impl AdminFeedbackItemView {
    #[must_use]
    pub fn from_row(row: AdminFeedbackRow) -> Self {
        match row {
            AdminFeedbackRow::Event(r) => Self {
                id: r.pid,
                scope: "event",
                rating: r.overall_rating,
                comment: r.comment,
                submission: None,
                attendee: AdminFeedbackAttendeeBriefView {
                    id: r.attendee_pid,
                    name: r.attendee_name,
                },
                created_at: rfc3339(r.created_at),
                updated_at: rfc3339(r.updated_at),
            },
            AdminFeedbackRow::Session(r) => Self {
                id: r.pid,
                scope: "sessions",
                rating: r.rating,
                comment: r.comment,
                submission: Some(AdminFeedbackSubmissionBriefView {
                    id: r.submission_pid,
                    topic_title: r.topic_title,
                    speaker_name: r.speaker_name,
                    speaker_profile_id: None,
                }),
                attendee: AdminFeedbackAttendeeBriefView {
                    id: r.attendee_pid,
                    name: r.attendee_name,
                },
                created_at: rfc3339(r.created_at),
                updated_at: rfc3339(r.updated_at),
            },
        }
    }
}
