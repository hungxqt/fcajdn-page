//! Views and request/response DTOs for Pre-Event Lab / Setup Checklists (`P2-F03`).
//! Identifiers are `pid` UUIDs, timestamps are RFC 3339 UTC.

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;
use validator::Validate;

use crate::{
    models::{
        _entities::{
            event_lab_checklist_items, lab_checklist_template_items, lab_checklist_templates,
        },
        lab_checklists::AdminLabReadinessMetrics,
    },
    views::common::rfc3339,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum LabChecklistCategoryDto {
    AwsAccount,
    CliTools,
    Repository,
    Documentation,
    HardwareNetwork,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct LabChecklistItemInput {
    #[serde(default)]
    pub id: Option<Uuid>,
    #[serde(deserialize_with = "crate::extractors::valid_json::single_line")]
    pub title: String,
    #[serde(
        default,
        deserialize_with = "crate::extractors::valid_json::multi_line_nonempty_opt"
    )]
    pub description: Option<String>,
    #[serde(deserialize_with = "crate::extractors::valid_json::single_line")]
    #[ts(type = "LabChecklistCategoryDto")]
    pub category: String,
    #[serde(
        default,
        deserialize_with = "crate::extractors::valid_json::single_line_nonempty_opt"
    )]
    pub resource_url: Option<String>,
    #[serde(
        default,
        deserialize_with = "crate::extractors::valid_json::single_line_nonempty_opt"
    )]
    pub resource_label: Option<String>,
    #[serde(default)]
    pub estimated_minutes: Option<i16>,
    #[serde(default = "default_true")]
    pub is_required: bool,
}

const fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Validate, TS)]
#[serde(deny_unknown_fields)]
pub struct ReplaceEventLabChecklistRequest {
    pub items: Vec<LabChecklistItemInput>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ApplyLabTemplateMode {
    Append,
    Replace,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Validate, TS)]
#[serde(deny_unknown_fields)]
pub struct ApplyLabChecklistTemplateRequest {
    pub template_id: Uuid,
    pub mode: ApplyLabTemplateMode,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Validate, TS)]
#[serde(deny_unknown_fields)]
pub struct ToggleLabChecklistProgressRequest {
    pub completed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Validate, TS)]
#[serde(deny_unknown_fields)]
pub struct CreateLabChecklistTemplateRequest {
    #[serde(deserialize_with = "crate::extractors::valid_json::single_line")]
    pub name: String,
    #[serde(
        default,
        deserialize_with = "crate::extractors::valid_json::multi_line_nonempty_opt"
    )]
    pub description: Option<String>,
    #[serde(default)]
    pub clone_from_event_id: Option<Uuid>,
    #[serde(default)]
    pub items: Option<Vec<LabChecklistItemInput>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Validate, TS)]
#[serde(deny_unknown_fields)]
pub struct UpdateLabChecklistTemplateRequest {
    #[serde(deserialize_with = "crate::extractors::valid_json::single_line")]
    pub name: String,
    #[serde(
        default,
        deserialize_with = "crate::extractors::valid_json::multi_line_nonempty_opt"
    )]
    pub description: Option<String>,
    pub items: Vec<LabChecklistItemInput>,
}

/// Public or participant-hydrated active event checklist item (`GET /api/v1/events/{id}/lab-checklist`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct EventLabChecklistItemView {
    pub id: Uuid,
    pub title: String,
    pub description: Option<String>,
    #[ts(type = "LabChecklistCategoryDto")]
    pub category: String,
    pub resource_url: Option<String>,
    pub resource_label: Option<String>,
    pub estimated_minutes: Option<i16>,
    pub is_required: bool,
    pub display_order: i16,
    pub completed: Option<bool>,
    pub completed_at: Option<String>,
}

/// Event lab checklist response for public visitors and confirmed participants.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct EventLabChecklistView {
    pub event_id: Uuid,
    pub can_track_progress: bool,
    pub total_items: i32,
    pub required_items: i32,
    pub total_estimated_minutes: i32,
    pub my_completed_items: Option<i32>,
    pub my_completed_required_items: Option<i32>,
    pub my_ready: Option<bool>,
    pub items: Vec<EventLabChecklistItemView>,
}

