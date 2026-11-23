//! `EventView` (design 8.6). Ids are `pid` UUIDs, times are RFC 3339 UTC with a `Z` suffix, absent
//! values are `null` (never omitted). No numeric ids, no emails.

use chrono::Utc;
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    authz::{policies, EventStaffRole},
    models::{
        _entities::{event_banners, events},
        event_capacity_audits::CapacityAuditWithActor,
    },
    services::events::{AdminEventCounts, AdminEventRow, EventCapacityBreakdown},
    views::{common::rfc3339, speaker_submissions::ReviewerView},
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

#[derive(Debug, Clone, Serialize, TS)]
pub struct ViewerParticipationView {
    #[serde(rename = "type")]
    #[ts(type = "'attendee' | 'speaker'")]
    pub kind: String,
    #[ts(
        type = "'waitlisted' | 'pending' | 'registered' | 'rejected' | 'cancelled' | 'approved' | 'withdrawn' | 'revision_requested' | 'revoked'"
    )]
    pub status: String,
    pub effective_status: String,
    pub participation_id: Uuid,
    pub checked_in: bool,
    pub registration_id: Option<Uuid>,
    pub submission_id: Option<Uuid>,
    /// 1-based FIFO position for the viewer's own `waitlisted` row, otherwise `null` (v1.7).
    #[ts(type = "number | null")]
    pub waitlist_position: Option<i64>,
}

#[derive(Debug, Serialize, TS)]
pub struct ViewerView {
    pub participation: Option<ViewerParticipationView>,
    pub can_manage: bool,
    /// v1.7: `waitlist_available`, no active participation and an active actor.
    pub can_join_waitlist: bool,
    /// Wave 4 (`Finding 23`, `API-15`): scoped per-event role held by a non-Admin caller (`null` otherwise).
    pub staff_role: Option<EventStaffRole>,
}

#[derive(Debug, Serialize, TS)]
pub struct EventView {
    pub id: Uuid,
    pub title: String,
    pub description: String,
    #[ts(type = "'draft' | 'published' | 'cancelled' | 'completed'")]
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
    pub banner_version: String,
    pub banner: Option<EventBannerView>,
    pub published_at: Option<String>,
    pub cancelled_at: Option<String>,
    pub cancellation_reason: Option<String>,
    pub has_recap: bool,
    pub has_recording: bool,
    pub recap_markdown: Option<String>,
    pub recording_url: Option<String>,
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
                staff_role: None,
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
            registered_count: event.general_registered_count,
            seats_remaining: event.general_seats_remaining(),
            registration_closes_at: event.registration_closes_at.map(rfc3339),
            registration_window,
            cancellation_deadline: event.cancellation_deadline.map(rfc3339),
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
            intake_questions: Vec::new(),
            created_at: rfc3339(event.created_at),
            updated_at: rfc3339(event.updated_at),
            viewer,
        }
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
    pub registered_count: i32,
    pub seats_remaining: i32,
    pub registration_closes_at: Option<String>,
    pub registration_window: RegistrationWindowView,
    pub cancellation_deadline: Option<String>,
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
            registered_count: event.general_registered_count,
            seats_remaining: event.general_seats_remaining(),
            registration_closes_at: event.registration_closes_at.map(rfc3339),
            registration_window,
            cancellation_deadline: event.cancellation_deadline.map(rfc3339),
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
            created_at: rfc3339(event.created_at),
            updated_at: rfc3339(event.updated_at),
        }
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

/// Admin detail view (`API-31`, `API-32`, `API-34`, `API-35`, design 8.24.2): `EventView` plus
/// two-ledger capacity figures, queue health counts, `pending_application_count` and
/// `waitlisted_count` (never exposed on public `EventView` per design 8.5.1 & 8.24.1). The
/// embedded `viewer.can_join_waitlist` is always `false`: the admin views are not a join decision
/// surface.
#[derive(Debug, Serialize, TS)]
pub struct AdminEventView {
    #[serde(flatten)]
    pub event: EventView,
    pub venue_capacity_limit: Option<i32>,
    pub general_registered_count: i32,
    pub extra_registered_count: i32,
    pub total_registered_count: i32,
    pub allocated_extra_count: i32,
    pub active_allocated_extra_count: i32,
    pub effective_capacity: i32,
    #[ts(type = "number")]
    pub eligible_general_pending_count: i64,
    #[ts(type = "number")]
    pub stalled_pending_count: i64,
    #[ts(type = "number")]
    pub stale_pending_count: i64,
    #[ts(type = "number")]
    pub pending_application_count: i64,
    #[ts(type = "number")]
    pub waitlisted_count: i64,
}

