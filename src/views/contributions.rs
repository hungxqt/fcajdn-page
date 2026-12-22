//! Contribution views (ADR-056).
//!
//! The `AdminContribution*` and `AdminFeatureSwitch*` views (design 4.7, 4.15) are
//! capability-gated: they carry internal reasons, actors, operations and evidence, and never
//! appear on public endpoints. The public views at the end of the file (design 4.10) carry only
//! public fields of publicly eligible members, or of the owner.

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

// ---------------------------------------------------------------------------------------------
// Public views (design 4.10). No internal reason, evidence, operation, actor, email or system
// reason: `tests/ts_bindings.rs` asserts it.
// ---------------------------------------------------------------------------------------------

/// A member as the public leaderboard and contribution pages show them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ContributionMemberRefView {
    pub id: Uuid,
    pub name: String,
    pub avatar_url: Option<String>,
}

/// One active rule (`GET /api/v1/community/contributions/config`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ContributionRuleSummaryView {
    pub kind: String,
    pub label: String,
    pub points: Option<i32>,
    pub automatic: bool,
}

/// `GET /api/v1/community/contributions/config`. Never 404: with the switch off it answers
/// `{ leaderboard_enabled: false, earliest_period: null, rules: [] }`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ContributionsConfigView {
    pub leaderboard_enabled: bool,
    /// Business month (`YYYY-MM`, `Asia/Ho_Chi_Minh`) of the oldest ledger row.
    pub earliest_period: Option<String>,
    pub rules: Vec<ContributionRuleSummaryView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct LeaderboardPeriodView {
    /// `all`, `year` or `month`.
    pub kind: String,
    pub year: Option<i32>,
    pub month: Option<u32>,
    pub label: String,
}

/// One ranked member (podium or list).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct LeaderboardEntryView {
    #[ts(type = "number")]
    pub rank: i64,
    pub member: ContributionMemberRefView,
    #[ts(type = "number")]
    pub total_points: i64,
    #[ts(type = "number")]
    pub events_contributed: i64,
    pub is_viewer: bool,
}

/// First and last rank of the list page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct LeaderboardRangeView {
    #[ts(type = "number")]
    pub first: i64,
    #[ts(type = "number")]
    pub last: i64,
}

/// My Ranking (signed-in viewers only).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct LeaderboardViewerView {
    pub eligible: bool,
    /// `profile_private`, `not_opted_in` or `no_points` when not eligible.
    pub reason: Option<String>,
    #[ts(type = "number | null")]
    pub rank: Option<i64>,
    #[ts(type = "number")]
    pub total_points: i64,
    #[ts(type = "number")]
    pub events_contributed: i64,
    pub contributions_url: String,
}

/// `GET /api/v1/community/leaderboard`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct LeaderboardView {
    pub period: LeaderboardPeriodView,
    #[ts(type = "number")]
    pub revision: i64,
    #[ts(type = "number")]
    pub latest_revision: i64,
    pub snapshot_expired: bool,
    pub updated_at: Option<String>,
    pub podium: Vec<LeaderboardEntryView>,
    /// Ranks 4 and up; `meta` counts them.
    pub items: Vec<LeaderboardEntryView>,
    pub meta: crate::views::common::PageMeta,
    /// Every ranked member, podium included.
    #[ts(type = "number")]
    pub ranked_members: i64,
    pub list_range: Option<LeaderboardRangeView>,
    pub viewer: Option<LeaderboardViewerView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ContributionBadgeView {
    pub name: String,
    pub icon_key: String,
}

/// One kind of the breakdown. `share_percent` is over active positive points.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ContributionBreakdownItemView {
    pub kind: String,
    pub label: String,
    #[ts(type = "number")]
    pub points: i64,
    #[ts(type = "number")]
    pub entries: i64,
    pub share_percent: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ContributionAdjustmentsView {
    #[ts(type = "number")]
    pub points: i64,
    #[ts(type = "number")]
    pub entries: i64,
}

/// One business month of the trend (signed points).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ContributionTrendPointView {
    pub month: String,
    #[ts(type = "number")]
    pub points: i64,
    #[ts(type = "number")]
    pub events: i64,
}

/// `GET /api/v1/members/{member_id}/contributions`. Always the current revision (no `as_of`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ContributionSummaryView {
    pub member: ContributionMemberRefView,
    pub is_owner: bool,
    pub publicly_listed: bool,
    #[ts(type = "number")]
    pub revision: i64,
    pub updated_at: Option<String>,
    #[ts(type = "number")]
    pub total_points: i64,
    #[ts(type = "number | null")]
    pub all_time_rank: Option<i64>,
    #[ts(type = "number | null")]
    pub ranked_members: Option<i64>,
    #[ts(type = "number | null")]
    pub honor_rank: Option<i64>,
    #[ts(type = "number")]
    pub events_contributed: i64,
    pub latest_badge: Option<ContributionBadgeView>,
    pub breakdown: Vec<ContributionBreakdownItemView>,
    pub adjustments: ContributionAdjustmentsView,
    pub trend: Vec<ContributionTrendPointView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ContributionHistoryEventView {
    /// Null when the event was deleted or is a draft.
    pub id: Option<Uuid>,
    pub title: String,
    pub linkable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ContributionHistoryTopicView {
    pub id: Uuid,
    pub title: String,
}

/// One history row. Public viewers get `counted` rows only, always with
/// `replaces_earlier_entry: false`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ContributionHistoryItemView {
    pub id: Uuid,
    pub contributed_on: String,
    pub kind: String,
    pub label: String,
    pub points: i32,
    /// `counted`, `reversed` or `replaced`.
    pub status: String,
    pub reversed_on: Option<String>,
    pub replaces_earlier_entry: bool,
    pub description: Option<String>,
    pub event: Option<ContributionHistoryEventView>,
    pub topic: Option<ContributionHistoryTopicView>,
}

/// `GET /api/v1/members/{member_id}/contributions/history`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ContributionHistoryView {
    pub items: Vec<ContributionHistoryItemView>,
    pub meta: crate::views::common::PageMeta,
}
