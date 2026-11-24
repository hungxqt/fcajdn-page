//! Custom per-event registration intake question and answer views (`Finding 29`,
//! `API-132`, `API-133`, `API-15`, `API-17..25`, `API-36`, `API-39..41`, `API-50..53`,
//! `API-65..69`). Ids are `pid` UUIDs, timestamps RFC 3339 UTC.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;
use uuid::Uuid;

use crate::{models::_entities::event_intake_questions, views::common::rfc3339};

pub const MAX_ACTIVE_INTAKE_QUESTIONS: usize = 10;

/// Public & active registration form question definition exposed inside `EventView` (`API-15`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct IntakeQuestionView {
    pub id: Uuid,
    pub label: String,
    pub help_text: Option<String>,
    #[ts(type = "'short_text' | 'single_select' | 'multi_select' | 'boolean'")]
    pub field_type: String,
    pub options: Vec<String>,
    pub is_required: bool,
    pub display_order: i16,
}

impl From<&event_intake_questions::Model> for IntakeQuestionView {
    fn from(q: &event_intake_questions::Model) -> Self {
        Self {
            id: q.pid,
            label: q.label.clone(),
            help_text: q.help_text.clone(),
            field_type: q.field_type.clone(),
            options: q.options.clone(),
            is_required: q.is_required,
            display_order: q.display_order,
        }
    }
}

/// Admin & `co_organizer` question builder view (`API-132`, `API-133`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct AdminIntakeQuestionView {
    pub id: Uuid,
    pub label: String,
    pub help_text: Option<String>,
    #[ts(type = "'short_text' | 'single_select' | 'multi_select' | 'boolean'")]
    pub field_type: String,
    pub options: Vec<String>,
    pub is_required: bool,
    pub display_order: i16,
    #[ts(type = "'active' | 'archived'")]
    pub status: String,
    #[ts(type = "number")]
    pub answer_count: i64,
    pub can_change_type: bool,
    pub created_at: String,
    pub updated_at: String,
}

impl AdminIntakeQuestionView {
    #[must_use]
    pub fn from_model(
        q: &event_intake_questions::Model,
        answer_count: i64,
        can_change_type: bool,
    ) -> Self {
        Self {
            id: q.pid,
            label: q.label.clone(),
            help_text: q.help_text.clone(),
            field_type: q.field_type.clone(),
            options: q.options.clone(),
            is_required: q.is_required,
            display_order: q.display_order,
            status: q.status.clone(),
            answer_count,
            can_change_type,
            created_at: rfc3339(q.created_at),
            updated_at: rfc3339(q.updated_at),
        }
    }
}

/// Response body of `GET` / `PUT /api/v1/admin/events/{event_id}/intake-questions` (`API-132`, `API-133`).
#[derive(Debug, Serialize, TS)]
pub struct AdminIntakeQuestionsResponse {
    pub event_id: Uuid,
    #[ts(type = "number")]
    pub max_active_questions: usize,
    pub active: Vec<AdminIntakeQuestionView>,
    pub archived: Vec<AdminIntakeQuestionView>,
}

/// Owner & admin view of one submitted answer (`Application.answers` / `AttendeeFallbackView.answers`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ApplicationAnswerView {
    pub question_id: Uuid,
    pub label: String,
    #[ts(type = "'short_text' | 'single_select' | 'multi_select' | 'boolean'")]
    pub field_type: String,
    pub is_required: bool,
    #[ts(type = "'active' | 'archived'")]
    pub status: String,
    #[ts(type = "string | string[] | boolean")]
    pub value: Value,
}
