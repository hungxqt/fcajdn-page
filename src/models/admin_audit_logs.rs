//! Unified append-only Admin audit log (Finding 11, closing `V53` / `Q51`).
//!
//! All entries record inside the mutation's `DatabaseTransaction` (`record_in_tx`), enforce strict
//! `(action, target_type)` pairing, and reject any PII or credential keys in `metadata`.

use std::str::FromStr;

use loco_rs::prelude::*;
use sea_orm::{ActiveValue::Set, DatabaseTransaction};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use uuid::Uuid;

pub use super::_entities::admin_audit_logs::{self, ActiveModel, Column, Entity, Model};
pub type AdminAuditLogs = Entity;

/// Deterministic UUID target for the `email_ownership_policies (id = 1)` singleton (`SMALLINT` PK).
pub const EMAIL_OWNERSHIP_POLICY_TARGET_PID: Uuid = Uuid::from_u128(1);
/// Deterministic UUID target for centralized realtime feature flags (`system_feature_flags`).
pub const REALTIME_FEATURE_FLAGS_TARGET_PID: Uuid = Uuid::from_u128(2);
/// Deterministic UUID target for the `multi_account_enabled` flag (Multi-account Switch).
pub const MULTI_ACCOUNT_POLICY_TARGET_PID: Uuid = Uuid::from_u128(3);

const FORBIDDEN_METADATA_KEYS: &[&str] = &[
    "email",
    "actor_email",
    "target_email",
    "recipient_email",
    "pending_email",
    "password",
    "password_hash",
    "token",
    "raw_token",
    "token_hash",
    "api_key",
    "secret",
    "ip",
    "ip_address",
    "remote_addr",
    "online_url",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuditTargetType {
    User,
    Event,
    Registration,
    SpeakerSubmission,
    Policy,
    EventSeries,
    TopicRequest,
    LuckyDraw,
    EventPhoto,
    LabChecklistTemplate,
    EventPoll,
    ReferralCode,
    PrepTemplate,
    Sponsor,
    ChatopsEndpoint,
    VolunteerRole,
    VolunteerAssignment,
    CommunityResource,
    ContributionMember,
    ContributionRule,
}

impl AuditTargetType {
    pub const ALL: [&'static str; 20] = [
        "user",
        "event",
        "registration",
        "speaker_submission",
        "policy",
        "event_series",
        "topic_request",
        "lucky_draw",
        "event_photo",
        "lab_checklist_template",
        "event_poll",
        "referral_code",
        "prep_template",
        "sponsor",
        "chatops_endpoint",
        "volunteer_role",
        "volunteer_assignment",
        "community_resource",
        "contribution_member",
        "contribution_rule",
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Event => "event",
            Self::Registration => "registration",
            Self::SpeakerSubmission => "speaker_submission",
            Self::Policy => "policy",
            Self::EventSeries => "event_series",
            Self::TopicRequest => "topic_request",
            Self::LuckyDraw => "lucky_draw",
            Self::EventPhoto => "event_photo",
            Self::LabChecklistTemplate => "lab_checklist_template",
            Self::EventPoll => "event_poll",
            Self::ReferralCode => "referral_code",
            Self::PrepTemplate => "prep_template",
            Self::Sponsor => "sponsor",
            Self::ChatopsEndpoint => "chatops_endpoint",
            Self::VolunteerRole => "volunteer_role",
            Self::VolunteerAssignment => "volunteer_assignment",
            Self::CommunityResource => "community_resource",
            Self::ContributionMember => "contribution_member",
            Self::ContributionRule => "contribution_rule",
        }
    }
}

