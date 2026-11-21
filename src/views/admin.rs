//! Admin-only views (design 7.12, 8.14, 8.15, PLAN 1.6).

use chrono::{DateTime, FixedOffset};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::{
    models::{
        _entities::{account_verification_audits, user_avatars, users},
        account_verification_audits::AuditWithActor,
        email_ownership_policy_audits::PolicyAuditWithActor,
        event_check_ins::{UserAttendanceHistoryRow, UserAttendanceSummary},
    },
    services::{
        admin_audit_logs::AuditLogRow, email_ownership_policies::AdminPolicySnapshot,
        ops::OpsSnapshot,
    },
    views::{common::rfc3339, users::UserView},
};

/// Cutover-safe & unscanned-event-safe attendance summary on `AdminUserDetailView` (`API-44`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserAttendanceSummaryView {
    pub checked_in_attendee_count: i64,
    pub checked_in_speaker_count: i64,
    pub tracked_completed_registered_count: i64,
    pub no_show_count: i64,
    pub cancelled_after_approval: i64,
    pub admin_revoked: i64,
    pub last_checked_in_at: Option<String>,
}

impl From<UserAttendanceSummary> for UserAttendanceSummaryView {
    fn from(s: UserAttendanceSummary) -> Self {
        Self {
            checked_in_attendee_count: s.checked_in_attendee_count,
            checked_in_speaker_count: s.checked_in_speaker_count,
            tracked_completed_registered_count: s.tracked_completed_registered_count,
            no_show_count: s.no_show_count,
            cancelled_after_approval: s.cancelled_after_approval,
            admin_revoked: s.admin_revoked,
            last_checked_in_at: s.last_checked_in_at.map(rfc3339),
        }
    }
}

/// Top-level applicant attendance reliability summary on `AdminRegistrationView` (`API-50..53`)
/// and `WaitlistItemView` (`API-66`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplicantAttendanceBriefView {
    pub checked_in_count: i64,
    pub tracked_completed_registered_count: i64,
    pub no_show_count: i64,
    pub cancelled_after_approval: i64,
    pub admin_revoked: i64,
}

impl From<UserAttendanceSummary> for ApplicantAttendanceBriefView {
    fn from(s: UserAttendanceSummary) -> Self {
        Self {
            checked_in_count: s.checked_in_count(),
            tracked_completed_registered_count: s.tracked_completed_registered_count,
            no_show_count: s.no_show_count,
            cancelled_after_approval: s.cancelled_after_approval,
            admin_revoked: s.admin_revoked,
        }
    }
}

/// Event brief embedded in `UserAttendanceHistoryItemView` (`API-77`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserAttendanceEventBriefView {
    pub id: Uuid,
    pub title: String,
    pub status: String,
    pub starts_at: String,
    pub ends_at: String,
}

/// One row of `GET /api/v1/admin/users/{id}/attendance` (`API-77`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserAttendanceHistoryItemView {
    pub participation_id: Uuid,
    pub participation_type: String,
    pub participation_status: String,
    pub outcome: String,
    pub checked_in_at: Option<String>,
    pub check_in_method: Option<String>,
    pub event: UserAttendanceEventBriefView,
}

impl UserAttendanceHistoryItemView {
    #[must_use]
    pub fn from_row(row: UserAttendanceHistoryRow) -> Self {
        Self {
            participation_id: row.participation_pid,
            participation_type: row.participation_type,
            participation_status: row.participation_status,
            outcome: row.outcome.as_str().to_string(),
            checked_in_at: row.checked_in_at.map(rfc3339),
            check_in_method: row.check_in_method,
            event: UserAttendanceEventBriefView {
                id: row.event_pid,
                title: row.event_title,
                status: row.event_status,
                starts_at: rfc3339(row.event_starts_at),
                ends_at: rfc3339(row.event_ends_at),
            },
        }
    }
}

/// Admin-only view of an `account_verification_audits` record (design 8.14).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerificationAuditView {
    pub id: Uuid,
    pub actor_user_id: Option<Uuid>,
    pub method: String,
    pub source: String,
    pub verified_at: String,
    pub reason: Option<String>,
}

