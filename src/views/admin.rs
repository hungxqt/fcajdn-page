//! Admin-only views (design 7.12, 8.14, 8.15, PLAN 1.6).

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    models::{
        _entities::{account_verification_audits, user_avatars, users},
        account_verification_audits::AuditWithActor,
        email_ownership_policy_audits::PolicyAuditWithActor,
    },
    services::email_ownership_policies::AdminPolicySnapshot,
    views::{common::rfc3339, users::UserView},
};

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

/// `GET /admin/users/{id}` (API-44): the admin view plus participation counts and verification
/// audits (design 8.14, 8.15).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdminUserDetailView {
    #[serde(flatten)]
    pub base: AdminUserView,
    pub speaker_submission_count: u64,
    pub registration_count: u64,
    pub pending_application_count: u64,
    pub verification_audit: Option<VerificationAuditView>,
    pub ownership_audit: Option<VerificationAuditView>,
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
        }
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
