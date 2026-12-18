//! `EventView` (design 8.6). Ids are `pid` UUIDs, times are RFC 3339 UTC with a `Z` suffix, absent
//! values are `null` (never omitted). No numeric ids, no emails.

use chrono::Utc;
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    authz::{policies, EventStaffRole},
    models::_entities::{event_banners, events},
    services::events::{AdminEventCounts, AdminEventRow},
    views::common::rfc3339,
    views::event_series::EventSeriesSummaryView,
};

/// Public metadata for an active event cover banner (`API-14`, `API-15`, `API-30..32`, `API-89..90`,
/// Finding 7 §3.1). Never exposes `object_key`, `sha256`, or `uploaded_by`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct EventBannerView {
    pub id: Uuid,
    pub url: String,
    pub content_type: String,
    pub width: i32,
    pub height: i32,
    #[ts(type = "number")]
    pub size_bytes: i64,
    pub updated_at: String,
}

impl EventBannerView {
    /// Build an `EventBannerView` from an active `event_banners::Model`. Returns `None` for
    /// non-active rows so `pending`/`retired` rows never leak as an active banner.
    #[must_use]
    pub fn from_model(event_pid: Uuid, banner: &event_banners::Model) -> Option<Self> {
        if banner.status != "active" {
            return None;
        }
        Some(Self {
            id: banner.pid,
            url: format!("/api/v1/events/{event_pid}/banner/{}", banner.pid),
            content_type: banner.content_type.clone(),
            width: banner.width,
            height: banner.height,
            size_bytes: banner.size_bytes,
            updated_at: rfc3339(banner.updated_at),
        })
    }
}

#[derive(Debug, Serialize, TS)]
pub struct LocationView {
    #[serde(rename = "type")]
    #[ts(type = "'in_person' | 'online' | 'hybrid'")]
    pub kind: String,
    pub venue_name: Option<String>,
    pub venue_address: Option<String>,
    pub online_url: Option<String>,
}

#[derive(Debug, Serialize, TS)]
pub struct SpeakerApplicationWindowView {
    pub enabled: bool,
    pub closes_at: Option<String>,
    pub is_open: bool,
}

#[derive(Debug, Serialize, TS)]
pub struct RegistrationWindowView {
    pub opens_at: Option<String>,
    pub closes_at: Option<String>,
    pub is_open: bool,
}

fn build_registration_window(
    event: &events::Model,
    now: chrono::DateTime<Utc>,
) -> RegistrationWindowView {
    let deadline = event
        .registration_closes_at
        .unwrap_or(event.starts_at)
        .to_utc();
    let opens_at = event.registration_opens_at.map(|v| v.to_utc());
    RegistrationWindowView {
        opens_at: event.registration_opens_at.map(rfc3339),
        closes_at: event.registration_closes_at.map(rfc3339),
        is_open: event.status == "published"
            && opens_at.is_none_or(|open| now >= open)
            && now < deadline,
    }
}

/// Seats left are public on the event page while a published event has not reached its
/// registration deadline (or its start), so applicants see availability before they apply.
/// Afterwards only admins see them. `registered_count` stays admin-only (`INV-10`).
fn shows_seats_remaining(event: &events::Model, now: chrono::DateTime<Utc>) -> bool {
    let deadline = event
        .registration_closes_at
        .unwrap_or(event.starts_at)
        .min(event.starts_at)
        .to_utc();
    event.status == "published" && now < deadline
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

#[derive(Debug, Clone, Serialize, TS)]
pub struct ViewerParticipationView {
    #[serde(rename = "type")]
    #[ts(type = "'attendee' | 'speaker' | 'co_speaker'")]
    pub kind: String,
    #[ts(
        type = "'pending' | 'registered' | 'rejected' | 'cancelled' | 'approved' | 'withdrawn' | 'revision_requested' | 'revoked'"
    )]
    pub status: String,
    pub effective_status: String,
    pub participation_id: Uuid,
    pub checked_in: bool,
    pub registration_id: Option<Uuid>,
    pub submission_id: Option<Uuid>,
    #[ts(type = "'not_requested' | 'pending' | 'confirmed' | 'released' | 'auto_released' | null")]
    pub reconfirmation_status: Option<String>,
    pub reconfirmation_requested_at: Option<String>,
    pub reconfirmation_responded_at: Option<String>,
    pub reconfirmation_open_at: Option<String>,
    pub reconfirmation_auto_release_deadline_at: Option<String>,
    pub can_reconfirm: bool,
}