impl VerificationAuditView {
    #[must_use]
    pub fn new(audit: &account_verification_audits::Model, actor_pid: Option<Uuid>) -> Self {
        Self {
            id: audit.pid,
            actor_user_id: actor_pid,
            method: audit.method.clone(),
            source: audit.source.clone(),
            verified_at: rfc3339(audit.verified_at),
            reason: audit.reason.clone(),
        }
    }

    #[must_use]
    pub fn from_with_actor(entry: &AuditWithActor) -> Self {
        Self::new(&entry.audit, entry.actor_pid)
    }
}

/// A user as an admin sees it: every `UserView` field plus the status audit fields. Never carries
/// the numeric id, password hash, api key, tokens, `token_version` or lockout counters.
/// Counts and verification audits live on [`AdminUserDetailView`] (detail only).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdminUserView {
    #[serde(flatten)]
    pub base: UserView,
    pub status_reason: Option<String>,
    pub status_changed_at: Option<String>,
    pub deactivated_at: Option<String>,
    pub last_login_at: Option<String>,
    pub email_verified_at: Option<String>,
}

impl AdminUserView {
    /// Build an `AdminUserView` with an optional active avatar attached.
    #[must_use]
    pub fn with_avatar(user: &users::Model, avatar: Option<&user_avatars::Model>) -> Self {
        Self {
            base: UserView::with_avatar(user, avatar),
            status_reason: user.status_reason.clone(),
            status_changed_at: user.status_changed_at.map(rfc3339),
            deactivated_at: user.deactivated_at.map(rfc3339),
            last_login_at: user.last_login_at.map(rfc3339),
            email_verified_at: user.email_verified_at.map(rfc3339),
        }
    }

    /// Build an `AdminUserView` without attaching an avatar (`avatar: None`).
    #[must_use]
    pub fn new(user: &users::Model) -> Self {
        Self::with_avatar(user, None)
    }
}

/// `GET /admin/users/{id}` (API-44): the admin view plus participation counts, attendance summary,
/// and verification audits (design 8.14, 8.15, 8.23.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdminUserDetailView {
    #[serde(flatten)]
    pub base: AdminUserView,
    pub speaker_submission_count: u64,
    pub registration_count: u64,
    pub pending_application_count: u64,
    pub verification_audit: Option<VerificationAuditView>,
    pub ownership_audit: Option<VerificationAuditView>,
    pub attendance_summary: UserAttendanceSummaryView,
}

impl AdminUserDetailView {
    /// Build an `AdminUserDetailView` with active avatar and verification/ownership audits.
    #[must_use]
    pub fn with_details(
        user: &users::Model,
        avatar: Option<&user_avatars::Model>,
        speaker_submission_count: u64,
        registration_count: u64,
        pending_application_count: u64,
        verification_audit: Option<VerificationAuditView>,
        ownership_audit: Option<VerificationAuditView>,
    ) -> Self {
        Self {
            base: AdminUserView::with_avatar(user, avatar),
            speaker_submission_count,
            registration_count,
            pending_application_count,
            verification_audit,
            ownership_audit,
            attendance_summary: UserAttendanceSummaryView::default(),
        }
    }

    /// Attach `attendance_summary` to an `AdminUserDetailView` (`API-44`).
    #[must_use]
    pub fn with_attendance(mut self, summary: UserAttendanceSummary) -> Self {
        self.attendance_summary = summary.into();
        self
    }

    /// Build an `AdminUserDetailView` without avatar or audits (compatibility helper).
    #[must_use]
    pub fn new(
        user: &users::Model,
        speaker_submission_count: u64,
        registration_count: u64,
        pending_application_count: u64,
    ) -> Self {
        Self::with_details(
            user,
            None,
            speaker_submission_count,
            registration_count,
            pending_application_count,
            None,
            None,
        )
    }
}

/// Response of `POST /api/v1/admin/users/{user_id}/verify-account` (API-57, design 8.14).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdminVerifyAccountView {
    #[serde(flatten)]
    pub base: AdminUserView,
    pub verification_audit: Option<VerificationAuditView>,
}

impl AdminVerifyAccountView {
    #[must_use]
    pub fn new(
        user: &users::Model,
        avatar: Option<&user_avatars::Model>,
        verification_audit: Option<VerificationAuditView>,
    ) -> Self {
        Self {
            base: AdminUserView::with_avatar(user, avatar),
            verification_audit,
        }
    }
}

