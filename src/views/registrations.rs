//! Attendee registration and application views (`RegistrationView`, `AttendeeView`,
//! `AdminRegistrationView`, design 8.6.6, 8.7.1, 8.12). Ids are `pid` UUIDs, times RFC 3339 UTC,
//! absent values are `null`.

use chrono::Utc;
use loco_rs::controller::views::pagination::PagerMeta;
use serde::Serialize;
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    errors::AppError,
    models::{
        _entities::{attendee_applications, event_participations, events, users},
        event_check_ins::UserAttendanceSummary,
        event_extra_slot_allocations::Model as ExtraSlotModel,
        event_participations::{effective_attendee_status, RegistrationStatus},
        events::EventStatus,
    },
    services::registrations::{
        AdminApplicationRow, AttendeeApplicationRow, AttendeeSummary, MyApplicationRow,
    },
    views::{
        admin::ApplicantAttendanceBriefView, common::rfc3339, speaker_submissions::ReviewerView,
    },
};

#[derive(Debug, Serialize, TS)]
pub struct RegistrationEventBrief {
    pub id: Uuid,
    pub title: String,
    #[ts(type = "'draft' | 'published' | 'cancelled' | 'completed'")]
    pub status: String,
    pub starts_at: String,
    pub ends_at: String,
}

impl RegistrationEventBrief {
    #[must_use]
    pub fn from_event(event: &events::Model) -> Self {
        Self {
            id: event.pid,
            title: event.title.clone(),
            status: event.status.clone(),
            starts_at: rfc3339(event.starts_at),
            ends_at: rfc3339(event.ends_at),
        }
    }
}

/// Application details exposed to the owner in `RegistrationView` (design 8.7.1, never includes `reviewed_by`).
#[derive(Debug, Serialize, TS)]
pub struct MyRegistrationApplicationView {
    pub reason: String,
    pub answers: Vec<crate::views::intake_questions::ApplicationAnswerView>,
    /// `direct` or `speaker_fallback` (v1.7).
    #[ts(type = "'direct' | 'speaker_fallback'")]
    pub source_type: String,
    /// `pid` of the speaker submission a fallback application originates from (v1.7).
    pub source_speaker_submission_id: Option<Uuid>,
    pub waitlisted_at: Option<String>,
    pub promoted_at: Option<String>,
    pub reviewed_at: Option<String>,
    pub review_note: Option<String>,
}

/// Compute `registered_at` (confirmation timestamp, design 8.7.1 & 8.6.6):
/// `reviewed_at` for post-v1.4 approved/cancelled-after-approval, `part.registered_at` for legacy
/// pre-v1.4 rows (`application = None`), and `None` for `pending`, `rejected`, or withdrawn.
fn confirmation_timestamp(
    reg_status: RegistrationStatus,
    part: &event_participations::Model,
    application: Option<&attendee_applications::Model>,
) -> Option<String> {
    match (reg_status, application) {
        (RegistrationStatus::Registered | RegistrationStatus::Cancelled, Some(app)) => {
            app.reviewed_at.map(rfc3339)
        }
        (RegistrationStatus::Registered | RegistrationStatus::Cancelled, None) => {
            Some(rfc3339(part.registered_at))
        }
        (
            RegistrationStatus::Waitlisted
            | RegistrationStatus::Pending
            | RegistrationStatus::Rejected,
            _,
        ) => None,
    }
}

#[derive(Debug, Serialize, TS)]
pub struct RegistrationView {
    pub id: Uuid,
    #[ts(type = "'waitlisted' | 'pending' | 'registered' | 'rejected' | 'cancelled'")]
    pub status: String,
    pub effective_status: String,
    pub applied_at: String,
    pub registered_at: Option<String>,
    pub cancelled_at: Option<String>,
    pub can_cancel_until: Option<String>,
    pub checked_in_at: Option<String>,
    /// 1-based FIFO position of an own `waitlisted` row (v1.7, D7), otherwise `null`.
    #[ts(type = "number | null")]
    pub waitlist_position: Option<i64>,
    pub application: Option<MyRegistrationApplicationView>,
    pub event: RegistrationEventBrief,
}