impl FromStr for AuditTargetType {
    type Err = &'static str;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s {
            "user" => Ok(Self::User),
            "event" => Ok(Self::Event),
            "registration" => Ok(Self::Registration),
            "speaker_submission" => Ok(Self::SpeakerSubmission),
            "policy" => Ok(Self::Policy),
            "event_series" => Ok(Self::EventSeries),
            "topic_request" => Ok(Self::TopicRequest),
            "lucky_draw" => Ok(Self::LuckyDraw),
            "event_photo" => Ok(Self::EventPhoto),
            "lab_checklist_template" => Ok(Self::LabChecklistTemplate),
            "event_poll" => Ok(Self::EventPoll),
            "referral_code" => Ok(Self::ReferralCode),
            "prep_template" => Ok(Self::PrepTemplate),
            "sponsor" => Ok(Self::Sponsor),
            "chatops_endpoint" => Ok(Self::ChatopsEndpoint),
            "volunteer_role" => Ok(Self::VolunteerRole),
            "volunteer_assignment" => Ok(Self::VolunteerAssignment),
            "community_resource" => Ok(Self::CommunityResource),
            "contribution_member" => Ok(Self::ContributionMember),
            "contribution_rule" => Ok(Self::ContributionRule),
            _ => Err("unknown admin audit target_type"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuditAction {
    UserRoleChanged,
    UserSuspended,
    UserReactivated,
    UserVerifiedByAdmin,
    EventPublished,
    EventCancelled,
    EventDraftDeleted,
    EventDeleted,
    EventStaffAssigned,
    EventStaffRevoked,
    EventRsvpReconfirmationPolicyUpdated,
    WaitlistPromoted,
    PolicyEmailOwnershipUpdated,
    PolicyRealtimeFeatureFlagsUpdated,
    PolicyMultiAccountUpdated,
    EventFinalized,
    AttendeeManuallyAdded,
    AttendeeRejected,
    AttendeeRevoked,
    AttendeeRsvpAutoReleased,
    SpeakerRejected,
    SpeakerRevoked,
    ParticipationRestrictionLifted,
    EventSeriesCreated,
    EventSeriesUpdated,
    TopicRequestModerated,
    TopicRequestMerged,
    QaModerated,
    VenueMapUpdated,
    CheckInRecorded,
    CheckInOfflineDiscarded,
    LuckyDrawPrizeCreated,
    LuckyDrawPrizeUpdated,
    LuckyDrawPrizeArchived,
    LuckyDrawExecuted,
    LuckyDrawWinnerClaimed,
    LuckyDrawWinnerForfeited,
    EventPhotoUploaded,
    EventPhotoUpdated,
    EventPhotoReordered,
    EventPhotoRetired,
    EventPhotoAlbumUpdated,
    EventPhotoTakedownResolved,
    LabChecklistUpdated,
    LabChecklistTemplateCreated,
    LabChecklistTemplateUpdated,
    LabChecklistTemplateArchived,
    PollCreated,
    PollUpdated,
    PollOpened,
    PollClosed,
    PollAnswerRevealed,
    PollArchived,
    ReferralCodeCreated,
    ReferralCodeUpdated,
    ReferralCodeDeactivated,
    EventPrepTemplateApplied,
    EventPrepTaskCreated,
    EventPrepTaskUpdated,
    EventPrepTaskDeleted,
    EventPrepTasksReordered,
    PrepTemplateCreated,
    PrepTemplateUpdated,
    PrepTemplateArchived,
    PrepTemplateRestored,
    EventSponsorsUpdated,
    SponsorCreated,
    SponsorUpdated,
    SponsorArchived,
    SponsorLogoUpdated,
    SponsorLogoDeleted,
    KioskConfigUpdated,
    KioskSessionLocked,
    KioskSessionUnlocked,
    BadgeRosterExported,
    ChatopsEndpointCreated,
    ChatopsEndpointUpdated,
    ChatopsEndpointDeleted,
    ChatopsTestSent,
    VolunteerRoleCreated,
    VolunteerRoleUpdated,
    VolunteerRoleArchived,
    VolunteerAssignmentReviewed,
    VolunteerAssignmentCompleted,
    SlidePublicAccessUpdated,
    CommunityResourceCreated,
    CommunityResourceUpdated,
    CommunityResourceArchived,
    CommunityResourceReportResolved,
    ContributionRecorded,
    ContributionAdjusted,
    ContributionReversed,
    ContributionReplaced,
    ContributionSourceCredited,
    ContributionBulkAwarded,
    ContributionRuleVersioned,
    ContributionRescored,
    PolicyFeatureSwitchUpdated,
}

impl AuditAction {
    pub const ALL: [&'static str; 98] = [
        "user.role_changed",
        "user.suspended",
        "user.reactivated",
        "user.verified_by_admin",
        "event.published",
        "event.cancelled",
        "event.draft_deleted",
        "event.deleted",
        "event.staff_assigned",
        "event.staff_revoked",
        "event.rsvp_reconfirmation_policy_updated",
        "waitlist.promoted",
        "policy.email_ownership_updated",
        "policy.realtime_feature_flags_updated",
        "policy.multi_account_updated",
        "event.finalized",
        "attendee.manually_added",
        "attendee.rejected",
        "attendee.revoked",
        "attendee.rsvp_auto_released",
        "speaker.rejected",
        "speaker.revoked",
        "slide.public_access_updated",
        "participation_restriction.lifted",
        "event_series.created",
        "event_series.updated",
        "topic_request.moderated",
        "topic_request.merged",
        "qa.moderated",
        "venue_map.updated",
        "check_in.recorded",
        "check_in.offline_discarded",
        "lucky_draw.prize_created",
        "lucky_draw.prize_updated",
        "lucky_draw.prize_archived",
        "lucky_draw.executed",
        "lucky_draw.winner_claimed",
        "lucky_draw.winner_forfeited",
        "event_photo.uploaded",
        "event_photo.updated",
        "event_photo.reordered",
        "event_photo.retired",
        "event_photo.album_updated",
        "event_photo.takedown_resolved",
        "lab_checklist.updated",
        "lab_checklist_template.created",
        "lab_checklist_template.updated",
        "lab_checklist_template.archived",
        "poll.created",
        "poll.updated",
        "poll.opened",
        "poll.closed",
        "poll.answer_revealed",
        "poll.archived",
        "referral_code.created",
        "referral_code.updated",
        "referral_code.deactivated",
        "event.prep_template_applied",
        "event.prep_task_created",
        "event.prep_task_updated",
        "event.prep_task_deleted",
        "event.prep_tasks_reordered",
        "prep_template.created",
        "prep_template.updated",
        "prep_template.archived",
        "prep_template.restored",
        "event.sponsors_updated",
        "sponsor.created",
        "sponsor.updated",
        "sponsor.archived",
        "sponsor.logo_updated",
        "sponsor.logo_deleted",
        "kiosk.config_updated",
        "kiosk.session_locked",
        "kiosk.session_unlocked",
        "badge.roster_exported",
        "chatops.endpoint_created",
        "chatops.endpoint_updated",
        "chatops.endpoint_deleted",
        "chatops.test_sent",
        "volunteer_role.created",
        "volunteer_role.updated",
        "volunteer_role.archived",
        "volunteer_assignment.reviewed",
        "volunteer_assignment.completed",
        "community_resource.created",
        "community_resource.updated",
        "community_resource.archived",
        "community_resource.report_resolved",
        "contribution.recorded",
        "contribution.adjusted",
        "contribution.reversed",
        "contribution.replaced",
        "contribution.source_credited",
        "contribution.bulk_awarded",
        "contribution_rule.versioned",
        "contribution.rescored",
        "policy.feature_switch_updated",
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UserRoleChanged => "user.role_changed",
            Self::UserSuspended => "user.suspended",
            Self::UserReactivated => "user.reactivated",
            Self::UserVerifiedByAdmin => "user.verified_by_admin",
            Self::EventPublished => "event.published",
            Self::EventCancelled => "event.cancelled",
            Self::EventDraftDeleted => "event.draft_deleted",
            Self::EventDeleted => "event.deleted",
            Self::EventStaffAssigned => "event.staff_assigned",
            Self::EventStaffRevoked => "event.staff_revoked",
            Self::EventRsvpReconfirmationPolicyUpdated => {
                "event.rsvp_reconfirmation_policy_updated"
            }
            Self::WaitlistPromoted => "waitlist.promoted",
            Self::PolicyEmailOwnershipUpdated => "policy.email_ownership_updated",
            Self::PolicyRealtimeFeatureFlagsUpdated => "policy.realtime_feature_flags_updated",
            Self::PolicyMultiAccountUpdated => "policy.multi_account_updated",
            Self::EventFinalized => "event.finalized",
            Self::AttendeeManuallyAdded => "attendee.manually_added",
            Self::AttendeeRejected => "attendee.rejected",
            Self::AttendeeRevoked => "attendee.revoked",
            Self::AttendeeRsvpAutoReleased => "attendee.rsvp_auto_released",
            Self::SpeakerRejected => "speaker.rejected",
            Self::SpeakerRevoked => "speaker.revoked",
            Self::ParticipationRestrictionLifted => "participation_restriction.lifted",
            Self::EventSeriesCreated => "event_series.created",
            Self::EventSeriesUpdated => "event_series.updated",
            Self::TopicRequestModerated => "topic_request.moderated",
            Self::TopicRequestMerged => "topic_request.merged",
            Self::QaModerated => "qa.moderated",
            Self::VenueMapUpdated => "venue_map.updated",
            Self::CheckInRecorded => "check_in.recorded",
            Self::CheckInOfflineDiscarded => "check_in.offline_discarded",
            Self::LuckyDrawPrizeCreated => "lucky_draw.prize_created",
            Self::LuckyDrawPrizeUpdated => "lucky_draw.prize_updated",
            Self::LuckyDrawPrizeArchived => "lucky_draw.prize_archived",
            Self::LuckyDrawExecuted => "lucky_draw.executed",
            Self::LuckyDrawWinnerClaimed => "lucky_draw.winner_claimed",
            Self::LuckyDrawWinnerForfeited => "lucky_draw.winner_forfeited",
            Self::EventPhotoUploaded => "event_photo.uploaded",
            Self::EventPhotoUpdated => "event_photo.updated",
            Self::EventPhotoReordered => "event_photo.reordered",
            Self::EventPhotoRetired => "event_photo.retired",
            Self::EventPhotoAlbumUpdated => "event_photo.album_updated",
            Self::EventPhotoTakedownResolved => "event_photo.takedown_resolved",
            Self::LabChecklistUpdated => "lab_checklist.updated",
            Self::LabChecklistTemplateCreated => "lab_checklist_template.created",
            Self::LabChecklistTemplateUpdated => "lab_checklist_template.updated",
            Self::LabChecklistTemplateArchived => "lab_checklist_template.archived",
            Self::PollCreated => "poll.created",
            Self::PollUpdated => "poll.updated",
            Self::PollOpened => "poll.opened",
            Self::PollClosed => "poll.closed",
            Self::PollAnswerRevealed => "poll.answer_revealed",
            Self::PollArchived => "poll.archived",
            Self::ReferralCodeCreated => "referral_code.created",
            Self::ReferralCodeUpdated => "referral_code.updated",
            Self::ReferralCodeDeactivated => "referral_code.deactivated",
            Self::EventPrepTemplateApplied => "event.prep_template_applied",
            Self::EventPrepTaskCreated => "event.prep_task_created",
            Self::EventPrepTaskUpdated => "event.prep_task_updated",
            Self::EventPrepTaskDeleted => "event.prep_task_deleted",
            Self::EventPrepTasksReordered => "event.prep_tasks_reordered",
            Self::PrepTemplateCreated => "prep_template.created",
            Self::PrepTemplateUpdated => "prep_template.updated",
            Self::PrepTemplateArchived => "prep_template.archived",
            Self::PrepTemplateRestored => "prep_template.restored",
            Self::EventSponsorsUpdated => "event.sponsors_updated",
            Self::SponsorCreated => "sponsor.created",
            Self::SponsorUpdated => "sponsor.updated",
            Self::SponsorArchived => "sponsor.archived",
            Self::SponsorLogoUpdated => "sponsor.logo_updated",
            Self::SponsorLogoDeleted => "sponsor.logo_deleted",
            Self::KioskConfigUpdated => "kiosk.config_updated",
            Self::KioskSessionLocked => "kiosk.session_locked",
            Self::KioskSessionUnlocked => "kiosk.session_unlocked",
            Self::BadgeRosterExported => "badge.roster_exported",
            Self::ChatopsEndpointCreated => "chatops.endpoint_created",
            Self::ChatopsEndpointUpdated => "chatops.endpoint_updated",
            Self::ChatopsEndpointDeleted => "chatops.endpoint_deleted",
            Self::ChatopsTestSent => "chatops.test_sent",
            Self::VolunteerRoleCreated => "volunteer_role.created",
            Self::VolunteerRoleUpdated => "volunteer_role.updated",
            Self::VolunteerRoleArchived => "volunteer_role.archived",
            Self::VolunteerAssignmentReviewed => "volunteer_assignment.reviewed",
            Self::VolunteerAssignmentCompleted => "volunteer_assignment.completed",
            Self::SlidePublicAccessUpdated => "slide.public_access_updated",
            Self::CommunityResourceCreated => "community_resource.created",
            Self::CommunityResourceUpdated => "community_resource.updated",
            Self::CommunityResourceArchived => "community_resource.archived",
            Self::CommunityResourceReportResolved => "community_resource.report_resolved",
            Self::ContributionRecorded => "contribution.recorded",
            Self::ContributionAdjusted => "contribution.adjusted",
            Self::ContributionReversed => "contribution.reversed",
            Self::ContributionReplaced => "contribution.replaced",
            Self::ContributionSourceCredited => "contribution.source_credited",
            Self::ContributionBulkAwarded => "contribution.bulk_awarded",
            Self::ContributionRuleVersioned => "contribution_rule.versioned",
            Self::ContributionRescored => "contribution.rescored",
            Self::PolicyFeatureSwitchUpdated => "policy.feature_switch_updated",
        }
    }

    #[must_use]
    pub const fn target_type(self) -> AuditTargetType {
        match self {
            Self::UserRoleChanged
            | Self::UserSuspended
            | Self::UserReactivated
            | Self::UserVerifiedByAdmin => AuditTargetType::User,
            Self::EventPublished
            | Self::EventCancelled
            | Self::EventDraftDeleted
            | Self::EventDeleted
            | Self::EventStaffAssigned
            | Self::EventStaffRevoked
            | Self::EventRsvpReconfirmationPolicyUpdated
            | Self::EventPrepTemplateApplied
            | Self::EventPrepTaskCreated
            | Self::EventPrepTaskUpdated
            | Self::EventPrepTaskDeleted
            | Self::EventPrepTasksReordered
            | Self::EventFinalized
            | Self::ParticipationRestrictionLifted
            | Self::QaModerated
            | Self::VenueMapUpdated
            | Self::CheckInRecorded
            | Self::CheckInOfflineDiscarded
            | Self::LabChecklistUpdated
            | Self::EventSponsorsUpdated
            | Self::KioskConfigUpdated
            | Self::KioskSessionLocked
            | Self::KioskSessionUnlocked
            | Self::BadgeRosterExported => AuditTargetType::Event,
            Self::WaitlistPromoted
            | Self::AttendeeManuallyAdded
            | Self::AttendeeRejected
            | Self::AttendeeRevoked
            | Self::AttendeeRsvpAutoReleased => AuditTargetType::Registration,
            Self::SpeakerRejected | Self::SpeakerRevoked | Self::SlidePublicAccessUpdated => {
                AuditTargetType::SpeakerSubmission
            }
            Self::PolicyEmailOwnershipUpdated
            | Self::PolicyRealtimeFeatureFlagsUpdated
            | Self::PolicyMultiAccountUpdated => AuditTargetType::Policy,
            Self::EventSeriesCreated | Self::EventSeriesUpdated => AuditTargetType::EventSeries,
            Self::TopicRequestModerated | Self::TopicRequestMerged => AuditTargetType::TopicRequest,
            Self::LuckyDrawPrizeCreated
            | Self::LuckyDrawPrizeUpdated
            | Self::LuckyDrawPrizeArchived
            | Self::LuckyDrawExecuted
            | Self::LuckyDrawWinnerClaimed
            | Self::LuckyDrawWinnerForfeited => AuditTargetType::LuckyDraw,
            Self::EventPhotoUploaded
            | Self::EventPhotoUpdated
            | Self::EventPhotoReordered
            | Self::EventPhotoRetired
            | Self::EventPhotoAlbumUpdated
            | Self::EventPhotoTakedownResolved => AuditTargetType::EventPhoto,
            Self::LabChecklistTemplateCreated
            | Self::LabChecklistTemplateUpdated
            | Self::LabChecklistTemplateArchived => AuditTargetType::LabChecklistTemplate,
            Self::PollCreated
            | Self::PollUpdated
            | Self::PollOpened
            | Self::PollClosed
            | Self::PollAnswerRevealed
            | Self::PollArchived => AuditTargetType::EventPoll,
            Self::ReferralCodeCreated
            | Self::ReferralCodeUpdated
            | Self::ReferralCodeDeactivated => AuditTargetType::ReferralCode,
            Self::PrepTemplateCreated
            | Self::PrepTemplateUpdated
            | Self::PrepTemplateArchived
            | Self::PrepTemplateRestored => AuditTargetType::PrepTemplate,
            Self::SponsorCreated
            | Self::SponsorUpdated
            | Self::SponsorArchived
            | Self::SponsorLogoUpdated
            | Self::SponsorLogoDeleted => AuditTargetType::Sponsor,
            Self::ChatopsEndpointCreated
            | Self::ChatopsEndpointUpdated
            | Self::ChatopsEndpointDeleted
            | Self::ChatopsTestSent => AuditTargetType::ChatopsEndpoint,
            Self::VolunteerRoleCreated
            | Self::VolunteerRoleUpdated
            | Self::VolunteerRoleArchived => AuditTargetType::VolunteerRole,
            Self::VolunteerAssignmentReviewed | Self::VolunteerAssignmentCompleted => {
                AuditTargetType::VolunteerAssignment
            }
            Self::CommunityResourceCreated
            | Self::CommunityResourceUpdated
            | Self::CommunityResourceArchived
            | Self::CommunityResourceReportResolved => AuditTargetType::CommunityResource,
            Self::ContributionRecorded
            | Self::ContributionAdjusted
            | Self::ContributionReversed
            | Self::ContributionReplaced
            | Self::ContributionSourceCredited => AuditTargetType::ContributionMember,
            Self::ContributionBulkAwarded => AuditTargetType::Event,
            Self::ContributionRuleVersioned | Self::ContributionRescored => {
                AuditTargetType::ContributionRule
            }
            Self::PolicyFeatureSwitchUpdated => AuditTargetType::Policy,
        }
    }
}

impl AuditAction {
    /// Actions written only by code the curated registration model removes. The table is
    /// append-only, so they stay in the CHECK and in `from_str` (the audit viewer must still
    /// parse old rows); nothing new may write them.
    #[must_use]
    pub const fn is_legacy(self) -> bool {
        matches!(self, Self::WaitlistPromoted)
    }
}

impl FromStr for AuditAction {
    type Err = &'static str;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s {
            "user.role_changed" => Ok(Self::UserRoleChanged),
            "user.suspended" => Ok(Self::UserSuspended),
            "user.reactivated" => Ok(Self::UserReactivated),
            "user.verified_by_admin" => Ok(Self::UserVerifiedByAdmin),
            "event.published" => Ok(Self::EventPublished),
            "event.cancelled" => Ok(Self::EventCancelled),
            "event.draft_deleted" => Ok(Self::EventDraftDeleted),
            "event.deleted" => Ok(Self::EventDeleted),
            "event.staff_assigned" => Ok(Self::EventStaffAssigned),
            "event.staff_revoked" => Ok(Self::EventStaffRevoked),
            "event.rsvp_reconfirmation_policy_updated" => {
                Ok(Self::EventRsvpReconfirmationPolicyUpdated)
            }
            "waitlist.promoted" => Ok(Self::WaitlistPromoted),
            "policy.email_ownership_updated" => Ok(Self::PolicyEmailOwnershipUpdated),
            "policy.realtime_feature_flags_updated" => Ok(Self::PolicyRealtimeFeatureFlagsUpdated),
            "policy.multi_account_updated" => Ok(Self::PolicyMultiAccountUpdated),
            "event.finalized" => Ok(Self::EventFinalized),
            "attendee.manually_added" => Ok(Self::AttendeeManuallyAdded),
            "attendee.rejected" => Ok(Self::AttendeeRejected),
            "attendee.revoked" => Ok(Self::AttendeeRevoked),
            "attendee.rsvp_auto_released" => Ok(Self::AttendeeRsvpAutoReleased),
            "speaker.rejected" => Ok(Self::SpeakerRejected),
            "speaker.revoked" => Ok(Self::SpeakerRevoked),
            "participation_restriction.lifted" => Ok(Self::ParticipationRestrictionLifted),
            "event_series.created" => Ok(Self::EventSeriesCreated),
            "event_series.updated" => Ok(Self::EventSeriesUpdated),
            "topic_request.moderated" => Ok(Self::TopicRequestModerated),
            "topic_request.merged" => Ok(Self::TopicRequestMerged),
            "qa.moderated" => Ok(Self::QaModerated),
            "venue_map.updated" => Ok(Self::VenueMapUpdated),
            "check_in.recorded" => Ok(Self::CheckInRecorded),
            "check_in.offline_discarded" => Ok(Self::CheckInOfflineDiscarded),
            "lucky_draw.prize_created" => Ok(Self::LuckyDrawPrizeCreated),
            "lucky_draw.prize_updated" => Ok(Self::LuckyDrawPrizeUpdated),
            "lucky_draw.prize_archived" => Ok(Self::LuckyDrawPrizeArchived),
            "lucky_draw.executed" => Ok(Self::LuckyDrawExecuted),
            "lucky_draw.winner_claimed" => Ok(Self::LuckyDrawWinnerClaimed),
            "lucky_draw.winner_forfeited" => Ok(Self::LuckyDrawWinnerForfeited),
            "event_photo.uploaded" => Ok(Self::EventPhotoUploaded),
            "event_photo.updated" => Ok(Self::EventPhotoUpdated),
            "event_photo.reordered" => Ok(Self::EventPhotoReordered),
            "event_photo.retired" => Ok(Self::EventPhotoRetired),
            "event_photo.album_updated" => Ok(Self::EventPhotoAlbumUpdated),
            "event_photo.takedown_resolved" => Ok(Self::EventPhotoTakedownResolved),
            "lab_checklist.updated" => Ok(Self::LabChecklistUpdated),
            "lab_checklist_template.created" => Ok(Self::LabChecklistTemplateCreated),
            "lab_checklist_template.updated" => Ok(Self::LabChecklistTemplateUpdated),
            "lab_checklist_template.archived" => Ok(Self::LabChecklistTemplateArchived),
            "poll.created" => Ok(Self::PollCreated),
            "poll.updated" => Ok(Self::PollUpdated),
            "poll.opened" => Ok(Self::PollOpened),
            "poll.closed" => Ok(Self::PollClosed),
            "poll.answer_revealed" => Ok(Self::PollAnswerRevealed),
            "poll.archived" => Ok(Self::PollArchived),
            "referral_code.created" => Ok(Self::ReferralCodeCreated),
            "referral_code.updated" => Ok(Self::ReferralCodeUpdated),
            "referral_code.deactivated" => Ok(Self::ReferralCodeDeactivated),
            "event.prep_template_applied" => Ok(Self::EventPrepTemplateApplied),
            "event.prep_task_created" => Ok(Self::EventPrepTaskCreated),
            "event.prep_task_updated" => Ok(Self::EventPrepTaskUpdated),
            "event.prep_task_deleted" => Ok(Self::EventPrepTaskDeleted),
            "event.prep_tasks_reordered" => Ok(Self::EventPrepTasksReordered),
            "prep_template.created" => Ok(Self::PrepTemplateCreated),
            "prep_template.updated" => Ok(Self::PrepTemplateUpdated),
            "prep_template.archived" => Ok(Self::PrepTemplateArchived),
            "prep_template.restored" => Ok(Self::PrepTemplateRestored),
            "event.sponsors_updated" => Ok(Self::EventSponsorsUpdated),
            "sponsor.created" => Ok(Self::SponsorCreated),
            "sponsor.updated" => Ok(Self::SponsorUpdated),
            "sponsor.archived" => Ok(Self::SponsorArchived),
            "sponsor.logo_updated" => Ok(Self::SponsorLogoUpdated),
            "sponsor.logo_deleted" => Ok(Self::SponsorLogoDeleted),
            "kiosk.config_updated" => Ok(Self::KioskConfigUpdated),
            "kiosk.session_locked" => Ok(Self::KioskSessionLocked),
            "kiosk.session_unlocked" => Ok(Self::KioskSessionUnlocked),
            "badge.roster_exported" => Ok(Self::BadgeRosterExported),
            "chatops.endpoint_created" => Ok(Self::ChatopsEndpointCreated),
            "chatops.endpoint_updated" => Ok(Self::ChatopsEndpointUpdated),
            "chatops.endpoint_deleted" => Ok(Self::ChatopsEndpointDeleted),
            "chatops.test_sent" => Ok(Self::ChatopsTestSent),
            "volunteer_role.created" => Ok(Self::VolunteerRoleCreated),
            "volunteer_role.updated" => Ok(Self::VolunteerRoleUpdated),
            "volunteer_role.archived" => Ok(Self::VolunteerRoleArchived),
            "volunteer_assignment.reviewed" => Ok(Self::VolunteerAssignmentReviewed),
            "volunteer_assignment.completed" => Ok(Self::VolunteerAssignmentCompleted),
            "slide.public_access_updated" => Ok(Self::SlidePublicAccessUpdated),
            "community_resource.created" => Ok(Self::CommunityResourceCreated),
            "community_resource.updated" => Ok(Self::CommunityResourceUpdated),
            "community_resource.archived" => Ok(Self::CommunityResourceArchived),
            "community_resource.report_resolved" => Ok(Self::CommunityResourceReportResolved),
            "contribution.recorded" => Ok(Self::ContributionRecorded),
            "contribution.adjusted" => Ok(Self::ContributionAdjusted),
            "contribution.reversed" => Ok(Self::ContributionReversed),
            "contribution.replaced" => Ok(Self::ContributionReplaced),
            "contribution.source_credited" => Ok(Self::ContributionSourceCredited),
            "contribution.bulk_awarded" => Ok(Self::ContributionBulkAwarded),
            "contribution_rule.versioned" => Ok(Self::ContributionRuleVersioned),
            "contribution.rescored" => Ok(Self::ContributionRescored),
            "policy.feature_switch_updated" => Ok(Self::PolicyFeatureSwitchUpdated),
            _ => Err("unknown admin audit action"),
        }
    }
}

