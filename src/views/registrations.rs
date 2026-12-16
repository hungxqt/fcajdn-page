//! Attendee registration and application views (`RegistrationView`, `AttendeeView`,
//! `AdminRegistrationView`, design 8.6.6, 8.7.1, 8.12). Ids are `pid` UUIDs, times RFC 3339 UTC,
//! absent values are `null`.

use chrono::Utc;
use loco_rs::controller::views::pagination::PagerMeta;
use serde::Serialize;
use ts_rs::TS;
use uuid::Uuid;

use crate::models::profile_links::ProfilePlatform;
use crate::{
    errors::AppError,
    models::{
        _entities::{
            attendee_applications, event_participation_restrictions, event_participations, events,
            users,
        },
        attendee_applications::applicant_visible_status,
        event_check_ins::UserAttendanceSummary,
        event_participations::{
            effective_attendee_status, CancelledBy, ReconfirmationCounts, RegistrationStatus,
            CONVERTED_TO_SPEAKER_REASON,
        },
        events::EventStatus,
    },
    services::registrations::{
        ActiveRestrictionRow, AdminApplicationRow, AttendeeApplicationRow, AttendeeSummary,
        MyApplicationRow,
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
    pub reviewed_at: Option<String>,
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
            RegistrationStatus::Pending
            | RegistrationStatus::Rejected
            | RegistrationStatus::Revoked,
            _,
        ) => None,
    }
}

/// Why a closed (cancelled, rejected, or revoked) attendee row was closed, as the owner may see it.
/// `None` for open rows and for system/unknown closures. Never carries admin notes.
fn closed_reason(
    reg_status: RegistrationStatus,
    part: &event_participations::Model,
) -> Option<&'static str> {
    match reg_status {
        RegistrationStatus::Rejected => Some("rejected_by_admin"),
        RegistrationStatus::Revoked => Some("revoked_by_admin"),
        RegistrationStatus::Cancelled => match part.cancelled_by.as_deref() {
            Some(by) if by == CancelledBy::User.as_str() => Some("withdrawn"),
            Some(by)
                if by == CancelledBy::System.as_str()
                    && part.cancel_reason.as_deref() == Some(CONVERTED_TO_SPEAKER_REASON) =>
            {
                Some("converted_to_speaker")
            }
            _ => None,
        },
        RegistrationStatus::Pending | RegistrationStatus::Registered => None,
    }
}

#[derive(Debug, Serialize, TS)]
pub struct RegistrationView {
    pub id: Uuid,
    #[ts(type = "'pending' | 'registered' | 'rejected' | 'cancelled' | 'revoked'")]
    pub status: String,
    pub effective_status: String,
    pub applied_at: String,
    pub registered_at: Option<String>,
    pub cancelled_at: Option<String>,
    pub can_cancel_until: Option<String>,
    pub checked_in_at: Option<String>,
    /// `converted_to_speaker`, `withdrawn`, `rejected_by_admin`, `revoked_by_admin` or `null`.
    pub closed_reason: Option<&'static str>,
    #[ts(type = "'not_requested' | 'pending' | 'confirmed' | 'released' | 'auto_released'")]
    pub reconfirmation_status: String,
    pub reconfirmation_requested_at: Option<String>,
    pub reconfirmation_responded_at: Option<String>,
    pub rsvp_reconfirmation_enabled: bool,
    pub reconfirmation_open_at: Option<String>,
    pub reconfirmation_auto_release_deadline_at: Option<String>,
    pub can_reconfirm: bool,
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
        checked_in_at: Option<sea_orm::prelude::DateTimeWithTimeZone>,
    ) -> Result<Self, AppError> {
        let stored_status: RegistrationStatus = registration.status.parse()?;
        let reg_status = applicant_visible_status(
            stored_status,
            application.and_then(|a| a.rejection_notified_at),
        );
        let masked = reg_status != stored_status;
        let event_status: EventStatus = event.status.parse()?;
        // No cancellation deadline in the curated model: a person may cancel until the event starts.
        let can_cancel_until = match reg_status {
            RegistrationStatus::Pending | RegistrationStatus::Registered => {
                Some(rfc3339(event.starts_at))
            }
            RegistrationStatus::Rejected
            | RegistrationStatus::Cancelled
            | RegistrationStatus::Revoked => None,
        };
        let app_view = application.map(|app| MyRegistrationApplicationView {
            reason: app.reason.clone(),
            answers: Vec::new(),
            reviewed_at: if masked {
                None
            } else {
                app.reviewed_at.map(rfc3339)
            },
        });
        let now = Utc::now();
        let can_reconfirm = reg_status == RegistrationStatus::Registered
            && event_status == EventStatus::Published
            && now < event.starts_at.to_utc()
            && (registration.reconfirmation_status == "pending"
                || registration.reconfirmation_status == "confirmed"
                || crate::services::rsvp_reconfirmation::is_reconfirmation_window_open_at(
                    event, now,
                ));
        let reconfirmation_open_at = event.rsvp_reconfirmation_enabled.then(|| {
            rfc3339(
                crate::services::rsvp_reconfirmation::reconfirmation_open_at_utc(event)
                    .fixed_offset(),
            )
        });
        let reconfirmation_auto_release_deadline_at =
            crate::services::rsvp_reconfirmation::auto_release_deadline_at_utc(event)
                .map(|dt| rfc3339(dt.fixed_offset()));
        Ok(Self {
            id: registration.pid,
            status: reg_status.as_str().to_string(),
            effective_status: effective_attendee_status(
                reg_status,
                event_status,
                event.starts_at,
                now,
            )
            .to_string(),
            applied_at: rfc3339(registration.registered_at),
            registered_at: confirmation_timestamp(reg_status, registration, application),
            cancelled_at: registration.cancelled_at.map(rfc3339),
            can_cancel_until,
            checked_in_at: checked_in_at.map(rfc3339),
            closed_reason: closed_reason(reg_status, registration),
            reconfirmation_status: registration.reconfirmation_status.clone(),
            reconfirmation_requested_at: registration.reconfirmation_requested_at.map(rfc3339),
            reconfirmation_responded_at: registration.reconfirmation_responded_at.map(rfc3339),
            rsvp_reconfirmation_enabled: event.rsvp_reconfirmation_enabled,
            reconfirmation_open_at,
            reconfirmation_auto_release_deadline_at,
            can_reconfirm,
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
            row.checked_in_at,
        )?
        .with_answers(row.answers.clone()))
    }
}