impl RegistrationView {
    /// # Errors
    /// `Internal` when a stored status is unknown.
    pub fn new(
        registration: &event_participations::Model,
        application: Option<&attendee_applications::Model>,
        event: &events::Model,
        source_submission_pid: Option<Uuid>,
        waitlist_position: Option<i64>,
        checked_in_at: Option<sea_orm::prelude::DateTimeWithTimeZone>,
    ) -> Result<Self, AppError> {
        let reg_status: RegistrationStatus = registration.status.parse()?;
        let event_status: EventStatus = event.status.parse()?;
        let can_cancel_until = match reg_status {
            // A waitlisted entry can be left (API-20, T9) until the event starts, like T4.
            RegistrationStatus::Waitlisted | RegistrationStatus::Pending => {
                Some(rfc3339(event.starts_at))
            }
            RegistrationStatus::Registered => Some(rfc3339(
                event.cancellation_deadline.unwrap_or(event.starts_at),
            )),
            RegistrationStatus::Rejected | RegistrationStatus::Cancelled => None,
        };
        let app_view = application.map(|app| MyRegistrationApplicationView {
            reason: app.reason.clone(),
            answers: Vec::new(),
            source_type: app.source_type.clone(),
            source_speaker_submission_id: source_submission_pid,
            waitlisted_at: app.waitlisted_at.map(rfc3339),
            promoted_at: app.promoted_at.map(rfc3339),
            reviewed_at: app.reviewed_at.map(rfc3339),
            review_note: app.review_note.clone(),
        });
        Ok(Self {
            id: registration.pid,
            status: registration.status.clone(),
            effective_status: effective_attendee_status(
                reg_status,
                event_status,
                event.starts_at,
                Utc::now(),
            )
            .to_string(),
            applied_at: rfc3339(registration.registered_at),
            registered_at: confirmation_timestamp(reg_status, registration, application),
            cancelled_at: registration.cancelled_at.map(rfc3339),
            can_cancel_until,
            checked_in_at: checked_in_at.map(rfc3339),
            waitlist_position,
            application: app_view,
            event: RegistrationEventBrief::from_event(event),
        })
    }

    /// Attach submitted intake question answers (`Finding 29`).
    #[must_use]
    pub fn with_answers(
        mut self,
        answers: Vec<crate::views::intake_questions::ApplicationAnswerView>,
    ) -> Self {
        if let Some(ref mut app) = self.application {
            app.answers = answers;
        }
        self
    }

    /// Build from a `MyApplicationRow`.
    ///
    /// # Errors
    /// `Internal` when a stored status is unknown.
    pub fn from_row(row: &MyApplicationRow) -> Result<Self, AppError> {
        Ok(Self::new(
            &row.participation,
            row.application.as_ref(),
            &row.event,
            row.source_submission_pid,
            row.waitlist_position,
            row.checked_in_at,
        )?
        .with_answers(row.answers.clone()))
    }
}

/// Application details exposed to Admins in API-36 and API-50..53 (design 8.6.6, 8.12, 8.24.3).
#[derive(Debug, Serialize, TS)]
pub struct AdminApplicationDetailView {
    pub reason: String,
    pub answers: Vec<crate::views::intake_questions::ApplicationAnswerView>,
    /// `direct` or `speaker_fallback` (v1.7).
    #[ts(type = "'direct' | 'speaker_fallback'")]
    pub source_type: String,
    pub source_speaker_submission_id: Option<Uuid>,
    pub waitlisted_at: Option<String>,
    pub promoted_at: Option<String>,
    /// Admin who promoted the entry; `null` for auto-promotion or when never promoted (v1.7).
    pub promoted_by: Option<ReviewerView>,
    #[ts(
        type = "'auto_fifo' | 'admin_fifo' | 'admin_override' | 'admin_batch' | 'targeted_extra' | null"
    )]
    pub promotion_mode: Option<String>,
    #[ts(type = "number | null")]
    pub original_waitlist_position: Option<i64>,
    pub promotion_override_reason: Option<String>,
    pub approval_priority_overridden: bool,
    pub approval_override_reason: Option<String>,
    #[ts(type = "number | null")]
    pub approval_priority_rank_at_decision: Option<i64>,
    pub reviewed_by: Option<ReviewerView>,
    pub reviewed_at: Option<String>,
    pub review_note: Option<String>,
}

