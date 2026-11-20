//! Targeted extra-slot allocation views (`API-86`, `API-87`, `API-88`, design `8.24.4`).
//! Ids are `pid` UUIDs, times are RFC 3339 UTC with a `Z` suffix, absent values are `null`.

use serde::Serialize;
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    services::waitlist::{ExtraSlotAllocationRecord, GrantExtraSlotsOutcome},
    views::{common::rfc3339, events::AdminEventCapacityView, speaker_submissions::ReviewerView},
};

#[derive(Debug, Serialize, TS)]
pub struct ExtraSlotBeneficiaryView {
    pub id: Uuid,
    pub name: String,
    pub email: String,
    #[ts(type = "'active' | 'suspended' | 'deactivated'")]
    pub status: String,
}

#[derive(Debug, Serialize, TS)]
pub struct ExtraSlotAllocationView {
    pub id: Uuid,
    pub event_id: Uuid,
    pub registration_id: Uuid,
    pub beneficiary: ExtraSlotBeneficiaryView,
    #[ts(type = "'waitlisted' | 'pending' | 'registered' | 'rejected' | 'cancelled'")]
    pub participation_status: String,
    #[ts(
        type = "'allocated' | 'consumed' | 'revoked' | 'released_withdrawn' | 'released_rejected' | 'released_cancelled' | 'voided_event_cancelled' | 'expired'"
    )]
    pub status: String,
    #[ts(
        type = "'allocated' | 'consumed' | 'revoked' | 'released_withdrawn' | 'released_rejected' | 'released_cancelled' | 'voided_event_cancelled' | 'expired'"
    )]
    pub effective_status: String,
    pub granted_by: ReviewerView,
    pub grant_reason: String,
    pub fifo_override: bool,
    pub fifo_override_reason: Option<String>,
    #[ts(type = "number | null")]
    pub original_fifo_position: Option<i64>,
    pub revoked_by: Option<ReviewerView>,
    pub revoked_reason: Option<String>,
    pub created_at: String,
    pub consumed_at: Option<String>,
    pub released_at: Option<String>,
}

impl ExtraSlotAllocationView {
    #[must_use]
    pub fn from_record(r: &ExtraSlotAllocationRecord) -> Self {
        Self {
            id: r.allocation.pid,
            event_id: r.event_pid,
            registration_id: r.registration_pid,
            beneficiary: ExtraSlotBeneficiaryView {
                id: r.beneficiary.pid,
                name: r.beneficiary.name.clone(),
                email: r.beneficiary.email.clone(),
                status: r.beneficiary.status.clone(),
            },
            participation_status: r.participation_status.clone(),
            status: r.allocation.status.clone(),
            effective_status: r.effective_status.to_string(),
            granted_by: ReviewerView {
                id: r.granted_by.pid,
                name: r.granted_by.name.clone(),
            },
            grant_reason: r.allocation.grant_reason.clone(),
            fifo_override: r.allocation.fifo_override,
            fifo_override_reason: r.allocation.fifo_override_reason.clone(),
            original_fifo_position: r.allocation.original_fifo_position,
            revoked_by: r.revoked_by.as_ref().map(|u| ReviewerView {
                id: u.pid,
                name: u.name.clone(),
            }),
            revoked_reason: r.allocation.revoked_reason.clone(),
            created_at: rfc3339(r.allocation.created_at),
            consumed_at: r.allocation.consumed_at.map(rfc3339),
            released_at: r.allocation.released_at.map(rfc3339),
        }
    }
}

#[derive(Debug, Serialize, TS)]
pub struct GrantExtraSlotsResponseView {
    pub event_id: Uuid,
    #[ts(type = "number")]
    pub granted_count: usize,
    #[ts(type = "number")]
    pub promoted_from_waitlist_count: usize,
    pub auto_promoted_general_count: i32,
    pub allocations: Vec<ExtraSlotAllocationView>,
    pub capacity: AdminEventCapacityView,
}

impl GrantExtraSlotsResponseView {
    #[must_use]
    pub fn from_outcome(outcome: &GrantExtraSlotsOutcome) -> Self {
        Self {
            event_id: outcome.event_pid,
            granted_count: outcome.granted_count,
            promoted_from_waitlist_count: outcome.promoted_from_waitlist_count,
            auto_promoted_general_count: outcome.auto_promoted_general_count,
            allocations: outcome
                .allocations
                .iter()
                .map(ExtraSlotAllocationView::from_record)
                .collect(),
            capacity: AdminEventCapacityView::from_breakdown(&outcome.capacity),
        }
    }
}