/// Active per-event self-service restriction surfaced on `ViewerView`.
#[derive(Debug, Clone, Serialize, TS)]
pub struct ViewerRestrictionView {
    #[ts(type = "'attendee' | 'speaker'")]
    pub source_type: String,
    pub reason: Option<String>,
    pub created_at: String,
}

/// The viewer's attendee, speaker, and co-speaker participations for one event (`INV-03`).
#[derive(Debug, Clone, Default)]
pub struct ViewerParticipations {
    pub attendee: Option<ViewerParticipationView>,
    pub speaker: Option<ViewerParticipationView>,
    pub co_speaker: Option<ViewerParticipationView>,
    pub restriction: Option<ViewerRestrictionView>,
}

impl ViewerParticipations {
    /// The single participation legacy clients read from `viewer.participation`: an approved
    /// speaker first, then approved co-speaker, then attendee, then non-approved speaker.
    #[must_use]
    pub fn primary(&self) -> Option<&ViewerParticipationView> {
        match (&self.attendee, &self.speaker, &self.co_speaker) {
            (_, Some(s), _) if s.status == "approved" => Some(s),
            (_, _, Some(cs)) if cs.status == "approved" => Some(cs),
            (Some(a), _, _) => Some(a),
            (None, s, _) => s.as_ref(),
        }
    }

    /// `(type, applicant-visible status)` pairs for the admission-granting policies.
    #[must_use]
    pub fn pairs(&self) -> Vec<(&str, &str)> {
        [&self.attendee, &self.speaker, &self.co_speaker]
            .into_iter()
            .flatten()
            .map(|p| (p.kind.as_str(), p.status.as_str()))
            .collect()
    }
}

#[derive(Debug, Serialize, TS)]
pub struct ViewerView {
    pub participation: Option<ViewerParticipationView>,
    pub attendee_participation: Option<ViewerParticipationView>,
    pub speaker_participation: Option<ViewerParticipationView>,
    pub co_speaker_participation: Option<ViewerParticipationView>,
    pub self_service_restricted: bool,
    pub restriction: Option<ViewerRestrictionView>,
    pub can_manage: bool,
    /// Wave 4 (`Finding 23`, `API-15`): scoped per-event role held by a non-Admin caller (`null` otherwise).
    pub staff_role: Option<EventStaffRole>,
}

#[derive(Debug, Serialize, TS)]
pub struct EventView {
    pub id: Uuid,
    pub title: String,
    pub description: String,
    pub selection_criteria_note: Option<String>,
    #[ts(type = "'draft' | 'published' | 'cancelled' | 'completed'")]
    pub status: String,
    pub starts_at: String,
    pub ends_at: String,
    pub timezone: String,
    pub location: LocationView,
    pub capacity: i32,
    /// Confirmed attendees. Admins only (`INV-10`); `null` for everyone else.
    pub registered_count: Option<i32>,
    /// Capacity minus confirmed attendees, never below 0. Admins always; everyone else while a
    /// published event has not reached its registration deadline or start, `null` afterwards.
    pub seats_remaining: Option<i32>,
    pub registration_opens_at: Option<String>,
    pub registration_closes_at: Option<String>,
    pub registration_window: RegistrationWindowView,
    pub speaker_application_window: SpeakerApplicationWindowView,
    pub speaker_materials_closes_at: Option<String>,
    pub max_speakers: Option<i32>,
    pub approved_speaker_count: i32,
    pub banner_version: String,
    pub banner: Option<EventBannerView>,
    pub published_at: Option<String>,
    pub cancelled_at: Option<String>,
    pub cancellation_reason: Option<String>,
    pub has_recap: bool,
    pub has_recording: bool,
    pub recap_markdown: Option<String>,
    pub recording_url: Option<String>,
    pub series: Option<EventSeriesSummaryView>,
    pub topic_tags: Vec<String>,
    pub qa_enabled: bool,
    pub qa_require_check_in: bool,
    pub networking_directory_enabled: bool,
    /// Live reactions and presence during the live window (organizer switch).
    pub live_engagement_enabled: bool,
    pub intake_questions: Vec<crate::views::intake_questions::IntakeQuestionView>,
    pub created_at: String,
    pub updated_at: String,
    pub viewer: Option<ViewerView>,
}

