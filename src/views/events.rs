//! `EventView` (design 8.6). Ids are `pid` UUIDs, times are RFC 3339 UTC with a `Z` suffix, absent
//! values are `null` (never omitted). No numeric ids, no emails.

use chrono::Utc;
use serde::Serialize;
use uuid::Uuid;

use crate::{authz::policies, models::_entities::events, views::common::rfc3339};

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

#[derive(Debug, Serialize)]
pub struct RegistrationWindowView {
    pub closes_at: Option<String>,
    pub is_open: bool,
    /// v1.7: the window is open and the event is full or has an eligible waiting list (never a
    /// waiting-list size).
    pub waitlist_available: bool,
}

fn build_registration_window(
    event: &events::Model,
    now: chrono::DateTime<Utc>,
    waitlist_available: bool,
) -> RegistrationWindowView {
    let deadline = event
        .registration_closes_at
        .unwrap_or(event.starts_at)
        .to_utc();
    RegistrationWindowView {
        closes_at: event.registration_closes_at.map(rfc3339),
        is_open: event.status == "published" && now < deadline,
        waitlist_available,
    }
}

fn build_speaker_application_window(
    event: &events::Model,
    now: chrono::DateTime<Utc>,
) -> SpeakerApplicationWindowView {
    let deadline = event
        .speaker_application_closes_at
        .unwrap_or(event.starts_at)
        .to_utc();
    SpeakerApplicationWindowView {
        enabled: event.speaker_applications_enabled,
        closes_at: event.speaker_application_closes_at.map(rfc3339),
        is_open: event.status == "published"
            && event.speaker_applications_enabled
            && now < deadline,
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ViewerParticipationView {
    #[serde(rename = "type")]
    pub kind: String,
    pub status: String,
    pub effective_status: String,
    pub registration_id: Option<Uuid>,
    pub submission_id: Option<Uuid>,
    /// 1-based FIFO position for the viewer's own `waitlisted` row, otherwise `null` (v1.7).
    pub waitlist_position: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct ViewerView {
    pub participation: Option<ViewerParticipationView>,
    pub can_manage: bool,
    /// v1.7: `waitlist_available`, no active participation and an active actor.
    pub can_join_waitlist: bool,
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
    pub registration_window: RegistrationWindowView,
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
        waitlist_available: bool,
        can_join_waitlist: bool,
    ) -> Self {
        let show_online_url = policies::can_view_online_url(
            viewer_is_admin,
            viewer_participation
                .as_ref()
                .map(|p| (p.kind.as_str(), p.status.as_str())),
        );

        let now = Utc::now();
        let registration_window = build_registration_window(event, now, waitlist_available);
        let speaker_application_window = build_speaker_application_window(event, now);

        let viewer = if is_guest {
            None
        } else {
            Some(ViewerView {
                participation: viewer_participation,
                can_manage: viewer_is_admin,
                can_join_waitlist,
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
            registration_window,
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
    pub registration_window: RegistrationWindowView,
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
    pub fn new(event: &events::Model, waitlist_available: bool) -> Self {
        let now = Utc::now();
        let registration_window = build_registration_window(event, now, waitlist_available);
        let speaker_application_window = build_speaker_application_window(event, now);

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
            registration_window,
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

/// Admin detail view (`API-31`, `API-32`, `API-34`, `API-35`): `EventView` plus
/// `pending_application_count` and `waitlisted_count` (never exposed on public `EventView` per
/// design 8.5.1). The embedded `viewer.can_join_waitlist` is always `false`: the admin views are
/// not a join decision surface.
#[derive(Debug, Serialize)]
pub struct AdminEventView {
    #[serde(flatten)]
    pub event: EventView,
    pub pending_application_count: i64,
    pub waitlisted_count: i64,
}

impl AdminEventView {
    #[must_use]
    pub fn new(
        event: &events::Model,
        pending_application_count: i64,
        waitlisted_count: i64,
        waitlist_available: bool,
    ) -> Self {
        Self {
            event: EventView::new(event, true, None, false, waitlist_available, false),
            pending_application_count,
            waitlisted_count,
        }
    }
}

/// Admin list item (`API-30`): `EventSummaryView` plus `pending_application_count` and
/// `waitlisted_count`.
#[derive(Debug, Serialize)]
pub struct AdminEventSummaryView {
    #[serde(flatten)]
    pub event: EventSummaryView,
    pub pending_application_count: i64,
    pub waitlisted_count: i64,
}

impl AdminEventSummaryView {
    #[must_use]
    pub fn new(
        event: &events::Model,
        pending_application_count: i64,
        waitlisted_count: i64,
        waitlist_available: bool,
    ) -> Self {
        Self {
            event: EventSummaryView::new(event, waitlist_available),
            pending_application_count,
            waitlisted_count,
        }
    }
}
