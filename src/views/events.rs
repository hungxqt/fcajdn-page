//! `EventView` (design 8.6). Ids are `pid` UUIDs, times are RFC 3339 UTC with a `Z` suffix, absent
//! values are `null` (never omitted). No numeric ids, no emails.

use serde::Serialize;
use uuid::Uuid;

use crate::{
    authz::policies,
    models::{
        _entities::{event_registrations, events, speaker_profiles, users},
        event_registrations::RegistrationStatus,
    },
    views::common::rfc3339,
};

/// `speaker {id, name, headline}`; `headline` is `null` when the speaker has no profile row.
#[derive(Debug, Clone, Serialize)]
pub struct SpeakerBrief {
    pub id: Uuid,
    pub name: String,
    pub headline: Option<String>,
}

impl SpeakerBrief {
    #[must_use]
    pub fn new(user: &users::Model, profile: Option<&speaker_profiles::Model>) -> Self {
        Self {
            id: user.pid,
            name: user.name.clone(),
            headline: profile.map(|p| p.headline.clone()),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct LocationView {
    #[serde(rename = "type")]
    pub kind: String,
    pub venue_name: Option<String>,
    pub venue_address: Option<String>,
    pub online_url: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ViewerView {
    pub registration_id: Option<Uuid>,
    pub registration_status: Option<String>,
    pub can_manage: bool,
}

#[derive(Debug, Serialize)]
pub struct EventView {
    pub id: Uuid,
    pub title: String,
    pub description: String,
    pub status: String,
    pub starts_at: String,
    pub ends_at: String,
    pub timezone: String,
    pub location: LocationView,
    pub capacity: i32,
    pub registered_count: i32,
    pub seats_remaining: i32,
    pub registration_closes_at: Option<String>,
    pub cancellation_deadline: Option<String>,
    pub speaker: Option<SpeakerBrief>,
    pub published_at: Option<String>,
    pub cancelled_at: Option<String>,
    pub cancellation_reason: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub viewer: Option<ViewerView>,
}

impl EventView {
    /// `viewer_can_manage` is `None` for a guest (`viewer: null`, no `online_url`).
    /// `registration` is the viewer's own registration for this event in any status (R8); a
    /// `registered` one reveals `online_url`.
    #[must_use]
    pub fn new(
        event: &events::Model,
        speaker: Option<SpeakerBrief>,
        viewer_can_manage: Option<bool>,
        registration: Option<&event_registrations::Model>,
    ) -> Self {
        let has_registered =
            registration.is_some_and(|r| r.status == RegistrationStatus::Registered.as_str());
        let show_online_url = viewer_can_manage
            .is_some_and(|manage| policies::can_view_online_url(manage, has_registered));
        Self {
            id: event.pid,
            title: event.title.clone(),
            description: event.description.clone(),
            status: event.status.clone(),
            starts_at: rfc3339(event.starts_at),
            ends_at: rfc3339(event.ends_at),
            timezone: event.timezone.clone(),
            location: LocationView {
                kind: event.location_type.clone(),
                venue_name: event.venue_name.clone(),
                venue_address: event.venue_address.clone(),
                online_url: event.online_url.clone().filter(|_| show_online_url),
            },
            capacity: event.capacity,
            registered_count: event.registered_count,
            seats_remaining: event.capacity - event.registered_count,
            registration_closes_at: event.registration_closes_at.map(rfc3339),
            cancellation_deadline: event.cancellation_deadline.map(rfc3339),
            speaker,
            published_at: event.published_at.map(rfc3339),
            cancelled_at: event.cancelled_at.map(rfc3339),
            cancellation_reason: event.cancellation_reason.clone(),
            created_at: rfc3339(event.created_at),
            updated_at: rfc3339(event.updated_at),
            viewer: viewer_can_manage.map(|can_manage| ViewerView {
                registration_id: registration.map(|r| r.pid),
                registration_status: registration.map(|r| r.status.clone()),
                can_manage,
            }),
        }
    }
}

/// A list item: `EventView` without `description` and `viewer`; `location.online_url` is always
/// `null` (design 8.6.1), the link only travels in the detail view.
#[derive(Debug, Serialize)]
pub struct EventSummaryView {
    pub id: Uuid,
    pub title: String,
    pub status: String,
    pub starts_at: String,
    pub ends_at: String,
    pub timezone: String,
    pub location: LocationView,
    pub capacity: i32,
    pub registered_count: i32,
    pub seats_remaining: i32,
    pub registration_closes_at: Option<String>,
    pub cancellation_deadline: Option<String>,
    pub speaker: Option<SpeakerBrief>,
    pub published_at: Option<String>,
    pub cancelled_at: Option<String>,
    pub cancellation_reason: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl EventSummaryView {
    #[must_use]
    pub fn new(event: &events::Model, speaker: Option<SpeakerBrief>) -> Self {
        Self {
            id: event.pid,
            title: event.title.clone(),
            status: event.status.clone(),
            starts_at: rfc3339(event.starts_at),
            ends_at: rfc3339(event.ends_at),
            timezone: event.timezone.clone(),
            location: LocationView {
                kind: event.location_type.clone(),
                venue_name: event.venue_name.clone(),
                venue_address: event.venue_address.clone(),
                online_url: None,
            },
            capacity: event.capacity,
            registered_count: event.registered_count,
            seats_remaining: event.capacity - event.registered_count,
            registration_closes_at: event.registration_closes_at.map(rfc3339),
            cancellation_deadline: event.cancellation_deadline.map(rfc3339),
            speaker,
            published_at: event.published_at.map(rfc3339),
            cancelled_at: event.cancelled_at.map(rfc3339),
            cancellation_reason: event.cancellation_reason.clone(),
            created_at: rfc3339(event.created_at),
            updated_at: rfc3339(event.updated_at),
        }
    }
}