/// Single flag transition recorded inside `PolicyRealtimeFeatureFlagsUpdated`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RealtimeFlagAuditChange {
    pub key: String,
    pub old_value: bool,
    pub new_value: bool,
}

/// One presence-tier row that an admin contribution operation added through the tier re-plan
/// (FR-PTS-14). Carries pids, kind, entry type and points only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContributionTierChange {
    pub entry_pid: Uuid,
    pub member_pid: Uuid,
    pub kind: String,
    pub entry_type: String,
    pub points: i32,
}

/// Strongly typed zero-PII/zero-secret metadata payloads for audited Admin mutations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuditPayload {
    UserRoleChanged {
        from_role: &'static str,
        to_role: &'static str,
    },
    UserSuspended {
        reason: String,
    },
    UserReactivated {
        reason: Option<String>,
    },
    UserVerifiedByAdmin {
        verification_audit_id: Uuid,
        reason: Option<String>,
    },
    EventPublished {
        title: String,
    },
    EventCancelled {
        title: String,
        reason: String,
    },
    EventDraftDeleted {
        title: String,
    },
    EventDeleted {
        title: String,
        previous_status: &'static str,
    },
    EventStaffAssigned {
        staff_assignment_id: Uuid,
        staff_user_id: Uuid,
        staff_role: &'static str,
        previous_staff_role: Option<&'static str>,
    },
    EventStaffRevoked {
        staff_assignment_id: Uuid,
        staff_user_id: Uuid,
        staff_role: &'static str,
    },
    WaitlistPromoted {
        event_pid: Uuid,
        applicant_user_id: Uuid,
        override_fifo: bool,
        promoted_mode: &'static str,
        reason: Option<String>,
    },
    EventFinalized {
        reject_all_pending: bool,
        rejected_count: i64,
        notified_count: i64,
    },
    AttendeeManuallyAdded {
        event_pid: Uuid,
        applicant_user_id: Uuid,
        approved_existing_pending: bool,
        confirmed_over_limit: bool,
    },
    AttendeeRejected {
        event_pid: Uuid,
        registration_id: Uuid,
        applicant_user_id: Uuid,
        previous_status: &'static str,
        reason: String,
        ticket_invalidated: bool,
        request_id: Option<String>,
    },
    AttendeeRevoked {
        event_pid: Uuid,
        registration_id: Uuid,
        applicant_user_id: Uuid,
        previous_status: &'static str,
        reason: String,
        ticket_invalidated: bool,
        request_id: Option<String>,
    },
    SpeakerRejected {
        event_pid: Uuid,
        proposal_id: Uuid,
        applicant_user_id: Uuid,
        previous_status: &'static str,
        reason: String,
        ticket_invalidated: bool,
        request_id: Option<String>,
    },
    SpeakerRevoked {
        event_pid: Uuid,
        proposal_id: Uuid,
        applicant_user_id: Uuid,
        previous_status: &'static str,
        reason: String,
        ticket_invalidated: bool,
        request_id: Option<String>,
    },
    ParticipationRestrictionLifted {
        restriction_id: Uuid,
        target_user_id: Uuid,
        reason: String,
        request_id: Option<String>,
    },
    PolicyEmailOwnershipUpdated {
        reset_change: Option<(bool, bool)>,
        event_change: Option<(bool, bool)>,
        mfa_change: Option<(bool, bool)>,
    },
    PolicyRealtimeFeatureFlagsUpdated {
        changes: Vec<RealtimeFlagAuditChange>,
    },
    PolicyMultiAccountUpdated {
        old_value: bool,
        new_value: bool,
    },
    EventSeriesCreated {
        slug: String,
        title: String,
    },
    EventSeriesUpdated {
        slug: String,
        title: String,
        is_archived: bool,
    },
    TopicRequestModerated {
        from_status: String,
        to_status: String,
        target_event_pid: Option<Uuid>,
    },
    TopicRequestMerged {
        target_topic_pid: Uuid,
        merged_votes: i64,
        merged_speaker_interests: i64,
        repointed_submissions: i64,
    },
    QaModerated {
        question_pid: Uuid,
        operation: &'static str,
    },
    CheckInRecorded {
        check_in_id: Uuid,
        participation_id: Uuid,
    },
    /// Pending offline check-ins deliberately discarded by their owner (ADR 3.10.5).
    CheckInOfflineDiscarded {
        count: u32,
    },
    VenueMapUpdated {
        title: String,
        zone_count: usize,
    },
    LuckyDrawPrizeCreated {
        event_pid: Uuid,
        prize_pid: Uuid,
        prize_title: String,
        quantity: i32,
    },
    LuckyDrawPrizeUpdated {
        event_pid: Uuid,
        prize_pid: Uuid,
        prize_title: String,
        quantity: i32,
    },
    LuckyDrawPrizeArchived {
        event_pid: Uuid,
        prize_pid: Uuid,
        prize_title: String,
    },
    LuckyDrawExecuted {
        event_pid: Uuid,
        prize_pid: Uuid,
        prize_title: String,
        round_number: i32,
        eligible_pool_size: i32,
        winner_count: usize,
        draw_request_id: Uuid,
    },
    LuckyDrawWinnerClaimed {
        event_pid: Uuid,
        prize_pid: Uuid,
        prize_title: String,
        winner_pid: Uuid,
        round_number: i32,
    },
    LuckyDrawWinnerForfeited {
        event_pid: Uuid,
        prize_pid: Uuid,
        prize_title: String,
        winner_pid: Uuid,
        round_number: i32,
        reason: Option<String>,
        redraw_triggered: bool,
    },
    EventRsvpReconfirmationPolicyUpdated {
        enabled: bool,
        lead_hours: i32,
        auto_release_enabled: bool,
        deadline_hours: Option<i32>,
    },
    AttendeeRsvpAutoReleased {
        event_pid: Uuid,
        registration_id: Uuid,
        applicant_user_id: Uuid,
        ticket_invalidated: bool,
        deadline_hours: i32,
    },
    EventPhotoUploaded {
        photo_id: Uuid,
        event_id: Uuid,
    },
    EventPhotoUpdated {
        photo_id: Uuid,
        event_id: Uuid,
        is_featured: bool,
        has_caption: bool,
        has_alt_text: bool,
    },
    EventPhotoReordered {
        event_id: Uuid,
        photo_count: usize,
    },
    EventPhotoRetired {
        photo_id: Uuid,
        event_id: Uuid,
        reason: &'static str,
    },
    EventPhotoAlbumUpdated {
        event_id: Uuid,
        visibility: &'static str,
        has_cover_photo: bool,
    },
    EventPhotoTakedownResolved {
        request_id: Uuid,
        photo_id: Uuid,
        event_id: Uuid,
        decision: &'static str,
    },
    LabChecklistUpdated {
        event_id: Uuid,
        active_count: usize,
        archived_count: usize,
        mode: &'static str,
    },
    LabChecklistTemplateCreated {
        template_id: Uuid,
        item_count: usize,
        cloned_from_event_id: Option<Uuid>,
    },
    LabChecklistTemplateUpdated {
        template_id: Uuid,
        item_count: usize,
    },
    LabChecklistTemplateArchived {
        template_id: Uuid,
    },
    PollCreated {
        event_pid: Uuid,
        poll_pid: Uuid,
        poll_kind: String,
        is_anonymous: bool,
    },
    PollUpdated {
        event_pid: Uuid,
        poll_pid: Uuid,
    },
    PollOpened {
        event_pid: Uuid,
        poll_pid: Uuid,
    },
    PollClosed {
        event_pid: Uuid,
        poll_pid: Uuid,
    },
    PollAnswerRevealed {
        event_pid: Uuid,
        poll_pid: Uuid,
    },
    PollArchived {
        event_pid: Uuid,
        poll_pid: Uuid,
    },
    ReferralCodeCreated {
        code_id: Uuid,
        code: String,
        event_id: Option<Uuid>,
        partner_category: String,
    },
    ReferralCodeUpdated {
        code_id: Uuid,
        code: String,
        event_id: Option<Uuid>,
        partner_category: String,
        is_active: bool,
    },
    ReferralCodeDeactivated {
        code_id: Uuid,
        code: String,
        event_id: Option<Uuid>,
    },
    EventPrepTemplateApplied {
        event_id: Uuid,
        template_id: Uuid,
        created_count: usize,
        allow_duplicate: bool,
    },
    EventPrepTaskCreated {
        event_id: Uuid,
        task_id: Uuid,
        category: String,
        assigned: bool,
    },
    EventPrepTaskUpdated {
        event_id: Uuid,
        task_id: Uuid,
        status: String,
        assignee_changed: bool,
    },
    EventPrepTaskDeleted {
        event_id: Uuid,
        task_id: Uuid,
        category: String,
    },
    EventPrepTasksReordered {
        event_id: Uuid,
        task_count: usize,
    },
    PrepTemplateCreated {
        template_id: Uuid,
        item_count: usize,
        duplicated_from: Option<Uuid>,
    },
    PrepTemplateUpdated {
        template_id: Uuid,
        item_count: usize,
    },
    PrepTemplateArchived {
        template_id: Uuid,
    },
    PrepTemplateRestored {
        template_id: Uuid,
    },
    EventSponsorsUpdated {
        event_pid: Uuid,
        operation: &'static str,
        sponsor_id: Option<Uuid>,
        attachment_id: Option<Uuid>,
        tier: Option<String>,
        count: Option<usize>,
    },
    SponsorCreated {
        sponsor_id: Uuid,
        name: String,
        is_community_partner: bool,
    },
    SponsorUpdated {
        sponsor_id: Uuid,
        name: String,
        status: String,
        is_community_partner: bool,
    },
    SponsorArchived {
        sponsor_id: Uuid,
        name: String,
    },
    SponsorLogoUpdated {
        sponsor_id: Uuid,
        logo_id: Uuid,
        logo_version: i64,
    },
    SponsorLogoDeleted {
        sponsor_id: Uuid,
        logo_id: Uuid,
        logo_version: i64,
    },
    KioskConfigUpdated {
        event_pid: Uuid,
        pin_updated: bool,
        auto_reset_seconds: i16,
        allow_manual_lookup: bool,
        allow_badge_print: bool,
        default_badge_layout: String,
    },
    KioskSessionLocked {
        event_pid: Uuid,
        session_pid: Uuid,
    },
    KioskSessionUnlocked {
        event_pid: Uuid,
        session_pid: Uuid,
        unlock_method: &'static str,
    },
    BadgeRosterExported {
        event_pid: Uuid,
        count: usize,
        layout: String,
        role_filter: Option<String>,
    },
    ChatopsEndpointCreated {
        endpoint_pid: Uuid,
        provider: String,
        event_id: Option<Uuid>,
        is_enabled: bool,
        trigger_count: usize,
    },
    ChatopsEndpointUpdated {
        endpoint_pid: Uuid,
        provider: String,
        event_id: Option<Uuid>,
        is_enabled: bool,
        trigger_count: usize,
        secret_rotated: bool,
    },
    ChatopsEndpointDeleted {
        endpoint_pid: Uuid,
        provider: String,
        event_id: Option<Uuid>,
    },
    ChatopsTestSent {
        endpoint_pid: Uuid,
        provider: String,
        delivery_pid: Uuid,
    },
    VolunteerRoleCreated {
        event_id: Uuid,
        role_id: Uuid,
        title: String,
        capacity: i32,
    },
    VolunteerRoleUpdated {
        event_id: Uuid,
        role_id: Uuid,
        title: String,
        capacity: i32,
        status: String,
    },
    VolunteerRoleArchived {
        event_id: Uuid,
        role_id: Uuid,
        title: String,
    },
    VolunteerAssignmentReviewed {
        event_id: Uuid,
        role_id: Uuid,
        assignment_id: Uuid,
        volunteer_user_id: Uuid,
        decision: String,
        previous_status: String,
    },
    VolunteerAssignmentCompleted {
        event_id: Uuid,
        role_id: Uuid,
        assignment_id: Uuid,
        volunteer_user_id: Uuid,
        outcome: String,
    },
    SlidePublicAccessUpdated {
        submission_pid: Uuid,
        event_id: Uuid,
        admin_share_slides_approved: bool,
        admin_public_slides_approved: bool,
    },
    CommunityResourceCreated {
        resource_pid: Uuid,
        resource_kind: String,
        event_id: Option<Uuid>,
        series_id: Option<Uuid>,
        is_featured: bool,
    },
    CommunityResourceUpdated {
        resource_pid: Uuid,
        status: String,
        health_status: String,
        is_featured: bool,
        event_id: Option<Uuid>,
    },
    CommunityResourceArchived {
        resource_pid: Uuid,
        event_id: Option<Uuid>,
    },
    CommunityResourceReportResolved {
        report_pid: Uuid,
        source_kind: String,
        target_pid: Uuid,
        outcome_status: String,
        resolution_note: Option<String>,
    },
    ContributionRecorded {
        operation_pid: Uuid,
        member_pid: Uuid,
        entry_pid: Uuid,
        kind: String,
        points: i32,
        event_pid: Option<Uuid>,
        internal_reason: String,
        evidence_count: usize,
    },
    ContributionAdjusted {
        operation_pid: Uuid,
        member_pid: Uuid,
        entry_pid: Uuid,
        points: i32,
        event_pid: Option<Uuid>,
        internal_reason: String,
        evidence_count: usize,
    },
    ContributionReversed {
        operation_pid: Uuid,
        member_pid: Uuid,
        reversed_entry_pid: Uuid,
        reversal_entry_pid: Uuid,
        kind: String,
        points: i32,
        internal_reason: String,
        evidence_count: usize,
        tier_changes: Vec<ContributionTierChange>,
    },
    ContributionReplaced {
        operation_pid: Uuid,
        member_pid: Uuid,
        replaced_entry_pid: Uuid,
        reversal_entry_pid: Uuid,
        new_entry_pid: Uuid,
        previous_kind: String,
        previous_points: i32,
        kind: String,
        points: i32,
        internal_reason: String,
        evidence_count: usize,
        tier_changes: Vec<ContributionTierChange>,
    },
    ContributionSourceCredited {
        operation_pid: Uuid,
        member_pid: Uuid,
        entry_pid: Uuid,
        kind: String,
        points: i32,
        source_type: String,
        source_pid: Uuid,
        event_pid: Option<Uuid>,
        internal_reason: String,
        evidence_count: usize,
        tier_changes: Vec<ContributionTierChange>,
    },
    ContributionBulkAwarded {
        operation_pid: Uuid,
        kind: String,
        points_each: i32,
        awarded_count: usize,
        excluded_count: usize,
        total_points: i64,
        internal_reason: String,
        evidence_count: usize,
    },
    ContributionRuleVersioned {
        operation_pid: Uuid,
        rule_pid: Uuid,
        kind: String,
        points: Option<i32>,
        enabled: bool,
        effective_from: String,
        internal_reason: String,
    },
    ContributionRescored {
        operation_pid: Uuid,
        rule_pid: Uuid,
        kind: String,
        points: Option<i32>,
        enabled: bool,
        effective_from: String,
        window_end: Option<String>,
        replaced_count: usize,
        award_count: usize,
        points_delta: i64,
        internal_reason: String,
        tier_changes: Vec<ContributionTierChange>,
    },
    PolicyFeatureSwitchUpdated {
        switch: String,
        old_value: bool,
        new_value: bool,
    },
}

