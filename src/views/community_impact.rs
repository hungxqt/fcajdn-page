//! Strictly PII-free public community impact response DTOs (`P4-F05`).

use serde::Serialize;
use ts_rs::TS;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, TS)]
pub struct PublicImpactHeadlineView {
    #[ts(type = "number")]
    pub total_community_members: i64,
    #[ts(type = "number")]
    pub active_community_members: i64,
    #[ts(type = "number")]
    pub unique_participants: i64,
    #[ts(type = "number")]
    pub completed_events: i64,
    #[ts(type = "number")]
    pub upcoming_events: i64,
    pub events_per_month: f64,
    pub knowledge_sharing_hours: f64,
    pub participant_learning_hours: f64,
    pub retention_rate_pct: f64,
    #[ts(type = "number")]
    pub total_qa_questions: i64,
    #[ts(type = "number")]
    pub total_reactions: i64,
    #[ts(type = "number")]
    pub total_poll_votes: i64,
    pub avg_feedback_rating: Option<f64>,
    #[ts(type = "number")]
    pub feedback_response_count: i64,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct PublicImpactPeriodPointView {
    pub period_key: String,
    #[ts(type = "number")]
    pub events_count: i64,
    #[ts(type = "number")]
    pub unique_participants: i64,
    #[ts(type = "number")]
    pub new_participants: i64,
    #[ts(type = "number")]
    pub returning_participants: i64,
    pub knowledge_sharing_hours: f64,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct PublicSpeakerImpactView {
    #[ts(type = "number")]
    pub unique_speakers: i64,
    #[ts(type = "number")]
    pub first_time_speakers: i64,
    #[ts(type = "number")]
    pub returning_speakers: i64,
    #[ts(type = "number")]
    pub total_talks_delivered: i64,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct PublicVolunteerImpactView {
    #[ts(type = "number")]
    pub unique_volunteers: i64,
    #[ts(type = "number")]
    pub completed_shifts: i64,
    pub volunteer_hours: f64,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct PublicResourceImpactView {
    #[ts(type = "number")]
    pub published_resources_total: i64,
    #[ts(type = "number")]
    pub published_slides: i64,
    #[ts(type = "number")]
    pub published_recordings: i64,
    #[ts(type = "number")]
    pub published_repositories: i64,
    #[ts(type = "number")]
    pub supplemental_guides: i64,
    #[ts(type = "number | null")]
    pub total_resource_accesses: Option<i64>,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct PublicTopicImpactView {
    #[ts(type = "number")]
    pub topics_suggested: i64,
    #[ts(type = "number")]
    pub topics_delivered: i64,
    #[ts(type = "number")]
    pub total_votes: i64,
    pub fulfillment_rate_pct: f64,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct PublicSeriesHighlightView {
    pub id: Uuid,
    pub slug: String,
    pub title: String,
    #[ts(type = "number")]
    pub events_count: i64,
    #[ts(type = "number")]
    pub unique_participants: i64,
    pub knowledge_sharing_hours: f64,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct PublicTagImpactView {
    pub tag: String,
    #[ts(type = "number")]
    pub events_count: i64,
    #[ts(type = "number")]
    pub unique_participants: i64,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct PublicCommunityImpactView {
    pub generated_at: String,
    pub window: String,
    pub granularity: String,
    pub timezone: String,
    pub headline: PublicImpactHeadlineView,
    pub timeline: Vec<PublicImpactPeriodPointView>,
    pub speakers: PublicSpeakerImpactView,
    pub volunteers: PublicVolunteerImpactView,
    pub resources: PublicResourceImpactView,
    pub topics: PublicTopicImpactView,
    pub series_highlights: Vec<PublicSeriesHighlightView>,
    pub top_tags: Vec<PublicTagImpactView>,
}