/// Admin-visible per-(event, user) self-service revocation restriction summary.
#[derive(Debug, Clone, Serialize, TS)]
pub struct ParticipationRestrictionView {
    pub id: Uuid,
    #[ts(type = "'attendee' | 'speaker'")]
    pub source_type: String,
    #[ts(type = "'active' | 'lifted'")]
    pub status: String,
    pub reason: Option<String>,
    pub created_at: String,
    pub created_by: Option<ReviewerView>,
    pub lifted_at: Option<String>,
    pub lifted_by: Option<ReviewerView>,
    pub lift_reason: Option<String>,
}

impl ParticipationRestrictionView {
    /// Convert a stored restriction model and optional creator/lifter user rows into a view.
    #[must_use]
    pub fn from_models(
        restriction: &event_participation_restrictions::Model,
        created_by: Option<&users::Model>,
        lifted_by: Option<&users::Model>,
    ) -> Self {
        Self {
            id: restriction.pid,
            source_type: restriction.source_participation_type.clone(),
            status: restriction.status.clone(),
            reason: Some(restriction.reason.clone()),
            created_at: rfc3339(restriction.created_at),
            created_by: created_by.map(|u| ReviewerView {
                id: u.pid,
                name: u.name.clone(),
            }),
            lifted_at: restriction.lifted_at.map(rfc3339),
            lifted_by: lifted_by.map(|u| ReviewerView {
                id: u.pid,
                name: u.name.clone(),
            }),
            lift_reason: restriction.lift_reason.clone(),
        }
    }

    #[must_use]
    pub fn from_row(row: &ActiveRestrictionRow) -> Self {
        Self::from_models(
            &row.restriction,
            row.created_by.as_ref(),
            row.lifted_by.as_ref(),
        )
    }
}

/// Response of `POST /api/v1/admin/events/{event_id}/restrictions/{user_id}/lift`.
#[derive(Debug, Serialize, TS)]
pub struct LiftRestrictionResponse {
    pub restriction: ParticipationRestrictionView,
    pub transitioned: bool,
}

/// Application details exposed to Admins in API-36 and API-50..53 (design 8.6.6, 8.12, 8.24.3).
#[derive(Debug, Serialize, TS)]
pub struct AdminApplicationDetailView {
    pub reason: String,
    pub answers: Vec<crate::views::intake_questions::ApplicationAnswerView>,
    pub reviewed_by: Option<ReviewerView>,
    pub reviewed_at: Option<String>,
    pub review_note: Option<String>,
    pub approved_by: Option<ReviewerView>,
    pub approved_at: Option<String>,
    pub approval_note: Option<String>,
    #[ts(type = "'pending' | 'registered' | null")]
    pub reviewed_from_status: Option<String>,
}