impl AdminApplicationDetailView {
    fn from_opt(
        application: Option<&attendee_applications::Model>,
        reviewer: Option<&users::Model>,
        source_submission_pid: Option<Uuid>,
        promoted_by: Option<&users::Model>,
        answers: Vec<crate::views::intake_questions::ApplicationAnswerView>,
    ) -> Option<Self> {
        application.map(|app| Self {
            reason: app.reason.clone(),
            answers,
            source_type: app.source_type.clone(),
            source_speaker_submission_id: source_submission_pid,
            waitlisted_at: app.waitlisted_at.map(rfc3339),
            promoted_at: app.promoted_at.map(rfc3339),
            promoted_by: promoted_by.map(|u| ReviewerView {
                id: u.pid,
                name: u.name.clone(),
            }),
            promotion_mode: app.promotion_mode.clone(),
            original_waitlist_position: app.original_waitlist_position,
            promotion_override_reason: app.promotion_override_reason.clone(),
            approval_priority_overridden: app.approval_priority_overridden,
            approval_override_reason: app.approval_override_reason.clone(),
            approval_priority_rank_at_decision: app.approval_priority_rank_at_decision,
            reviewed_by: reviewer.map(|u| ReviewerView {
                id: u.pid,
                name: u.name.clone(),
            }),
            reviewed_at: app.reviewed_at.map(rfc3339),
            review_note: app.review_note.clone(),
        })
    }
}

/// `attendee {id, name, email}` of API-36; `email` is `null` unless the viewer may see it.
#[derive(Debug, Serialize, TS)]
pub struct AttendeeBrief {
    pub id: Uuid,
    pub name: String,
    pub email: Option<String>,
    #[ts(type = "'active' | 'suspended' | 'deactivated'")]
    pub status: String,
}

/// An item of `GET /api/v1/admin/events/{id}/registrations` (API-36, design 8.6.6, 8.24.2).
#[derive(Debug, Serialize, TS)]
pub struct AttendeeView {
    pub id: Uuid,
    #[ts(type = "'waitlisted' | 'pending' | 'registered' | 'rejected' | 'cancelled'")]
    pub status: String,
    pub effective_status: String,
    #[ts(type = "'general' | 'targeted_extra' | null")]
    pub capacity_source: Option<String>,
    pub applied_at: String,
    pub registered_at: Option<String>,
    pub checked_in_at: Option<String>,
    #[ts(type = "'qr' | 'manual' | null")]
    pub check_in_method: Option<String>,
    pub attendee: AttendeeBrief,
    pub application: Option<AdminApplicationDetailView>,
    pub review: AdminReviewHintsView,
}

impl AttendeeView {
    /// # Errors
    /// `Internal` when a stored status is unknown.
    pub fn new(row: AttendeeApplicationRow, event: &events::Model) -> Result<Self, AppError> {
        let reg_status: RegistrationStatus = row.participation.status.parse()?;
        let event_status: EventStatus = event.status_enum()?;
        let registered_at =
            confirmation_timestamp(reg_status, &row.participation, row.application.as_ref());
        let application = AdminApplicationDetailView::from_opt(
            row.application.as_ref(),
            row.reviewer.as_ref(),
            row.source_submission_pid,
            row.promoted_by_user.as_ref(),
            row.answers,
        );
        let (checked_in_at, check_in_method) = match row.check_in {
            Some(ci) => (Some(rfc3339(ci.checked_in_at)), Some(ci.method)),
            None => (None, None),
        };
        Ok(Self {
            id: row.participation.pid,
            status: row.participation.status,
            effective_status: effective_attendee_status(
                reg_status,
                event_status,
                event.starts_at,
                Utc::now(),
            )
            .to_string(),
            capacity_source: row.participation.capacity_source,
            applied_at: rfc3339(row.participation.registered_at),
            registered_at,
            checked_in_at,
            check_in_method,
            attendee: AttendeeBrief {
                id: row.attendee.pid,
                name: row.attendee.name,
                email: row.email,
                status: row.attendee.status,
            },
            application,
            review: AdminReviewHintsView {
                can_approve: row.can_approve,
                can_approve_with_priority_override: row.can_approve_with_priority_override,
                can_reject: row.can_reject,
                approve_blocked_reason: row
                    .approve_blocked_reason
                    .map(|reason| reason.as_str().to_string()),
            },
        })
    }
}