impl EventView {
    #[must_use]
    pub fn new(
        event: &events::Model,
        viewer_is_admin: bool,
        viewer_participations: ViewerParticipations,
        is_guest: bool,
    ) -> Self {
        let show_online_url =
            policies::can_view_online_url_any(viewer_is_admin, &viewer_participations.pairs());

        let now = Utc::now();
        let registration_window = build_registration_window(event, now);
        let speaker_application_window = build_speaker_application_window(event, now);

        let viewer = if is_guest {
            None
        } else {
            Some(ViewerView {
                participation: viewer_participations.primary().cloned(),
                attendee_participation: viewer_participations.attendee.clone(),
                speaker_participation: viewer_participations.speaker.clone(),
                co_speaker_participation: viewer_participations.co_speaker.clone(),
                self_service_restricted: viewer_participations.restriction.is_some(),
                restriction: viewer_participations.restriction.clone(),
                can_manage: viewer_is_admin,
                staff_role: None,
            })
        };

        Self {
            id: event.pid,
            title: event.title.clone(),
            description: event.description.clone(),
            selection_criteria_note: event.selection_criteria_note.clone(),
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
            registered_count: viewer_is_admin.then_some(event.registered_count),
            registration_opens_at: event.registration_opens_at.map(rfc3339),
            seats_remaining: (viewer_is_admin || shows_seats_remaining(event, now))
                .then_some((event.capacity - event.registered_count).max(0)),
            registration_closes_at: event.registration_closes_at.map(rfc3339),
            registration_window,
            speaker_application_window,
            speaker_materials_closes_at: event.speaker_materials_closes_at.map(rfc3339),
            max_speakers: event.max_speakers,
            approved_speaker_count: event.approved_speaker_count,
            banner_version: event.banner_version.to_string(),
            banner: None,
            published_at: event.published_at.map(rfc3339),
            cancelled_at: event.cancelled_at.map(rfc3339),
            cancellation_reason: event.cancellation_reason.clone(),
            has_recap: event.recap_markdown.is_some(),
            has_recording: event.recording_url.is_some(),
            recap_markdown: event.recap_markdown.clone(),
            recording_url: event.recording_url.clone(),
            series: None,
            topic_tags: event.topic_tags.clone(),
            qa_enabled: event.qa_enabled,
            qa_require_check_in: event.qa_require_check_in,
            networking_directory_enabled: event.networking_directory_enabled,
            live_engagement_enabled: event.live_engagement_enabled,
            intake_questions: Vec::new(),
            created_at: rfc3339(event.created_at),
            updated_at: rfc3339(event.updated_at),
            viewer,
        }
    }

    /// Attach series summary metadata (`Finding 34`).
    #[must_use]
    pub fn with_series(mut self, series: Option<EventSeriesSummaryView>) -> Self {
        self.series = series;
        self
    }

    /// Attach active intake question definitions (`Finding 29`, `API-15`).
    #[must_use]
    pub fn with_intake_questions(
        mut self,
        intake_questions: Vec<crate::views::intake_questions::IntakeQuestionView>,
    ) -> Self {
        self.intake_questions = intake_questions;
        self
    }

    /// Attach an active `event_banners::Model` (if any) to this `EventView`.
    #[must_use]
    pub fn with_banner(mut self, banner: Option<&event_banners::Model>) -> Self {
        let event_pid = self.id;
        self.banner = banner.and_then(|b| EventBannerView::from_model(event_pid, b));
        self
    }

    /// Alias of [`Self::with_banner`].
    #[must_use]
    pub fn with_active_banner(self, banner: Option<&event_banners::Model>) -> Self {
        self.with_banner(banner)
    }

    /// Attach the viewer's scoped event staff role (`Finding 23`, `API-15`).
    #[must_use]
    pub fn with_staff_role(mut self, staff_role: Option<EventStaffRole>) -> Self {
        if let Some(ref mut viewer) = self.viewer {
            viewer.staff_role = staff_role;
        }
        self
    }
}

