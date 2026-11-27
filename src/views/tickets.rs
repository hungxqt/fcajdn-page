//! Owner ticket response views (`API-70`, plan §3) and shared `Cache-Control: no-store` helper.

use axum::{
    http::{header::CACHE_CONTROL, HeaderValue},
    response::Response,
};
use chrono::Utc;
use serde::Serialize;
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    errors::AppError,
    models::{
        event_participations::ParticipationType,
        event_tickets::{
            check_in_window_bounds, format_qr_payload, Model as TicketModel, OwnTicketBundle,
            TicketBlockedReason,
        },
        users,
    },
    views::common::rfc3339,
};

/// Attach `Cache-Control: no-store` to every ticket and check-in HTTP response (including errors).
pub async fn with_no_store(mut resp: Response) -> Response {
    resp.headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    resp
}

#[derive(Serialize, TS)]
pub struct TicketParticipantView {
    pub name: String,
    #[serde(rename = "type")]
    #[ts(type = "'attendee' | 'speaker' | 'co_speaker'")]
    pub participation_type: String,
}

#[derive(Serialize, TS)]
pub struct TicketEventView {
    pub id: Uuid,
    pub title: String,
    pub starts_at: String,
    pub ends_at: String,
    pub timezone: String,
}

/// Response body of `GET /api/v1/me/participations/{participation_id}/ticket` (`API-70`).
///
/// Intentionally omits `Debug` so `ticket_id`, `qr_payload`, and `participant.name` cannot be
/// accidentally formatted into diagnostic logs.
#[derive(Serialize, TS)]
pub struct TicketView {
    pub ticket_id: String,
    pub qr_payload: String,
    pub participation_id: Uuid,
    pub participant: TicketParticipantView,
    pub event: TicketEventView,
    pub issued_at: String,
    #[ts(type = "'eligible' | 'ineligible'")]
    pub admission_status: &'static str,
    #[ts(
        type = "'participation_ineligible' | 'participant_suspended' | 'event_cancelled' | 'event_completed' | 'event_not_published' | 'event_ended' | null"
    )]
    pub blocked_reason: Option<&'static str>,
    pub check_in_opens_at: String,
    pub check_in_closes_at: String,
    pub checked_in_at: Option<String>,
}

impl TicketView {
    /// Build `API-70` view from a loaded owner ticket bundle and current authenticated user.
    ///
    /// # Errors
    /// Returns `AppError::Internal` if stored participation/event/account status enums are corrupt.
    pub fn from_bundle(bundle: &OwnTicketBundle, owner: &users::Model) -> Result<Self, AppError> {
        let role: ParticipationType = bundle.participation.participation_type.parse()?;
        let eligibility = TicketModel::evaluate_live_eligibility_with_ticket(
            &bundle.ticket,
            &bundle.participation,
            &bundle.event,
            owner,
            Utc::now(),
        )?;
        let (opens_at, closes_at) = check_in_window_bounds(&bundle.event);

        Ok(Self {
            ticket_id: bundle.ticket.ticket_code.clone(),
            qr_payload: format_qr_payload(&bundle.ticket.ticket_code),
            participation_id: bundle.participation.pid,
            participant: TicketParticipantView {
                name: owner.name.clone(),
                participation_type: role.as_str().to_string(),
            },
            event: TicketEventView {
                id: bundle.event.pid,
                title: bundle.event.title.clone(),
                starts_at: rfc3339(bundle.event.starts_at),
                ends_at: rfc3339(bundle.event.ends_at),
                timezone: bundle.event.timezone.clone(),
            },
            issued_at: rfc3339(bundle.ticket.issued_at),
            admission_status: eligibility.admission_status_str(),
            blocked_reason: eligibility
                .blocked_reason()
                .map(TicketBlockedReason::as_str),
            check_in_opens_at: rfc3339(opens_at.fixed_offset()),
            check_in_closes_at: rfc3339(closes_at.fixed_offset()),
            checked_in_at: bundle.checked_in_at.map(rfc3339),
        })
    }
}
