//! Response DTOs for RSVP reconfirmation (`P1-F04`).
//!
//! `RsvpReconfirmationInspectView` is strictly zero-PII: unauthenticated callers holding an email
//! token never learn recipient email, name, user UUID, or ticket code.

use serde::Serialize;
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    services::rsvp_reconfirmation::{ActionOutcome, InspectOutcome},
    views::common::rfc3339,
};

#[derive(Debug, Serialize, TS)]
pub struct RsvpReconfirmationInspectView {
    pub event_id: Uuid,
    pub event_title: String,
    pub starts_at: String,
    pub ends_at: String,
    pub timezone: String,
    #[ts(type = "'in_person' | 'online' | 'hybrid'")]
    pub location_type: String,
    pub venue_name: Option<String>,
    #[ts(type = "'not_requested' | 'pending' | 'confirmed' | 'released' | 'auto_released'")]
    pub reconfirmation_status: String,
    pub participation_status: String,
    pub can_confirm: bool,
    pub can_release: bool,
    pub auto_release_enabled: bool,
    pub auto_release_deadline_at: Option<String>,
    pub has_checked_in: bool,
}

impl From<InspectOutcome> for RsvpReconfirmationInspectView {
    fn from(o: InspectOutcome) -> Self {
        Self {
            event_id: o.event_id,
            event_title: o.event_title,
            starts_at: rfc3339(o.starts_at.fixed_offset()),
            ends_at: rfc3339(o.ends_at.fixed_offset()),
            timezone: o.timezone,
            location_type: o.location_type.as_str().to_string(),
            venue_name: o.venue_name,
            reconfirmation_status: o.reconfirmation_status.as_str().to_string(),
            participation_status: o.participation_status,
            can_confirm: o.can_confirm,
            can_release: o.can_release,
            auto_release_enabled: o.auto_release_enabled,
            auto_release_deadline_at: o
                .auto_release_deadline_at
                .map(|d| rfc3339(d.fixed_offset())),
            has_checked_in: o.has_checked_in,
        }
    }
}

#[derive(Debug, Serialize, TS)]
pub struct RsvpReconfirmationResponseView {
    #[ts(type = "'not_requested' | 'pending' | 'confirmed' | 'released' | 'auto_released'")]
    pub reconfirmation_status: String,
    pub participation_status: String,
    pub ticket_invalidated: bool,
    pub event_id: Uuid,
    pub event_title: String,
    pub already_applied: bool,
}

impl From<ActionOutcome> for RsvpReconfirmationResponseView {
    fn from(o: ActionOutcome) -> Self {
        Self {
            reconfirmation_status: o.reconfirmation_status.as_str().to_string(),
            participation_status: o.participation_status,
            ticket_invalidated: o.ticket_invalidated,
            event_id: o.event_id,
            event_title: o.event_title,
            already_applied: o.already_applied,
        }
    }
}
