//! Admin contribution views (ADR-056, design 4.7). Capability-gated: these carry internal
//! reasons, actors, operations and evidence, and never appear on public endpoints.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;
use uuid::Uuid;

/// `GET /api/v1/admin/contributions/access`: the caller's own capabilities.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdminContributionAccessView {
    pub capabilities: Vec<String>,
    pub can_view: bool,
    pub can_manage: bool,
    pub can_configure: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdminContributionUserRefView {
    pub id: Uuid,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdminContributionEventRefView {
    pub id: Uuid,
    pub title: String,
}

/// One active capability grant (`GET /holders`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdminContributionHolderView {
    pub grant_id: Uuid,
    pub user: AdminContributionUserRefView,
    pub email: String,
    pub capability: String,
    pub grant_reason: String,
    pub granted_at: String,
}

/// One row of the member search (`GET /members`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdminContributionMemberRowView {
    pub id: Uuid,
    pub name: String,
    pub email: String,
    pub status: String,
    #[ts(type = "number")]
    pub total: i64,
    #[ts(type = "number")]
    pub entry_count: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdminContributionKindTotalView {
    pub kind: String,
    #[ts(type = "number")]
    pub points: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdminContributionMemberView {
    pub id: Uuid,
    pub name: String,
    pub email: String,
    pub status: String,
    pub public_profile_enabled: bool,
    pub leaderboard_opted_in: bool,
    pub publicly_eligible: bool,
}

/// `GET /members/{member_id}`: summary and negative flag.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdminContributionMemberSummaryView {
    pub member: AdminContributionMemberView,
    #[ts(type = "number")]
    pub total: i64,
    pub negative: bool,
    #[ts(type = "number")]
    pub entry_count: i64,
    pub breakdown: Vec<AdminContributionKindTotalView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdminContributionEvidenceView {
    pub id: Uuid,
    pub evidence_type: String,
    pub url: Option<String>,
    pub original_filename: Option<String>,
    pub content_type: Option<String>,
    #[ts(type = "number | null")]
    pub size_bytes: Option<i64>,
    pub status: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdminContributionOperationRefView {
    pub id: Uuid,
    pub operation_type: String,
}

/// One ledger row with its internal fields (`GET /members/{member_id}/entries`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdminContributionEntryView {
    pub id: Uuid,
    pub entry_type: String,
    pub kind: String,
    pub points: i32,
    pub source_type: Option<String>,
    pub source_generation: Option<i32>,
    pub event_id: Option<Uuid>,
    pub event_title: Option<String>,
    pub event_exists: bool,
    pub contributed_at: String,
    pub recorded_at: String,
    pub public_description: Option<String>,
    pub internal_reason: Option<String>,
    pub system_reason: Option<String>,
    pub origin: String,
    pub created_by: Option<AdminContributionUserRefView>,
    pub operation: Option<AdminContributionOperationRefView>,
    pub rule_id: Option<Uuid>,
    pub reverses_entry_id: Option<Uuid>,
    pub replaces_entry_id: Option<Uuid>,
    pub reversed_by_entry_id: Option<Uuid>,
    #[ts(type = "number")]
    pub revision: i64,
    pub evidence: Vec<AdminContributionEvidenceView>,
}

/// One source of a member with its evaluation (`GET /members/{member_id}/sources`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdminContributionSourceView {
    pub source_type: String,
    pub source_id: Uuid,
    pub kind: Option<String>,
    pub event_id: Option<Uuid>,
    pub event_title: Option<String>,
    pub contributed_at: Option<String>,
    pub points: Option<i32>,
    pub entitled: bool,
    /// The first failed condition (`event_not_completed`, `participation_not_approved`, ...).
    pub condition: Option<String>,
    pub active_award_id: Option<Uuid>,
    pub sticky: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdminContributionNegativeBalanceView {
    pub member: AdminContributionUserRefView,
    pub email: String,
    pub status: String,
    #[ts(type = "number")]
    pub total: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdminContributionOperationView {
    pub id: Uuid,
    pub operation_type: String,
    pub actor: AdminContributionUserRefView,
    pub member: Option<AdminContributionUserRefView>,
    pub event: Option<AdminContributionEventRefView>,
    pub internal_reason: String,
    pub created_at: String,
    #[ts(type = "number")]
    pub entry_count: i64,
    #[ts(type = "number")]
    pub evidence_count: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AdminContributionRunView {
    pub id: Uuid,
    pub mode: String,
    pub scope: String,
    pub status: String,
    pub triggered_by: String,
    #[ts(type = "Record<string, unknown>")]
    pub stats: Value,
    pub error: Option<String>,
    pub started_at: String,
    pub heartbeat_at: String,
    pub finished_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdminContributionQueueItemView {
    pub scope_type: String,
    pub hook: String,
    pub error_code: Option<String>,
    pub enqueued_at: String,
}

/// `GET /queue`: the repair queue backlog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdminContributionQueueView {
    #[ts(type = "number")]
    pub backlog: i64,
    pub oldest_enqueued_at: Option<String>,
    pub items: Vec<AdminContributionQueueItemView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdminContributionRuleView {
    pub id: Uuid,
    pub kind: String,
    pub points: Option<i32>,
    pub enabled: bool,
    pub effective_from: String,
    pub created_by: Option<AdminContributionUserRefView>,
    pub reason: String,
    pub created_at: String,
    /// The version in force now for its kind.
    pub in_force: bool,
}

/// A ledger row written by an operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdminContributionEntryRefView {
    pub id: Uuid,
    pub member_id: Uuid,
    pub entry_type: String,
    pub kind: String,
    pub points: i32,
}

/// The stored result of record, adjust, reverse, replace, credit source and rule version.
/// A replay returns it unchanged with `Idempotency-Replayed: true`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdminContributionOperationResultView {
    pub operation_id: Uuid,
    pub operation_type: String,
    pub member_id: Option<Uuid>,
    /// The operation's own rows (award, adjustment, reversal).
    pub entries: Vec<AdminContributionEntryRefView>,
    /// Presence-tier rows the re-plan added (FR-PTS-14).
    pub tier_changes: Vec<AdminContributionEntryRefView>,
    #[ts(type = "number | null")]
    pub total_after: Option<i64>,
    pub rule_id: Option<Uuid>,
    pub evidence_count: u32,
}

/// One person linked to a completed event (`GET /events/{event_id}/bulk-candidates`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdminContributionBulkCandidateView {
    pub id: Uuid,
    pub name: String,
    pub email: String,
    /// `staff`, `volunteer`, `speaker` and/or `attendee`.
    pub roles: Vec<String>,
    pub has_volunteer_award: bool,
    pub has_organizer_award: bool,
    pub account_inactive: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdminContributionBulkPreviewMemberView {
    pub id: Uuid,
    pub name: Option<String>,
    /// `will_award`, `excluded_self`, `already_awarded` or `not_found`.
    pub status: String,
    pub has_volunteer_award: bool,
    pub account_inactive: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdminContributionBulkTotalsView {
    pub will_award: u32,
    #[ts(type = "number")]
    pub points: i64,
}

/// `POST /events/{event_id}/bulk-preview` (design 4.7 bulk award contract).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdminContributionBulkPreviewView {
    pub rule_id: Option<Uuid>,
    pub points_each: i32,
    pub contributed_at: String,
    pub members: Vec<AdminContributionBulkPreviewMemberView>,
    pub totals: AdminContributionBulkTotalsView,
    pub preview_hash: String,
}

/// `POST /events/{event_id}/bulk-award`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdminContributionBulkAwardResultView {
    pub operation_id: Uuid,
    pub awarded: u32,
    #[ts(type = "number")]
    pub points: i64,
    pub entries: Vec<Uuid>,
}

/// An affected award of a re-score.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdminContributionRescoreRowView {
    pub entry_id: Uuid,
    pub member: AdminContributionUserRefView,
    pub kind: String,
    pub origin: String,
    pub event_id: Option<Uuid>,
    pub contributed_at: String,
    pub old_points: i32,
    /// `None` when the kind is disabled for the window (reversal only).
    pub new_points: Option<i32>,
}