/// A list item: `EventView` without `description` and `viewer`; `location.online_url` is always
/// `null` (design 8.6.1), the link only travels in the detail view.
#[derive(Debug, Serialize, TS)]
pub struct EventSummaryView {
    pub id: Uuid,
    pub title: String,
    #[ts(type = "'draft' | 'published' | 'cancelled' | 'completed'")]
    pub status: String,
    pub starts_at: String,
    pub ends_at: String,
    pub timezone: String,
    pub location: LocationView,
    pub capacity: i32,
    pub registered_count: Option<i32>,
    pub seats_remaining: Option<i32>,
    pub registration_opens_at: Option<String>,
    pub registration_closes_at: Option<String>,
    pub registration_window: RegistrationWindowView,
    pub speaker_application_window: SpeakerApplicationWindowView,
    pub speaker_materials_closes_at: Option<String>,
    pub max_speakers: Option<i32>,
    pub approved_speaker_count: i32,
    pub banner_version: String,
    pub banner: Option<EventBannerView>,
    pub published_at: Option<String>,
    pub cancelled_at: Option<String>,
    pub cancellation_reason: Option<String>,
    pub has_recap: bool,
    pub has_recording: bool,
    pub series: Option<EventSeriesSummaryView>,
    pub topic_tags: Vec<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl EventSummaryView {
    #[must_use]
    pub fn new(event: &events::Model) -> Self {
        let now = Utc::now();
        let registration_window = build_registration_window(event, now);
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
            registered_count: None,
            registration_opens_at: event.registration_opens_at.map(rfc3339),
            seats_remaining: None,
            registration_closes_at: event.registration_closes_at.map(rfc3339),
            registration_window,
            speaker_application_window,
            speaker_materials_closes_at: event.speaker_materials_closes_at.map(rfc3339),
            max_speakers: event.max_speakers,
            approved_speaker_count: event.approved_speaker_count,
            banner_version: event.banner_version.to_string(),
            banner: None,
            published_at: event.published_at.map(rfc3339),
            cancelled_at: event.cancelled_at.map(rfc3339),
            cancellation_reason: event.cancellation_reason.clone(),
            has_recap: event.recap_markdown.is_some(),
            has_recording: event.recording_url.is_some(),
            series: None,
            topic_tags: event.topic_tags.clone(),
            created_at: rfc3339(event.created_at),
            updated_at: rfc3339(event.updated_at),
        }
    }

    /// Attach series summary metadata (`Finding 34`).
    #[must_use]
    pub fn with_series(mut self, series: Option<EventSeriesSummaryView>) -> Self {
        self.series = series;
        self
    }

    /// Fill the real `registered_count` and `seats_remaining` for an Admin list item; public list
    /// items keep them `null` (`INV-10`).
    #[must_use]
    pub fn with_admin_counts(mut self, event: &events::Model) -> Self {
        self.registered_count = Some(event.registered_count);
        self.seats_remaining = Some((event.capacity - event.registered_count).max(0));
        self
    }

    /// Attach an active `event_banners::Model` (if any) to this `EventSummaryView`.
    #[must_use]
    pub fn with_banner(mut self, banner: Option<&event_banners::Model>) -> Self {
        let event_pid = self.id;
        self.banner = banner.and_then(|b| EventBannerView::from_model(event_pid, b));
        self
    }

    /// Alias of [`Self::with_banner`].
    #[must_use]
    pub fn with_active_banner(self, banner: Option<&event_banners::Model>) -> Self {
        self.with_banner(banner)
    }
}

/// Admin detail view (`API-31`, `API-32`, `API-34`, `API-35`): `EventView` (with the real
/// `registered_count`) plus the room limit and pending-queue counts.
#[derive(Debug, Serialize, TS)]
pub struct AdminEventView {
    #[serde(flatten)]
    pub event: EventView,
    pub venue_capacity_limit: i32,
    #[ts(type = "number")]
    pub stale_pending_count: i64,
    #[ts(type = "number")]
    pub pending_application_count: i64,
    pub finalized_at: Option<String>,
    pub rsvp_reconfirmation_enabled: bool,
    pub rsvp_reconfirmation_lead_hours: i32,
    pub rsvp_reconfirmation_auto_release_enabled: bool,
    pub rsvp_reconfirmation_deadline_hours: Option<i32>,
    pub rsvp_reconfirmation_sent_at: Option<String>,
}

