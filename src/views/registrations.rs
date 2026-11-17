//! Attendee registration and application views (`RegistrationView`, `AttendeeView`,
//! `AdminRegistrationView`, design 8.6.6, 8.7.1, 8.12). Ids are `pid` UUIDs, times RFC 3339 UTC,
//! absent values are `null`.

use chrono::Utc;
use loco_rs::controller::views::pagination::PagerMeta;
use serde::Serialize;
use uuid::Uuid;

use crate::{
    authz::Actor,
    errors::AppError,
    models::{
        _entities::{attendee_applications, event_participations, events, users},
        event_participations::{effective_attendee_status, RegistrationStatus},
        events::EventStatus,
    },
    services::registrations::{
        can_reject_application, compute_approve_block_reason, AdminApplicationRow,
        AttendeeApplicationRow, AttendeeReviewOutcome, AttendeeSummary, MyApplicationRow,
    },
    views::{common::rfc3339, speaker_submissions::ReviewerView},
};

#[derive(Debug, Serialize)]
pub struct RegistrationEventBrief {
    pub id: Uuid,
    pub title: String,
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
#[derive(Debug, Serialize)]
pub struct MyRegistrationApplicationView {
    pub reason: String,
    /// `direct` or `speaker_fallback` (v1.7).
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

#[derive(Debug, Serialize)]
pub struct RegistrationView {
    pub id: Uuid,
    pub status: String,
    pub effective_status: String,
    pub applied_at: String,
    pub registered_at: Option<String>,
    pub cancelled_at: Option<String>,
    pub can_cancel_until: Option<String>,
    /// 1-based FIFO position of an own `waitlisted` row (v1.7, D7), otherwise `null`.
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
            waitlist_position,
            application: app_view,
            event: RegistrationEventBrief::from_event(event),
        })
    }

    /// Build from a `MyApplicationRow`.
    ///
    /// # Errors
    /// `Internal` when a stored status is unknown.
    pub fn from_row(row: &MyApplicationRow) -> Result<Self, AppError> {
        Self::new(
            &row.participation,
            row.application.as_ref(),
            &row.event,
            row.source_submission_pid,
            row.waitlist_position,
        )
    }
}

/// Application details exposed to Admins in API-36 and API-50..53 (design 8.6.6, 8.12).
#[derive(Debug, Serialize)]
pub struct AdminApplicationDetailView {
    pub reason: String,
    /// `direct` or `speaker_fallback` (v1.7).
    pub source_type: String,
    pub source_speaker_submission_id: Option<Uuid>,
    pub waitlisted_at: Option<String>,
    pub promoted_at: Option<String>,
    /// Admin who promoted the entry; `null` for auto-promotion or when never promoted (v1.7).
    pub promoted_by: Option<ReviewerView>,
    pub promotion_override_reason: Option<String>,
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
    ) -> Option<Self> {
        application.map(|app| Self {
            reason: app.reason.clone(),
            source_type: app.source_type.clone(),
            source_speaker_submission_id: source_submission_pid,
            waitlisted_at: app.waitlisted_at.map(rfc3339),
            promoted_at: app.promoted_at.map(rfc3339),
            promoted_by: promoted_by.map(|u| ReviewerView {
                id: u.pid,
                name: u.name.clone(),
            }),
            promotion_override_reason: app.promotion_override_reason.clone(),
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
#[derive(Debug, Serialize)]
pub struct AttendeeBrief {
    pub id: Uuid,
    pub name: String,
    pub email: Option<String>,
}

/// An item of `GET /api/v1/admin/events/{id}/registrations` (API-36, design 8.6.6).
#[derive(Debug, Serialize)]
pub struct AttendeeView {
    pub id: Uuid,
    pub status: String,
    pub effective_status: String,
    pub applied_at: String,
    pub registered_at: Option<String>,
    pub attendee: AttendeeBrief,
    pub application: Option<AdminApplicationDetailView>,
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
        );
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
            applied_at: rfc3339(row.participation.registered_at),
            registered_at,
            attendee: AttendeeBrief {
                id: row.attendee.pid,
                name: row.attendee.name,
                email: row.email,
            },
            application,
        })
    }
}

/// Status & capacity summary of `GET /api/v1/admin/events/{id}/registrations` (API-36, design 8.6.6).
#[derive(Debug, Serialize)]
pub struct AttendeeSummaryView {
    pub waitlisted: i64,
    pub pending: i64,
    pub registered: i64,
    pub rejected: i64,
    pub cancelled: i64,
    pub capacity: i32,
    pub seats_remaining: i32,
}

impl From<AttendeeSummary> for AttendeeSummaryView {
    fn from(s: AttendeeSummary) -> Self {
        Self {
            waitlisted: s.waitlisted,
            pending: s.pending,
            registered: s.registered,
            rejected: s.rejected,
            cancelled: s.cancelled,
            capacity: s.capacity,
            seats_remaining: s.seats_remaining,
        }
    }
}

