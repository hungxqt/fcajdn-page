//! Admin check-in admission and attendance history views (`API-71`, `API-72`, plan §3).

use loco_rs::model::query::PageResponse;
use serde::Serialize;
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    errors::AppError,
    models::{
        event_check_ins::{AdmitReceipt, CheckInHistoryRow, CheckInMethod, CheckInSummary},
        event_participations::ParticipationType,
    },
    views::common::{rfc3339, ListMeta},
};

#[derive(Serialize, TS)]
pub struct CheckInParticipantView {
    pub name: String,
    #[serde(rename = "type")]
    #[ts(type = "'attendee' | 'speaker'")]
    pub participation_type: String,
}

#[derive(Serialize, TS)]
pub struct CheckInActorView {
    pub id: Uuid,
    pub name: String,
}

#[derive(Serialize, TS)]
pub struct CheckInReceiptView {
    pub id: Uuid,
    pub checked_in_at: String,
    #[ts(type = "'qr' | 'manual'")]
    pub method: &'static str,
    pub checked_in_by: CheckInActorView,
}

/// Response body of `POST /api/v1/admin/events/{event_id}/check-ins` (`API-71`).
///
/// Intentionally omits `Debug` so ticket codes and participant names cannot leak into logs.
#[derive(Serialize, TS)]
pub struct CheckInResponseView {
    #[ts(type = "'checked_in' | 'already_checked_in'")]
    pub result: &'static str,
    pub ticket_id: String,
    pub participant: CheckInParticipantView,
    pub check_in: CheckInReceiptView,
}

impl CheckInResponseView {
    /// Build `API-71` view: outer `ticket_id` and `participant` describe the presented ticket,
    /// while `check_in` always describes the original persisted admission receipt.
    ///
    /// # Errors
    /// Returns `AppError::Internal` if stored role or check-in method enums are corrupt.
    pub fn from_receipt(receipt: &AdmitReceipt) -> Result<Self, AppError> {
        let role: ParticipationType = receipt.presented_participation.participation_type.parse()?;
        let model = receipt.outcome.model();
        let method: CheckInMethod = model.method.parse()?;

        Ok(Self {
            result: receipt.outcome.result_str(),
            ticket_id: receipt.presented_ticket.ticket_code.clone(),
            participant: CheckInParticipantView {
                name: receipt.participant.name.clone(),
                participation_type: role.as_str().to_string(),
            },
            check_in: CheckInReceiptView {
                id: model.pid,
                checked_in_at: rfc3339(model.checked_in_at),
                method: method.as_str(),
                checked_in_by: CheckInActorView {
                    id: receipt.checked_in_by_user.pid,
                    name: receipt.checked_in_by_user.name.clone(),
                },
            },
        })
    }
}

#[derive(Serialize, TS)]
pub struct CheckInHistoryItemView {
    pub id: Uuid,
    pub ticket_id: String,
    pub participant: CheckInParticipantView,
    pub checked_in_at: String,
    #[ts(type = "'qr' | 'manual'")]
    pub method: &'static str,
    pub checked_in_by: CheckInActorView,
}

impl CheckInHistoryItemView {
    /// Convert a joined attendance history row into its allowlisted DTO (never exposing email).
    ///
    /// # Errors
    /// Returns `AppError::Internal` if stored check-in `method` is corrupt.
    pub fn from_row(row: CheckInHistoryRow) -> Result<Self, AppError> {
        let method: CheckInMethod = row.check_in.method.parse()?;
        Ok(Self {
            id: row.check_in.pid,
            ticket_id: row.ticket_code,
            participant: CheckInParticipantView {
                name: row.participant_name,
                participation_type: row.participant_type,
            },
            checked_in_at: rfc3339(row.check_in.checked_in_at),
            method: method.as_str(),
            checked_in_by: CheckInActorView {
                id: row.checked_in_by_pid,
                name: row.checked_in_by_name,
            },
        })
    }
}

#[derive(Serialize, TS)]
pub struct CheckInSummaryView {
    #[ts(type = "number")]
    pub checked_in_total: i64,
    #[ts(type = "number")]
    pub checked_in_attendees: i64,
    #[ts(type = "number")]
    pub checked_in_speakers: i64,
}

impl From<CheckInSummary> for CheckInSummaryView {
    fn from(s: CheckInSummary) -> Self {
        Self {
            checked_in_total: s.checked_in_total,
            checked_in_attendees: s.checked_in_attendees,
            checked_in_speakers: s.checked_in_speakers,
        }
    }
}

/// Response body of `GET /api/v1/admin/events/{event_id}/check-ins` (`API-72`).
#[derive(Serialize, TS)]
pub struct CheckInHistoryResponse {
    pub data: Vec<CheckInHistoryItemView>,
    pub meta: ListMeta,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
    pub summary: CheckInSummaryView,
}

impl CheckInHistoryResponse {
    /// Assemble offset paginated history items and whole-event summary.
    ///
    /// # Errors
    /// Propagates corrupt enum errors from [`CheckInHistoryItemView::from_row`].
    pub fn from_page_and_summary(
        page: PageResponse<CheckInHistoryRow>,
        summary: CheckInSummary,
    ) -> Result<Self, AppError> {
        Self::from_cursor_and_summary(page.page, ListMeta::from(page.meta), None, summary)
    }

    /// Assemble offset or keyset cursor history items with optional `next_cursor` and summary.
    ///
    /// # Errors
    /// Propagates corrupt enum errors from [`CheckInHistoryItemView::from_row`].
    pub fn from_cursor_and_summary(
        rows: Vec<CheckInHistoryRow>,
        meta: ListMeta,
        next_cursor: Option<String>,
        summary: CheckInSummary,
    ) -> Result<Self, AppError> {
        let data = rows
            .into_iter()
            .map(CheckInHistoryItemView::from_row)
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            data,
            meta,
            next_cursor,
            summary: CheckInSummaryView::from(summary),
        })
    }
}