/// Status & capacity summary of `GET /api/v1/admin/events/{id}/registrations` (API-36, design 8.6.6, 8.24.2).
#[derive(Debug, Serialize, TS)]
pub struct AttendeeSummaryView {
    #[ts(type = "number")]
    pub waitlisted: i64,
    #[ts(type = "number")]
    pub pending: i64,
    #[ts(type = "number")]
    pub registered: i64,
    #[ts(type = "number")]
    pub checked_in: i64,
    #[ts(type = "number")]
    pub rejected: i64,
    #[ts(type = "number")]
    pub cancelled: i64,
    pub capacity: i32,
    pub seats_remaining: i32,
    pub base_capacity: i32,
    pub general_registered: i32,
    pub extra_registered: i32,
    pub allocated_extra: i32,
    pub active_allocated_extra: i32,
    #[ts(type = "number")]
    pub expired_extra: i64,
    pub effective_capacity: i32,
    #[ts(type = "number")]
    pub stalled_pending: i64,
    #[ts(type = "number")]
    pub stale_pending_count: i64,
}

impl From<AttendeeSummary> for AttendeeSummaryView {
    fn from(s: AttendeeSummary) -> Self {
        Self {
            waitlisted: s.waitlisted,
            pending: s.pending,
            registered: s.registered,
            checked_in: s.checked_in,
            rejected: s.rejected,
            cancelled: s.cancelled,
            capacity: s.capacity,
            seats_remaining: s.seats_remaining,
            base_capacity: s.base_capacity,
            general_registered: s.general_registered,
            extra_registered: s.extra_registered,
            allocated_extra: s.allocated_extra,
            active_allocated_extra: s.active_allocated_extra,
            expired_extra: s.expired_extra,
            effective_capacity: s.effective_capacity,
            stalled_pending: s.stalled_pending,
            stale_pending_count: s.stale_pending_count,
        }
    }
}

/// Enveloped response for API-36 (`{ data, meta, summary }`).
#[derive(Debug, Serialize, TS)]
pub struct AttendeesListResponse {
    pub data: Vec<AttendeeView>,
    #[ts(as = "crate::views::common::PageMeta")]
    pub meta: PagerMeta,
    pub summary: AttendeeSummaryView,
}

/// Enveloped response for API-52 (`GET /api/v1/admin/registrations`).
#[derive(Debug, Serialize, TS)]
pub struct AdminRegistrationsListResponse {
    pub data: Vec<AdminRegistrationView>,
    #[ts(as = "crate::views::common::PageMeta")]
    pub meta: PagerMeta,
    #[ts(type = "number")]
    pub stale_pending_count: i64,
}

#[derive(Debug, Serialize, TS)]
pub struct BatchReviewItemResultView {
    pub id: Uuid,
    #[ts(type = "'waitlisted' | 'pending' | 'registered' | 'rejected' | 'cancelled'")]
    pub status: String,
    pub effective_status: String,
    #[ts(type = "'approved' | 'rejected' | 'already_registered' | 'already_rejected'")]
    pub outcome: String,
    pub ticket_issued: bool,
}

#[derive(Debug, Serialize, TS)]
pub struct BatchReviewRegistrationsView {
    pub event_id: Uuid,
    #[ts(type = "'approve' | 'reject'")]
    pub decision: String,
    #[ts(type = "number")]
    pub processed_count: usize,
    #[ts(type = "number")]
    pub approved_count: usize,
    #[ts(type = "number")]
    pub rejected_count: usize,
    #[ts(type = "number")]
    pub already_target_count: usize,
    #[ts(type = "number")]
    pub waitlist_promoted_count: usize,
    pub items: Vec<BatchReviewItemResultView>,
}

