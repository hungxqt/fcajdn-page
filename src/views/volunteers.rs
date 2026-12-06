//! Volunteer Management (`P4-F04`) request/response DTOs & `ts-rs` contracts.
//!
//! Strictly avoids exposing volunteer email addresses, internal numeric PKs, or reviewer identities.

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;
use validator::Validate;

use crate::{
    extractors::valid_json::{multi_line_opt, single_line, single_line_opt},
    models::{
        event_volunteer_assignments::{
            VolunteerAssignmentStatus, VolunteerCompletionOutcome, VolunteerReviewDecision,
        },
        event_volunteer_roles::VolunteerRoleStatus,
    },
    services::volunteers::{
        HydratedVolunteerAssignment, PublicVolunteerRolesResult, VolunteerRoleWithMetrics,
    },
    views::common::rfc3339,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct VolunteerRoleView {
    pub id: Uuid,
    pub event_id: Uuid,
    pub title: String,
    pub description: String,
    pub capacity: i32,
    pub approved_count: i32,
    pub remaining_slots: i32,
    pub status: VolunteerRoleStatus,
    pub display_order: i32,
    pub created_at: String,
    pub updated_at: String,
}

impl VolunteerRoleView {
    #[must_use]
    pub fn from_model(event_pid: Uuid, role: &crate::models::event_volunteer_roles::Model) -> Self {
        Self {
            id: role.pid,
            event_id: event_pid,
            title: role.title.clone(),
            description: role.description.clone(),
            capacity: role.capacity,
            approved_count: role.approved_count,
            remaining_slots: role.remaining_slots(),
            status: role.status_enum(),
            display_order: role.display_order,
            created_at: rfc3339(role.created_at),
            updated_at: rfc3339(role.updated_at),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AdminVolunteerRoleView {
    pub id: Uuid,
    pub event_id: Uuid,
    pub title: String,
    pub description: String,
    pub capacity: i32,
    pub approved_count: i32,
    pub remaining_slots: i32,
    #[ts(type = "number")]
    pub pending_count: i64,
    #[ts(type = "number")]
    pub completed_count: i64,
    pub status: VolunteerRoleStatus,
    pub display_order: i32,
    pub created_at: String,
    pub updated_at: String,
}

impl AdminVolunteerRoleView {
    #[must_use]
    pub fn from_metrics(event_pid: Uuid, item: &VolunteerRoleWithMetrics) -> Self {
        Self {
            id: item.role.pid,
            event_id: event_pid,
            title: item.role.title.clone(),
            description: item.role.description.clone(),
            capacity: item.role.capacity,
            approved_count: item.role.approved_count,
            remaining_slots: item.role.remaining_slots(),
            pending_count: item.pending_count,
            completed_count: item.completed_count,
            status: item.role.status_enum(),
            display_order: item.role.display_order,
            created_at: rfc3339(item.role.created_at),
            updated_at: rfc3339(item.role.updated_at),
        }
    }
}

/// Organizer-visible volunteer brief (intentionally omits `email` and numeric DB ID).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct VolunteerApplicantBriefView {
    pub id: Uuid,
    pub name: String,
    pub avatar_url: Option<String>,
    pub job_title: Option<String>,
    pub company_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct VolunteerAssignmentEventBriefView {
    pub id: Uuid,
    pub title: String,
    #[ts(type = "'draft' | 'published' | 'cancelled' | 'completed'")]
    pub status: String,
    pub starts_at: String,
    pub ends_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct VolunteerAssignmentView {
    pub id: Uuid,
    pub event_id: Uuid,
    pub role_id: Uuid,
    pub role_title: String,
    pub status: VolunteerAssignmentStatus,
    pub motivation: String,
    pub briefing_note: Option<String>,
    pub reviewed_at: Option<String>,
    pub confirmed_at: Option<String>,
    pub withdrawn_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl VolunteerAssignmentView {
    pub fn try_from_hydrated(
        h: &HydratedVolunteerAssignment,
    ) -> Result<Self, crate::errors::AppError> {
        Ok(Self {
            id: h.assignment.pid,
            event_id: h.event_pid,
            role_id: h.role_pid,
            role_title: h.role_title.clone(),
            status: h.assignment.status_enum()?,
            motivation: h.assignment.motivation.clone(),
            briefing_note: h.assignment.briefing_note.clone(),
            reviewed_at: h.assignment.reviewed_at.map(rfc3339),
            confirmed_at: h.assignment.confirmed_at.map(rfc3339),
            withdrawn_at: h.assignment.withdrawn_at.map(rfc3339),
            created_at: rfc3339(h.assignment.created_at),
            updated_at: rfc3339(h.assignment.updated_at),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct MyVolunteerAssignmentView {
    pub id: Uuid,
    pub event: VolunteerAssignmentEventBriefView,
    pub role_id: Uuid,
    pub role_title: String,
    pub status: VolunteerAssignmentStatus,
    pub motivation: String,
    pub briefing_note: Option<String>,
    pub reviewed_at: Option<String>,
    pub confirmed_at: Option<String>,
    pub withdrawn_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl MyVolunteerAssignmentView {
    pub fn try_from_hydrated(
        h: &HydratedVolunteerAssignment,
    ) -> Result<Self, crate::errors::AppError> {
        Ok(Self {
            id: h.assignment.pid,
            event: VolunteerAssignmentEventBriefView {
                id: h.event_pid,
                title: h.event_title.clone(),
                status: h.event_status.clone(),
                starts_at: rfc3339(h.event_starts_at),
                ends_at: rfc3339(h.event_ends_at),
            },
            role_id: h.role_pid,
            role_title: h.role_title.clone(),
            status: h.assignment.status_enum()?,
            motivation: h.assignment.motivation.clone(),
            briefing_note: h.assignment.briefing_note.clone(),
            reviewed_at: h.assignment.reviewed_at.map(rfc3339),
            confirmed_at: h.assignment.confirmed_at.map(rfc3339),
            withdrawn_at: h.assignment.withdrawn_at.map(rfc3339),
            created_at: rfc3339(h.assignment.created_at),
            updated_at: rfc3339(h.assignment.updated_at),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AdminVolunteerAssignmentView {
    pub id: Uuid,
    pub event_id: Uuid,
    pub role_id: Uuid,
    pub role_title: String,
    pub applicant: VolunteerApplicantBriefView,
    pub status: VolunteerAssignmentStatus,
    pub motivation: String,
    pub briefing_note: Option<String>,
    pub reviewed_at: Option<String>,
    pub confirmed_at: Option<String>,
    pub withdrawn_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl AdminVolunteerAssignmentView {
    pub fn try_from_hydrated(
        h: &HydratedVolunteerAssignment,
    ) -> Result<Self, crate::errors::AppError> {
        Ok(Self {
            id: h.assignment.pid,
            event_id: h.event_pid,
            role_id: h.role_pid,
            role_title: h.role_title.clone(),
            applicant: VolunteerApplicantBriefView {
                id: h.applicant_pid,
                name: h.applicant_name.clone(),
                avatar_url: h.applicant_avatar_url.clone(),
                job_title: h.applicant_job_title.clone(),
                company_name: h.applicant_company_name.clone(),
            },
            status: h.assignment.status_enum()?,
            motivation: h.assignment.motivation.clone(),
            briefing_note: h.assignment.briefing_note.clone(),
            reviewed_at: h.assignment.reviewed_at.map(rfc3339),
            confirmed_at: h.assignment.confirmed_at.map(rfc3339),
            withdrawn_at: h.assignment.withdrawn_at.map(rfc3339),
            created_at: rfc3339(h.assignment.created_at),
            updated_at: rfc3339(h.assignment.updated_at),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PublicVolunteerRolesResponse {
    pub roles: Vec<VolunteerRoleView>,
    pub my_assignment: Option<VolunteerAssignmentView>,
}

impl PublicVolunteerRolesResponse {
    pub fn try_from_result(
        event_pid: Uuid,
        result: PublicVolunteerRolesResult,
    ) -> Result<Self, crate::errors::AppError> {
        let my_assignment = result
            .my_assignment
            .as_ref()
            .map(VolunteerAssignmentView::try_from_hydrated)
            .transpose()?;
        let roles = result
            .roles
            .iter()
            .map(|r| VolunteerRoleView::from_model(event_pid, r))
            .collect();
        Ok(Self {
            roles,
            my_assignment,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AdminVolunteerRolesListResponse {
    pub data: Vec<AdminVolunteerRoleView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct BatchVolunteerCompletionResponse {
    pub updated: Vec<AdminVolunteerAssignmentView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Validate, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct CreateVolunteerRoleRequest {
    #[serde(deserialize_with = "single_line")]
    pub title: String,
    #[ts(optional, type = "string")]
    #[serde(default, deserialize_with = "multi_line_opt")]
    pub description: Option<String>,
    pub capacity: i32,
    #[ts(optional)]
    #[serde(default)]
    pub display_order: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Validate, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct UpdateVolunteerRoleRequest {
    #[ts(optional)]
    #[serde(default, deserialize_with = "single_line_opt")]
    pub title: Option<String>,
    #[ts(optional)]
    #[serde(default, deserialize_with = "multi_line_opt")]
    pub description: Option<String>,
    #[ts(optional)]
    #[serde(default)]
    pub capacity: Option<i32>,
    #[ts(optional)]
    #[serde(default)]
    pub status: Option<VolunteerRoleStatus>,
    #[ts(optional)]
    #[serde(default)]
    pub display_order: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Validate, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct ApplyVolunteerRequest {
    pub role_id: Uuid,
    #[ts(optional, type = "string | null")]
    #[serde(default, deserialize_with = "multi_line_opt")]
    pub motivation: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Validate, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct ReviewVolunteerAssignmentRequest {
    pub decision: VolunteerReviewDecision,
    #[ts(optional, type = "string | null")]
    #[serde(default, deserialize_with = "multi_line_opt")]
    pub briefing_note: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Validate, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct CompleteVolunteerAssignmentRequest {
    #[ts(optional)]
    #[serde(default)]
    pub outcome: Option<VolunteerCompletionOutcome>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Validate, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct BatchCompleteVolunteerAssignmentsRequest {
    pub assignment_ids: Vec<Uuid>,
    #[ts(optional)]
    #[serde(default)]
    pub outcome: Option<VolunteerCompletionOutcome>,
}