#[allow(clippy::too_many_arguments)]
fn moderation_metadata(
    event_pid: Uuid,
    entity_key: &'static str,
    entity_id: Uuid,
    applicant_user_id: Uuid,
    previous_status: &'static str,
    new_status: &'static str,
    decision: &'static str,
    reason: String,
    ticket_invalidated: bool,
    request_id: Option<String>,
) -> Value {
    let mut map = Map::new();
    map.insert("event_id".to_string(), Value::String(event_pid.to_string()));
    map.insert(
        "event_pid".to_string(),
        Value::String(event_pid.to_string()),
    );
    map.insert(entity_key.to_string(), Value::String(entity_id.to_string()));
    map.insert(
        "applicant_user_id".to_string(),
        Value::String(applicant_user_id.to_string()),
    );
    map.insert(
        "user_id".to_string(),
        Value::String(applicant_user_id.to_string()),
    );
    map.insert(
        "previous_status".to_string(),
        Value::String(previous_status.to_string()),
    );
    map.insert(
        "new_status".to_string(),
        Value::String(new_status.to_string()),
    );
    map.insert("decision".to_string(), Value::String(decision.to_string()));
    map.insert("reason".to_string(), Value::String(reason));
    map.insert(
        "ticket_invalidated".to_string(),
        Value::Bool(ticket_invalidated),
    );
    if let Some(req_id) = request_id.filter(|s| !s.trim().is_empty()) {
        map.insert("request_id".to_string(), Value::String(req_id));
    }
    Value::Object(map)
}

impl AuditPayload {
    #[must_use]
    pub const fn action(&self) -> AuditAction {
        match self {
            Self::UserRoleChanged { .. } => AuditAction::UserRoleChanged,
            Self::UserSuspended { .. } => AuditAction::UserSuspended,
            Self::UserReactivated { .. } => AuditAction::UserReactivated,
            Self::UserVerifiedByAdmin { .. } => AuditAction::UserVerifiedByAdmin,
            Self::EventPublished { .. } => AuditAction::EventPublished,
            Self::EventCancelled { .. } => AuditAction::EventCancelled,
            Self::EventDraftDeleted { .. } => AuditAction::EventDraftDeleted,
            Self::EventDeleted { .. } => AuditAction::EventDeleted,
            Self::EventStaffAssigned { .. } => AuditAction::EventStaffAssigned,
            Self::EventStaffRevoked { .. } => AuditAction::EventStaffRevoked,
            Self::WaitlistPromoted { .. } => AuditAction::WaitlistPromoted,
            Self::PolicyEmailOwnershipUpdated { .. } => AuditAction::PolicyEmailOwnershipUpdated,
            Self::PolicyRealtimeFeatureFlagsUpdated { .. } => {
                AuditAction::PolicyRealtimeFeatureFlagsUpdated
            }
            Self::PolicyMultiAccountUpdated { .. } => AuditAction::PolicyMultiAccountUpdated,
            Self::EventFinalized { .. } => AuditAction::EventFinalized,
            Self::AttendeeManuallyAdded { .. } => AuditAction::AttendeeManuallyAdded,
            Self::AttendeeRejected { .. } => AuditAction::AttendeeRejected,
            Self::AttendeeRevoked { .. } => AuditAction::AttendeeRevoked,
            Self::SpeakerRejected { .. } => AuditAction::SpeakerRejected,
            Self::SpeakerRevoked { .. } => AuditAction::SpeakerRevoked,
            Self::ParticipationRestrictionLifted { .. } => {
                AuditAction::ParticipationRestrictionLifted
            }
            Self::EventSeriesCreated { .. } => AuditAction::EventSeriesCreated,
            Self::EventSeriesUpdated { .. } => AuditAction::EventSeriesUpdated,
            Self::TopicRequestModerated { .. } => AuditAction::TopicRequestModerated,
            Self::TopicRequestMerged { .. } => AuditAction::TopicRequestMerged,
            Self::QaModerated { .. } => AuditAction::QaModerated,
            Self::VenueMapUpdated { .. } => AuditAction::VenueMapUpdated,
            Self::CheckInRecorded { .. } => AuditAction::CheckInRecorded,
            Self::CheckInOfflineDiscarded { .. } => AuditAction::CheckInOfflineDiscarded,
            Self::LuckyDrawPrizeCreated { .. } => AuditAction::LuckyDrawPrizeCreated,
            Self::LuckyDrawPrizeUpdated { .. } => AuditAction::LuckyDrawPrizeUpdated,
            Self::LuckyDrawPrizeArchived { .. } => AuditAction::LuckyDrawPrizeArchived,
            Self::LuckyDrawExecuted { .. } => AuditAction::LuckyDrawExecuted,
            Self::LuckyDrawWinnerClaimed { .. } => AuditAction::LuckyDrawWinnerClaimed,
            Self::LuckyDrawWinnerForfeited { .. } => AuditAction::LuckyDrawWinnerForfeited,
            Self::EventRsvpReconfirmationPolicyUpdated { .. } => {
                AuditAction::EventRsvpReconfirmationPolicyUpdated
            }
            Self::AttendeeRsvpAutoReleased { .. } => AuditAction::AttendeeRsvpAutoReleased,
            Self::EventPhotoUploaded { .. } => AuditAction::EventPhotoUploaded,
            Self::EventPhotoUpdated { .. } => AuditAction::EventPhotoUpdated,
            Self::EventPhotoReordered { .. } => AuditAction::EventPhotoReordered,
            Self::EventPhotoRetired { .. } => AuditAction::EventPhotoRetired,
            Self::EventPhotoAlbumUpdated { .. } => AuditAction::EventPhotoAlbumUpdated,
            Self::EventPhotoTakedownResolved { .. } => AuditAction::EventPhotoTakedownResolved,
            Self::LabChecklistUpdated { .. } => AuditAction::LabChecklistUpdated,
            Self::LabChecklistTemplateCreated { .. } => AuditAction::LabChecklistTemplateCreated,
            Self::LabChecklistTemplateUpdated { .. } => AuditAction::LabChecklistTemplateUpdated,
            Self::LabChecklistTemplateArchived { .. } => AuditAction::LabChecklistTemplateArchived,
            Self::PollCreated { .. } => AuditAction::PollCreated,
            Self::PollUpdated { .. } => AuditAction::PollUpdated,
            Self::PollOpened { .. } => AuditAction::PollOpened,
            Self::PollClosed { .. } => AuditAction::PollClosed,
            Self::PollAnswerRevealed { .. } => AuditAction::PollAnswerRevealed,
            Self::PollArchived { .. } => AuditAction::PollArchived,
            Self::ReferralCodeCreated { .. } => AuditAction::ReferralCodeCreated,
            Self::ReferralCodeUpdated { .. } => AuditAction::ReferralCodeUpdated,
            Self::ReferralCodeDeactivated { .. } => AuditAction::ReferralCodeDeactivated,
            Self::EventPrepTemplateApplied { .. } => AuditAction::EventPrepTemplateApplied,
            Self::EventPrepTaskCreated { .. } => AuditAction::EventPrepTaskCreated,
            Self::EventPrepTaskUpdated { .. } => AuditAction::EventPrepTaskUpdated,
            Self::EventPrepTaskDeleted { .. } => AuditAction::EventPrepTaskDeleted,
            Self::EventPrepTasksReordered { .. } => AuditAction::EventPrepTasksReordered,
            Self::PrepTemplateCreated { .. } => AuditAction::PrepTemplateCreated,
            Self::PrepTemplateUpdated { .. } => AuditAction::PrepTemplateUpdated,
            Self::PrepTemplateArchived { .. } => AuditAction::PrepTemplateArchived,
            Self::PrepTemplateRestored { .. } => AuditAction::PrepTemplateRestored,
            Self::EventSponsorsUpdated { .. } => AuditAction::EventSponsorsUpdated,
            Self::SponsorCreated { .. } => AuditAction::SponsorCreated,
            Self::SponsorUpdated { .. } => AuditAction::SponsorUpdated,
            Self::SponsorArchived { .. } => AuditAction::SponsorArchived,
            Self::SponsorLogoUpdated { .. } => AuditAction::SponsorLogoUpdated,
            Self::SponsorLogoDeleted { .. } => AuditAction::SponsorLogoDeleted,
            Self::KioskConfigUpdated { .. } => AuditAction::KioskConfigUpdated,
            Self::KioskSessionLocked { .. } => AuditAction::KioskSessionLocked,
            Self::KioskSessionUnlocked { .. } => AuditAction::KioskSessionUnlocked,
            Self::BadgeRosterExported { .. } => AuditAction::BadgeRosterExported,
            Self::ChatopsEndpointCreated { .. } => AuditAction::ChatopsEndpointCreated,
            Self::ChatopsEndpointUpdated { .. } => AuditAction::ChatopsEndpointUpdated,
            Self::ChatopsEndpointDeleted { .. } => AuditAction::ChatopsEndpointDeleted,
            Self::ChatopsTestSent { .. } => AuditAction::ChatopsTestSent,
            Self::VolunteerRoleCreated { .. } => AuditAction::VolunteerRoleCreated,
            Self::VolunteerRoleUpdated { .. } => AuditAction::VolunteerRoleUpdated,
            Self::VolunteerRoleArchived { .. } => AuditAction::VolunteerRoleArchived,
            Self::VolunteerAssignmentReviewed { .. } => AuditAction::VolunteerAssignmentReviewed,
            Self::VolunteerAssignmentCompleted { .. } => AuditAction::VolunteerAssignmentCompleted,
            Self::SlidePublicAccessUpdated { .. } => AuditAction::SlidePublicAccessUpdated,
            Self::CommunityResourceCreated { .. } => AuditAction::CommunityResourceCreated,
            Self::CommunityResourceUpdated { .. } => AuditAction::CommunityResourceUpdated,
            Self::CommunityResourceArchived { .. } => AuditAction::CommunityResourceArchived,
            Self::CommunityResourceReportResolved { .. } => {
                AuditAction::CommunityResourceReportResolved
            }
            Self::ContributionRecorded { .. } => AuditAction::ContributionRecorded,
            Self::ContributionAdjusted { .. } => AuditAction::ContributionAdjusted,
            Self::ContributionReversed { .. } => AuditAction::ContributionReversed,
            Self::ContributionReplaced { .. } => AuditAction::ContributionReplaced,
            Self::ContributionSourceCredited { .. } => AuditAction::ContributionSourceCredited,
            Self::ContributionBulkAwarded { .. } => AuditAction::ContributionBulkAwarded,
            Self::ContributionRuleVersioned { .. } => AuditAction::ContributionRuleVersioned,
            Self::ContributionRescored { .. } => AuditAction::ContributionRescored,
            Self::PolicyFeatureSwitchUpdated { .. } => AuditAction::PolicyFeatureSwitchUpdated,
        }
    }