/// Organizer per-item readiness metrics alongside editable item fields.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
pub struct AdminLabChecklistItemStatView {
    pub id: Uuid,
    pub source_template_id: Option<Uuid>,
    pub title: String,
    pub description: Option<String>,
    #[ts(type = "LabChecklistCategoryDto")]
    pub category: String,
    pub resource_url: Option<String>,
    pub resource_label: Option<String>,
    pub estimated_minutes: Option<i16>,
    pub is_required: bool,
    pub display_order: i16,
    #[ts(type = "number")]
    pub completed_count: i64,
    pub completed_pct: f64,
}

/// Aggregate-only organizer lab readiness metrics for confirmed attendees (`AdminEventLabChecklistView`).
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
pub struct AdminEventLabReadinessView {
    #[ts(type = "number")]
    pub confirmed_attendee_count: i64,
    #[ts(type = "number")]
    pub fully_ready_count: i64,
    pub fully_ready_pct: f64,
    #[ts(type = "number")]
    pub started_count: i64,
    #[ts(type = "number")]
    pub not_started_count: i64,
    pub items: Vec<AdminLabChecklistItemStatView>,
}

impl AdminEventLabReadinessView {
    #[must_use]
    pub fn from_metrics(
        metrics: AdminLabReadinessMetrics,
        items: Vec<AdminLabChecklistItemStatView>,
    ) -> Self {
        Self {
            confirmed_attendee_count: metrics.confirmed_attendee_count,
            fully_ready_count: metrics.fully_ready_count,
            fully_ready_pct: metrics.fully_ready_pct,
            started_count: metrics.started_count,
            not_started_count: metrics.not_started_count,
            items,
        }
    }
}

/// Organizer management payload combining active event checklist summary and readiness stats.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
pub struct AdminEventLabChecklistView {
    pub event_id: Uuid,
    pub total_items: i32,
    pub required_items: i32,
    pub total_estimated_minutes: i32,
    pub readiness: AdminEventLabReadinessView,
}

impl AdminLabChecklistItemStatView {
    #[must_use]
    pub fn from_model(
        item: &event_lab_checklist_items::Model,
        source_template_pid: Option<Uuid>,
        completed_count: i64,
        completed_pct: f64,
    ) -> Self {
        Self {
            id: item.pid,
            source_template_id: source_template_pid,
            title: item.title.clone(),
            description: item.description.clone(),
            category: item.category.clone(),
            resource_url: item.resource_url.clone(),
            resource_label: item.resource_label.clone(),
            estimated_minutes: item.estimated_minutes,
            is_required: item.is_required,
            display_order: item.display_order,
            completed_count,
            completed_pct,
        }
    }
}

/// Reusable checklist template item representation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct LabChecklistTemplateItemView {
    pub id: Uuid,
    pub title: String,
    pub description: Option<String>,
    #[ts(type = "LabChecklistCategoryDto")]
    pub category: String,
    pub resource_url: Option<String>,
    pub resource_label: Option<String>,
    pub estimated_minutes: Option<i16>,
    pub is_required: bool,
    pub display_order: i16,
}

impl From<&lab_checklist_template_items::Model> for LabChecklistTemplateItemView {
    fn from(item: &lab_checklist_template_items::Model) -> Self {
        Self {
            id: item.pid,
            title: item.title.clone(),
            description: item.description.clone(),
            category: item.category.clone(),
            resource_url: item.resource_url.clone(),
            resource_label: item.resource_label.clone(),
            estimated_minutes: item.estimated_minutes,
            is_required: item.is_required,
            display_order: item.display_order,
        }
    }
}

/// Reusable organizer lab checklist template summary and ordered items.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct LabChecklistTemplateView {
    pub id: Uuid,
    pub name: String,
    pub description: Option<String>,
    #[ts(type = "'active' | 'archived'")]
    pub status: String,
    pub item_count: i32,
    pub items: Vec<LabChecklistTemplateItemView>,
    pub created_at: String,
    pub updated_at: String,
}

impl LabChecklistTemplateView {
    #[must_use]
    pub fn from_models(
        template: &lab_checklist_templates::Model,
        items: &[lab_checklist_template_items::Model],
    ) -> Self {
        Self {
            id: template.pid,
            name: template.name.clone(),
            description: template.description.clone(),
            status: template.status.clone(),
            item_count: i32::try_from(items.len()).unwrap_or(i32::MAX),
            items: items
                .iter()
                .map(LabChecklistTemplateItemView::from)
                .collect(),
            created_at: rfc3339(template.created_at),
            updated_at: rfc3339(template.updated_at),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct LabChecklistTemplateListResponse {
    pub data: Vec<LabChecklistTemplateView>,
}