impl AdminEventView {
    #[must_use]
    pub fn from_counts(event: &events::Model, counts: AdminEventCounts) -> Self {
        let now = Utc::now();
        Self {
            event: EventView::new(event, true, None, false, counts.waitlist_available, false),
            venue_capacity_limit: event.venue_capacity_limit,
            general_registered_count: event.general_registered_count,
            extra_registered_count: event.extra_registered_count,
            total_registered_count: event.registered_count,
            allocated_extra_count: event.allocated_extra_count,
            active_allocated_extra_count: event.active_allocated_extra_count_at(now),
            effective_capacity: event.effective_capacity_at(now),
            eligible_general_pending_count: counts.eligible_general_pending_count,
            stalled_pending_count: counts.stalled_pending_count,
            stale_pending_count: counts.stale_pending_count,
            pending_application_count: counts.pending_application_count,
            waitlisted_count: counts.waitlisted_count,
        }
    }

    #[must_use]
    pub fn new(
        event: &events::Model,
        pending_application_count: i64,
        waitlisted_count: i64,
        waitlist_available: bool,
    ) -> Self {
        Self::from_counts(
            event,
            AdminEventCounts {
                pending_application_count,
                waitlisted_count,
                waitlist_available,
                eligible_general_pending_count: 0,
                stalled_pending_count: 0,
                stale_pending_count: 0,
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
}

/// Admin list item (`API-30`, design 8.24.2): `EventSummaryView` plus two-ledger capacity figures,
/// queue health counts, `pending_application_count` and `waitlisted_count`.
#[derive(Debug, Serialize, TS)]
pub struct AdminEventSummaryView {
    #[serde(flatten)]
    pub event: EventSummaryView,
    pub venue_capacity_limit: Option<i32>,
    pub general_registered_count: i32,
    pub extra_registered_count: i32,
    pub total_registered_count: i32,
    pub allocated_extra_count: i32,
    pub active_allocated_extra_count: i32,
    pub effective_capacity: i32,
    #[ts(type = "number")]
    pub eligible_general_pending_count: i64,
    #[ts(type = "number")]
    pub stalled_pending_count: i64,
    #[ts(type = "number")]
    pub stale_pending_count: i64,
    #[ts(type = "number")]
    pub pending_application_count: i64,
    #[ts(type = "number")]
    pub waitlisted_count: i64,
}

impl AdminEventSummaryView {
    #[must_use]
    pub fn from_row(row: &AdminEventRow) -> Self {
        let now = Utc::now();
        Self {
            event: EventSummaryView::new(&row.event, row.waitlist_available),
            venue_capacity_limit: row.event.venue_capacity_limit,
            general_registered_count: row.event.general_registered_count,
            extra_registered_count: row.event.extra_registered_count,
            total_registered_count: row.event.registered_count,
            allocated_extra_count: row.event.allocated_extra_count,
            active_allocated_extra_count: row.event.active_allocated_extra_count_at(now),
            effective_capacity: row.event.effective_capacity_at(now),
            eligible_general_pending_count: row.eligible_general_pending_count,
            stalled_pending_count: row.stalled_pending_count,
            stale_pending_count: row.stale_pending_count,
            pending_application_count: row.pending_application_count,
            waitlisted_count: row.waitlisted_count,
        }
    }

    #[must_use]
    pub fn new(
        event: &events::Model,
        pending_application_count: i64,
        waitlisted_count: i64,
        waitlist_available: bool,
    ) -> Self {
        let now = Utc::now();
        Self {
            event: EventSummaryView::new(event, waitlist_available),
            venue_capacity_limit: event.venue_capacity_limit,
            general_registered_count: event.general_registered_count,
            extra_registered_count: event.extra_registered_count,
            total_registered_count: event.registered_count,
            allocated_extra_count: event.allocated_extra_count,
            active_allocated_extra_count: event.active_allocated_extra_count_at(now),
            effective_capacity: event.effective_capacity_at(now),
            eligible_general_pending_count: 0,
            stalled_pending_count: 0,
            stale_pending_count: 0,
            pending_application_count,
            waitlisted_count,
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
}

/// One append-only capacity adjustment audit entry (`API-84`, `API-85`, design 8.24.2).
#[derive(Debug, Serialize, TS)]
pub struct EventCapacityAuditView {
    pub id: Uuid,
    pub actor: ReviewerView,
    pub source_endpoint: String,
    pub previous_capacity: i32,
    pub new_capacity: i32,
    pub previous_venue_limit: Option<i32>,
    pub new_venue_limit: Option<i32>,
    pub auto_promoted_count: i32,
    pub reason: String,
    pub created_at: String,
}

impl EventCapacityAuditView {
    #[must_use]
    pub fn from_record(item: &CapacityAuditWithActor) -> Self {
        Self {
            id: item.audit.pid,
            actor: ReviewerView {
                id: item.actor_pid,
                name: item.actor_name.clone(),
            },
            source_endpoint: item.audit.source_endpoint.clone(),
            previous_capacity: item.audit.previous_capacity,
            new_capacity: item.audit.new_capacity,
            previous_venue_limit: item.audit.previous_venue_limit,
            new_venue_limit: item.audit.new_venue_limit,
            auto_promoted_count: item.audit.auto_promoted_count,
            reason: item.audit.reason.clone(),
            created_at: rfc3339(item.audit.created_at),
        }
    }
}

/// Full two-ledger capacity & backlog breakdown (`API-84`, `API-85`, `API-86`, design 8.24.2).
#[derive(Debug, Serialize, TS)]
pub struct AdminEventCapacityView {
    pub event_id: Uuid,
    #[ts(type = "'draft' | 'published' | 'cancelled' | 'completed'")]
    pub event_status: String,
    pub is_expired: bool,
    pub base_capacity: i32,
    pub venue_capacity_limit: Option<i32>,
    pub effective_venue_limit: i32,
    pub general_registered_count: i32,
    pub general_seats_remaining: i32,
    #[ts(type = "number")]
    pub eligible_general_pending_count: i64,
    #[ts(type = "number")]
    pub open_general_review_slots: i64,
    #[ts(type = "number")]
    pub over_staged_general_pending_count: i64,
    #[ts(type = "number")]
    pub targeted_pending_count: i64,
    pub allocated_extra_count: i32,
    pub active_allocated_extra_count: i32,
    #[ts(type = "number")]
    pub consumed_extra_count: i64,
    #[ts(type = "number")]
    pub expired_extra_count: i64,
    #[ts(type = "number")]
    pub released_extra_count: i64,
    pub active_extra_capacity: i32,
    pub effective_capacity: i32,
    pub total_registered_count: i32,
    #[ts(type = "number")]
    pub eligible_waitlist_count: i64,
    #[ts(type = "number")]
    pub stalled_pending_count: i64,
    #[ts(type = "number | null")]
    pub oldest_pending_age_seconds: Option<i64>,
    #[ts(type = "number")]
    pub pending_review_threshold_hours: i64,
    pub auto_promoted_count: i32,
    pub recent_audits: Vec<EventCapacityAuditView>,
}

impl AdminEventCapacityView {
    #[must_use]
    pub fn from_breakdown(b: &EventCapacityBreakdown) -> Self {
        Self {
            event_id: b.event.pid,
            event_status: b.event.status.clone(),
            is_expired: b.is_expired,
            base_capacity: b.event.capacity,
            venue_capacity_limit: b.event.venue_capacity_limit,
            effective_venue_limit: b.effective_venue_limit,
            general_registered_count: b.event.general_registered_count,
            general_seats_remaining: b.event.general_seats_remaining(),
            eligible_general_pending_count: b.eligible_general_pending_count,
            open_general_review_slots: b.open_general_review_slots,
            over_staged_general_pending_count: b.over_staged_general_pending_count,
            targeted_pending_count: b.targeted_pending_count,
            allocated_extra_count: b.event.allocated_extra_count,
            active_allocated_extra_count: b.active_allocated_extra_count,
            consumed_extra_count: b.consumed_extra_count,
            expired_extra_count: b.expired_extra_count,
            released_extra_count: b.released_extra_count,
            active_extra_capacity: b.active_extra_capacity,
            effective_capacity: b.effective_capacity,
            total_registered_count: b.event.registered_count,
            eligible_waitlist_count: b.eligible_waitlist_count,
            stalled_pending_count: b.stalled_pending_count,
            oldest_pending_age_seconds: b.oldest_pending_age_seconds,
            pending_review_threshold_hours: b.pending_review_threshold_hours,
            auto_promoted_count: b.auto_promoted_count,
            recent_audits: b
                .recent_audits
                .iter()
                .map(EventCapacityAuditView::from_record)
                .collect(),
        }
    }
}