    #[must_use]
    pub fn into_metadata(self) -> Value {
        match self {
            Self::UserRoleChanged { from_role, to_role } => json!({
                "from_role": from_role,
                "to_role": to_role,
            }),
            Self::UserSuspended { reason } => json!({
                "reason": reason,
            }),
            Self::UserReactivated { reason } => {
                let mut map = Map::new();
                if let Some(r) = reason {
                    map.insert("reason".to_string(), Value::String(r));
                }
                Value::Object(map)
            }
            Self::UserVerifiedByAdmin {
                verification_audit_id,
                reason,
            } => {
                let mut map = Map::new();
                map.insert(
                    "verification_audit_id".to_string(),
                    Value::String(verification_audit_id.to_string()),
                );
                if let Some(r) = reason {
                    map.insert("reason".to_string(), Value::String(r));
                }
                Value::Object(map)
            }
            Self::EventPublished { title } | Self::EventDraftDeleted { title } => json!({
                "title": title,
            }),
            Self::EventDeleted {
                title,
                previous_status,
            } => json!({
                "title": title,
                "previous_status": previous_status,
            }),
            Self::EventStaffAssigned {
                staff_assignment_id,
                staff_user_id,
                staff_role,
                previous_staff_role,
            } => {
                let mut map = Map::new();
                map.insert(
                    "staff_assignment_id".to_string(),
                    Value::String(staff_assignment_id.to_string()),
                );
                map.insert(
                    "staff_user_id".to_string(),
                    Value::String(staff_user_id.to_string()),
                );
                map.insert(
                    "staff_role".to_string(),
                    Value::String(staff_role.to_string()),
                );
                if let Some(prev) = previous_staff_role {
                    map.insert(
                        "previous_staff_role".to_string(),
                        Value::String(prev.to_string()),
                    );
                }
                Value::Object(map)
            }
            Self::EventStaffRevoked {
                staff_assignment_id,
                staff_user_id,
                staff_role,
            } => json!({
                "staff_assignment_id": staff_assignment_id.to_string(),
                "staff_user_id": staff_user_id.to_string(),
                "staff_role": staff_role,
            }),
            Self::EventCancelled { title, reason } => json!({
                "title": title,
                "reason": reason,
            }),
            Self::WaitlistPromoted {
                event_pid,
                applicant_user_id,
                override_fifo,
                promoted_mode,
                reason,
            } => {
                let mut map = Map::new();
                map.insert(
                    "event_pid".to_string(),
                    Value::String(event_pid.to_string()),
                );
                map.insert(
                    "applicant_user_id".to_string(),
                    Value::String(applicant_user_id.to_string()),
                );
                map.insert("override_fifo".to_string(), Value::Bool(override_fifo));
                map.insert(
                    "promoted_mode".to_string(),
                    Value::String(promoted_mode.to_string()),
                );
                if let Some(r) = reason {
                    map.insert("reason".to_string(), Value::String(r));
                }
                Value::Object(map)
            }
            Self::EventFinalized {
                reject_all_pending,
                rejected_count,
                notified_count,
            } => json!({
                "reject_all_pending": reject_all_pending,
                "rejected_count": rejected_count,
                "notified_count": notified_count,
            }),
            Self::AttendeeManuallyAdded {
                event_pid,
                applicant_user_id,
                approved_existing_pending,
                confirmed_over_limit,
            } => json!({
                "event_pid": event_pid.to_string(),
                "applicant_user_id": applicant_user_id.to_string(),
                "approved_existing_pending": approved_existing_pending,
                "confirmed_over_limit": confirmed_over_limit,
            }),
            Self::AttendeeRejected {
                event_pid,
                registration_id,
                applicant_user_id,
                previous_status,
                reason,
                ticket_invalidated,
                request_id,
            } => moderation_metadata(
                event_pid,
                "registration_id",
                registration_id,
                applicant_user_id,
                previous_status,
                "rejected",
                "reject",
                reason,
                ticket_invalidated,
                request_id,
            ),
            Self::AttendeeRevoked {
                event_pid,
                registration_id,
                applicant_user_id,
                previous_status,
                reason,
                ticket_invalidated,
                request_id,
            } => moderation_metadata(
                event_pid,
                "registration_id",
                registration_id,
                applicant_user_id,
                previous_status,
                "revoked",
                "revoke",
                reason,
                ticket_invalidated,
                request_id,
            ),
            Self::SpeakerRejected {
                event_pid,
                proposal_id,
                applicant_user_id,
                previous_status,
                reason,
                ticket_invalidated,
                request_id,
            } => moderation_metadata(
                event_pid,
                "proposal_id",
                proposal_id,
                applicant_user_id,
                previous_status,
                "rejected",
                "reject",
                reason,
                ticket_invalidated,
                request_id,
            ),
            Self::SpeakerRevoked {
                event_pid,
                proposal_id,
                applicant_user_id,
                previous_status,
                reason,
                ticket_invalidated,
                request_id,
            } => moderation_metadata(
                event_pid,
                "proposal_id",
                proposal_id,
                applicant_user_id,
                previous_status,
                "revoked",
                "revoke",
                reason,
                ticket_invalidated,
                request_id,
            ),
            Self::ParticipationRestrictionLifted {
                restriction_id,
                target_user_id,
                reason,
                request_id,
            } => {
                let mut map = Map::new();
                map.insert(
                    "restriction_id".to_string(),
                    Value::String(restriction_id.to_string()),
                );
                map.insert(
                    "target_user_id".to_string(),
                    Value::String(target_user_id.to_string()),
                );
                map.insert("reason".to_string(), Value::String(reason));
                if let Some(req_id) = request_id {
                    map.insert("request_id".to_string(), Value::String(req_id));
                }
                Value::Object(map)
            }
            Self::PolicyEmailOwnershipUpdated {
                reset_change,
                event_change,
                mfa_change,
            } => {
                let mut changes = Map::new();
                if let Some((from, to)) = reset_change {
                    changes.insert(
                        "require_email_ownership_for_password_reset".to_string(),
                        json!({ "from": from, "to": to }),
                    );
                }
                if let Some((from, to)) = event_change {
                    changes.insert(
                        "require_email_ownership_for_event_emails".to_string(),
                        json!({ "from": from, "to": to }),
                    );
                }
                if let Some((from, to)) = mfa_change {
                    changes.insert(
                        "require_mfa_for_admins".to_string(),
                        json!({ "from": from, "to": to }),
                    );
                }
                json!({ "changes": Value::Object(changes) })
            }
            Self::PolicyRealtimeFeatureFlagsUpdated { changes } => {
                let items: Vec<Value> = changes
                    .into_iter()
                    .map(|c| {
                        json!({
                            "key": c.key,
                            "old_value": c.old_value,
                            "new_value": c.new_value,
                        })
                    })
                    .collect();
                json!({ "changes": items })
            }
            Self::PolicyMultiAccountUpdated {
                old_value,
                new_value,
            } => json!({
                "old_value": old_value,
                "new_value": new_value,
            }),
            Self::EventSeriesCreated { slug, title } => json!({
                "slug": slug,
                "title": title,
            }),
            Self::EventSeriesUpdated {
                slug,
                title,
                is_archived,
            } => json!({
                "slug": slug,
                "title": title,
                "is_archived": is_archived,
            }),
            Self::TopicRequestModerated {
                from_status,
                to_status,
                target_event_pid,
            } => {
                let mut map = Map::new();
                map.insert("from_status".to_string(), Value::String(from_status));
                map.insert("to_status".to_string(), Value::String(to_status));
                if let Some(pid) = target_event_pid {
                    map.insert(
                        "target_event_pid".to_string(),
                        Value::String(pid.to_string()),
                    );
                }
                Value::Object(map)
            }
            Self::TopicRequestMerged {
                target_topic_pid,
                merged_votes,
                merged_speaker_interests,
                repointed_submissions,
            } => json!({
                "target_topic_pid": target_topic_pid.to_string(),
                "merged_votes": merged_votes,
                "merged_speaker_interests": merged_speaker_interests,
                "repointed_submissions": repointed_submissions,
            }),
            Self::QaModerated {
                question_pid,
                operation,
            } => json!({
                "question_pid": question_pid.to_string(),
                "operation": operation,
            }),
            Self::CheckInRecorded {
                check_in_id,
                participation_id,
            } => json!({
                "check_in_id": check_in_id,
                "participation_id": participation_id,
                "method": super::event_check_ins::CheckInMethod::ManualSearch.as_str(),
            }),
            Self::CheckInOfflineDiscarded { count } => json!({ "count": count }),
            Self::VenueMapUpdated { title, zone_count } => json!({
                "title": title,
                "zone_count": zone_count,
            }),
            Self::LuckyDrawPrizeCreated {
                event_pid,
                prize_pid,
                prize_title,
                quantity,
            } => json!({
                "event_pid": event_pid.to_string(),
                "prize_pid": prize_pid.to_string(),
                "prize_title": prize_title,
                "quantity": quantity,
            }),
            Self::LuckyDrawPrizeUpdated {
                event_pid,
                prize_pid,
                prize_title,
                quantity,
            } => json!({
                "event_pid": event_pid.to_string(),
                "prize_pid": prize_pid.to_string(),
                "prize_title": prize_title,
                "quantity": quantity,
            }),
            Self::LuckyDrawPrizeArchived {
                event_pid,
                prize_pid,
                prize_title,
            } => json!({
                "event_pid": event_pid.to_string(),
                "prize_pid": prize_pid.to_string(),
                "prize_title": prize_title,
            }),
            Self::LuckyDrawExecuted {
                event_pid,
                prize_pid,
                prize_title,
                round_number,
                eligible_pool_size,
                winner_count,
                draw_request_id,
            } => json!({
                "event_pid": event_pid.to_string(),
                "prize_pid": prize_pid.to_string(),
                "prize_title": prize_title,
                "round_number": round_number,
                "eligible_pool_size": eligible_pool_size,
                "winner_count": winner_count,
                "draw_request_id": draw_request_id.to_string(),
            }),
            Self::LuckyDrawWinnerClaimed {
                event_pid,
                prize_pid,
                prize_title,
                winner_pid,
                round_number,
            } => json!({
                "event_pid": event_pid.to_string(),
                "prize_pid": prize_pid.to_string(),
                "prize_title": prize_title,
                "winner_pid": winner_pid.to_string(),
                "round_number": round_number,
            }),
            Self::LuckyDrawWinnerForfeited {
                event_pid,
                prize_pid,
                prize_title,
                winner_pid,
                round_number,
                reason,
                redraw_triggered,
            } => {
                let mut map = Map::new();
                map.insert(
                    "event_pid".to_string(),
                    Value::String(event_pid.to_string()),
                );
                map.insert(
                    "prize_pid".to_string(),
                    Value::String(prize_pid.to_string()),
                );
                map.insert("prize_title".to_string(), Value::String(prize_title));
                map.insert(
                    "winner_pid".to_string(),
                    Value::String(winner_pid.to_string()),
                );
                map.insert("round_number".to_string(), json!(round_number));
                map.insert(
                    "redraw_triggered".to_string(),
                    Value::Bool(redraw_triggered),
                );
                if let Some(reason) = reason {
                    map.insert("reason".to_string(), Value::String(reason));
                }
                Value::Object(map)
            }
            Self::EventRsvpReconfirmationPolicyUpdated {
                enabled,
                lead_hours,
                auto_release_enabled,
                deadline_hours,
            } => json!({
                "rsvp_reconfirmation_enabled": enabled,
                "rsvp_reconfirmation_lead_hours": lead_hours,
                "rsvp_reconfirmation_auto_release_enabled": auto_release_enabled,
                "rsvp_reconfirmation_deadline_hours": deadline_hours,
            }),
            Self::AttendeeRsvpAutoReleased {
                event_pid,
                registration_id,
                applicant_user_id,
                ticket_invalidated,
                deadline_hours,
            } => json!({
                "event_pid": event_pid.to_string(),
                "registration_id": registration_id.to_string(),
                "applicant_user_id": applicant_user_id.to_string(),
                "ticket_invalidated": ticket_invalidated,
                "deadline_hours": deadline_hours,
                "released_by": "system",
            }),
            Self::EventPhotoUploaded { photo_id, event_id } => json!({
                "photo_id": photo_id,
                "event_id": event_id,
            }),
            Self::EventPhotoUpdated {
                photo_id,
                event_id,
                is_featured,
                has_caption,
                has_alt_text,
            } => json!({
                "photo_id": photo_id,
                "event_id": event_id,
                "is_featured": is_featured,
                "has_caption": has_caption,
                "has_alt_text": has_alt_text,
            }),
            Self::EventPhotoReordered {
                event_id,
                photo_count,
            } => json!({
                "event_id": event_id,
                "photo_count": photo_count,
            }),
            Self::EventPhotoRetired {
                photo_id,
                event_id,
                reason,
            } => json!({
                "photo_id": photo_id,
                "event_id": event_id,
                "reason": reason,
            }),
            Self::EventPhotoAlbumUpdated {
                event_id,
                visibility,
                has_cover_photo,
            } => json!({
                "event_id": event_id,
                "visibility": visibility,
                "has_cover_photo": has_cover_photo,
            }),
            Self::EventPhotoTakedownResolved {
                request_id,
                photo_id,
                event_id,
                decision,
            } => json!({
                "request_id": request_id,
                "photo_id": photo_id,
                "event_id": event_id,
                "decision": decision,
            }),
            Self::LabChecklistUpdated {
                event_id,
                active_count,
                archived_count,
                mode,
            } => json!({
                "event_id": event_id,
                "active_count": active_count,
                "archived_count": archived_count,
                "mode": mode,
            }),
            Self::LabChecklistTemplateCreated {
                template_id,
                item_count,
                cloned_from_event_id,
            } => json!({
                "template_id": template_id,
                "item_count": item_count,
                "cloned_from_event_id": cloned_from_event_id,
            }),
            Self::LabChecklistTemplateUpdated {
                template_id,
                item_count,
            } => json!({
                "template_id": template_id,
                "item_count": item_count,
            }),
            Self::LabChecklistTemplateArchived { template_id } => json!({
                "template_id": template_id,
            }),
            Self::PollCreated {
                event_pid,
                poll_pid,
                poll_kind,
                is_anonymous,
            } => json!({
                "event_pid": event_pid.to_string(),
                "poll_pid": poll_pid.to_string(),
                "poll_kind": poll_kind,
                "is_anonymous": is_anonymous,
            }),
            Self::PollUpdated {
                event_pid,
                poll_pid,
            } => json!({
                "event_pid": event_pid.to_string(),
                "poll_pid": poll_pid.to_string(),
            }),
            Self::PollOpened {
                event_pid,
                poll_pid,
            } => json!({
                "event_pid": event_pid.to_string(),
                "poll_pid": poll_pid.to_string(),
            }),
            Self::PollClosed {
                event_pid,
                poll_pid,
            } => json!({
                "event_pid": event_pid.to_string(),
                "poll_pid": poll_pid.to_string(),
            }),
            Self::PollAnswerRevealed {
                event_pid,
                poll_pid,
            } => json!({
                "event_pid": event_pid.to_string(),
                "poll_pid": poll_pid.to_string(),
            }),
            Self::PollArchived {
                event_pid,
                poll_pid,
            } => json!({
                "event_pid": event_pid.to_string(),
                "poll_pid": poll_pid.to_string(),
            }),
            Self::ReferralCodeCreated {
                code_id,
                code,
                event_id,
                partner_category,
            } => json!({
                "code_id": code_id.to_string(),
                "code": code,
                "event_id": event_id.map(|id| id.to_string()),
                "partner_category": partner_category,
            }),
            Self::ReferralCodeUpdated {
                code_id,
                code,
                event_id,
                partner_category,
                is_active,
            } => json!({
                "code_id": code_id.to_string(),
                "code": code,
                "event_id": event_id.map(|id| id.to_string()),
                "partner_category": partner_category,
                "is_active": is_active,
            }),
            Self::ReferralCodeDeactivated {
                code_id,
                code,
                event_id,
            } => json!({
                "code_id": code_id.to_string(),
                "code": code,
                "event_id": event_id.map(|id| id.to_string()),
            }),
            Self::EventPrepTemplateApplied {
                event_id,
                template_id,
                created_count,
                allow_duplicate,
            } => json!({
                "event_id": event_id.to_string(),
                "template_id": template_id.to_string(),
                "created_count": created_count,
                "allow_duplicate": allow_duplicate,
            }),
            Self::EventPrepTaskCreated {
                event_id,
                task_id,
                category,
                assigned,
            } => json!({
                "event_id": event_id.to_string(),
                "task_id": task_id.to_string(),
                "category": category,
                "assigned": assigned,
            }),
            Self::EventPrepTaskUpdated {
                event_id,
                task_id,
                status,
                assignee_changed,
            } => json!({
                "event_id": event_id.to_string(),
                "task_id": task_id.to_string(),
                "status": status,
                "assignee_changed": assignee_changed,
            }),
            Self::EventPrepTaskDeleted {
                event_id,
                task_id,
                category,
            } => json!({
                "event_id": event_id.to_string(),
                "task_id": task_id.to_string(),
                "category": category,
            }),
            Self::EventPrepTasksReordered {
                event_id,
                task_count,
            } => json!({
                "event_id": event_id.to_string(),
                "task_count": task_count,
            }),
            Self::PrepTemplateCreated {
                template_id,
                item_count,
                duplicated_from,
            } => json!({
                "template_id": template_id.to_string(),
                "item_count": item_count,
                "duplicated_from": duplicated_from.map(|id| id.to_string()),
            }),
            Self::PrepTemplateUpdated {
                template_id,
                item_count,
            } => json!({
                "template_id": template_id.to_string(),
                "item_count": item_count,
            }),
            Self::PrepTemplateArchived { template_id } => json!({
                "template_id": template_id.to_string(),
            }),
            Self::PrepTemplateRestored { template_id } => json!({
                "template_id": template_id.to_string(),
            }),
            Self::EventSponsorsUpdated {
                event_pid,
                operation,
                sponsor_id,
                attachment_id,
                tier,
                count,
            } => json!({
                "event_pid": event_pid.to_string(),
                "operation": operation,
                "sponsor_id": sponsor_id.map(|id| id.to_string()),
                "attachment_id": attachment_id.map(|id| id.to_string()),
                "tier": tier,
                "count": count,
            }),
            Self::SponsorCreated {
                sponsor_id,
                name,
                is_community_partner,
            } => json!({
                "sponsor_id": sponsor_id.to_string(),
                "name": name,
                "is_community_partner": is_community_partner,
            }),
            Self::SponsorUpdated {
                sponsor_id,
                name,
                status,
                is_community_partner,
            } => json!({
                "sponsor_id": sponsor_id.to_string(),
                "name": name,
                "status": status,
                "is_community_partner": is_community_partner,
            }),
            Self::SponsorArchived { sponsor_id, name } => json!({
                "sponsor_id": sponsor_id.to_string(),
                "name": name,
            }),
            Self::SponsorLogoUpdated {
                sponsor_id,
                logo_id,
                logo_version,
            } => json!({
                "sponsor_id": sponsor_id.to_string(),
                "logo_id": logo_id.to_string(),
                "logo_version": logo_version,
            }),
            Self::SponsorLogoDeleted {
                sponsor_id,
                logo_id,
                logo_version,
            } => json!({
                "sponsor_id": sponsor_id.to_string(),
                "logo_id": logo_id.to_string(),
                "logo_version": logo_version,
            }),
            Self::KioskConfigUpdated {
                event_pid,
                pin_updated,
                auto_reset_seconds,
                allow_manual_lookup,
                allow_badge_print,
                default_badge_layout,
            } => json!({
                "event_pid": event_pid.to_string(),
                "pin_updated": pin_updated,
                "auto_reset_seconds": auto_reset_seconds,
                "allow_manual_lookup": allow_manual_lookup,
                "allow_badge_print": allow_badge_print,
                "default_badge_layout": default_badge_layout,
            }),
            Self::KioskSessionLocked {
                event_pid,
                session_pid,
            } => json!({
                "event_pid": event_pid.to_string(),
                "session_pid": session_pid.to_string(),
            }),
            Self::KioskSessionUnlocked {
                event_pid,
                session_pid,
                unlock_method,
            } => json!({
                "event_pid": event_pid.to_string(),
                "session_pid": session_pid.to_string(),
                "unlock_method": unlock_method,
            }),
            Self::BadgeRosterExported {
                event_pid,
                count,
                layout,
                role_filter,
            } => json!({
                "event_pid": event_pid.to_string(),
                "count": count,
                "layout": layout,
                "role_filter": role_filter,
            }),
            Self::ChatopsEndpointCreated {
                endpoint_pid,
                provider,
                event_id,
                is_enabled,
                trigger_count,
            } => json!({
                "endpoint_pid": endpoint_pid.to_string(),
                "provider": provider,
                "event_id": event_id.map(|id| id.to_string()),
                "is_enabled": is_enabled,
                "trigger_count": trigger_count,
            }),
            Self::ChatopsEndpointUpdated {
                endpoint_pid,
                provider,
                event_id,
                is_enabled,
                trigger_count,
                secret_rotated,
            } => json!({
                "endpoint_pid": endpoint_pid.to_string(),
                "provider": provider,
                "event_id": event_id.map(|id| id.to_string()),
                "is_enabled": is_enabled,
                "trigger_count": trigger_count,
                "secret_rotated": secret_rotated,
            }),
            Self::ChatopsEndpointDeleted {
                endpoint_pid,
                provider,
                event_id,
            } => json!({
                "endpoint_pid": endpoint_pid.to_string(),
                "provider": provider,
                "event_id": event_id.map(|id| id.to_string()),
            }),
            Self::ChatopsTestSent {
                endpoint_pid,
                provider,
                delivery_pid,
            } => json!({
                "endpoint_pid": endpoint_pid.to_string(),
                "provider": provider,
                "delivery_pid": delivery_pid.to_string(),
            }),
            Self::VolunteerRoleCreated {
                event_id,
                role_id,
                title,
                capacity,
            } => json!({
                "event_id": event_id.to_string(),
                "role_id": role_id.to_string(),
                "title": title,
                "capacity": capacity,
            }),
            Self::VolunteerRoleUpdated {
                event_id,
                role_id,
                title,
                capacity,
                status,
            } => json!({
                "event_id": event_id.to_string(),
                "role_id": role_id.to_string(),
                "title": title,
                "capacity": capacity,
                "status": status,
            }),
            Self::VolunteerRoleArchived {
                event_id,
                role_id,
                title,
            } => json!({
                "event_id": event_id.to_string(),
                "role_id": role_id.to_string(),
                "title": title,
            }),
            Self::VolunteerAssignmentReviewed {
                event_id,
                role_id,
                assignment_id,
                volunteer_user_id,
                decision,
                previous_status,
            } => json!({
                "event_id": event_id.to_string(),
                "role_id": role_id.to_string(),
                "assignment_id": assignment_id.to_string(),
                "volunteer_user_id": volunteer_user_id.to_string(),
                "decision": decision,
                "previous_status": previous_status,
            }),
            Self::VolunteerAssignmentCompleted {
                event_id,
                role_id,
                assignment_id,
                volunteer_user_id,
                outcome,
            } => json!({
                "event_id": event_id.to_string(),
                "role_id": role_id.to_string(),
                "assignment_id": assignment_id.to_string(),
                "volunteer_user_id": volunteer_user_id.to_string(),
                "outcome": outcome,
            }),
            Self::SlidePublicAccessUpdated {
                submission_pid,
                event_id,
                admin_share_slides_approved,
                admin_public_slides_approved,
            } => json!({
                "submission_pid": submission_pid.to_string(),
                "event_id": event_id.to_string(),
                "admin_share_slides_approved": admin_share_slides_approved,
                "admin_public_slides_approved": admin_public_slides_approved,
            }),
            Self::CommunityResourceCreated {
                resource_pid,
                resource_kind,
                event_id,
                series_id,
                is_featured,
            } => json!({
                "resource_pid": resource_pid.to_string(),
                "resource_kind": resource_kind,
                "event_id": event_id.map(|id| id.to_string()),
                "series_id": series_id.map(|id| id.to_string()),
                "is_featured": is_featured,
            }),
            Self::CommunityResourceUpdated {
                resource_pid,
                status,
                health_status,
                is_featured,
                event_id,
            } => json!({
                "resource_pid": resource_pid.to_string(),
                "status": status,
                "health_status": health_status,
                "is_featured": is_featured,
                "event_id": event_id.map(|id| id.to_string()),
            }),
            Self::CommunityResourceArchived {
                resource_pid,
                event_id,
            } => json!({
                "resource_pid": resource_pid.to_string(),
                "event_id": event_id.map(|id| id.to_string()),
            }),
            Self::CommunityResourceReportResolved {
                report_pid,
                source_kind,
                target_pid,
                outcome_status,
                resolution_note,
            } => json!({
                "report_pid": report_pid.to_string(),
                "source_kind": source_kind,
                "target_pid": target_pid.to_string(),
                "outcome_status": outcome_status,
                "resolution_note": resolution_note,
            }),
            Self::ContributionRecorded {
                operation_pid,
                member_pid,
                entry_pid,
                kind,
                points,
                event_pid,
                internal_reason,
                evidence_count,
            } => json!({
                "operation_pid": operation_pid.to_string(),
                "member_pid": member_pid.to_string(),
                "entry_pid": entry_pid.to_string(),
                "kind": kind,
                "points": points,
                "event_pid": event_pid.map(|id| id.to_string()),
                "internal_reason": internal_reason,
                "evidence_count": evidence_count,
            }),
            Self::ContributionAdjusted {
                operation_pid,
                member_pid,
                entry_pid,
                points,
                event_pid,
                internal_reason,
                evidence_count,
            } => json!({
                "operation_pid": operation_pid.to_string(),
                "member_pid": member_pid.to_string(),
                "entry_pid": entry_pid.to_string(),
                "kind": "adjustment",
                "points": points,
                "event_pid": event_pid.map(|id| id.to_string()),
                "internal_reason": internal_reason,
                "evidence_count": evidence_count,
            }),
            Self::ContributionReversed {
                operation_pid,
                member_pid,
                reversed_entry_pid,
                reversal_entry_pid,
                kind,
                points,
                internal_reason,
                evidence_count,
                tier_changes,
            } => json!({
                "operation_pid": operation_pid.to_string(),
                "member_pid": member_pid.to_string(),
                "reversed_entry_pid": reversed_entry_pid.to_string(),
                "reversal_entry_pid": reversal_entry_pid.to_string(),
                "kind": kind,
                "points": points,
                "internal_reason": internal_reason,
                "evidence_count": evidence_count,
                "tier_changes": tier_changes,
            }),
            Self::ContributionReplaced {
                operation_pid,
                member_pid,
                replaced_entry_pid,
                reversal_entry_pid,
                new_entry_pid,
                previous_kind,
                previous_points,
                kind,
                points,
                internal_reason,
                evidence_count,
                tier_changes,
            } => json!({
                "operation_pid": operation_pid.to_string(),
                "member_pid": member_pid.to_string(),
                "replaced_entry_pid": replaced_entry_pid.to_string(),
                "reversal_entry_pid": reversal_entry_pid.to_string(),
                "new_entry_pid": new_entry_pid.to_string(),
                "previous_kind": previous_kind,
                "previous_points": previous_points,
                "kind": kind,
                "points": points,
                "internal_reason": internal_reason,
                "evidence_count": evidence_count,
                "tier_changes": tier_changes,
            }),
            Self::ContributionSourceCredited {
                operation_pid,
                member_pid,
                entry_pid,
                kind,
                points,
                source_type,
                source_pid,
                event_pid,
                internal_reason,
                evidence_count,
                tier_changes,
            } => json!({
                "operation_pid": operation_pid.to_string(),
                "member_pid": member_pid.to_string(),
                "entry_pid": entry_pid.to_string(),
                "kind": kind,
                "points": points,
                "source_type": source_type,
                "source_pid": source_pid.to_string(),
                "event_pid": event_pid.map(|id| id.to_string()),
                "internal_reason": internal_reason,
                "evidence_count": evidence_count,
                "tier_changes": tier_changes,
            }),
            Self::ContributionBulkAwarded {
                operation_pid,
                kind,
                points_each,
                awarded_count,
                excluded_count,
                total_points,
                internal_reason,
                evidence_count,
            } => json!({
                "operation_pid": operation_pid.to_string(),
                "kind": kind,
                "points_each": points_each,
                "awarded_count": awarded_count,
                "excluded_count": excluded_count,
                "total_points": total_points,
                "internal_reason": internal_reason,
                "evidence_count": evidence_count,
            }),
            Self::ContributionRuleVersioned {
                operation_pid,
                rule_pid,
                kind,
                points,
                enabled,
                effective_from,
                internal_reason,
            } => json!({
                "operation_pid": operation_pid.to_string(),
                "rule_pid": rule_pid.to_string(),
                "kind": kind,
                "points": points,
                "enabled": enabled,
                "effective_from": effective_from,
                "internal_reason": internal_reason,
            }),
            Self::ContributionRescored {
                operation_pid,
                rule_pid,
                kind,
                points,
                enabled,
                effective_from,
                window_end,
                replaced_count,
                award_count,
                points_delta,
                internal_reason,
                tier_changes,
            } => json!({
                "operation_pid": operation_pid.to_string(),
                "rule_pid": rule_pid.to_string(),
                "kind": kind,
                "points": points,
                "enabled": enabled,
                "effective_from": effective_from,
                "window_end": window_end,
                "replaced_count": replaced_count,
                "award_count": award_count,
                "points_delta": points_delta,
                "internal_reason": internal_reason,
                "tier_changes": tier_changes,
            }),
            Self::PolicyFeatureSwitchUpdated {
                switch,
                old_value,
                new_value,
            } => json!({
                "switch": switch,
                "old_value": old_value,
                "new_value": new_value,
            }),
        }
    }
}

