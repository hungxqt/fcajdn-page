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
    pub draft_events: i64,
    #[ts(type = "number")]
    pub cancelled_events: i64,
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
    #[ts(type = "number")]
    pub total_community_members: i64,
    #[ts(type = "number")]
    pub total_accounts_all_statuses: i64,
    #[ts(type = "number")]
    pub active_community_members: i64,
    #[ts(type = "number")]
    pub unique_participants: i64,
    pub window_repeat_rate_pct: f64,
    pub lifetime_return_rate_pct: f64,
    pub events_per_month: f64,
    #[ts(type = "number")]
    pub tracked_events_count: i64,
    pub tracked_conversion_rate_pct: f64,
    pub no_show_rate_pct: f64,
    pub knowledge_sharing_hours: f64,
    pub participant_learning_hours: f64,
    pub reconfirmation_confirmed_rate_pct: f64,
    #[ts(type = "number")]
    pub seats_released_via_reconfirmation: i64,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct AnalyticsCohortPointView {
    pub month: String,
    pub period_key: String,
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
    pub knowledge_sharing_hours: f64,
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
pub struct AdminDistributionBucketView {
    pub label: String,
    #[ts(type = "number")]
    pub count: i64,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct AdminTopicHighlightView {
    pub title: String,
    pub status: String,
    #[ts(type = "number")]
    pub votes_count: i64,
    pub is_delivered: bool,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct AdminSpeakerAnalyticsView {
    #[ts(type = "number")]
    pub total_submissions: i64,
    #[ts(type = "number")]
    pub approved_submissions: i64,
    #[ts(type = "number")]
    pub rejected_submissions: i64,
    #[ts(type = "number")]
    pub pending_submissions: i64,
    pub approval_rate_pct: f64,
    #[ts(type = "number")]
    pub unique_approved_speakers: i64,
    #[ts(type = "number")]
    pub first_time_speakers: i64,
    #[ts(type = "number")]
    pub repeat_speakers: i64,
    #[ts(type = "number")]
    pub co_speakers_approved: i64,
    #[ts(type = "number")]
    pub submissions_with_slides: i64,
    #[ts(type = "number")]
    pub submissions_with_recording: i64,
    #[ts(type = "number")]
    pub submissions_with_repo: i64,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct AdminVolunteerAnalyticsView {
    #[ts(type = "number")]
    pub total_roles: i64,
    #[ts(type = "number")]
    pub total_capacity: i64,
    #[ts(type = "number")]
    pub approved_assignments: i64,
    #[ts(type = "number")]
    pub completed_assignments: i64,
    #[ts(type = "number")]
    pub no_show_assignments: i64,
    #[ts(type = "number")]
    pub unique_volunteers: i64,
    pub role_fill_rate_pct: f64,
    pub completion_rate_pct: f64,
    pub volunteer_hours: f64,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct AdminResourceAnalyticsView {
    #[ts(type = "number")]
    pub published_curated_resources: i64,
    #[ts(type = "number")]
    pub total_federated_resources: i64,
    #[ts(type = "number")]
    pub curated_access_count: i64,
    #[ts(type = "number")]
    pub derived_access_count: i64,
    #[ts(type = "number")]
    pub total_resource_accesses: i64,
    #[ts(type = "number")]
    pub healthy_resources: i64,
    #[ts(type = "number")]
    pub broken_resources: i64,
    pub top_categories: Vec<AdminDistributionBucketView>,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct AdminTopicAnalyticsView {
    #[ts(type = "number")]
    pub total_requests: i64,
    #[ts(type = "number")]
    pub open_requests: i64,
    #[ts(type = "number")]
    pub accepted_for_cfp_requests: i64,
    #[ts(type = "number")]
    pub scheduled_requests: i64,
    #[ts(type = "number")]
    pub delivered_requests: i64,
    #[ts(type = "number")]
    pub total_votes: i64,
    #[ts(type = "number")]
    pub unique_voters: i64,
    pub delivery_rate_pct: f64,
    pub top_topics: Vec<AdminTopicHighlightView>,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct AdminEngagementAnalyticsView {
    #[ts(type = "number")]
    pub total_qa_questions: i64,
    #[ts(type = "number")]
    pub answered_qa_questions: i64,
    #[ts(type = "number")]
    pub total_reactions: i64,
    #[ts(type = "number")]
    pub total_polls: i64,
    #[ts(type = "number")]
    pub total_poll_votes: i64,
    #[ts(type = "number")]
    pub total_feedback_responses: i64,
    pub avg_feedback_rating: Option<f64>,
    #[ts(type = "number")]
    pub total_photo_albums: i64,
    #[ts(type = "number")]
    pub total_photos: i64,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct AdminAttributionChannelView {
    pub source: String,
    #[ts(type = "number")]
    pub registrations_count: i64,
    #[ts(type = "number")]
    pub check_ins_count: i64,
    pub check_in_rate_pct: f64,
    pub share_of_registrations_pct: f64,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct AdminOpsFrictionView {
    #[ts(type = "number")]
    pub pending_applications_count: i64,
    #[ts(type = "number")]
    pub rejected_applications_count: i64,
    #[ts(type = "number")]
    pub waitlisted_registrations_count: i64,
    #[ts(type = "number")]
    pub cancelled_registrations_count: i64,
    #[ts(type = "number")]
    pub reconfirmation_requested_count: i64,
    #[ts(type = "number")]
    pub reconfirmation_confirmed_count: i64,
    #[ts(type = "number")]
    pub reconfirmation_declined_count: i64,
    #[ts(type = "number")]
    pub reconfirmation_expired_count: i64,
    #[ts(type = "number")]
    pub no_show_count: i64,
    pub no_show_rate_pct: f64,
    pub median_approval_latency_hours: Option<f64>,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct AdminAnalyticsOverviewView {
    pub granularity: String,
    pub timezone: String,
    pub all_time: bool,
    pub kpis: AnalyticsKpiSummaryView,
    pub cohorts: Vec<AnalyticsCohortPointView>,
    pub funnel: AnalyticsFunnelView,
    pub series_breakdown: Vec<AnalyticsSeriesPerformanceView>,
    pub topic_tags_breakdown: Vec<AnalyticsTagPerformanceView>,
    pub attribution_summary: AttributionSummaryView,
    pub speakers: AdminSpeakerAnalyticsView,
    pub volunteers: AdminVolunteerAnalyticsView,
    pub resources: AdminResourceAnalyticsView,
    pub topics: AdminTopicAnalyticsView,
    pub engagement: AdminEngagementAnalyticsView,
    pub attribution_channels: Vec<AdminAttributionChannelView>,
    pub ops_friction: AdminOpsFrictionView,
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

/// One event in an attendee comparison. Check-in coverage is independent of the selected basis.
#[derive(Debug, Serialize, TS)]
pub struct EventOverlapEvent {
    pub id: Uuid,
    pub title: String,
    #[ts(type = "'published' | 'completed'")]
    pub status: String,
    pub starts_at: String,
    pub ends_at: String,
    pub has_check_ins: bool,
}

#[derive(Debug, Serialize, TS)]
pub struct EventOverlapEvents {
    pub a: EventOverlapEvent,
    pub b: EventOverlapEvent,
}

#[derive(Debug, Serialize, TS)]
pub struct EventOverlapSummary {
    #[ts(type = "number")]
    pub a_total: u64,
    #[ts(type = "number")]
    pub b_total: u64,
    #[ts(type = "number")]
    pub both: u64,
    #[ts(type = "number")]
    pub a_only: u64,
    #[ts(type = "number")]
    pub b_only: u64,
}

#[derive(Debug, Serialize, TS)]
pub struct EventOverlapUser {
    pub id: Uuid,
    pub name: String,
    pub masked_email: String,
}

/// Counts cover the whole comparison. Pagination applies only to the selected segment.
#[derive(Debug, Serialize, TS)]
pub struct EventOverlapResponse {
    pub events: EventOverlapEvents,
    pub summary: EventOverlapSummary,
    pub data: Vec<EventOverlapUser>,
    pub meta: super::common::PageMeta,
}
