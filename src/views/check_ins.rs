//! Admin check-in admission and attendance history views (`API-71`, `API-72`, plan §3).

use loco_rs::model::query::PageResponse;
use serde::Serialize;
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    errors::AppError,
    models::{
        event_check_ins::{
            AdmitReceipt, CheckInGuestRow, CheckInHistoryRow, CheckInMethod, CheckInPackData,
            CheckInPackEntry, CheckInProgress, CheckInSummary, SyncBatchOutcome,
            SyncCheckInItemResult, SyncOutcomeKind,
        },
        event_participations::ParticipationType,
    },
    views::common::{rfc3339, ListMeta},
};

#[derive(Serialize, TS)]
pub struct CheckInGuestView {
    pub id: Uuid,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub user_id: Option<Uuid>,
    pub name: String,
    pub email: String,
    #[serde(rename = "type")]
    #[ts(type = "'attendee' | 'speaker' | 'co_speaker'")]
    pub participation_type: String,
    pub status: String,
    pub checked_in_at: Option<String>,
    pub eligible: bool,
}

#[derive(Serialize, TS)]
pub struct CheckInGuestsResponse {
    pub data: Vec<CheckInGuestView>,
}

impl CheckInGuestsResponse {
    pub fn from_rows(rows: Vec<(CheckInGuestRow, bool)>, include_user_id: bool) -> Self {
        Self {
            data: rows
                .into_iter()
                .map(|(row, eligible)| CheckInGuestView {
                    id: row.id,
                    user_id: include_user_id.then_some(row.user_pid),
                    name: row.name,
                    email: row.email,
                    participation_type: row.participation_type,
                    status: row.status,
                    checked_in_at: row.checked_in_at.map(rfc3339),
                    eligible,
                })
                .collect(),
        }
    }
}

#[derive(Serialize, TS)]
pub struct CheckInProgressView {
    #[ts(type = "number")]
    pub checked_in_attendees: i64,
    #[ts(type = "number")]
    pub confirmed_attendees: i64,
    #[ts(type = "number")]
    pub checked_in_speakers: i64,
    #[ts(type = "number")]
    pub approved_speakers: i64,
}

impl From<CheckInProgress> for CheckInProgressView {
    fn from(progress: CheckInProgress) -> Self {
        Self {
            checked_in_attendees: progress.checked_in_attendees,
            confirmed_attendees: progress.confirmed_attendees,
            checked_in_speakers: progress.checked_in_speakers,
            approved_speakers: progress.approved_speakers,
        }
    }
}

