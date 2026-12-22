//! Community contribution ledger (ADR-056, design 4.4).
//!
//! The ledger (`contribution_entries`) is insert-only and is the only source of truth for points.
//! Every automatic award comes from the reconciler ([`reconcile`]), which compares the verified
//! state of each source with the ledger and writes the difference. Writers follow one lock order
//! (design 4.3): the events they write rows for ([`locks::EventLocks`]), then the ledger lock
//! (`contribution_ledger_state`, READ COMMITTED only), then they read sources and plan.

pub mod access;
pub mod admin;
pub mod admin_reads;
pub mod evidence;
pub mod evidence_sources;
pub mod hooks;
pub mod idempotency;
pub mod locks;
pub mod notice_watcher;
pub mod profile;
pub mod queue;
pub mod ranking;
pub mod realtime;
pub mod reconcile;
pub mod rules;

use std::fmt;

use uuid::Uuid;

/// SQL predicate of a publicly eligible member over `users u` joined to
/// `member_leaderboard_settings s` (`s.user_id = u.id`): an active account with a public profile
/// that opted in. The ranking statements reuse it; `public_member_ids` (design 4.3 step 5) and
/// `policies::is_publicly_listed` mirror it.
pub const PUBLIC_ELIGIBILITY_SQL: &str =
    "u.status = 'active' AND u.public_profile_enabled AND COALESCE(s.opted_in, FALSE)";

/// The eight rule kinds plus `adjustment` (design 4.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ContributionKind {
    EventAttendance,
    QaQuestion,
    TopicProposal,
    CoSpeakerTalk,
    SpeakerTalk,
    VolunteerTask,
    OrganizerDuty,
    SpecialContribution,
    Adjustment,
}

impl ContributionKind {
    /// Kinds that have a row in `contribution_rules`.
    pub const RULE_KINDS: [Self; 8] = [
        Self::EventAttendance,
        Self::QaQuestion,
        Self::TopicProposal,
        Self::CoSpeakerTalk,
        Self::SpeakerTalk,
        Self::VolunteerTask,
        Self::OrganizerDuty,
        Self::SpecialContribution,
    ];

    /// Presence tiers, highest first (design 3.2 rule 1).
    pub const PRESENCE_TIERS: [Self; 3] = [
        Self::SpeakerTalk,
        Self::CoSpeakerTalk,
        Self::EventAttendance,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::EventAttendance => "event_attendance",
            Self::QaQuestion => "qa_question",
            Self::TopicProposal => "topic_proposal",
            Self::CoSpeakerTalk => "co_speaker_talk",
            Self::SpeakerTalk => "speaker_talk",
            Self::VolunteerTask => "volunteer_task",
            Self::OrganizerDuty => "organizer_duty",
            Self::SpecialContribution => "special_contribution",
            Self::Adjustment => "adjustment",
        }
    }

    /// English label used by the UI and the CLI tables.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::EventAttendance => "Event attendance",
            Self::QaQuestion => "Q&A question",
            Self::TopicProposal => "Topic proposal",
            Self::CoSpeakerTalk => "Co-speaker talk",
            Self::SpeakerTalk => "Main speaker talk",
            Self::VolunteerTask => "Volunteer task",
            Self::OrganizerDuty => "Organizer duty",
            Self::SpecialContribution => "Special contribution",
            Self::Adjustment => "Adjustment",
        }
    }

    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "event_attendance" => Some(Self::EventAttendance),
            "qa_question" => Some(Self::QaQuestion),
            "topic_proposal" => Some(Self::TopicProposal),
            "co_speaker_talk" => Some(Self::CoSpeakerTalk),
            "speaker_talk" => Some(Self::SpeakerTalk),
            "volunteer_task" => Some(Self::VolunteerTask),
            "organizer_duty" => Some(Self::OrganizerDuty),
            "special_contribution" => Some(Self::SpecialContribution),
            "adjustment" => Some(Self::Adjustment),
            _ => None,
        }
    }

    #[must_use]
    pub const fn is_presence_tier(self) -> bool {
        matches!(
            self,
            Self::SpeakerTalk | Self::CoSpeakerTalk | Self::EventAttendance
        )
    }

    /// Rank inside the presence tier: 0 is the highest.
    #[must_use]
    pub const fn presence_rank(self) -> Option<usize> {
        match self {
            Self::SpeakerTalk => Some(0),
            Self::CoSpeakerTalk => Some(1),
            Self::EventAttendance => Some(2),
            _ => None,
        }
    }
}

impl fmt::Display for ContributionKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EntryType {
    Award,
    Adjustment,
    Reversal,
}

impl EntryType {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Award => "award",
            Self::Adjustment => "adjustment",
            Self::Reversal => "reversal",
        }
    }

    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "award" => Some(Self::Award),
            "adjustment" => Some(Self::Adjustment),
            "reversal" => Some(Self::Reversal),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Origin {
    System,
    Backfill,
    Admin,
}

impl Origin {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Backfill => "backfill",
            Self::Admin => "admin",
        }
    }

    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "system" => Some(Self::System),
            "backfill" => Some(Self::Backfill),
            "admin" => Some(Self::Admin),
            _ => None,
        }
    }
}

