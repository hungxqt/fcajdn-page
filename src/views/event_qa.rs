//! Live event & session Q&A DTOs (`Finding 32`).

use serde::Serialize;
use ts_rs::TS;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, TS)]
pub struct QuestionAuthorView {
    pub id: Option<Uuid>,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct QuestionSessionBriefView {
    pub id: Uuid,
    pub title: String,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct EventQuestionView {
    pub id: Uuid,
    pub event_id: Uuid,
    pub session: Option<QuestionSessionBriefView>,
    pub body: String,
    pub is_anonymous: bool,
    #[ts(type = "'pending_moderation' | 'open' | 'answered' | 'hidden'")]
    pub status: String,
    pub is_pinned: bool,
    pub upvote_count: i32,
    pub viewer_has_upvoted: bool,
    pub is_author: bool,
    pub author: QuestionAuthorView,
    pub answered_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Serialize, TS)]
pub struct EventQuestionListResponse {
    pub data: Vec<EventQuestionView>,
    pub qa_enabled: bool,
    pub qa_require_check_in: bool,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct QuestionUpvoteResponseView {
    pub id: Uuid,
    pub upvote_count: i32,
    pub viewer_has_upvoted: bool,
}
