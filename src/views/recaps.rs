//! Personalized post-event recap DTOs (`Finding 46`).

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct RecapTalkItemView {
    pub id: Uuid,
    pub topic_title: String,
    pub role: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct RecapBadgeItemView {
    pub slug: String,
    pub name: String,
    pub icon_key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct EventRecapSummary {
    pub role_summary: String,
    pub checked_in: bool,
    pub checked_in_at: Option<String>,
    pub feedback_submitted: bool,
    pub certificate_code: Option<String>,
    #[ts(type = "number")]
    pub questions_asked_count: i64,
    pub talks: Vec<RecapTalkItemView>,
    pub badges_earned: Vec<RecapBadgeItemView>,
    #[ts(type = "number")]
    pub total_event_sessions: i64,
    #[ts(type = "number")]
    pub total_event_attendees_checked_in: i64,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct UserEventRecapView {
    pub id: Uuid,
    pub event_id: Uuid,
    pub event_title: String,
    pub generated_at: String,
    pub summary: EventRecapSummary,
}

/// Paginated summary item returned by `GET /api/v1/me/recaps` (`P1-F02`).
#[derive(Debug, Clone, Serialize, TS)]
pub struct MyEventRecapSummaryView {
    pub id: Uuid,
    pub event_id: Uuid,
    pub event_title: String,
    pub event_starts_at: String,
    pub event_ends_at: String,
    pub event_timezone: String,
    pub generated_at: String,
    pub summary: EventRecapSummary,
}
