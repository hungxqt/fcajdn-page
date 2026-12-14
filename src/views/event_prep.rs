//! Organizer Event Prep Checklist (`P3-F04`) request/response contracts & `ts-rs` bindings.

use chrono::{DateTime, FixedOffset};
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;
use validator::Validate;

use crate::{
    extractors::valid_json::{
        double_option, multi_line_nonempty_double_option, multi_line_nonempty_opt, single_line,
        single_line_present,
    },
    models::{event_prep_tasks::PrepTaskStatus, event_prep_templates::PrepCategory},
};

/// Operational role label for an eligible event prep task assignee.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum PrepAssigneeRoleLabel {
    Admin,
    CoOrganizer,
    CheckInStaff,
}

/// Public organizer/staff assignee option (email intentionally omitted).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct PrepAssigneeOptionView {
    pub user_id: Uuid,
    pub display_name: String,
    pub role_label: PrepAssigneeRoleLabel,
}

/// Ordered item inside a reusable event prep checklist template.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct PrepTemplateItemView {
    pub id: Uuid,
    pub category: PrepCategory,
    pub title: String,
    pub notes: Option<String>,
    pub due_offset_days: Option<i16>,
    pub display_order: i32,
}

/// Compact template metadata row returned by `GET /api/v1/admin/prep-templates`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct PrepTemplateSummaryView {
    pub id: Uuid,
    pub slug: String,
    pub name: String,
    pub description: Option<String>,
    pub is_archived: bool,
    pub item_count: i32,
    pub updated_at: String,
}

/// Detailed prep checklist template with ordered relative-offset items.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct PrepTemplateDetailView {
    pub id: Uuid,
    pub slug: String,
    pub name: String,
    pub description: Option<String>,
    pub is_archived: bool,
    pub items: Vec<PrepTemplateItemView>,
    pub created_at: String,
    pub updated_at: String,
}

/// Envelope returned by `GET /api/v1/admin/prep-templates`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct PrepTemplateListResponse {
    pub templates: Vec<PrepTemplateSummaryView>,
}

/// Single event operational prep checklist task.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct PrepTaskView {
    pub id: Uuid,
    pub category: PrepCategory,
    pub title: String,
    pub notes: Option<String>,
    pub status: PrepTaskStatus,
    pub assignee: Option<PrepAssigneeOptionView>,
    pub due_at: Option<String>,
    pub is_overdue: bool,
    pub display_order: i32,
    pub completed_at: Option<String>,
    pub completed_by_name: Option<String>,
    pub updated_at: String,
}

/// Completion and overdue metrics across an event's prep checklist.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct PrepChecklistSummaryView {
    pub total_tasks: i32,
    pub actionable_tasks: i32,
    pub todo_count: i32,
    pub in_progress_count: i32,
    pub done_count: i32,
    pub skipped_count: i32,
    pub overdue_count: i32,
    pub completion_pct: i32,
    pub applied_template_ids: Vec<Uuid>,
}

/// Full organizer prep checklist payload for an event (`GET .../prep-tasks`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct EventPrepChecklistResponse {
    pub event_id: Uuid,
    pub summary: PrepChecklistSummaryView,
    pub tasks: Vec<PrepTaskView>,
    pub eligible_assignees: Vec<PrepAssigneeOptionView>,
}

/// Single template item input used in `POST` / `PUT /api/v1/admin/prep-templates`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Validate, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct PrepTemplateItemInput {
    pub category: PrepCategory,
    #[serde(deserialize_with = "single_line")]
    pub title: String,
    #[ts(optional, type = "string | null")]
    #[serde(default, deserialize_with = "multi_line_nonempty_opt")]
    pub notes: Option<String>,
    #[ts(optional, type = "number | null")]
    #[serde(default)]
    pub due_offset_days: Option<i16>,
    #[ts(optional, type = "number | null")]
    #[serde(default)]
    pub display_order: Option<i32>,
}

/// Request payload for `POST /api/v1/admin/prep-templates`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Validate, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct CreatePrepTemplateRequest {
    #[serde(deserialize_with = "single_line")]
    pub name: String,
    #[ts(optional, type = "string | null")]
    #[serde(default, deserialize_with = "multi_line_nonempty_opt")]
    pub description: Option<String>,
    pub items: Vec<PrepTemplateItemInput>,
}

/// Request payload for `PUT /api/v1/admin/prep-templates/{template_id}`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Validate, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct UpdatePrepTemplateRequest {
    #[serde(deserialize_with = "single_line")]
    pub name: String,
    #[ts(optional, type = "string | null")]
    #[serde(default, deserialize_with = "multi_line_nonempty_opt")]
    pub description: Option<String>,
    pub items: Vec<PrepTemplateItemInput>,
}

/// Request payload for `PATCH /api/v1/admin/prep-templates/{template_id}/archive`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Validate, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct ArchivePrepTemplateRequest {
    pub is_archived: bool,
}

/// Request payload for `POST /api/v1/admin/events/{event_id}/prep-tasks/apply-template`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Validate, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct ApplyPrepTemplateRequest {
    pub template_id: Uuid,
    #[ts(optional)]
    #[serde(default)]
    pub allow_duplicate: Option<bool>,
}

/// Request payload for `POST /api/v1/admin/events/{event_id}/prep-tasks`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Validate, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct CreatePrepTaskRequest {
    pub category: PrepCategory,
    #[serde(deserialize_with = "single_line")]
    pub title: String,
    #[ts(optional, type = "string | null")]
    #[serde(default, deserialize_with = "multi_line_nonempty_opt")]
    pub notes: Option<String>,
    #[ts(optional, type = "string | null")]
    #[serde(default)]
    pub assignee_user_id: Option<Uuid>,
    #[ts(optional, type = "string | null")]
    #[serde(default)]
    pub due_at: Option<DateTime<FixedOffset>>,
    #[ts(optional, type = "number | null")]
    #[serde(default)]
    pub display_order: Option<i32>,
}

/// Request payload for `PATCH /api/v1/admin/events/{event_id}/prep-tasks/{task_id}`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Validate, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct UpdatePrepTaskRequest {
    #[ts(optional)]
    #[serde(default)]
    pub category: Option<PrepCategory>,
    #[ts(optional)]
    #[serde(default, deserialize_with = "single_line_present")]
    pub title: Option<String>,
    #[ts(optional, type = "string | null")]
    #[serde(default, deserialize_with = "multi_line_nonempty_double_option")]
    pub notes: Option<Option<String>>,
    #[ts(optional)]
    #[serde(default)]
    pub status: Option<PrepTaskStatus>,
    #[ts(optional, type = "string | null")]
    #[serde(default, deserialize_with = "double_option")]
    pub assignee_user_id: Option<Option<Uuid>>,
    #[ts(optional, type = "string | null")]
    #[serde(default, deserialize_with = "double_option")]
    pub due_at: Option<Option<DateTime<FixedOffset>>>,
    #[ts(optional)]
    #[serde(default)]
    pub display_order: Option<i32>,
}

/// Request payload for `PUT /api/v1/admin/events/{event_id}/prep-tasks/order`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Validate, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct ReorderPrepTasksRequest {
    pub task_ids: Vec<Uuid>,
}
