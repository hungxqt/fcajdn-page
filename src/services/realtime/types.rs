//! Core types, module registry, and zero-leak authorization rules for SSE realtime updates.

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use chrono::{DateTime, FixedOffset};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{authz::EventStaffRole, models::system_feature_flags::DefaultFlagSeed};

/// Master global feature flag key controlling all SSE realtime functionality.
pub const GLOBAL_REALTIME_FLAG_KEY: &str = "realtime.enabled";
pub const GLOBAL_REALTIME_FLAG_DESCRIPTION: &str =
    "Master switch enabling or disabling SSE real-time updates across the entire platform.";

/// Canonical realtime module feature flags (1-to-1 with real platform modules).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum RealtimeModule {
    PublicEvents,
    EventDetails,
    AttendeeRegistration,
    CheckIn,
    SpeakerProposals,
    ReviewQueue,
    LiveQa,
    Volunteers,
    Announcements,
    Community,
    EventResources,
    AdminDashboard,
    Analytics,
    AuditLogs,
}

impl RealtimeModule {
    pub const ALL: [Self; 14] = [
        Self::PublicEvents,
        Self::EventDetails,
        Self::AttendeeRegistration,
        Self::CheckIn,
        Self::SpeakerProposals,
        Self::ReviewQueue,
        Self::LiveQa,
        Self::Volunteers,
        Self::Announcements,
        Self::Community,
        Self::EventResources,
        Self::AdminDashboard,
        Self::Analytics,
        Self::AuditLogs,
    ];

    #[must_use]
    pub const fn as_key(self) -> &'static str {
        match self {
            Self::PublicEvents => "realtime.public_events",
            Self::EventDetails => "realtime.event_details",
            Self::AttendeeRegistration => "realtime.attendee_registration",
            Self::CheckIn => "realtime.checkin",
            Self::SpeakerProposals => "realtime.speaker_proposals",
            Self::ReviewQueue => "realtime.review_queue",
            Self::LiveQa => "realtime.live_qa",
            Self::Volunteers => "realtime.volunteers",
            Self::Announcements => "realtime.announcements",
            Self::Community => "realtime.community",
            Self::EventResources => "realtime.event_resources",
            Self::AdminDashboard => "realtime.admin_dashboard",
            Self::Analytics => "realtime.analytics",
            Self::AuditLogs => "realtime.audit_logs",
        }
    }

    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        match key.trim() {
            "realtime.public_events" => Some(Self::PublicEvents),
            "realtime.event_details" => Some(Self::EventDetails),
            "realtime.attendee_registration" => Some(Self::AttendeeRegistration),
            "realtime.checkin" => Some(Self::CheckIn),
            "realtime.speaker_proposals" => Some(Self::SpeakerProposals),
            "realtime.review_queue" => Some(Self::ReviewQueue),
            "realtime.live_qa" => Some(Self::LiveQa),
            "realtime.volunteers" => Some(Self::Volunteers),
            "realtime.announcements" => Some(Self::Announcements),
            "realtime.community" => Some(Self::Community),
            "realtime.event_resources" => Some(Self::EventResources),
            "realtime.admin_dashboard" => Some(Self::AdminDashboard),
            "realtime.analytics" => Some(Self::Analytics),
            "realtime.audit_logs" => Some(Self::AuditLogs),
            _ => None,
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::PublicEvents => "Public Events",
            Self::EventDetails => "Event Details & Schedule",
            Self::AttendeeRegistration => "Attendee Registration",
            Self::CheckIn => "Check-in & Kiosk",
            Self::SpeakerProposals => "Speaker & Proposals",
            Self::ReviewQueue => "Review Queue",
            Self::LiveQa => "Live Q&A, Polls & Draw",
            Self::Volunteers => "Volunteer Management",
            Self::Announcements => "Announcements & Notifications",
            Self::Community => "Community & Engagement",
            Self::EventResources => "Event & Community Resources",
            Self::AdminDashboard => "Admin Operations",
            Self::Analytics => "Analytics & Attribution",
            Self::AuditLogs => "Audit Logs & Settings",
        }
    }

    #[must_use]
    pub const fn description(self) -> &'static str {
        match self {
            Self::PublicEvents => {
                "Real-time updates for public event listings, calendar, series, sponsors, and recommendations."
            }
            Self::EventDetails => {
                "Real-time updates for event details, agenda, venue map, photo gallery, lab checklist, and directory."
            }
            Self::AttendeeRegistration => {
                "Real-time updates for attendee registrations, seat approvals/revocations, RSVP reconfirmation, and tickets."
            }
            Self::CheckIn => {
                "Real-time updates for door check-ins, kiosk state, and check-in progress counters."
            }
            Self::SpeakerProposals => {
                "Real-time updates for speaker proposals, review decisions, co-speakers, slide sharing, and schedules."
            }
            Self::ReviewQueue => {
                "Real-time updates for registration and speaker review queues and participation tracking."
            }
            Self::LiveQa => {
                "Real-time updates for live Q&A, live polls, mini-quizzes, reactions, presence, and lucky draw."
            }
            Self::Volunteers => {
                "Real-time updates for volunteer roles, applications, assignments, and completions."
            }
            Self::Announcements => {
                "Real-time updates for event announcements and the in-app notification bell/inbox."
            }
            Self::Community => {
                "Real-time updates for Topic Bank, Community Impact, feedback, badges, certificates, and recaps."
            }
            Self::EventResources => {
                "Real-time updates for the Community Resource Library, approved slides, recordings, and resource reports."
            }
            Self::AdminDashboard => {
                "Real-time updates for Admin operations, users, staff assignments, prep checklists, notifications, ChatOps, and health."
            }
            Self::Analytics => {
                "Real-time updates for analytics overview, live event telemetry, referral codes, and attribution."
            }
            Self::AuditLogs => {
                "Real-time updates for Admin audit logs and centralized system settings."
            }
        }
    }

    #[must_use]
    pub fn default_seeds() -> Vec<DefaultFlagSeed> {
        let mut seeds = Vec::with_capacity(Self::ALL.len() + 1);
        seeds.push(DefaultFlagSeed {
            key: GLOBAL_REALTIME_FLAG_KEY,
            enabled: false,
            description: GLOBAL_REALTIME_FLAG_DESCRIPTION,
        });
        for module in Self::ALL {
            seeds.push(DefaultFlagSeed {
                key: module.as_key(),
                enabled: true,
                description: module.description(),
            });
        }
        seeds
    }
}

