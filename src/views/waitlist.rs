//! Waiting list views (design 8.21.2, 8.21.4: API-66 and API-68). Ids are `pid` UUIDs, times
//! RFC 3339 UTC, absent values are `null`. `reason` is private and only reaches Admins here.

use serde::Serialize;
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    services::waitlist::{PromoteNextOutcome, WaitlistRow},
    views::{admin::ApplicantAttendanceBriefView, common::rfc3339},
};

/// `user {id, name, email, status}` of an API-66 item.
#[derive(Debug, Serialize, TS)]
pub struct WaitlistUserView {
    pub id: Uuid,
    pub name: String,
    pub email: String,
    #[ts(type = "'active' | 'suspended' | 'deactivated'")]
    pub status: String,
}

/// An item of `GET /api/v1/admin/waitlist` (API-66, design 8.21.2, 8.24.3).
#[derive(Debug, Serialize, TS)]
pub struct WaitlistItemView {
    pub id: Uuid,
    pub event_id: Uuid,
    pub event_title: String,
    pub event_starts_at: String,
    #[ts(type = "'draft' | 'published' | 'cancelled' | 'completed'")]
    pub event_status: String,
    pub event_capacity: i32,
    pub event_registered_count: i32,
    pub event_total_registered_count: i32,
    pub seats_remaining: i32,
    #[ts(type = "number")]
    pub active_pending_count: i64,
    #[ts(type = "number")]
    pub open_general_review_slots: i64,
    pub allocated_extra_count: i32,
    #[ts(type = "number")]
    pub stalled_pending_count: i64,
    pub user: WaitlistUserView,
    pub applicant_attendance: ApplicantAttendanceBriefView,
    #[ts(type = "'waitlisted' | 'pending' | 'registered' | 'rejected' | 'cancelled'")]
    pub status: String,
    pub effective_status: String,
    pub reason: String,
    pub answers: Vec<crate::views::intake_questions::ApplicationAnswerView>,
    #[ts(type = "'direct' | 'speaker_fallback'")]
    pub source_type: String,
    pub source_speaker_submission_id: Option<Uuid>,
    pub waitlisted_at: String,
    #[ts(type = "number | null")]
    pub fifo_position: Option<i64>,
    pub is_eligible_for_auto_promote: bool,
    pub can_promote_fifo: bool,
    pub can_promote_with_override: bool,
}

impl WaitlistItemView {
    #[must_use]
    pub fn from_row(row: &WaitlistRow) -> Self {
        let application = row.application.as_ref();
        Self {
            id: row.participation.pid,
            event_id: row.event.pid,
            event_title: row.event.title.clone(),
            event_starts_at: rfc3339(row.event.starts_at),
            event_status: row.event.status.clone(),
            event_capacity: row.event.capacity,
            event_registered_count: row.event.general_registered_count,
            event_total_registered_count: row.event.registered_count,
            seats_remaining: row.seats_remaining,
            active_pending_count: row.active_pending_count,
            open_general_review_slots: row.open_general_review_slots,
            allocated_extra_count: row.allocated_extra_count,
            stalled_pending_count: row.stalled_pending_count,
            user: WaitlistUserView {
                id: row.applicant.pid,
                name: row.applicant.name.clone(),
                email: row.applicant.email.clone(),
                status: row.applicant.status.clone(),
            },
            applicant_attendance: row.applicant_attendance.into(),
            status: row.participation.status.clone(),
            effective_status: row.effective_status.to_string(),
            reason: application.map(|a| a.reason.clone()).unwrap_or_default(),
            answers: row.answers.clone(),
            source_type: application
                .map(|a| a.source_type.clone())
                .unwrap_or_default(),
            source_speaker_submission_id: row.source_submission_pid,
            waitlisted_at: rfc3339(
                application
                    .and_then(|a| a.waitlisted_at)
                    .unwrap_or(row.participation.registered_at),
            ),
            fifo_position: row.fifo_position,
            is_eligible_for_auto_promote: row.is_eligible_for_auto_promote,
            can_promote_fifo: row.can_promote_fifo,
            can_promote_with_override: row.can_promote_with_override,
        }
    }
}

#[derive(Debug, Serialize, TS)]
pub struct PromotedEntryView {
    pub registration_id: Uuid,
    pub user_id: Uuid,
    pub promoted_at: String,
}

/// Response of `POST /api/v1/admin/events/{event_id}/waitlist/promote-next` (API-68).
#[derive(Debug, Serialize, TS)]
pub struct PromoteNextView {
    pub event_id: Uuid,
    #[ts(type = "number")]
    pub requested_count: i64,
    #[ts(type = "number")]
    pub promoted_count: usize,
    #[ts(type = "number")]
    pub remaining_eligible_waitlist_count: i64,
    pub promoted: Vec<PromotedEntryView>,
}

impl PromoteNextView {
    #[must_use]
    pub fn from_outcome(outcome: &PromoteNextOutcome) -> Self {
        Self {
            event_id: outcome.event.pid,
            requested_count: outcome.requested_count,
            promoted_count: outcome.promoted.len(),
            remaining_eligible_waitlist_count: outcome.remaining_eligible_waitlist_count,
            promoted: outcome
                .promoted
                .iter()
                .map(|p| PromotedEntryView {
                    registration_id: p.registration_pid,
                    user_id: p.user_pid,
                    promoted_at: rfc3339(p.promoted_at),
                })
                .collect(),
        }
    }
}
