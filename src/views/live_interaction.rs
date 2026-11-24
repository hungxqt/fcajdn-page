//! Live reaction stream and ephemeral presence DTOs (`Finding 42`).

use serde::Serialize;
use ts_rs::TS;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, TS)]
pub struct ReactionKindCountView {
    #[ts(type = "'applause' | 'insightful' | 'question' | 'fire' | 'heart'")]
    pub reaction_kind: String,
    #[ts(type = "number")]
    pub count: i64,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct RecentReactionItemView {
    pub id: Uuid,
    #[ts(type = "'applause' | 'insightful' | 'question' | 'fire' | 'heart'")]
    pub reaction_kind: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct EventReactionsSummaryView {
    #[ts(type = "number")]
    pub window_seconds: i64,
    #[ts(type = "number")]
    pub total_count: i64,
    pub counts: Vec<ReactionKindCountView>,
    pub recent: Vec<RecentReactionItemView>,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct EventPresenceSummaryView {
    #[ts(type = "number")]
    pub ttl_seconds: i64,
    #[ts(type = "number")]
    pub active_count: i64,
    #[ts(type = "number")]
    pub typing_count: i64,
    #[ts(type = "number")]
    pub event_surface_count: i64,
    #[ts(type = "number")]
    pub qa_surface_count: i64,
    #[ts(type = "number")]
    pub program_surface_count: i64,
}