impl AdminApplicationDetailView {
    fn from_opt(
        application: Option<&attendee_applications::Model>,
        reviewer: Option<&users::Model>,
        approver: Option<&users::Model>,
        answers: Vec<crate::views::intake_questions::ApplicationAnswerView>,
    ) -> Option<Self> {
        application.map(|app| Self {
            reason: app.reason.clone(),
            answers,
            reviewed_by: reviewer.map(|u| ReviewerView {
                id: u.pid,
                name: u.name.clone(),
            }),
            reviewed_at: app.reviewed_at.map(rfc3339),
            review_note: app.review_note.clone(),
            approved_by: approver.map(|u| ReviewerView {
                id: u.pid,
                name: u.name.clone(),
            }),
            approved_at: app.approved_at.map(rfc3339),
            approval_note: app.approval_note.clone(),
            reviewed_from_status: app.reviewed_from_status.clone(),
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
    #[ts(type = "'pending' | 'registered' | 'rejected' | 'cancelled' | 'revoked'")]
    pub status: String,
    pub effective_status: String,
    pub applied_at: String,
    pub registered_at: Option<String>,
    pub checked_in_at: Option<String>,
    #[ts(type = "'qr' | 'manual' | null")]
    pub check_in_method: Option<String>,
    pub has_checked_in: bool,
    #[ts(type = "'not_requested' | 'pending' | 'confirmed' | 'released' | 'auto_released'")]
    pub reconfirmation_status: String,
    pub reconfirmation_requested_at: Option<String>,
    pub reconfirmation_responded_at: Option<String>,
    pub attendee: AttendeeBrief,
    pub application: Option<AdminApplicationDetailView>,
    pub review: AdminReviewHintsView,
    pub active_restriction: Option<ParticipationRestrictionView>,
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
            row.approver.as_ref(),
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
            applied_at: rfc3339(row.participation.registered_at),
            registered_at,
            checked_in_at,
            check_in_method,
            has_checked_in: row.has_checked_in,
            reconfirmation_status: row.participation.reconfirmation_status,
            reconfirmation_requested_at: row.participation.reconfirmation_requested_at.map(rfc3339),
            reconfirmation_responded_at: row.participation.reconfirmation_responded_at.map(rfc3339),
            attendee: AttendeeBrief {
                id: row.attendee.pid,
                name: row.attendee.name,
                email: row.email,
                status: row.attendee.status,
            },
            application,
            review: AdminReviewHintsView {
                can_approve: row.can_approve,
                can_reject: row.can_reject,
                can_revoke: row.can_revoke,
                approve_blocked_reason: row
                    .approve_blocked_reason
                    .map(|reason| reason.as_str().to_string()),
                reject_blocked_reason: row
                    .reject_blocked_reason
                    .map(|reason| reason.as_str().to_string()),
                revoke_blocked_reason: row
                    .revoke_blocked_reason
                    .map(|reason| reason.as_str().to_string()),
            },
            active_restriction: row
                .active_restriction
                .as_ref()
                .map(ParticipationRestrictionView::from_row),
        })
    }
}

/// RSVP reconfirmation summary counts of `AttendeeSummaryView` (`API-36`, `P1-F04`).
#[derive(Debug, Serialize, TS)]
pub struct ReconfirmationCountsView {
    #[ts(type = "number")]
    pub confirmed: i64,
    #[ts(type = "number")]
    pub pending: i64,
    #[ts(type = "number")]
    pub released: i64,
    #[ts(type = "number")]
    pub auto_released: i64,
    #[ts(type = "number")]
    pub not_requested: i64,
}

impl From<ReconfirmationCounts> for ReconfirmationCountsView {
    fn from(c: ReconfirmationCounts) -> Self {
        Self {
            confirmed: c.confirmed,
            pending: c.pending,
            released: c.released,
            auto_released: c.auto_released,
            not_requested: c.not_requested,
        }
    }
}

/// Status & capacity summary of `GET /api/v1/admin/events/{id}/registrations` (API-36, design 8.6.6, 8.24.2).
#[derive(Debug, Serialize, TS)]
pub struct AttendeeSummaryView {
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
    #[ts(type = "number")]
    pub revoked: i64,
    pub capacity: i32,
    pub seats_remaining: i32,
    #[ts(type = "number")]
    pub stale_pending_count: i64,
    pub reconfirmation_counts: ReconfirmationCountsView,
}