/// Target audience allowed to receive a given realtime invalidation notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EventAudience {
    /// Publicly visible non-draft resource update.
    Public,
    /// Single user by internal surrogate ID.
    User(i64),
    /// Explicit set of user IDs (e.g. primary speaker + co-speakers, or batch recipients).
    Users(Vec<i64>),
    /// Confirmed participants of `event_pid`, scoped event staff, or global admins.
    EventParticipants { event_pid: Uuid },
    /// Global admins or verified scoped staff with `role >= min_role` on `event_pid`.
    EventStaff {
        event_pid: Uuid,
        min_role: EventStaffRole,
    },
    /// Active verified global admins only.
    AdminOnly,
}

/// Compact, zero-PII SSE wire payload serialized as JSON on `event: invalidate`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RealtimeWireEvent {
    pub event_id: Uuid,
    pub topic: String,
    pub module: String,
    pub version: u64,
    pub timestamp: String,
}

/// Internal broadcast notification wrapping wire payload + server-side authorization metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RealtimeNotification {
    pub wire: RealtimeWireEvent,
    pub module_enum: RealtimeModule,
    pub audience: EventAudience,
    pub scoped_event_pid: Option<Uuid>,
}

/// Out-of-band lifecycle signals delivered on the shared broadcast channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlSignal {
    /// Immediately close active SSE streams belonging to `session_id` (logout, revoke, kiosk lock/unlock).
    InvalidateSession(i64),
    /// Immediately close all active SSE streams belonging to `user_id` (suspend, deactivate, role demotion).
    InvalidateUser(i64),
    /// Close active SSE streams belonging to `user_id` so the client reconnects and reloads `StreamPrincipal`.
    RefreshPrincipal(i64),
}