/// Enveloped response for API-36 (`{ data, meta, summary }`).
#[derive(Debug, Serialize)]
pub struct AttendeesListResponse {
    pub data: Vec<AttendeeView>,
    pub meta: PagerMeta,
    pub summary: AttendeeSummaryView,
}

#[derive(Debug, Serialize)]
pub struct AdminApplicantBrief {
    pub id: Uuid,
    pub name: String,
    pub email: String,
    pub status: String,
}

#[derive(Debug, Serialize)]
pub struct AdminRegistrationEventBrief {
    pub id: Uuid,
    pub title: String,
    pub status: String,
    pub starts_at: String,
    pub capacity: i32,
    pub registered_count: i32,
    pub seats_remaining: i32,
}

#[derive(Debug, Serialize)]
pub struct AdminReviewHintsView {
    pub can_approve: bool,
    pub can_reject: bool,
    pub approve_blocked_reason: Option<String>,
}

/// Admin attendee registration/application view (`API-50`, `API-51`, `API-52`, `API-53`, design 8.12).
#[derive(Debug, Serialize)]
pub struct AdminRegistrationView {
    pub id: Uuid,
    pub status: String,
    pub effective_status: String,
    pub applied_at: String,
    pub registered_at: Option<String>,
    pub cancelled_at: Option<String>,
    pub applicant: AdminApplicantBrief,
    pub event: AdminRegistrationEventBrief,
    pub application: Option<AdminApplicationDetailView>,
    pub review: AdminReviewHintsView,
}

impl AdminRegistrationView {
    #[allow(clippy::too_many_arguments)]
    fn build(
        part: &event_participations::Model,
        application: Option<&attendee_applications::Model>,
        event: &events::Model,
        applicant: &users::Model,
        reviewer: Option<&users::Model>,
        audit: (Option<Uuid>, Option<&users::Model>),
        can_approve: bool,
        can_reject: bool,
        approve_blocked_reason: Option<String>,
    ) -> Result<Self, AppError> {
        let reg_status: RegistrationStatus = part.status.parse()?;
        let event_status: EventStatus = event.status_enum()?;
        let now = Utc::now();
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
            applied_at: rfc3339(part.registered_at),
            registered_at: confirmation_timestamp(reg_status, part, application),
            cancelled_at: part.cancelled_at.map(rfc3339),
            applicant: AdminApplicantBrief {
                id: applicant.pid,
                name: applicant.name.clone(),
                email: applicant.email.clone(),
                status: applicant.status.clone(),
            },
            event: AdminRegistrationEventBrief {
                id: event.pid,
                title: event.title.clone(),
                status: event.status.clone(),
                starts_at: rfc3339(event.starts_at),
                capacity: event.capacity,
                registered_count: event.registered_count,
                seats_remaining: std::cmp::max(0, event.capacity - event.registered_count),
            },
            application: AdminApplicationDetailView::from_opt(
                application,
                reviewer,
                audit.0,
                audit.1,
            ),
            review: AdminReviewHintsView {
                can_approve,
                can_reject,
                approve_blocked_reason,
            },
        })
    }

    /// # Errors
    /// `Internal` when a stored status is unknown.
    pub fn from_row(row: &AdminApplicationRow) -> Result<Self, AppError> {
        Self::build(
            &row.participation,
            row.application.as_ref(),
            &row.event,
            &row.applicant,
            row.reviewer.as_ref(),
            (row.source_submission_pid, row.promoted_by_user.as_ref()),
            row.can_approve,
            row.can_reject,
            row.approve_blocked_reason.map(|r| r.as_str().to_string()),
        )
    }

    /// Build from an `AttendeeReviewOutcome` (`API-50`, `API-51`); `audit` is
    /// `registrations::audit_extras` of the outcome application.
    ///
    /// # Errors
    /// `Internal` when a stored status is unknown.
    pub fn from_outcome(
        outcome: &AttendeeReviewOutcome,
        admin: &Actor,
        audit: (Option<Uuid>, Option<&users::Model>),
    ) -> Result<Self, AppError> {
        let block_reason = compute_approve_block_reason(
            admin,
            &outcome.applicant,
            &outcome.participation,
            &outcome.event,
            Utc::now(),
        );
        let can_approve = block_reason.is_none();
        let can_reject = can_reject_application(
            admin,
            outcome.applicant.id,
            &outcome.participation,
            &outcome.event,
        );
        Self::build(
            &outcome.participation,
            outcome.application.as_ref(),
            &outcome.event,
            &outcome.applicant,
            outcome.reviewer.as_ref(),
            audit,
            can_approve,
            can_reject,
            block_reason.map(|r| r.as_str().to_string()),
        )
    }
}