impl BatchReviewRegistrationsView {
    #[must_use]
    pub fn from_outcome(outcome: crate::services::registrations::BatchReviewOutcome) -> Self {
        Self {
            event_id: outcome.event_pid,
            decision: outcome.decision.as_str().to_string(),
            processed_count: outcome.processed_count,
            approved_count: outcome.approved_count,
            rejected_count: outcome.rejected_count,
            already_target_count: outcome.already_target_count,
            waitlist_promoted_count: outcome.waitlist_promoted_count,
            items: outcome
                .items
                .into_iter()
                .map(|item| BatchReviewItemResultView {
                    id: item.id,
                    status: item.status,
                    effective_status: item.effective_status,
                    outcome: item.outcome.to_string(),
                    ticket_issued: item.ticket_issued,
                })
                .collect(),
        }
    }
}

#[derive(Debug, Serialize, TS)]
pub struct AdminApplicantBrief {
    pub id: Uuid,
    pub name: String,
    pub email: String,
    #[ts(type = "'active' | 'suspended' | 'deactivated'")]
    pub status: String,
}

#[derive(Debug, Serialize, TS)]
pub struct AdminRegistrationEventBrief {
    pub id: Uuid,
    pub title: String,
    #[ts(type = "'draft' | 'published' | 'cancelled' | 'completed'")]
    pub status: String,
    pub starts_at: String,
    pub capacity: i32,
    pub registered_count: i32,
    pub seats_remaining: i32,
    pub general_registered_count: i32,
    pub extra_registered_count: i32,
    pub total_registered_count: i32,
    pub allocated_extra_count: i32,
    pub active_allocated_extra_count: i32,
    #[ts(type = "number")]
    pub eligible_general_pending_count: i64,
    #[ts(type = "number")]
    pub open_general_review_slots: i64,
}

#[derive(Debug, Serialize, TS)]
pub struct AdminReviewHintsView {
    pub can_approve: bool,
    pub can_approve_with_priority_override: bool,
    pub can_reject: bool,
    #[ts(
        type = "'own_application' | 'event_full' | 'event_not_open' | 'started' | 'applicant_not_active' | 'not_pending' | 'priority_ahead' | null"
    )]
    pub approve_blocked_reason: Option<String>,
}

#[derive(Debug, Serialize, TS)]
pub struct AdminRegistrationExtraSlotBrief {
    pub allocation_id: Uuid,
    #[ts(
        type = "'allocated' | 'consumed' | 'revoked' | 'released_withdrawn' | 'released_rejected' | 'released_cancelled' | 'voided_event_cancelled' | 'expired'"
    )]
    pub status: String,
    #[ts(
        type = "'allocated' | 'consumed' | 'revoked' | 'released_withdrawn' | 'released_rejected' | 'released_cancelled' | 'voided_event_cancelled' | 'expired'"
    )]
    pub effective_status: String,
    pub grant_reason: String,
    pub granted_at: String,
}

impl AdminRegistrationExtraSlotBrief {
    fn from_model(
        esa: &ExtraSlotModel,
        event: &events::Model,
        event_status: EventStatus,
        now: chrono::DateTime<Utc>,
    ) -> Result<Self, AppError> {
        let effective_status = esa
            .effective_status_at(event_status, event.starts_at, now)?
            .to_string();
        Ok(Self {
            allocation_id: esa.pid,
            status: esa.status.clone(),
            effective_status,
            grant_reason: esa.grant_reason.clone(),
            granted_at: rfc3339(esa.created_at),
        })
    }
}