/// Item distributed across the single shared broadcast channel.
#[derive(Debug, Clone)]
pub enum BroadcastItem {
    Notification(Arc<RealtimeNotification>),
    Control(ControlSignal),
}

/// Immutable per-connection authorization snapshot captured once at SSE connect time.
#[derive(Debug, Clone, Default)]
pub struct StreamPrincipal {
    pub user_id: Option<i64>,
    pub user_pid: Option<Uuid>,
    pub session_id: Option<i64>,
    pub is_admin: bool,
    pub email_verified: bool,
    pub staff_roles: HashMap<Uuid, EventStaffRole>,
    pub participant_events: HashSet<Uuid>,
    pub kiosk_locked_event_pid: Option<Uuid>,
    pub session_expires_at: Option<DateTime<FixedOffset>>,
}

impl StreamPrincipal {
    /// Pure guest principal.
    #[must_use]
    pub fn guest() -> Self {
        Self::default()
    }

    /// Check whether this connection is authorized to receive `notif`.
    #[must_use]
    pub fn can_receive(&self, notif: &RealtimeNotification) -> bool {
        if let Some(locked_pid) = self.kiosk_locked_event_pid {
            // Kiosk-locked sessions may only observe CheckIn updates strictly for their locked event.
            if notif.module_enum != RealtimeModule::CheckIn
                || notif.scoped_event_pid != Some(locked_pid)
            {
                return false;
            }
            return match &notif.audience {
                EventAudience::EventStaff {
                    event_pid,
                    min_role,
                } => {
                    *event_pid == locked_pid
                        && (self.is_admin
                            || (self.email_verified
                                && self
                                    .staff_roles
                                    .get(event_pid)
                                    .is_some_and(|role| *role >= *min_role)))
                }
                EventAudience::AdminOnly => self.is_admin,
                _ => false,
            };
        }

        match &notif.audience {
            EventAudience::Public => true,
            EventAudience::User(uid) => self.user_id == Some(*uid),
            EventAudience::Users(uids) => self.user_id.is_some_and(|id| uids.contains(&id)),
            EventAudience::EventParticipants { event_pid } => {
                self.is_admin
                    || self.participant_events.contains(event_pid)
                    || (self.email_verified && self.staff_roles.contains_key(event_pid))
            }
            EventAudience::EventStaff {
                event_pid,
                min_role,
            } => {
                self.is_admin
                    || (self.email_verified
                        && self
                            .staff_roles
                            .get(event_pid)
                            .is_some_and(|role| *role >= *min_role))
            }
            EventAudience::AdminOnly => self.is_admin,
        }
    }

