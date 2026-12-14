//! Views and DTOs for Check-In Kiosk Mode and Name Badge Export (`P3-F02`).

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;
use validator::Validate;

use crate::{
    models::event_kiosk_configs::BadgeLayout,
    services::{
        check_in_kiosk::{
            KioskConfigSnapshot, KioskLockOutcome, KioskLookupEntry, UpsertKioskConfigInput,
        },
        name_badges::{BadgeExportOutcome, BadgeRecord, BadgeRoleKind},
    },
    views::common::{rfc3339, PageMeta},
};

#[derive(Debug, Serialize, TS)]
pub struct KioskEventSummaryView {
    pub id: Uuid,
    pub title: String,
    pub status: String,
    pub starts_at: String,
    pub ends_at: String,
    pub check_in_opens_at: String,
    pub check_in_closes_at: String,
    pub sync_closes_at: String,
}

#[derive(Debug, Serialize, TS)]
pub struct KioskConfigView {
    pub event: KioskEventSummaryView,
    pub has_exit_pin: bool,
    pub pin_set_at: Option<String>,
    pub auto_reset_seconds: i16,
    pub allow_manual_lookup: bool,
    pub allow_badge_print: bool,
    pub default_badge_layout: BadgeLayout,
    pub session_locked_to_event: bool,
}

impl From<KioskConfigSnapshot> for KioskConfigView {
    fn from(snap: KioskConfigSnapshot) -> Self {
        Self {
            event: KioskEventSummaryView {
                id: snap.event.pid,
                title: snap.event.title,
                status: snap.event.status,
                starts_at: rfc3339(snap.event.starts_at),
                ends_at: rfc3339(snap.event.ends_at),
                check_in_opens_at: rfc3339(snap.check_in_opens_at.fixed_offset()),
                check_in_closes_at: rfc3339(snap.check_in_closes_at.fixed_offset()),
                sync_closes_at: rfc3339(snap.sync_closes_at.fixed_offset()),
            },
            has_exit_pin: snap.has_exit_pin,
            pin_set_at: snap.pin_set_at.map(rfc3339),
            auto_reset_seconds: snap.auto_reset_seconds,
            allow_manual_lookup: snap.allow_manual_lookup,
            allow_badge_print: snap.allow_badge_print,
            default_badge_layout: snap.default_badge_layout,
            session_locked_to_event: snap.session_locked_to_event,
        }
    }
}

/// Configuration payload for `PUT /api/v1/admin/events/{event_id}/kiosk/config`.
///
/// Intentionally omits `Debug` so raw exit PINs cannot be logged.
#[derive(Deserialize, Validate, TS)]
#[serde(deny_unknown_fields)]
pub struct UpsertKioskConfigRequest {
    #[ts(optional)]
    pub exit_pin: Option<String>,
    pub auto_reset_seconds: i16,
    pub allow_manual_lookup: bool,
    pub allow_badge_print: bool,
    pub default_badge_layout: BadgeLayout,
}

impl From<UpsertKioskConfigRequest> for UpsertKioskConfigInput {
    fn from(req: UpsertKioskConfigRequest) -> Self {
        Self {
            exit_pin: req.exit_pin,
            auto_reset_seconds: req.auto_reset_seconds,
            allow_manual_lookup: req.allow_manual_lookup,
            allow_badge_print: req.allow_badge_print,
            default_badge_layout: req.default_badge_layout,
        }
    }
}

#[derive(Debug, Serialize, TS)]
pub struct KioskLockResponse {
    pub locked_event_id: Uuid,
    pub locked_at: String,
}

impl From<KioskLockOutcome> for KioskLockResponse {
    fn from(outcome: KioskLockOutcome) -> Self {
        Self {
            locked_event_id: outcome.locked_event_id,
            locked_at: rfc3339(outcome.locked_at),
        }
    }
}