impl AdminEventView {
    #[must_use]
    pub fn from_counts(event: &events::Model, counts: AdminEventCounts) -> Self {
        Self {
            event: EventView::new(event, true, ViewerParticipations::default(), false),
            venue_capacity_limit: event.venue_capacity_limit,
            stale_pending_count: counts.stale_pending_count,
            pending_application_count: counts.pending_application_count,
            finalized_at: event.finalized_at.map(rfc3339),
            rsvp_reconfirmation_enabled: event.rsvp_reconfirmation_enabled,
            rsvp_reconfirmation_lead_hours: event.rsvp_reconfirmation_lead_hours,
            rsvp_reconfirmation_auto_release_enabled: event
                .rsvp_reconfirmation_auto_release_enabled,
            rsvp_reconfirmation_deadline_hours: event.rsvp_reconfirmation_deadline_hours,
            rsvp_reconfirmation_sent_at: counts
                .rsvp_reconfirmation_sent_at
                .map(|dt| rfc3339(dt.fixed_offset())),
        }
    }

    #[must_use]
    pub fn new(event: &events::Model, pending_application_count: i64) -> Self {
        Self::from_counts(
            event,
            AdminEventCounts {
                pending_application_count,
                stale_pending_count: 0,
                rsvp_reconfirmation_sent_at: None,
            },
        )
    }

    /// Attach an active `event_banners::Model` (if any) to this `AdminEventView`.
    #[must_use]
    pub fn with_banner(mut self, banner: Option<&event_banners::Model>) -> Self {
        self.event = self.event.with_banner(banner);
        self
    }

    /// Alias of [`Self::with_banner`].
    #[must_use]
    pub fn with_active_banner(self, banner: Option<&event_banners::Model>) -> Self {
        self.with_banner(banner)
    }

    /// Attach active intake question definitions (`Finding 29`, `API-31..35`, `API-96`).
    #[must_use]
    pub fn with_intake_questions(
        mut self,
        intake_questions: Vec<crate::views::intake_questions::IntakeQuestionView>,
    ) -> Self {
        self.event = self.event.with_intake_questions(intake_questions);
        self
    }

    /// Attach series summary metadata (`Finding 34`).
    #[must_use]
    pub fn with_series(mut self, series: Option<EventSeriesSummaryView>) -> Self {
        self.event = self.event.with_series(series);
        self
    }
}

/// Admin list item (`API-30`): `EventSummaryView` plus the room limit and pending-queue counts.
#[derive(Debug, Serialize, TS)]
pub struct AdminEventSummaryView {
    #[serde(flatten)]
    pub event: EventSummaryView,
    pub venue_capacity_limit: i32,
    #[ts(type = "number")]
    pub stale_pending_count: i64,
    #[ts(type = "number")]
    pub pending_application_count: i64,
    pub finalized_at: Option<String>,
}

impl AdminEventSummaryView {
    #[must_use]
    pub fn from_row(row: &AdminEventRow) -> Self {
        Self {
            event: EventSummaryView::new(&row.event).with_admin_counts(&row.event),
            venue_capacity_limit: row.event.venue_capacity_limit,
            stale_pending_count: row.stale_pending_count,
            pending_application_count: row.pending_application_count,
            finalized_at: row.event.finalized_at.map(rfc3339),
        }
    }

    #[must_use]
    pub fn new(event: &events::Model, pending_application_count: i64) -> Self {
        Self {
            event: EventSummaryView::new(event).with_admin_counts(event),
            venue_capacity_limit: event.venue_capacity_limit,
            stale_pending_count: 0,
            pending_application_count,
            finalized_at: event.finalized_at.map(rfc3339),
        }
    }

    /// Attach an active `event_banners::Model` (if any) to this `AdminEventSummaryView`.
    #[must_use]
    pub fn with_banner(mut self, banner: Option<&event_banners::Model>) -> Self {
        self.event = self.event.with_banner(banner);
        self
    }

    /// Alias of [`Self::with_banner`].
    #[must_use]
    pub fn with_active_banner(self, banner: Option<&event_banners::Model>) -> Self {
        self.with_banner(banner)
    }

    /// Attach series summary metadata (`Finding 34`).
    #[must_use]
    pub fn with_series(mut self, series: Option<EventSeriesSummaryView>) -> Self {
        self.event = self.event.with_series(series);
        self
    }
}