    /// Check whether a [`ControlSignal`] should terminate this stream.
    #[must_use]
    pub fn matches_control(&self, signal: ControlSignal) -> bool {
        match signal {
            ControlSignal::InvalidateSession(sid) => self.session_id == Some(sid),
            ControlSignal::InvalidateUser(uid) | ControlSignal::RefreshPrincipal(uid) => {
                self.user_id == Some(uid)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notif(
        module_enum: RealtimeModule,
        audience: EventAudience,
        scoped_event_pid: Option<Uuid>,
    ) -> RealtimeNotification {
        RealtimeNotification {
            wire: RealtimeWireEvent {
                event_id: Uuid::new_v4(),
                topic: "test:topic".to_string(),
                module: module_enum.as_key().to_string(),
                version: 1,
                timestamp: "2026-12-15T10:00:00Z".to_string(),
            },
            module_enum,
            audience,
            scoped_event_pid,
        }
    }

    #[test]
    fn guest_only_receives_public_events() {
        let guest = StreamPrincipal::guest();
        let e_pid = Uuid::new_v4();
        assert!(guest.can_receive(&notif(
            RealtimeModule::PublicEvents,
            EventAudience::Public,
            None
        )));
        assert!(!guest.can_receive(&notif(
            RealtimeModule::AdminDashboard,
            EventAudience::AdminOnly,
            None
        )));
        assert!(!guest.can_receive(&notif(
            RealtimeModule::AttendeeRegistration,
            EventAudience::User(42),
            None
        )));
        assert!(!guest.can_receive(&notif(
            RealtimeModule::Announcements,
            EventAudience::EventParticipants { event_pid: e_pid },
            Some(e_pid)
        )));
        assert!(!guest.can_receive(&notif(
            RealtimeModule::CheckIn,
            EventAudience::EventStaff {
                event_pid: e_pid,
                min_role: EventStaffRole::CheckInStaff,
            },
            Some(e_pid)
        )));
    }

    #[test]
    fn user_isolation_and_co_speaker_targeting() {
        let user_a = StreamPrincipal {
            user_id: Some(10),
            email_verified: true,
            ..Default::default()
        };
        assert!(user_a.can_receive(&notif(
            RealtimeModule::AttendeeRegistration,
            EventAudience::User(10),
            None
        )));
        assert!(!user_a.can_receive(&notif(
            RealtimeModule::AttendeeRegistration,
            EventAudience::User(20),
            None
        )));
        assert!(user_a.can_receive(&notif(
            RealtimeModule::SpeakerProposals,
            EventAudience::Users(vec![10, 11]),
            None
        )));
        assert!(!user_a.can_receive(&notif(
            RealtimeModule::SpeakerProposals,
            EventAudience::Users(vec![11, 12]),
            None
        )));
    }

    #[test]
    fn staff_role_hierarchy_and_email_verification_enforced() {
        let event_a = Uuid::new_v4();
        let event_b = Uuid::new_v4();

        let mut staff_roles = HashMap::new();
        staff_roles.insert(event_a, EventStaffRole::CheckInStaff);

        let check_in_only = StreamPrincipal {
            user_id: Some(5),
            email_verified: true,
            staff_roles: staff_roles.clone(),
            ..Default::default()
        };
        assert!(check_in_only.can_receive(&notif(
            RealtimeModule::CheckIn,
            EventAudience::EventStaff {
                event_pid: event_a,
                min_role: EventStaffRole::CheckInStaff,
            },
            Some(event_a)
        )));
        assert!(!check_in_only.can_receive(&notif(
            RealtimeModule::ReviewQueue,
            EventAudience::EventStaff {
                event_pid: event_a,
                min_role: EventStaffRole::CoOrganizer,
            },
            Some(event_a)
        )));
        assert!(!check_in_only.can_receive(&notif(
            RealtimeModule::CheckIn,
            EventAudience::EventStaff {
                event_pid: event_b,
                min_role: EventStaffRole::CheckInStaff,
            },
            Some(event_b)
        )));

        let unverified_staff = StreamPrincipal {
            user_id: Some(6),
            email_verified: false,
            staff_roles,
            ..Default::default()
        };
        assert!(!unverified_staff.can_receive(&notif(
            RealtimeModule::CheckIn,
            EventAudience::EventStaff {
                event_pid: event_a,
                min_role: EventStaffRole::CheckInStaff,
            },
            Some(event_a)
        )));
    }

    #[test]
    fn kiosk_locked_session_isolates_all_other_events_and_public_traffic() {
        let locked_event = Uuid::new_v4();
        let other_event = Uuid::new_v4();
        let mut staff_roles = HashMap::new();
        staff_roles.insert(locked_event, EventStaffRole::CheckInStaff);
        staff_roles.insert(other_event, EventStaffRole::CoOrganizer);

        let kiosk = StreamPrincipal {
            user_id: Some(9),
            session_id: Some(99),
            email_verified: true,
            staff_roles,
            kiosk_locked_event_pid: Some(locked_event),
            ..Default::default()
        };

        assert!(kiosk.can_receive(&notif(
            RealtimeModule::CheckIn,
            EventAudience::EventStaff {
                event_pid: locked_event,
                min_role: EventStaffRole::CheckInStaff,
            },
            Some(locked_event)
        )));
        assert!(!kiosk.can_receive(&notif(
            RealtimeModule::PublicEvents,
            EventAudience::Public,
            None
        )));
        assert!(!kiosk.can_receive(&notif(
            RealtimeModule::CheckIn,
            EventAudience::EventStaff {
                event_pid: other_event,
                min_role: EventStaffRole::CheckInStaff,
            },
            Some(other_event)
        )));
        assert!(!kiosk.can_receive(&notif(
            RealtimeModule::Announcements,
            EventAudience::User(9),
            None
        )));
    }
}