/// Admin attendee registration/application view (`API-50`, `API-51`, `API-52`, `API-53`,
/// `API-67`, `API-69`, design 8.12, 8.24.3).
#[derive(Debug, Serialize, TS)]
pub struct AdminRegistrationView {
    pub id: Uuid,
    #[ts(type = "'waitlisted' | 'pending' | 'registered' | 'rejected' | 'cancelled'")]
    pub status: String,
    pub effective_status: String,
    #[ts(type = "'general' | 'targeted_extra' | null")]
    pub capacity_source: Option<String>,
    #[ts(type = "'direct_pending' | 'promoted_waitlist' | 'targeted_extra'")]
    pub queue_category: String,
    #[ts(type = "number | null")]
    pub priority_rank: Option<i64>,
    #[ts(type = "number")]
    pub ahead_count: i64,
    pub requires_priority_override: bool,
    pub pending_since: Option<String>,
    #[ts(type = "number | null")]
    pub pending_age_seconds: Option<i64>,
    pub is_stalled: bool,
    pub extra_slot: Option<AdminRegistrationExtraSlotBrief>,
    pub applied_at: String,
    pub registered_at: Option<String>,
    pub cancelled_at: Option<String>,
    pub applicant: AdminApplicantBrief,
    pub applicant_attendance: ApplicantAttendanceBriefView,
    pub event: AdminRegistrationEventBrief,
    pub application: Option<AdminApplicationDetailView>,
    pub review: AdminReviewHintsView,
}

impl AdminRegistrationView {
    /// # Errors
    /// `Internal` when a stored status is unknown.
    pub fn from_row(row: &AdminApplicationRow) -> Result<Self, AppError> {
        let part = &row.participation;
        let application = row.application.as_ref();
        let event = &row.event;
        let applicant = &row.applicant;
        let reg_status: RegistrationStatus = part.status.parse()?;
        let event_status: EventStatus = event.status_enum()?;
        let now = Utc::now();
        let extra_slot = row
            .extra_slot
            .as_ref()
            .map(|esa| AdminRegistrationExtraSlotBrief::from_model(esa, event, event_status, now))
            .transpose()?;

        let _ = UserAttendanceSummary::default(); // keep import explicit for readability
        Ok(Self {
            id: part.pid,
            status: part.status.clone(),
            effective_status: effective_attendee_status(
                reg_status,
                event_status,
                event.starts_at,
                now,
            )
            .to_string(),
            capacity_source: part.capacity_source.clone(),
            queue_category: row.queue_category.as_str().to_string(),
            priority_rank: row.priority_rank,
            ahead_count: row.ahead_count,
            requires_priority_override: row.requires_priority_override,
            pending_since: row.pending_since.map(|dt| rfc3339(dt.fixed_offset())),
            pending_age_seconds: row.pending_age_seconds,
            is_stalled: row.is_stalled,
            extra_slot,
            applied_at: rfc3339(part.registered_at),
            registered_at: confirmation_timestamp(reg_status, part, application),
            cancelled_at: part.cancelled_at.map(rfc3339),
            applicant: AdminApplicantBrief {
                id: applicant.pid,
                name: applicant.name.clone(),
                email: applicant.email.clone(),
                status: applicant.status.clone(),
            },
            applicant_attendance: row.applicant_attendance.into(),
            event: AdminRegistrationEventBrief {
                id: event.pid,
                title: event.title.clone(),
                status: event.status.clone(),
                starts_at: rfc3339(event.starts_at),
                capacity: event.capacity,
                registered_count: event.general_registered_count,
                seats_remaining: event.general_seats_remaining(),
                general_registered_count: event.general_registered_count,
                extra_registered_count: event.extra_registered_count,
                total_registered_count: event.registered_count,
                allocated_extra_count: event.allocated_extra_count,
                active_allocated_extra_count: event.active_allocated_extra_count_at(now),
                eligible_general_pending_count: row.eligible_general_pending_count,
                open_general_review_slots: row.open_general_review_slots,
            },
            application: AdminApplicationDetailView::from_opt(
                application,
                row.reviewer.as_ref(),
                row.source_submission_pid,
                row.promoted_by_user.as_ref(),
                row.answers.clone(),
            ),
            review: AdminReviewHintsView {
                can_approve: row.can_approve,
                can_approve_with_priority_override: row.can_approve_with_priority_override,
                can_reject: row.can_reject,
                approve_blocked_reason: row.approve_blocked_reason.map(|r| r.as_str().to_string()),
            },
        })
    }
}