/// Source table of an automatic award (`contribution_entries.source_type`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SourceType {
    EventCheckIn,
    EventParticipation,
    VolunteerAssignment,
    EventQuestion,
    TopicRequest,
}

impl SourceType {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::EventCheckIn => "event_check_in",
            Self::EventParticipation => "event_participation",
            Self::VolunteerAssignment => "volunteer_assignment",
            Self::EventQuestion => "event_question",
            Self::TopicRequest => "topic_request",
        }
    }

    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "event_check_in" => Some(Self::EventCheckIn),
            "event_participation" => Some(Self::EventParticipation),
            "volunteer_assignment" => Some(Self::VolunteerAssignment),
            "event_question" => Some(Self::EventQuestion),
            "topic_request" => Some(Self::TopicRequest),
            _ => None,
        }
    }
}

/// `contribution_entries.system_reason`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SystemReason {
    EventCompleted,
    CheckInSynced,
    VolunteerCompleted,
    QaModerated,
    TopicModerated,
    EventDeleted,
    TierSuperseded,
    SourceInvalidated,
    AdminTierChange,
    ReconcileRepair,
    Backfill,
    Rescore,
}

impl SystemReason {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::EventCompleted => "event_completed",
            Self::CheckInSynced => "check_in_synced",
            Self::VolunteerCompleted => "volunteer_completed",
            Self::QaModerated => "qa_moderated",
            Self::TopicModerated => "topic_moderated",
            Self::EventDeleted => "event_deleted",
            Self::TierSuperseded => "tier_superseded",
            Self::SourceInvalidated => "source_invalidated",
            Self::AdminTierChange => "admin_tier_change",
            Self::ReconcileRepair => "reconcile_repair",
            Self::Backfill => "backfill",
            Self::Rescore => "rescore",
        }
    }
}

/// What a ledger write changed, returned to the caller so it can publish the per-member SSE
/// topics after commit (design 4.3 step 6, 4.12). An empty set means nothing was written.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ContributionChangeSet {
    pub revision: i64,
    pub public_revision: i64,
    /// Members whose rows changed, ascending and de-duplicated.
    pub member_ids: Vec<i64>,
    /// Events the written rows name, de-duplicated.
    pub event_pids: Vec<Uuid>,
    /// The subset of `member_ids` that is publicly eligible, ascending.
    pub public_member_ids: Vec<i64>,
    /// `users.pid` of `public_member_ids`, in the same order.
    pub public_member_pids: Vec<Uuid>,
    /// Number of ledger rows written.
    pub rows_written: usize,
}

impl ContributionChangeSet {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows_written == 0
    }

    /// Fold another change set of the same request into this one (several transactions, for
    /// example the per-scan transactions of an offline sync batch).
    pub fn merge(&mut self, other: &Self) {
        if other.is_empty() {
            return;
        }
        self.revision = self.revision.max(other.revision);
        self.public_revision = self.public_revision.max(other.public_revision);
        self.rows_written += other.rows_written;
        for id in &other.member_ids {
            if !self.member_ids.contains(id) {
                self.member_ids.push(*id);
            }
        }
        self.member_ids.sort_unstable();
        for pid in &other.event_pids {
            if !self.event_pids.contains(pid) {
                self.event_pids.push(*pid);
            }
        }
        for (id, pid) in other
            .public_member_ids
            .iter()
            .zip(other.public_member_pids.iter())
        {
            if !self.public_member_ids.contains(id) {
                self.public_member_ids.push(*id);
                self.public_member_pids.push(*pid);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_round_trip_and_presence_order() {
        for kind in ContributionKind::RULE_KINDS {
            assert_eq!(ContributionKind::parse(kind.as_str()), Some(kind));
        }
        assert_eq!(
            ContributionKind::parse("adjustment"),
            Some(ContributionKind::Adjustment)
        );
        assert!(ContributionKind::parse("certificate").is_none());
        let ranks: Vec<_> = ContributionKind::PRESENCE_TIERS
            .iter()
            .map(|k| k.presence_rank())
            .collect();
        assert_eq!(ranks, vec![Some(0), Some(1), Some(2)]);
        assert!(!ContributionKind::VolunteerTask.is_presence_tier());
    }

    #[test]
    fn change_sets_merge_without_duplicates() {
        let mut a = ContributionChangeSet {
            revision: 3,
            public_revision: 1,
            member_ids: vec![2],
            event_pids: vec![],
            public_member_ids: vec![2],
            public_member_pids: vec![Uuid::from_u128(2)],
            rows_written: 1,
        };
        let b = ContributionChangeSet {
            revision: 4,
            public_revision: 2,
            member_ids: vec![1, 2],
            event_pids: vec![],
            public_member_ids: vec![2],
            public_member_pids: vec![Uuid::from_u128(2)],
            rows_written: 2,
        };
        a.merge(&b);
        assert_eq!(a.revision, 4);
        assert_eq!(a.member_ids, vec![1, 2]);
        assert_eq!(a.public_member_ids, vec![2]);
        assert_eq!(a.rows_written, 3);
        a.merge(&ContributionChangeSet::default());
        assert_eq!(a.rows_written, 3);
    }
}