fn contains_forbidden_key(value: &Value) -> Option<&str> {
    match value {
        Value::Object(map) => {
            for (k, v) in map {
                let lower = k.to_ascii_lowercase();
                if FORBIDDEN_METADATA_KEYS.contains(&lower.as_str()) {
                    return Some(k.as_str());
                }
                if let Some(found) = contains_forbidden_key(v) {
                    return Some(found);
                }
            }
            None
        }
        Value::Array(items) => {
            for item in items {
                if let Some(found) = contains_forbidden_key(item) {
                    return Some(found);
                }
            }
            None
        }
        _ => None,
    }
}

pub fn validate_metadata_object(metadata: &Value) -> std::result::Result<(), DbErr> {
    if !metadata.is_object() {
        return Err(DbErr::Custom(
            "admin_audit_logs metadata must be a JSON object".to_string(),
        ));
    }
    if let Some(bad_key) = contains_forbidden_key(metadata) {
        return Err(DbErr::Custom(format!(
            "admin_audit_logs metadata contains forbidden key: {bad_key}"
        )));
    }
    Ok(())
}

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {
    async fn before_save<C>(self, _db: &C, insert: bool) -> std::result::Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        if !insert {
            return Err(DbErr::Custom("admin_audit_logs is append-only".to_string()));
        }

        let mut this = self;
        if !this.pid.is_set() {
            this.pid = Set(Uuid::new_v4());
        }
        if !this.metadata.is_set() {
            this.metadata = Set(json!({}));
        }

        let action_str = this
            .action
            .try_as_ref()
            .ok_or_else(|| DbErr::Custom("admin_audit_logs action is required".to_string()))?;
        let action = AuditAction::from_str(action_str)
            .map_err(|e| DbErr::Custom(format!("{e}: {action_str}")))?;

        let target_type_str = this
            .target_type
            .try_as_ref()
            .ok_or_else(|| DbErr::Custom("admin_audit_logs target_type is required".to_string()))?;
        if target_type_str != action.target_type().as_str() {
            return Err(DbErr::Custom(format!(
                "admin_audit_logs target_type '{target_type_str}' mismatches action '{}'",
                action.as_str()
            )));
        }

        if let Some(metadata) = this.metadata.try_as_ref() {
            validate_metadata_object(metadata)?;
        }

        Ok(this)
    }
}