/// Unlock payload for `POST /api/v1/admin/events/{event_id}/kiosk/unlock`.
///
/// Intentionally omits `Debug` so raw PINs and passwords cannot be logged.
#[derive(Deserialize, Validate, TS)]
#[serde(deny_unknown_fields)]
pub struct UnlockKioskRequest {
    #[ts(type = "'pin' | 'password'")]
    pub method: String,
    #[ts(optional)]
    pub pin: Option<String>,
    #[ts(optional)]
    pub password: Option<String>,
}

/// Masked guest lookup row for kiosk check-in (`P3-F02`).
#[derive(Serialize, TS)]
pub struct KioskLookupItemView {
    pub participation_id: Uuid,
    pub name: String,
    pub masked_email: String,
    pub affiliation: Option<String>,
    pub ticket_last4: String,
    #[serde(rename = "type")]
    #[ts(type = "'attendee' | 'speaker' | 'co_speaker'")]
    pub participation_type: String,
    pub checked_in_at: Option<String>,
}

impl From<KioskLookupEntry> for KioskLookupItemView {
    fn from(entry: KioskLookupEntry) -> Self {
        Self {
            participation_id: entry.participation_id,
            name: entry.name,
            masked_email: entry.masked_email,
            affiliation: entry.affiliation,
            ticket_last4: entry.ticket_last4,
            participation_type: entry.participation_type,
            checked_in_at: entry.checked_in_at.map(rfc3339),
        }
    }
}

#[derive(Serialize, TS)]
pub struct KioskLookupResponse {
    pub data: Vec<KioskLookupItemView>,
}

/// Name badge print item (`P3-F02`). Intentionally omits `Debug` because it carries `ticket_id`
/// and `qr_payload`.
#[derive(Serialize, TS)]
pub struct BadgeItemView {
    pub user_id: Uuid,
    pub participation_id: Option<Uuid>,
    pub display_name: String,
    pub role: BadgeRoleKind,
    pub role_label: String,
    pub secondary_role: Option<BadgeRoleKind>,
    pub secondary_role_label: Option<String>,
    pub company_name: Option<String>,
    pub job_title: Option<String>,
    pub affiliation: Option<String>,
    pub ticket_id: Option<String>,
    pub qr_payload: Option<String>,
    pub checked_in: bool,
    pub checked_in_at: Option<String>,
}

impl From<BadgeRecord> for BadgeItemView {
    fn from(record: BadgeRecord) -> Self {
        Self {
            user_id: record.user_pid,
            participation_id: record.participation_id,
            display_name: record.display_name,
            role: record.role,
            role_label: record.role.label().to_string(),
            secondary_role: record.secondary_role,
            secondary_role_label: record.secondary_role.map(|r| r.label().to_string()),
            company_name: record.company_name,
            job_title: record.job_title,
            affiliation: record.affiliation,
            ticket_id: record.ticket_id,
            qr_payload: record.qr_payload,
            checked_in: record.checked_in,
            checked_in_at: record.checked_in_at.map(rfc3339),
        }
    }
}

/// Response body for `GET /api/v1/admin/events/{event_id}/badges` (`P3-F02`).
#[derive(Serialize, TS)]
pub struct BadgeRosterResponse {
    pub event_id: Uuid,
    pub event_title: String,
    pub default_layout: BadgeLayout,
    pub meta: PageMeta,
    pub data: Vec<BadgeItemView>,
}

impl From<BadgeExportOutcome> for BadgeRosterResponse {
    fn from(outcome: BadgeExportOutcome) -> Self {
        Self {
            event_id: outcome.event_id,
            event_title: outcome.event_title,
            default_layout: outcome.default_layout,
            meta: PageMeta {
                page: outcome.page,
                page_size: outcome.page_size,
                total_pages: outcome.total_pages,
                total_items: outcome.total_items,
            },
            data: outcome.items.into_iter().map(BadgeItemView::from).collect(),
        }
    }
}