/// Admin-only view of one `email_ownership_policy_audits` record (API-62, API-63, design 8.20).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmailOwnershipPolicyAuditView {
    pub id: Uuid,
    pub setting_key: String,
    pub old_value: bool,
    pub new_value: bool,
    pub actor_user_id: Uuid,
    pub actor_name: Option<String>,
    pub actor_email: Option<String>,
    pub created_at: String,
}

impl EmailOwnershipPolicyAuditView {
    #[must_use]
    pub fn from_with_actor(entry: &PolicyAuditWithActor) -> Self {
        Self {
            id: entry.audit.pid,
            setting_key: entry.audit.setting_key.clone(),
            old_value: entry.audit.old_value,
            new_value: entry.audit.new_value,
            actor_user_id: entry.actor_pid,
            actor_name: entry.actor_name.clone(),
            actor_email: entry.actor_email.clone(),
            created_at: rfc3339(entry.audit.created_at),
        }
    }
}

/// Admin response for `GET`/`PATCH /api/v1/admin/settings/email-ownership` (API-62, API-63).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdminEmailOwnershipSettingsView {
    pub require_email_ownership_for_password_reset: bool,
    pub require_email_ownership_for_event_emails: bool,
    pub updated_at: Option<String>,
    pub updated_by_user_id: Option<Uuid>,
    pub recent_audits: Vec<EmailOwnershipPolicyAuditView>,
}