impl Model {
    /// Insert one append-only audit row inside the caller's open `DatabaseTransaction`.
    ///
    /// # Errors
    /// Propagates any database or validation error so the enclosing transaction rolls back cleanly.
    pub async fn record_in_tx(
        tx: &DatabaseTransaction,
        actor_user_id: i64,
        target_pid: Uuid,
        payload: AuditPayload,
    ) -> std::result::Result<Self, DbErr> {
        let action = payload.action();
        let target_type = action.target_type();
        let metadata = payload.into_metadata();
        ActiveModel {
            actor_user_id: Set(actor_user_id),
            action: Set(action.as_str().to_string()),
            target_type: Set(target_type.as_str().to_string()),
            target_pid: Set(target_pid),
            metadata: Set(metadata),
            ..Default::default()
        }
        .insert(tx)
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn singleton_policy_target_pid_is_canonical() {
        assert_eq!(
            EMAIL_OWNERSHIP_POLICY_TARGET_PID.to_string(),
            "00000000-0000-0000-0000-000000000001"
        );
        assert_eq!(
            MULTI_ACCOUNT_POLICY_TARGET_PID.to_string(),
            "00000000-0000-0000-0000-000000000003"
        );
    }

    #[test]
    fn all_payloads_produce_clean_metadata_objects() {
        let event_pid = Uuid::new_v4();
        let user_pid = Uuid::new_v4();
        let audit_pid = Uuid::new_v4();
        let payloads = [
            AuditPayload::UserRoleChanged {
                from_role: "user",
                to_role: "admin",
            },
            AuditPayload::UserSuspended {
                reason: "Spam".to_string(),
            },
            AuditPayload::UserReactivated { reason: None },
            AuditPayload::UserVerifiedByAdmin {
                verification_audit_id: audit_pid,
                reason: Some("ID checked".to_string()),
            },
            AuditPayload::EventPublished {
                title: "Meetup".to_string(),
            },
            AuditPayload::EventCancelled {
                title: "Meetup".to_string(),
                reason: "Weather".to_string(),
            },
            AuditPayload::EventDraftDeleted {
                title: "Draft".to_string(),
            },
            AuditPayload::EventDeleted {
                title: "Published Meetup".to_string(),
                previous_status: "published",
            },
            AuditPayload::EventStaffAssigned {
                staff_assignment_id: audit_pid,
                staff_user_id: user_pid,
                staff_role: "co_organizer",
                previous_staff_role: Some("check_in_staff"),
            },
            AuditPayload::EventStaffRevoked {
                staff_assignment_id: audit_pid,
                staff_user_id: user_pid,
                staff_role: "co_organizer",
            },
            AuditPayload::WaitlistPromoted {
                event_pid,
                applicant_user_id: user_pid,
                override_fifo: true,
                promoted_mode: "admin_override",
                reason: Some("Guest".to_string()),
            },
            AuditPayload::PolicyEmailOwnershipUpdated {
                reset_change: Some((true, false)),
                event_change: None,
                mfa_change: Some((false, true)),
            },
            AuditPayload::PolicyRealtimeFeatureFlagsUpdated {
                changes: vec![RealtimeFlagAuditChange {
                    key: "realtime.enabled".to_string(),
                    old_value: true,
                    new_value: false,
                }],
            },
            AuditPayload::PolicyMultiAccountUpdated {
                old_value: false,
                new_value: true,
            },
            AuditPayload::EventFinalized {
                reject_all_pending: true,
                rejected_count: 4,
                notified_count: 7,
            },
            AuditPayload::AttendeeManuallyAdded {
                event_pid,
                applicant_user_id: user_pid,
                approved_existing_pending: false,
                confirmed_over_limit: true,
            },
            AuditPayload::AttendeeRejected {
                event_pid,
                registration_id: audit_pid,
                applicant_user_id: user_pid,
                previous_status: "registered",
                reason: "Seats reassigned".to_string(),
                ticket_invalidated: true,
                request_id: Some("req-1".to_string()),
            },
            AuditPayload::AttendeeRevoked {
                event_pid,
                registration_id: audit_pid,
                applicant_user_id: user_pid,
                previous_status: "pending",
                reason: "Eligibility check".to_string(),
                ticket_invalidated: false,
                request_id: Some("req-2".to_string()),
            },
            AuditPayload::SpeakerRejected {
                event_pid,
                proposal_id: audit_pid,
                applicant_user_id: user_pid,
                previous_status: "approved",
                reason: "Schedule change".to_string(),
                ticket_invalidated: true,
                request_id: None,
            },
            AuditPayload::SpeakerRevoked {
                event_pid,
                proposal_id: audit_pid,
                applicant_user_id: user_pid,
                previous_status: "pending",
                reason: "Code of conduct".to_string(),
                ticket_invalidated: false,
                request_id: None,
            },
            AuditPayload::ParticipationRestrictionLifted {
                restriction_id: audit_pid,
                target_user_id: user_pid,
                reason: "Cleared after review".to_string(),
                request_id: None,
            },
            AuditPayload::EventSeriesCreated {
                slug: "rust-danang".to_string(),
                title: "Rust Da Nang".to_string(),
            },
            AuditPayload::EventSeriesUpdated {
                slug: "rust-danang".to_string(),
                title: "Rust Da Nang Updated".to_string(),
                is_archived: false,
            },
            AuditPayload::TopicRequestModerated {
                from_status: "open".to_string(),
                to_status: "accepted_for_cfp".to_string(),
                target_event_pid: Some(event_pid),
            },
            AuditPayload::TopicRequestMerged {
                target_topic_pid: audit_pid,
                merged_votes: 3,
                merged_speaker_interests: 1,
                repointed_submissions: 2,
            },
            AuditPayload::QaModerated {
                question_pid: audit_pid,
                operation: "pin",
            },
            AuditPayload::CheckInRecorded {
                check_in_id: audit_pid,
                participation_id: user_pid,
            },
            AuditPayload::CheckInOfflineDiscarded { count: 3 },
            AuditPayload::VenueMapUpdated {
                title: "Main Hall".to_string(),
                zone_count: 4,
            },
            AuditPayload::LuckyDrawPrizeCreated {
                event_pid,
                prize_pid: audit_pid,
                prize_title: "AWS Credits Voucher".to_string(),
                quantity: 2,
            },
            AuditPayload::LuckyDrawPrizeUpdated {
                event_pid,
                prize_pid: audit_pid,
                prize_title: "AWS Credits Voucher".to_string(),
                quantity: 3,
            },
            AuditPayload::LuckyDrawPrizeArchived {
                event_pid,
                prize_pid: audit_pid,
                prize_title: "AWS Credits Voucher".to_string(),
            },
            AuditPayload::LuckyDrawExecuted {
                event_pid,
                prize_pid: audit_pid,
                prize_title: "AWS Credits Voucher".to_string(),
                round_number: 1,
                eligible_pool_size: 42,
                winner_count: 1,
                draw_request_id: user_pid,
            },
            AuditPayload::LuckyDrawWinnerClaimed {
                event_pid,
                prize_pid: audit_pid,
                prize_title: "AWS Credits Voucher".to_string(),
                winner_pid: user_pid,
                round_number: 1,
            },
            AuditPayload::LuckyDrawWinnerForfeited {
                event_pid,
                prize_pid: audit_pid,
                prize_title: "AWS Credits Voucher".to_string(),
                winner_pid: user_pid,
                round_number: 1,
                reason: Some("Not present in room".to_string()),
                redraw_triggered: true,
            },
            AuditPayload::EventPhotoUploaded {
                photo_id: audit_pid,
                event_id: event_pid,
            },
            AuditPayload::EventPhotoUpdated {
                photo_id: audit_pid,
                event_id: event_pid,
                is_featured: true,
                has_caption: true,
                has_alt_text: false,
            },
            AuditPayload::EventPhotoReordered {
                event_id: event_pid,
                photo_count: 5,
            },
            AuditPayload::EventPhotoRetired {
                photo_id: audit_pid,
                event_id: event_pid,
                reason: "deleted_by_organizer",
            },
            AuditPayload::EventPhotoAlbumUpdated {
                event_id: event_pid,
                visibility: "public",
                has_cover_photo: true,
            },
            AuditPayload::EventPhotoTakedownResolved {
                request_id: user_pid,
                photo_id: audit_pid,
                event_id: event_pid,
                decision: "approve_remove",
            },
            AuditPayload::EventRsvpReconfirmationPolicyUpdated {
                enabled: true,
                lead_hours: 48,
                auto_release_enabled: false,
                deadline_hours: None,
            },
            AuditPayload::AttendeeRsvpAutoReleased {
                event_pid,
                registration_id: audit_pid,
                applicant_user_id: user_pid,
                ticket_invalidated: true,
                deadline_hours: 12,
            },
            AuditPayload::LabChecklistUpdated {
                event_id: event_pid,
                active_count: 3,
                archived_count: 1,
                mode: "replace",
            },
            AuditPayload::LabChecklistTemplateCreated {
                template_id: audit_pid,
                item_count: 3,
                cloned_from_event_id: Some(event_pid),
            },
            AuditPayload::LabChecklistTemplateUpdated {
                template_id: audit_pid,
                item_count: 4,
            },
            AuditPayload::LabChecklistTemplateArchived {
                template_id: audit_pid,
            },
            AuditPayload::PollCreated {
                event_pid,
                poll_pid: audit_pid,
                poll_kind: "single_choice".to_string(),
                is_anonymous: true,
            },
            AuditPayload::PollUpdated {
                event_pid,
                poll_pid: audit_pid,
            },
            AuditPayload::PollOpened {
                event_pid,
                poll_pid: audit_pid,
            },
            AuditPayload::PollClosed {
                event_pid,
                poll_pid: audit_pid,
            },
            AuditPayload::PollAnswerRevealed {
                event_pid,
                poll_pid: audit_pid,
            },
            AuditPayload::PollArchived {
                event_pid,
                poll_pid: audit_pid,
            },
            AuditPayload::ReferralCodeCreated {
                code_id: audit_pid,
                code: "dut-aws-club".to_string(),
                event_id: Some(event_pid),
                partner_category: "university".to_string(),
            },
            AuditPayload::ReferralCodeUpdated {
                code_id: audit_pid,
                code: "dut-aws-club".to_string(),
                event_id: Some(event_pid),
                partner_category: "ambassador".to_string(),
                is_active: true,
            },
            AuditPayload::ReferralCodeDeactivated {
                code_id: audit_pid,
                code: "dut-aws-club".to_string(),
                event_id: None,
            },
            AuditPayload::EventPrepTemplateApplied {
                event_id: event_pid,
                template_id: audit_pid,
                created_count: 15,
                allow_duplicate: false,
            },
            AuditPayload::EventPrepTaskCreated {
                event_id: event_pid,
                task_id: audit_pid,
                category: "venue".to_string(),
                assigned: true,
            },
            AuditPayload::EventPrepTaskUpdated {
                event_id: event_pid,
                task_id: audit_pid,
                status: "done".to_string(),
                assignee_changed: false,
            },
            AuditPayload::EventPrepTaskDeleted {
                event_id: event_pid,
                task_id: audit_pid,
                category: "venue".to_string(),
            },
            AuditPayload::EventPrepTasksReordered {
                event_id: event_pid,
                task_count: 4,
            },
            AuditPayload::PrepTemplateCreated {
                template_id: audit_pid,
                item_count: 15,
                duplicated_from: None,
            },
            AuditPayload::PrepTemplateUpdated {
                template_id: audit_pid,
                item_count: 12,
            },
            AuditPayload::PrepTemplateArchived {
                template_id: audit_pid,
            },
            AuditPayload::PrepTemplateRestored {
                template_id: audit_pid,
            },
            AuditPayload::EventSponsorsUpdated {
                event_pid,
                operation: "attached",
                sponsor_id: Some(audit_pid),
                attachment_id: Some(audit_pid),
                tier: Some("gold".to_string()),
                count: None,
            },
            AuditPayload::SponsorCreated {
                sponsor_id: audit_pid,
                name: "Cloud Partner".to_string(),
                is_community_partner: true,
            },
            AuditPayload::SponsorUpdated {
                sponsor_id: audit_pid,
                name: "Cloud Partner".to_string(),
                status: "active".to_string(),
                is_community_partner: true,
            },
            AuditPayload::SponsorArchived {
                sponsor_id: audit_pid,
                name: "Cloud Partner".to_string(),
            },
            AuditPayload::SponsorLogoUpdated {
                sponsor_id: audit_pid,
                logo_id: audit_pid,
                logo_version: 1,
            },
            AuditPayload::SponsorLogoDeleted {
                sponsor_id: audit_pid,
                logo_id: audit_pid,
                logo_version: 2,
            },
            AuditPayload::KioskConfigUpdated {
                event_pid,
                pin_updated: true,
                auto_reset_seconds: 4,
                allow_manual_lookup: true,
                allow_badge_print: true,
                default_badge_layout: "a4_8up".to_string(),
            },
            AuditPayload::KioskSessionLocked {
                event_pid,
                session_pid: audit_pid,
            },
            AuditPayload::KioskSessionUnlocked {
                event_pid,
                session_pid: audit_pid,
                unlock_method: "pin",
            },
            AuditPayload::BadgeRosterExported {
                event_pid,
                count: 42,
                layout: "a4_8up".to_string(),
                role_filter: Some("speaker".to_string()),
            },
            AuditPayload::ChatopsEndpointCreated {
                endpoint_pid: audit_pid,
                provider: "discord".to_string(),
                event_id: Some(event_pid),
                is_enabled: true,
                trigger_count: 3,
            },
            AuditPayload::ChatopsEndpointUpdated {
                endpoint_pid: audit_pid,
                provider: "discord".to_string(),
                event_id: None,
                is_enabled: true,
                trigger_count: 4,
                secret_rotated: true,
            },
            AuditPayload::ChatopsEndpointDeleted {
                endpoint_pid: audit_pid,
                provider: "slack".to_string(),
                event_id: None,
            },
            AuditPayload::ChatopsTestSent {
                endpoint_pid: audit_pid,
                provider: "telegram".to_string(),
                delivery_pid: audit_pid,
            },
            AuditPayload::VolunteerRoleCreated {
                event_id: event_pid,
                role_id: audit_pid,
                title: "Check-in Desk".to_string(),
                capacity: 4,
            },
            AuditPayload::VolunteerRoleUpdated {
                event_id: event_pid,
                role_id: audit_pid,
                title: "Check-in Desk".to_string(),
                capacity: 6,
                status: "open".to_string(),
            },
            AuditPayload::VolunteerRoleArchived {
                event_id: event_pid,
                role_id: audit_pid,
                title: "Check-in Desk".to_string(),
            },
            AuditPayload::VolunteerAssignmentReviewed {
                event_id: event_pid,
                role_id: audit_pid,
                assignment_id: audit_pid,
                volunteer_user_id: audit_pid,
                decision: "approve".to_string(),
                previous_status: "pending".to_string(),
            },
            AuditPayload::VolunteerAssignmentCompleted {
                event_id: event_pid,
                role_id: audit_pid,
                assignment_id: audit_pid,
                volunteer_user_id: audit_pid,
                outcome: "completed".to_string(),
            },
            AuditPayload::SlidePublicAccessUpdated {
                submission_pid: audit_pid,
                event_id: audit_pid,
                admin_share_slides_approved: true,
                admin_public_slides_approved: true,
            },
            AuditPayload::CommunityResourceCreated {
                resource_pid: audit_pid,
                resource_kind: "guide".to_string(),
                event_id: Some(audit_pid),
                series_id: None,
                is_featured: true,
            },
            AuditPayload::CommunityResourceUpdated {
                resource_pid: audit_pid,
                status: "published".to_string(),
                health_status: "healthy".to_string(),
                is_featured: false,
                event_id: None,
            },
            AuditPayload::CommunityResourceArchived {
                resource_pid: audit_pid,
                event_id: None,
            },
            AuditPayload::CommunityResourceReportResolved {
                report_pid: audit_pid,
                source_kind: "community_resource".to_string(),
                target_pid: audit_pid,
                outcome_status: "resolved".to_string(),
                resolution_note: Some("Updated URL".to_string()),
            },
            AuditPayload::ContributionRecorded {
                operation_pid: audit_pid,
                member_pid: user_pid,
                entry_pid: audit_pid,
                kind: "organizer_duty".to_string(),
                points: 40,
                event_pid: Some(event_pid),
                internal_reason: "Ran the registration desk".to_string(),
                evidence_count: 1,
            },
            AuditPayload::ContributionAdjusted {
                operation_pid: audit_pid,
                member_pid: user_pid,
                entry_pid: audit_pid,
                points: -5,
                event_pid: None,
                internal_reason: "Duplicate manual award".to_string(),
                evidence_count: 0,
            },
            AuditPayload::ContributionReversed {
                operation_pid: audit_pid,
                member_pid: user_pid,
                reversed_entry_pid: audit_pid,
                reversal_entry_pid: audit_pid,
                kind: "speaker_talk".to_string(),
                points: -50,
                internal_reason: "Talk was cancelled on the day".to_string(),
                evidence_count: 0,
                tier_changes: vec![ContributionTierChange {
                    entry_pid: audit_pid,
                    member_pid: user_pid,
                    kind: "event_attendance".to_string(),
                    entry_type: "award".to_string(),
                    points: 10,
                }],
            },
            AuditPayload::ContributionReplaced {
                operation_pid: audit_pid,
                member_pid: user_pid,
                replaced_entry_pid: audit_pid,
                reversal_entry_pid: audit_pid,
                new_entry_pid: audit_pid,
                previous_kind: "special_contribution".to_string(),
                previous_points: 30,
                kind: "special_contribution".to_string(),
                points: 20,
                internal_reason: "Corrected the amount".to_string(),
                evidence_count: 2,
                tier_changes: Vec::new(),
            },
            AuditPayload::ContributionSourceCredited {
                operation_pid: audit_pid,
                member_pid: user_pid,
                entry_pid: audit_pid,
                kind: "speaker_talk".to_string(),
                points: 50,
                source_type: "event_participation".to_string(),
                source_pid: audit_pid,
                event_pid: Some(event_pid),
                internal_reason: "Door scan was missed".to_string(),
                evidence_count: 1,
                tier_changes: Vec::new(),
            },
            AuditPayload::ContributionBulkAwarded {
                operation_pid: audit_pid,
                kind: "organizer_duty".to_string(),
                points_each: 40,
                awarded_count: 12,
                excluded_count: 1,
                total_points: 480,
                internal_reason: "Organizing team of the meetup".to_string(),
                evidence_count: 0,
            },
            AuditPayload::ContributionRuleVersioned {
                operation_pid: audit_pid,
                rule_pid: audit_pid,
                kind: "event_attendance".to_string(),
                points: Some(15),
                enabled: true,
                effective_from: "2027-01-01T00:00:00Z".to_string(),
                internal_reason: "New scoring season".to_string(),
            },
            AuditPayload::ContributionRescored {
                operation_pid: audit_pid,
                rule_pid: audit_pid,
                kind: "qa_question".to_string(),
                points: Some(3),
                enabled: true,
                effective_from: "2026-01-01T00:00:00Z".to_string(),
                window_end: None,
                replaced_count: 4,
                award_count: 4,
                points_delta: 4,
                internal_reason: "Questions were undervalued".to_string(),
                tier_changes: Vec::new(),
            },
            AuditPayload::PolicyFeatureSwitchUpdated {
                switch: "community_leaderboard_enabled".to_string(),
                old_value: false,
                new_value: true,
            },
        ];

        assert_eq!(payloads.len(), AuditAction::ALL.len());
        for p in payloads {
            let meta = p.into_metadata();
            validate_metadata_object(&meta).expect("metadata must be zero-PII object");
        }
    }

    #[test]
    fn payload_actions_match_their_declared_action_and_target() {
        let event_pid = Uuid::new_v4();
        let user_pid = Uuid::new_v4();
        let finalized = AuditPayload::EventFinalized {
            reject_all_pending: false,
            rejected_count: 0,
            notified_count: 0,
        };
        assert_eq!(finalized.action(), AuditAction::EventFinalized);
        let added = AuditPayload::AttendeeManuallyAdded {
            event_pid,
            applicant_user_id: user_pid,
            approved_existing_pending: true,
            confirmed_over_limit: false,
        };
        assert_eq!(added.action(), AuditAction::AttendeeManuallyAdded);
        let revoked = AuditPayload::AttendeeRevoked {
            event_pid,
            registration_id: Uuid::new_v4(),
            applicant_user_id: user_pid,
            previous_status: "registered",
            reason: "Policy".to_string(),
            ticket_invalidated: true,
            request_id: None,
        };
        assert_eq!(revoked.action(), AuditAction::AttendeeRevoked);
    }

    #[test]
    fn from_str_accepts_the_new_actions_with_their_target_types() {
        for (raw, target) in [
            ("event.finalized", AuditTargetType::Event),
            ("attendee.manually_added", AuditTargetType::Registration),
            ("attendee.rejected", AuditTargetType::Registration),
            ("attendee.revoked", AuditTargetType::Registration),
            ("speaker.rejected", AuditTargetType::SpeakerSubmission),
            ("speaker.revoked", AuditTargetType::SpeakerSubmission),
            ("participation_restriction.lifted", AuditTargetType::Event),
            ("event_series.created", AuditTargetType::EventSeries),
            ("event_series.updated", AuditTargetType::EventSeries),
            ("topic_request.moderated", AuditTargetType::TopicRequest),
            ("topic_request.merged", AuditTargetType::TopicRequest),
            ("qa.moderated", AuditTargetType::Event),
            ("venue_map.updated", AuditTargetType::Event),
            ("check_in.recorded", AuditTargetType::Event),
            ("lucky_draw.prize_created", AuditTargetType::LuckyDraw),
            ("lucky_draw.prize_updated", AuditTargetType::LuckyDraw),
            ("lucky_draw.prize_archived", AuditTargetType::LuckyDraw),
            ("lucky_draw.executed", AuditTargetType::LuckyDraw),
            ("lucky_draw.winner_claimed", AuditTargetType::LuckyDraw),
            ("lucky_draw.winner_forfeited", AuditTargetType::LuckyDraw),
            (
                "event.rsvp_reconfirmation_policy_updated",
                AuditTargetType::Event,
            ),
            ("attendee.rsvp_auto_released", AuditTargetType::Registration),
            ("event_photo.uploaded", AuditTargetType::EventPhoto),
            ("event_photo.updated", AuditTargetType::EventPhoto),
            ("event_photo.reordered", AuditTargetType::EventPhoto),
            ("event_photo.retired", AuditTargetType::EventPhoto),
            ("event_photo.album_updated", AuditTargetType::EventPhoto),
            ("event_photo.takedown_resolved", AuditTargetType::EventPhoto),
            ("lab_checklist.updated", AuditTargetType::Event),
            (
                "lab_checklist_template.created",
                AuditTargetType::LabChecklistTemplate,
            ),
            (
                "lab_checklist_template.updated",
                AuditTargetType::LabChecklistTemplate,
            ),
            (
                "lab_checklist_template.archived",
                AuditTargetType::LabChecklistTemplate,
            ),
            ("poll.created", AuditTargetType::EventPoll),
            ("poll.updated", AuditTargetType::EventPoll),
            ("poll.opened", AuditTargetType::EventPoll),
            ("poll.closed", AuditTargetType::EventPoll),
            ("poll.answer_revealed", AuditTargetType::EventPoll),
            ("poll.archived", AuditTargetType::EventPoll),
            ("referral_code.created", AuditTargetType::ReferralCode),
            ("referral_code.updated", AuditTargetType::ReferralCode),
            ("referral_code.deactivated", AuditTargetType::ReferralCode),
            ("event.prep_template_applied", AuditTargetType::Event),
            ("event.prep_task_created", AuditTargetType::Event),
            ("event.prep_task_updated", AuditTargetType::Event),
            ("event.prep_task_deleted", AuditTargetType::Event),
            ("event.prep_tasks_reordered", AuditTargetType::Event),
            ("prep_template.created", AuditTargetType::PrepTemplate),
            ("prep_template.updated", AuditTargetType::PrepTemplate),
            ("prep_template.archived", AuditTargetType::PrepTemplate),
            ("prep_template.restored", AuditTargetType::PrepTemplate),
            ("event.sponsors_updated", AuditTargetType::Event),
            ("sponsor.created", AuditTargetType::Sponsor),
            ("sponsor.updated", AuditTargetType::Sponsor),
            ("sponsor.archived", AuditTargetType::Sponsor),
            ("sponsor.logo_updated", AuditTargetType::Sponsor),
            ("sponsor.logo_deleted", AuditTargetType::Sponsor),
            ("kiosk.config_updated", AuditTargetType::Event),
            ("kiosk.session_locked", AuditTargetType::Event),
            ("kiosk.session_unlocked", AuditTargetType::Event),
            ("badge.roster_exported", AuditTargetType::Event),
            ("chatops.endpoint_created", AuditTargetType::ChatopsEndpoint),
            ("chatops.endpoint_updated", AuditTargetType::ChatopsEndpoint),
            ("chatops.endpoint_deleted", AuditTargetType::ChatopsEndpoint),
            ("chatops.test_sent", AuditTargetType::ChatopsEndpoint),
            ("volunteer_role.created", AuditTargetType::VolunteerRole),
            ("volunteer_role.updated", AuditTargetType::VolunteerRole),
            ("volunteer_role.archived", AuditTargetType::VolunteerRole),
            (
                "volunteer_assignment.reviewed",
                AuditTargetType::VolunteerAssignment,
            ),
            (
                "volunteer_assignment.completed",
                AuditTargetType::VolunteerAssignment,
            ),
            (
                "slide.public_access_updated",
                AuditTargetType::SpeakerSubmission,
            ),
            (
                "community_resource.created",
                AuditTargetType::CommunityResource,
            ),
            (
                "community_resource.updated",
                AuditTargetType::CommunityResource,
            ),
            (
                "community_resource.archived",
                AuditTargetType::CommunityResource,
            ),
            (
                "community_resource.report_resolved",
                AuditTargetType::CommunityResource,
            ),
            (
                "policy.realtime_feature_flags_updated",
                AuditTargetType::Policy,
            ),
            ("policy.multi_account_updated", AuditTargetType::Policy),
            ("check_in.offline_discarded", AuditTargetType::Event),
            ("contribution.recorded", AuditTargetType::ContributionMember),
            ("contribution.adjusted", AuditTargetType::ContributionMember),
            ("contribution.reversed", AuditTargetType::ContributionMember),
            ("contribution.replaced", AuditTargetType::ContributionMember),
            (
                "contribution.source_credited",
                AuditTargetType::ContributionMember,
            ),
            ("contribution.bulk_awarded", AuditTargetType::Event),
            (
                "contribution_rule.versioned",
                AuditTargetType::ContributionRule,
            ),
            ("contribution.rescored", AuditTargetType::ContributionRule),
            ("policy.feature_switch_updated", AuditTargetType::Policy),
        ] {
            let action = AuditAction::from_str(raw).expect(raw);
            assert_eq!(action.as_str(), raw);
            assert_eq!(action.target_type(), target, "{raw}");
        }
    }

    #[test]
    fn from_str_tolerates_legacy_actions_kept_by_the_append_only_table() {
        // `admin_audit_logs` is append-only: rows written by code that Phase 2 deletes must
        // still parse (the audit viewer filters and renders them).
        let legacy = AuditAction::from_str("waitlist.promoted").expect("legacy action");
        assert_eq!(legacy.target_type(), AuditTargetType::Registration);
        assert!(legacy.is_legacy());
        assert!(!AuditAction::EventFinalized.is_legacy());
        assert!(AuditAction::from_str("waitlist.cleared").is_err());
    }

    #[test]
    fn every_listed_action_round_trips() {
        assert_eq!(AuditAction::ALL.len(), 98);
        assert_eq!(AuditTargetType::ALL.len(), 20);
        for raw in AuditAction::ALL {
            let action = AuditAction::from_str(raw).expect(raw);
            assert_eq!(action.as_str(), raw);
            assert!(AuditTargetType::ALL.contains(&action.target_type().as_str()));
        }
    }

    #[test]
    fn metadata_validator_rejects_non_objects_and_forbidden_keys() {
        assert!(validate_metadata_object(&json!(["bad"])).is_err());
        assert!(validate_metadata_object(&json!("bad")).is_err());
        assert!(validate_metadata_object(&json!({ "email": "a@b.c" })).is_err());
        assert!(
            validate_metadata_object(&json!({ "nested": { "online_url": "https://x" } })).is_err()
        );
        assert!(validate_metadata_object(&json!({ "items": [{ "token": "abc" }] })).is_err());
    }
}