/// A presence-tier row the re-score adds (for example attendance when talks are disabled).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdminContributionRescoreFallbackView {
    pub member: AdminContributionUserRefView,
    pub kind: String,
    pub entry_type: String,
    pub points: i32,
    pub event_id: Option<Uuid>,
}

/// `POST /rescore/preview` (design 4.7 re-score rules).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdminContributionRescorePreviewView {
    pub kind: String,
    pub effective_from: String,
    pub window_end: Option<String>,
    pub points: Option<i32>,
    pub enabled: bool,
    pub affected: Vec<AdminContributionRescoreRowView>,
    pub fallback_rows: Vec<AdminContributionRescoreFallbackView>,
    pub row_count: u32,
    #[ts(type = "number")]
    pub points_delta: i64,
    pub actor_affected: bool,
    pub preview_hash: String,
}

/// `POST /rescore`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdminContributionRescoreResultView {
    pub operation_id: Uuid,
    pub rule_id: Uuid,
    pub replaced_count: u32,
    pub award_count: u32,
    pub row_count: u32,
    #[ts(type = "number")]
    pub points_delta: i64,
}

/// `POST /api/v1/admin/contributions/evidence`: a pending upload of the caller. It is purged
/// unless an operation attaches it before `expires_at`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdminContributionEvidenceUploadView {
    pub id: Uuid,
    pub evidence_type: String,
    pub original_filename: Option<String>,
    pub content_type: String,
    #[ts(type = "number")]
    pub size_bytes: i64,
    pub sha256: String,
    pub status: String,
    pub expires_at: String,
    pub created_at: String,
}

/// The rollout state of the leaderboard switch (capability holders only).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdminFeatureSwitchRolloutView {
    pub ready: bool,
    pub missing: Vec<String>,
}

/// One runtime feature switch on `/admin/settings` (Addendum 2026-12-20 (1), design 4.15).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdminFeatureSwitchView {
    pub key: String,
    pub label: String,
    pub description: String,
    pub enabled: bool,
    pub can_edit: bool,
    pub requires_step_up: bool,
    pub rollout: Option<AdminFeatureSwitchRolloutView>,
    pub updated_at: Option<String>,
    pub updated_by: Option<AdminContributionUserRefView>,
}

/// One `policy.feature_switch_updated` audit row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdminFeatureSwitchAuditView {
    pub switch: String,
    pub old_value: bool,
    pub new_value: bool,
    pub actor: Option<AdminContributionUserRefView>,
    pub at: String,
}

/// `GET` and `PATCH /api/v1/admin/settings/feature-switches`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdminFeatureSwitchesView {
    pub switches: Vec<AdminFeatureSwitchView>,
    pub recent_audits: Vec<AdminFeatureSwitchAuditView>,
}