#[derive(Serialize, TS)]
pub struct CheckInParticipantView {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub user_id: Option<Uuid>,
    #[serde(rename = "type")]
    #[ts(type = "'attendee' | 'speaker' | 'co_speaker'")]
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
    #[ts(type = "'qr' | 'manual' | 'manual_search'")]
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
    /// Returns `AppError::Internal` if the stored participation role is invalid.
    pub fn from_receipt(receipt: &AdmitReceipt) -> Result<Self, AppError> {
        let role: ParticipationType = receipt.presented_participation.participation_type.parse()?;
        let model = receipt.outcome.model();
        let method = CheckInMethod::from_stored(&model.method);

        Ok(Self {
            result: receipt.outcome.result_str(),
            ticket_id: receipt.presented_ticket.ticket_code.clone(),
            participant: CheckInParticipantView {
                name: receipt.participant.name.clone(),
                user_id: None,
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
    #[ts(type = "'qr' | 'manual' | 'manual_search'")]
    pub method: &'static str,
    pub checked_in_by: CheckInActorView,
    /// Server time of the offline sync that recorded this row; `null` for online admissions.
    pub synced_at: Option<String>,
}

impl CheckInHistoryItemView {
    /// Convert a joined attendance history row into its allowlisted DTO (never exposing email).
    #[must_use]
    pub fn from_row(row: CheckInHistoryRow, include_user_id: bool) -> Self {
        let method = CheckInMethod::from_stored(&row.check_in.method);
        Self {
            id: row.check_in.pid,
            ticket_id: row.ticket_code,
            participant: CheckInParticipantView {
                name: row.participant_name,
                user_id: include_user_id.then_some(row.participant_pid),
                participation_type: row.participant_type,
            },
            checked_in_at: rfc3339(row.check_in.checked_in_at),
            method: method.as_str(),
            checked_in_by: CheckInActorView {
                id: row.checked_in_by_pid,
                name: row.checked_in_by_name,
            },
            synced_at: row.check_in.synced_at.map(rfc3339),
        }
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
    #[must_use]
    pub fn from_page_and_summary(
        page: PageResponse<CheckInHistoryRow>,
        summary: CheckInSummary,
    ) -> Self {
        Self::from_cursor_and_summary(page.page, ListMeta::from(page.meta), None, summary, false)
    }

    /// Assemble offset or keyset cursor history items with optional `next_cursor` and summary.
    #[must_use]
    pub fn from_cursor_and_summary(
        rows: Vec<CheckInHistoryRow>,
        meta: ListMeta,
        next_cursor: Option<String>,
        summary: CheckInSummary,
        include_user_id: bool,
    ) -> Self {
        Self {
            data: rows
                .into_iter()
                .map(|row| CheckInHistoryItemView::from_row(row, include_user_id))
                .collect(),
            meta,
            next_cursor,
            summary: CheckInSummaryView::from(summary),
        }
    }
}

/// Event metadata & admission/sync windows in `GET /api/v1/admin/events/{event_id}/check-in-pack` (`API-134`).
#[derive(Debug, Serialize, TS)]
pub struct CheckInPackEventView {
    pub id: Uuid,
    pub title: String,
    pub starts_at: String,
    pub ends_at: String,
    pub check_in_opens_at: String,
    pub check_in_closes_at: String,
    pub sync_closes_at: String,
}

/// One PII-minimized ticket verification entry (`API-134`, `P3-F02`). Intentionally omits `Debug`,
/// plaintext emails, and plaintext ticket codes so cached entries contain only SHA-256 hashes,
/// display names, masked emails, and optional affiliation.
#[derive(Serialize, TS)]
pub struct CheckInPackEntryView {
    pub ticket_code_hash: String,
    pub participant_name: String,
    pub masked_email: String,
    pub affiliation: Option<String>,
    #[serde(rename = "type")]
    #[ts(type = "'attendee' | 'speaker' | 'co_speaker'")]
    pub participation_type: String,
    pub checked_in_at: Option<String>,
}

impl From<CheckInPackEntry> for CheckInPackEntryView {
    fn from(entry: CheckInPackEntry) -> Self {
        Self {
            ticket_code_hash: entry.ticket_code_hash,
            participant_name: entry.participant_name,
            masked_email: entry.masked_email,
            affiliation: entry.affiliation,
            participation_type: entry.participation_type,
            checked_in_at: entry.checked_in_at.map(rfc3339),
        }
    }
}

/// Response body of `GET /api/v1/admin/events/{event_id}/check-in-pack` (`API-134`).
/// Intentionally omits `Debug` to prevent participant list logging.
#[derive(Serialize, TS)]
pub struct CheckInPackResponse {
    pub event: CheckInPackEventView,
    pub generated_at: String,
    pub entries: Vec<CheckInPackEntryView>,
}

impl From<CheckInPackData> for CheckInPackResponse {
    fn from(pack: CheckInPackData) -> Self {
        Self {
            event: CheckInPackEventView {
                id: pack.event.pid,
                title: pack.event.title,
                starts_at: rfc3339(pack.event.starts_at),
                ends_at: rfc3339(pack.event.ends_at),
                check_in_opens_at: rfc3339(pack.opens_at.fixed_offset()),
                check_in_closes_at: rfc3339(pack.closes_at.fixed_offset()),
                sync_closes_at: rfc3339(pack.sync_closes_at.fixed_offset()),
            },
            generated_at: rfc3339(pack.generated_at.fixed_offset()),
            entries: pack
                .entries
                .into_iter()
                .map(CheckInPackEntryView::from)
                .collect(),
        }
    }
}

/// Per-entry reconciliation result returned by `POST /api/v1/admin/events/{event_id}/check-ins/sync` (`API-135`).
/// Intentionally omits `Debug` because it contains `ticket_id` and participant receipt data.
#[derive(Serialize, TS)]
pub struct SyncCheckInItemView {
    pub ticket_id: String,
    #[ts(type = "'checked_in' | 'already_checked_in' | 'conflict'")]
    pub outcome: &'static str,
    pub reason: Option<&'static str>,
    pub receipt: Option<CheckInResponseView>,
}

impl SyncCheckInItemView {
    /// Convert a batch sync item result into its serialized view.
    ///
    /// # Errors
    /// Propagates internal enum conversion errors from [`CheckInResponseView::from_receipt`].
    pub fn from_result(item: SyncCheckInItemResult) -> Result<Self, AppError> {
        let outcome = match item.outcome {
            SyncOutcomeKind::CheckedIn => "checked_in",
            SyncOutcomeKind::AlreadyCheckedIn => "already_checked_in",
            SyncOutcomeKind::Conflict => "conflict",
        };
        let receipt = item
            .receipt
            .as_ref()
            .map(CheckInResponseView::from_receipt)
            .transpose()?;
        Ok(Self {
            ticket_id: item.ticket_id,
            outcome,
            reason: item.reason,
            receipt,
        })
    }
}

/// Batch reconciliation response returned by `POST /api/v1/admin/events/{event_id}/check-ins/sync` (`API-135`).
/// Intentionally omits `Debug`.
#[derive(Serialize, TS)]
pub struct SyncCheckInsResponse {
    #[ts(type = "number")]
    pub checked_in_count: usize,
    #[ts(type = "number")]
    pub already_checked_in_count: usize,
    #[ts(type = "number")]
    pub conflict_count: usize,
    pub results: Vec<SyncCheckInItemView>,
    pub summary: CheckInSummaryView,
}

impl SyncCheckInsResponse {
    /// Assemble batch reconciliation totals, ordered item outcomes, and refreshed summary.
    ///
    /// # Errors
    /// Propagates errors from [`SyncCheckInItemView::from_result`].
    pub fn from_outcome(outcome: SyncBatchOutcome) -> Result<Self, AppError> {
        let mut results = Vec::with_capacity(outcome.results.len());
        for item in outcome.results {
            results.push(SyncCheckInItemView::from_result(item)?);
        }
        Ok(Self {
            checked_in_count: outcome.checked_in_count,
            already_checked_in_count: outcome.already_checked_in_count,
            conflict_count: outcome.conflict_count,
            results,
            summary: CheckInSummaryView::from(outcome.summary),
        })
    }
}