impl From<AttendeeSummary> for AttendeeSummaryView {
    fn from(s: AttendeeSummary) -> Self {
        Self {
            pending: s.pending,
            registered: s.registered,
            checked_in: s.checked_in,
            rejected: s.rejected,
            cancelled: s.cancelled,
            revoked: s.revoked,
            capacity: s.capacity,
            seats_remaining: s.seats_remaining,
            stale_pending_count: s.stale_pending_count,
            reconfirmation_counts: s.reconfirmation_counts.into(),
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
    #[ts(type = "'pending' | 'registered' | 'rejected' | 'cancelled'")]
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
    /// Selection profile, visible to Admins only (never to the applicant, public or speaker views).
    pub occupation_status: Option<String>,
    pub school_name: Option<String>,
    pub job_title: Option<String>,
    pub company_name: Option<String>,
    pub cloud_experience_band: Option<String>,
    pub linkedin_url: Option<String>,
    pub facebook_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub invalid_linkedin_url: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub invalid_facebook_url: Option<bool>,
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
}

#[derive(Debug, Serialize, TS)]
pub struct AdminReviewHintsView {
    pub can_approve: bool,
    pub can_reject: bool,
    pub can_revoke: bool,
    #[ts(
        type = "'own_application' | 'event_not_open' | 'started' | 'applicant_not_active' | 'not_pending' | null"
    )]
    pub approve_blocked_reason: Option<String>,
    #[ts(
        type = "'own_application' | 'event_not_open' | 'started' | 'checked_in' | 'not_moderatable' | null"
    )]
    pub reject_blocked_reason: Option<String>,
    #[ts(
        type = "'admin_only' | 'own_application' | 'event_not_open' | 'started' | 'checked_in' | 'not_moderatable' | null"
    )]
    pub revoke_blocked_reason: Option<String>,
}

/// Admin attendee registration/application view (`API-50`, `API-51`, `API-52`, `API-53`,
/// design 8.12, 8.24.3).
#[derive(Debug, Serialize, TS)]
pub struct AdminRegistrationView {
    pub id: Uuid,
    #[ts(type = "'pending' | 'registered' | 'rejected' | 'cancelled' | 'revoked'")]
    pub status: String,
    pub effective_status: String,
    #[ts(type = "number | null")]
    pub pending_age_seconds: Option<i64>,
    pub applied_at: String,
    pub registered_at: Option<String>,
    pub cancelled_at: Option<String>,
    pub has_checked_in: bool,
    pub applicant: AdminApplicantBrief,
    pub applicant_attendance: ApplicantAttendanceBriefView,
    pub event: AdminRegistrationEventBrief,
    pub application: Option<AdminApplicationDetailView>,
    pub review: AdminReviewHintsView,
    pub active_restriction: Option<ParticipationRestrictionView>,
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
        let (linkedin_url, invalid_linkedin_url) =
            ProfilePlatform::LinkedIn.for_review(applicant.linkedin_url.as_deref());
        let (facebook_url, invalid_facebook_url) =
            ProfilePlatform::Facebook.for_review(applicant.facebook_url.as_deref());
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
            pending_age_seconds: row.pending_age_seconds,
            applied_at: rfc3339(part.registered_at),
            registered_at: confirmation_timestamp(reg_status, part, application),
            cancelled_at: part.cancelled_at.map(rfc3339),
            has_checked_in: row.has_checked_in,
            applicant: AdminApplicantBrief {
                id: applicant.pid,
                name: applicant.name.clone(),
                email: applicant.email.clone(),
                status: applicant.status.clone(),
                occupation_status: applicant.occupation_status.clone(),
                school_name: applicant.school_name.clone(),
                job_title: applicant.job_title.clone(),
                company_name: applicant.company_name.clone(),
                cloud_experience_band: applicant.cloud_experience_band.clone(),
                linkedin_url,
                facebook_url,
                invalid_linkedin_url,
                invalid_facebook_url,
            },
            applicant_attendance: row.applicant_attendance.into(),
            event: AdminRegistrationEventBrief {
                id: event.pid,
                title: event.title.clone(),
                status: event.status.clone(),
                starts_at: rfc3339(event.starts_at),
                capacity: event.capacity,
                registered_count: event.registered_count,
                seats_remaining: (event.capacity - event.registered_count).max(0),
            },
            application: AdminApplicationDetailView::from_opt(
                application,
                row.reviewer.as_ref(),
                row.approver.as_ref(),
                row.answers.clone(),
            ),
            review: AdminReviewHintsView {
                can_approve: row.can_approve,
                can_reject: row.can_reject,
                can_revoke: row.can_revoke,
                approve_blocked_reason: row.approve_blocked_reason.map(|r| r.as_str().to_string()),
                reject_blocked_reason: row.reject_blocked_reason.map(|r| r.as_str().to_string()),
                revoke_blocked_reason: row.revoke_blocked_reason.map(|r| r.as_str().to_string()),
            },
            active_restriction: row
                .active_restriction
                .as_ref()
                .map(ParticipationRestrictionView::from_row),
        })
    }
}