impl AdminEmailOwnershipSettingsView {
    #[must_use]
    pub fn from_snapshot(snapshot: &AdminPolicySnapshot) -> Self {
        Self {
            require_email_ownership_for_password_reset: snapshot
                .require_email_ownership_for_password_reset,
            require_email_ownership_for_event_emails: snapshot
                .require_email_ownership_for_event_emails,
            updated_at: snapshot.updated_at.map(rfc3339),
            updated_by_user_id: snapshot.updated_by_user_id,
            recent_audits: snapshot
                .recent_audits
                .iter()
                .map(EmailOwnershipPolicyAuditView::from_with_actor)
                .collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdminOpsOutboxHealthView {
    pub pending: i64,
    pub processing: i64,
    pub failed: i64,
    pub oldest_unfinished_age_secs: i64,
    pub expired_leases_5m: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdminOpsEmailHealthView {
    pub pending: i64,
    pub sending: i64,
    pub sent_1h: i64,
    pub failed_1h: i64,
    pub pending_stale_1h: i64,
    pub expired_leases_5m: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdminOpsQueueHealthView {
    pub queued: i64,
    pub backlog_5m: i64,
    pub failed_1h: i64,
    pub failed_total: i64,
    pub table_missing: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdminOpsInvariantsHealthView {
    pub registration_counter_drift: i64,
    pub approved_speaker_count_drift: i64,
    pub published_without_outbox: i64,
    pub attendee_without_application: i64,
    pub attendee_decision_mismatch: i64,
    pub attendee_self_review: i64,
    pub active_participation_duplicates: i64,
    pub waitlisted_with_active_conflict: i64,
    pub waitlisted_without_application: i64,
    pub orphan_requested_fallbacks: i64,
    pub activated_fallback_mismatch: i64,
    pub waitlist_promotion_stall: i64,
    pub pending_application_count: i64,
    pub pending_oldest_age_secs: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdminOpsStorageCleanupHealthView {
    pub submission_files_stale_pending: i64,
    pub submission_files_unpurged_1h: i64,
    pub submission_files_unpurged_24h: i64,
    pub avatars_stale_pending: i64,
    pub avatars_retired_unpurged_1h: i64,
    pub avatars_retired_unpurged_24h: i64,
    pub event_banners_stale_pending: i64,
    pub event_banners_retired_unpurged_1h: i64,
    pub event_banners_retired_unpurged_24h: i64,
}

/// `GET /api/v1/admin/ops/health` response (`API-101`, Finding 11).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdminOpsHealthView {
    pub healthy: bool,
    pub generated_at: String,
    pub breaches: Vec<String>,
    pub outbox: AdminOpsOutboxHealthView,
    pub email_notifications: AdminOpsEmailHealthView,
    pub queue: AdminOpsQueueHealthView,
    pub invariants: AdminOpsInvariantsHealthView,
    pub storage_cleanup: AdminOpsStorageCleanupHealthView,
}

impl AdminOpsHealthView {
    #[must_use]
    pub fn from_snapshot(s: &OpsSnapshot, generated_at: DateTime<FixedOffset>) -> Self {
        let breaches: Vec<String> = s.breaches().into_iter().map(str::to_string).collect();
        Self {
            healthy: breaches.is_empty(),
            generated_at: rfc3339(generated_at),
            breaches,
            outbox: AdminOpsOutboxHealthView {
                pending: s.outbox_pending,
                processing: s.outbox_processing,
                failed: s.outbox_failed,
                oldest_unfinished_age_secs: s.outbox_oldest_unfinished_age_secs,
                expired_leases_5m: s.expired_outbox_leases_5m,
            },
            email_notifications: AdminOpsEmailHealthView {
                pending: s.email_pending,
                sending: s.email_sending,
                sent_1h: s.email_sent_1h,
                failed_1h: s.email_failed_1h,
                pending_stale_1h: s.email_pending_stale_1h,
                expired_leases_5m: s.expired_email_leases_5m,
            },
            queue: AdminOpsQueueHealthView {
                queued: s.queue_queued,
                backlog_5m: s.queue_backlog_5m,
                failed_1h: s.queue_failed_1h,
                failed_total: s.queue_failed_total,
                table_missing: s.queue_table_missing,
            },
            invariants: AdminOpsInvariantsHealthView {
                registration_counter_drift: s.registration_counter_drift,
                approved_speaker_count_drift: s.approved_speaker_count_drift,
                published_without_outbox: s.published_without_outbox,
                attendee_without_application: s.attendee_without_application,
                attendee_decision_mismatch: s.attendee_decision_mismatch,
                attendee_self_review: s.attendee_self_review,
                active_participation_duplicates: s.active_participation_duplicates,
                waitlisted_with_active_conflict: s.waitlisted_with_active_conflict,
                waitlisted_without_application: s.waitlisted_without_application,
                orphan_requested_fallbacks: s.orphan_requested_fallbacks,
                activated_fallback_mismatch: s.activated_fallback_mismatch,
                waitlist_promotion_stall: s.waitlist_promotion_stall,
                pending_application_count: s.pending_application_count,
                pending_oldest_age_secs: s.pending_oldest_age_secs,
            },
            storage_cleanup: AdminOpsStorageCleanupHealthView {
                submission_files_stale_pending: s.submission_files_stale_pending,
                submission_files_unpurged_1h: s.submission_files_unpurged_1h,
                submission_files_unpurged_24h: s.submission_files_unpurged_24h,
                avatars_stale_pending: s.avatars_stale_pending,
                avatars_retired_unpurged_1h: s.avatars_retired_unpurged_1h,
                avatars_retired_unpurged_24h: s.avatars_retired_unpurged_24h,
                event_banners_stale_pending: s.event_banners_stale_pending,
                event_banners_retired_unpurged_1h: s.event_banners_retired_unpurged_1h,
                event_banners_retired_unpurged_24h: s.event_banners_retired_unpurged_24h,
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdminAuditActorView {
    pub id: Uuid,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdminAuditTargetView {
    #[serde(rename = "type")]
    pub kind: String,
    pub id: Uuid,
    pub display_name: String,
    pub exists: bool,
}

/// One row of `GET /api/v1/admin/audit-logs` (`API-102`, Finding 11).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdminAuditLogView {
    pub id: Uuid,
    pub action: String,
    pub actor: AdminAuditActorView,
    pub target: AdminAuditTargetView,
    pub metadata: Value,
    pub created_at: String,
}

impl AdminAuditLogView {
    #[must_use]
    pub fn from_row(row: AuditLogRow) -> Self {
        Self {
            id: row.audit.pid,
            action: row.audit.action,
            actor: AdminAuditActorView {
                id: row.actor_pid,
                name: row.actor_name,
            },
            target: AdminAuditTargetView {
                kind: row.audit.target_type,
                id: row.audit.target_pid,
                display_name: row.target_display_name,
                exists: row.target_exists,
            },
            metadata: row.audit.metadata,
            created_at: rfc3339(row.audit.created_at),
        }
    }
}
