//! `EventView` (design 8.6). Ids are `pid` UUIDs, times are RFC 3339 UTC with a `Z` suffix, absent
//! values are `null` (never omitted). No numeric ids, no emails.

use chrono::Utc;
use serde::Serialize;
use uuid::Uuid;

use crate::{
    authz::policies,
    models::{
        _entities::events,
        event_participations::{ParticipationType, RegistrationStatus, SpeakerParticipationStatus},
    },
    views::common::rfc3339,
};

#[derive(Debug, Serialize)]
pub struct LocationView {
    #[serde(rename = "type")]
    pub kind: String,
    pub venue_name: Option<String>,
    pub venue_address: Option<String>,
    pub online_url: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct SpeakerApplicationWindowView {
    pub enabled: bool,
    pub closes_at: Option<String>,
    pub is_open: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ViewerParticipationView {
    #[serde(rename = "type")]
    pub kind: String,
    pub status: String,
    pub registration_id: Option<Uuid>,
    pub submission_id: Option<Uuid>,
}

#[derive(Debug, Serialize)]
pub struct ViewerView {
    pub participation: Option<ViewerParticipationView>,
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
    pub speaker_application_window: SpeakerApplicationWindowView,
    pub speaker_materials_closes_at: Option<String>,
    pub max_speakers: Option<i32>,
    pub approved_speaker_count: i32,
    pub published_at: Option<String>,
    pub cancelled_at: Option<String>,
    pub cancellation_reason: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub viewer: Option<ViewerView>,
}

impl EventView {
    #[must_use]
    pub fn new(
        event: &events::Model,
        viewer_is_admin: bool,
        viewer_participation: Option<ViewerParticipationView>,
        is_guest: bool,
    ) -> Self {
        let has_registered = viewer_participation.as_ref().is_some_and(|p| {
            (p.kind == ParticipationType::Attendee.as_str()
                && p.status == RegistrationStatus::Registered.as_str())
                || (p.kind == ParticipationType::Speaker.as_str()
                    && p.status == SpeakerParticipationStatus::Approved.as_str())
        });
        let show_online_url = policies::can_view_online_url(viewer_is_admin, has_registered);

        let window_deadline = event
            .speaker_application_closes_at
            .unwrap_or(event.starts_at)
            .to_utc();
        let is_window_open = event.status == "published"
            && event.speaker_applications_enabled
            && Utc::now() < window_deadline;

        let speaker_application_window = SpeakerApplicationWindowView {
            enabled: event.speaker_applications_enabled,
            closes_at: event.speaker_application_closes_at.map(rfc3339),
            is_open: is_window_open,
        };

        let viewer = if is_guest {
            None
        } else {
            Some(ViewerView {
                participation: viewer_participation,
                can_manage: viewer_is_admin,
            })
        };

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
            speaker_application_window,
            speaker_materials_closes_at: event.speaker_materials_closes_at.map(rfc3339),
            max_speakers: event.max_speakers,
            approved_speaker_count: event.approved_speaker_count,
            published_at: event.published_at.map(rfc3339),
            cancelled_at: event.cancelled_at.map(rfc3339),
            cancellation_reason: event.cancellation_reason.clone(),
            created_at: rfc3339(event.created_at),
            updated_at: rfc3339(event.updated_at),
            viewer,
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
    pub speaker_application_window: SpeakerApplicationWindowView,
    pub speaker_materials_closes_at: Option<String>,
    pub max_speakers: Option<i32>,
    pub approved_speaker_count: i32,
    pub published_at: Option<String>,
    pub cancelled_at: Option<String>,
    pub cancellation_reason: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl EventSummaryView {
    #[must_use]
    pub fn new(event: &events::Model) -> Self {
        let window_deadline = event
            .speaker_application_closes_at
            .unwrap_or(event.starts_at)
            .to_utc();
        let is_window_open = event.status == "published"
            && event.speaker_applications_enabled
            && Utc::now() < window_deadline;

        let speaker_application_window = SpeakerApplicationWindowView {
            enabled: event.speaker_applications_enabled,
            closes_at: event.speaker_application_closes_at.map(rfc3339),
            is_open: is_window_open,
        };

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
            speaker_application_window,
            speaker_materials_closes_at: event.speaker_materials_closes_at.map(rfc3339),
            max_speakers: event.max_speakers,
            approved_speaker_count: event.approved_speaker_count,
            published_at: event.published_at.map(rfc3339),
            cancelled_at: event.cancelled_at.map(rfc3339),
            cancellation_reason: event.cancellation_reason.clone(),
            created_at: rfc3339(event.created_at),
            updated_at: rfc3339(event.updated_at),
        }
    }
}
