//! Organizer longitudinal & live event analytics DTOs (`Finding 33` + `Finding 45`).

use serde::Serialize;
use ts_rs::TS;
use uuid::Uuid;

use crate::views::attribution::AttributionSummaryView;

#[derive(Debug, Clone, Serialize, TS)]
pub struct AnalyticsKpiSummaryView {
    #[ts(type = "number")]
    pub total_events: i64,
    #[ts(type = "number")]
    pub published_events: i64,
    #[ts(type = "number")]
    pub completed_events: i64,
    #[ts(type = "number")]
    pub total_registrations: i64,
    #[ts(type = "number")]
    pub total_check_ins: i64,
    pub overall_check_in_rate_pct: f64,
    #[ts(type = "number")]
    pub total_speaker_submissions: i64,
    #[ts(type = "number")]
    pub approved_speaker_submissions: i64,
    #[ts(type = "number")]
    pub repeat_attendee_count: i64,
    pub retention_rate_pct: f64,
    #[ts(type = "number")]
    pub total_qa_questions: i64,
    pub avg_feedback_rating: Option<f64>,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct AnalyticsCohortPointView {
    pub month: String,
    #[ts(type = "number")]
    pub events_count: i64,
    #[ts(type = "number")]
    pub unique_attendees: i64,
    #[ts(type = "number")]
    pub new_attendees: i64,
    #[ts(type = "number")]
    pub returning_attendees: i64,
    #[ts(type = "number")]
    pub registrations_count: i64,
    #[ts(type = "number")]
    pub check_ins_count: i64,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct AnalyticsFunnelView {
    #[ts(type = "number")]
    pub attendee_applied: i64,
    #[ts(type = "number")]
    pub attendee_approved: i64,
    #[ts(type = "number")]
    pub attendee_checked_in: i64,
    #[ts(type = "number")]
    pub speaker_applied: i64,
    #[ts(type = "number")]
    pub speaker_approved: i64,
    #[ts(type = "number")]
    pub feedback_submitted: i64,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct AnalyticsSeriesPerformanceView {
    pub id: Uuid,
    pub slug: String,
    pub title: String,
    #[ts(type = "number")]
    pub events_count: i64,
    #[ts(type = "number")]
    pub total_registered: i64,
    #[ts(type = "number")]
    pub total_checked_in: i64,
    pub check_in_rate_pct: f64,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct AnalyticsTagPerformanceView {
    pub tag: String,
    #[ts(type = "number")]
    pub events_count: i64,
    #[ts(type = "number")]
    pub total_registered: i64,
    #[ts(type = "number")]
    pub total_checked_in: i64,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct AdminAnalyticsOverviewView {
    pub kpis: AnalyticsKpiSummaryView,
    pub cohorts: Vec<AnalyticsCohortPointView>,
    pub funnel: AnalyticsFunnelView,
    pub series_breakdown: Vec<AnalyticsSeriesPerformanceView>,
    pub topic_tags_breakdown: Vec<AnalyticsTagPerformanceView>,
    pub attribution_summary: AttributionSummaryView,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct AdminLiveReactionCountView {
    #[ts(type = "'applause' | 'insightful' | 'question' | 'fire' | 'heart'")]
    pub reaction_kind: String,
    #[ts(type = "number")]
    pub count: i64,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct AdminLiveEventAnalyticsView {
    pub event_id: Uuid,
    pub event_title: String,
    pub status: String,
    pub registered_count: i32,
    pub capacity: i32,
    #[ts(type = "number")]
    pub checked_in_count: i64,
    pub check_in_rate_pct: f64,
    #[ts(type = "number")]
    pub active_presence_count: i64,
    #[ts(type = "number")]
    pub typing_count: i64,
    #[ts(type = "number")]
    pub qa_total_count: i64,
    #[ts(type = "number")]
    pub qa_open_count: i64,
    #[ts(type = "number")]
    pub qa_answered_count: i64,
    #[ts(type = "number")]
    pub reactions_total: i64,
    pub reactions_by_kind: Vec<AdminLiveReactionCountView>,
    #[ts(type = "number")]
    pub open_polls_count: i64,
    #[ts(type = "number")]
    pub total_polls_count: i64,
    #[ts(type = "number")]
    pub unique_poll_voters_count: i64,
}
