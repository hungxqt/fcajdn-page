//! HTTP response views for Personalized Event Recommendations (`P4-F06`).

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::views::events::EventSummaryView;

/// Selection mode used to build `GET /api/v1/events/recommendations`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum RecommendationMode {
    Personalized,
    PopularFallback,
    OptedOut,
}

/// Deterministic machine-readable signal category explaining why an event was recommended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum RecommendationReasonKind {
    FollowedSeries,
    FollowedTopic,
    ProfileInterest,
    PastAttendance,
    TopicVoted,
    CfpSpeakerMatch,
    UpcomingSoon,
    SeatsLimited,
    PopularFallback,
}

/// Single explainability chip attached to a recommended event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct RecommendationReasonView {
    pub kind: RecommendationReasonKind,
    pub label: String,
}

/// Public event summary enriched with up to three distinct recommendation reasons.
#[derive(Debug, Serialize, TS)]
pub struct RecommendedEventItemView {
    #[serde(flatten)]
    pub event: EventSummaryView,
    pub reasons: Vec<RecommendationReasonView>,
}

/// Response envelope of `GET /api/v1/events/recommendations`.
#[derive(Debug, Serialize, TS)]
pub struct EventRecommendationsResponse {
    pub mode: RecommendationMode,
    pub personalization_enabled: bool,
    pub has_profile_interests: bool,
    pub data: Vec<RecommendedEventItemView>,
}
