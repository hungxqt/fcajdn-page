use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    models::{
        _entities::{user_avatars, users},
        email_ownership_policies::EmailOwnershipPolicy,
        users::{missing_profile_fields, validate_profile},
    },
    views::common::rfc3339,
};

/// Public metadata for an active user avatar (design 8.13). Never exposes `object_key` or `sha256`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AvatarView {
    pub id: Uuid,
    pub url: String,
    pub content_type: String,
    pub width: i32,
    pub height: i32,
    #[ts(type = "number")]
    pub size_bytes: i64,
    pub updated_at: String,
}

impl AvatarView {
    /// Build an `AvatarView` from an active `user_avatars` model. Returns `None` for tombstones
    /// or non-active rows so retired/pending rows never leak as an active avatar.
    #[must_use]
    pub fn from_model(owner_pid: Uuid, avatar: &user_avatars::Model) -> Option<Self> {
        if avatar.status != "active" {
            return None;
        }
        Some(Self {
            id: avatar.pid,
            url: format!("/api/v1/users/{owner_pid}/avatar/{}", avatar.pid),
            content_type: avatar.content_type.clone()?,
            width: avatar.width?,
            height: avatar.height?,
            size_bytes: avatar.size_bytes?,
            updated_at: rfc3339(avatar.updated_at),
        })
    }
}

/// Mailbox ownership evidence status (design 7.14, 8.13).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct EmailOwnershipView {
    #[ts(type = "'proven' | 'unproven'")]
    pub status: String,
    pub verified_at: Option<String>,
}

impl EmailOwnershipView {
    #[must_use]
    pub fn from_user(user: &users::Model) -> Self {
        Self {
            status: if user.email_ownership_verified_at.is_some() {
                "proven".to_string()
            } else {
                "unproven".to_string()
            },
            verified_at: user.email_ownership_verified_at.map(rfc3339),
        }
    }
}

/// Response of `POST /api/v1/me/email-ownership/confirm` (API-59, design 8.19).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct EmailOwnershipConfirmResponse {
    pub email_ownership: EmailOwnershipView,
}

impl EmailOwnershipConfirmResponse {
    #[must_use]
    pub fn from_user(user: &users::Model) -> Self {
        Self {
            email_ownership: EmailOwnershipView::from_user(user),
        }
    }
}

/// Account verification gate status & method (design 7.14, 8.13).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AccountVerificationView {
    #[ts(type = "'verified' | 'unverified'")]
    pub status: String,
    #[ts(type = "'email_link' | 'admin_manual' | 'google_oauth' | null")]
    pub method: Option<String>,
    pub verified_at: Option<String>,
}

impl AccountVerificationView {
    #[must_use]
    pub fn from_user(user: &users::Model) -> Self {
        let verified = user.email_verified_at.is_some();
        Self {
            status: if verified {
                "verified".to_string()
            } else {
                "unverified".to_string()
            },
            method: if verified {
                user.account_verification_method.clone()
            } else {
                None
            },
            verified_at: user.email_verified_at.map(rfc3339),
        }
    }
}

/// Snapshot view returned by `POST /api/v1/me/avatar/uploads/{attempt_id}/abandon` (API-60)
/// and `GET /api/v1/me/avatar/uploads/{attempt_id}` (API-61, design 8.18.5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AvatarUploadStatusView {
    pub attempt_id: Uuid,
    #[ts(type = "'pending' | 'active' | 'retired'")]
    pub status: String,
    #[ts(type = "'failed' | 'abandoned' | 'expired' | 'replaced' | 'removed' | null")]
    pub retired_reason: Option<String>,
    pub avatar_version: String,
    pub avatar: Option<AvatarView>,
}

impl AvatarUploadStatusView {
    #[must_use]
    pub fn new(
        attempt_row: &user_avatars::Model,
        owner: &users::Model,
        active_avatar: Option<&user_avatars::Model>,
    ) -> Self {
        Self {
            attempt_id: attempt_row.attempt_id,
            status: attempt_row.status.clone(),
            retired_reason: attempt_row.retired_reason.clone(),
            avatar_version: owner.avatar_version.to_string(),
            avatar: active_avatar.and_then(|a| AvatarView::from_model(owner.pid, a)),
        }
    }
}

/// Effective global email ownership requirement policy returned to authenticated callers
/// (API-64, design 8.20).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct EmailOwnershipPolicyView {
    pub require_email_ownership_for_password_reset: bool,
    pub require_email_ownership_for_event_emails: bool,
    pub require_mfa_for_admins: bool,
}

impl EmailOwnershipPolicyView {
    #[must_use]
    pub const fn from_policy(policy: EmailOwnershipPolicy) -> Self {
        Self {
            require_email_ownership_for_password_reset: policy
                .require_email_ownership_for_password_reset,
            require_email_ownership_for_event_emails: policy
                .require_email_ownership_for_event_emails,
            require_mfa_for_admins: policy.require_mfa_for_admins,
        }
    }
}

const DEFAULT_EMAIL_VERIFICATION_TTL_HOURS: i64 = 24;

/// Pending verified email-change challenge surfaced to the signed-in owner (API-08, API-92).
/// Never exposes `email_change_token_hash`, `email_change_generation`, or `email_change_request_tv`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct PendingEmailChangeView {
    pub pending_email: String,
    pub requested_at: String,
    pub expires_at: String,
}

impl PendingEmailChangeView {
    #[must_use]
    pub fn from_user(user: &users::Model, ttl_hours: i64) -> Option<Self> {
        let pending_email = user.pending_email.clone()?;
        let requested_at = user.email_change_requested_at?;
        let expires_at = user.active_pending_email_change_expiry(ttl_hours, chrono::Utc::now())?;
        Some(Self {
            pending_email,
            requested_at: rfc3339(requested_at),
            expires_at: rfc3339(expires_at),
        })
    }
}

/// The applicant profile of the signed-in user (or of any user for an Admin). Owner-and-Admin
/// only: no public, participant or speaker-facing view embeds it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ProfileView {
    pub occupation_status: Option<String>,
    pub school_name: Option<String>,
    pub cloud_experience_band: Option<String>,
    pub job_title: Option<String>,
    pub company_name: Option<String>,
    pub linkedin_url: Option<String>,
    pub facebook_url: Option<String>,
    /// `true` when `API-17` and `API-21` would accept this profile.
    pub complete: bool,
    /// Fields the gate requires the applicant to add or fix.
    pub missing_fields: Vec<String>,
}

impl ProfileView {
    #[must_use]
    pub fn from_user(user: &users::Model) -> Self {
        let violations = validate_profile(&user.profile_fields());
        Self {
            occupation_status: user.occupation_status.clone(),
            school_name: user.school_name.clone(),
            cloud_experience_band: user.cloud_experience_band.clone(),
            job_title: user.job_title.clone(),
            company_name: user.company_name.clone(),
            linkedin_url: user.linkedin_url.clone(),
            facebook_url: user.facebook_url.clone(),
            complete: violations.is_empty(),
            missing_fields: missing_profile_fields(&violations)
                .into_iter()
                .map(str::to_string)
                .collect(),
        }
    }
}

/// Public view of a user. Never carries the numeric id, password hash, api key, tokens or
/// lockout counters (design 7.12, 8.13).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct UserView {
    /// The `pid`.
    pub id: Uuid,
    pub email: String,
    pub name: String,
    #[ts(type = "'user' | 'admin'")]
    pub role: String,
    #[ts(type = "'active' | 'suspended' | 'deactivated'")]
    pub status: String,
    pub email_verified: bool,
    /// RFC 3339, UTC, `Z` suffix.
    pub created_at: String,
    pub email_ownership: EmailOwnershipView,
    pub verification: AccountVerificationView,
    pub pending_email_change: Option<PendingEmailChangeView>,
    /// Decimal string representation of `users.avatar_version` to avoid JS precision loss.
    pub avatar_version: String,
    pub avatar: Option<AvatarView>,
    pub has_password: bool,
    pub mfa_enabled: bool,
    pub mfa_enabled_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub mfa_recovery_codes_remaining: Option<u32>,
    pub headline: Option<String>,
    pub default_speaker_bio: Option<String>,
    pub github_url: Option<String>,
    pub linkedin_url: Option<String>,
    pub website_url: Option<String>,
    pub technical_interests: Vec<String>,
    pub personalization_enabled: bool,
    #[serde(default)]
    pub profile: ProfileView,
}

/// Response of `POST /api/v1/me/email-change` (`API-92`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct EmailChangeRequestResponse {
    pub message: String,
    pub user: UserView,
}

impl EmailChangeRequestResponse {
    #[must_use]
    pub fn new(message: &str, user: UserView) -> Self {
        Self {
            message: message.to_string(),
            user,
        }
    }
}

impl UserView {
    /// Build a `UserView` with an optional active avatar and explicit email-change expiry TTL.
    #[must_use]
    pub fn with_avatar_and_ttl(
        user: &users::Model,
        avatar: Option<&user_avatars::Model>,
        email_verification_ttl_hours: i64,
    ) -> Self {
        Self {
            id: user.pid,
            email: user.email.clone(),
            name: user.name.clone(),
            role: user.role.clone(),
            status: user.status.clone(),
            email_verified: user.email_verified_at.is_some(),
            created_at: rfc3339(user.created_at),
            email_ownership: EmailOwnershipView::from_user(user),
            verification: AccountVerificationView::from_user(user),
            pending_email_change: PendingEmailChangeView::from_user(
                user,
                email_verification_ttl_hours,
            ),
            avatar_version: user.avatar_version.to_string(),
            avatar: avatar.and_then(|a| AvatarView::from_model(user.pid, a)),
            has_password: user.has_password(),
            mfa_enabled: user.mfa_enabled_at.is_some(),
            mfa_enabled_at: user.mfa_enabled_at.map(rfc3339),
            mfa_recovery_codes_remaining: None,
            headline: user.headline.clone(),
            default_speaker_bio: user.default_speaker_bio.clone(),
            github_url: user.github_url.clone(),
            linkedin_url: user.linkedin_url.clone(),
            website_url: user.website_url.clone(),
            technical_interests: user.technical_interests.clone(),
            personalization_enabled: user.personalization_enabled,
            profile: ProfileView::from_user(user),
        }
    }

    /// Attach the remaining unused single-use recovery code count (populated on `API-08`,
    /// `API-112`, and `API-114`).
    #[must_use]
    pub const fn with_mfa_recovery_codes_remaining(mut self, remaining: u32) -> Self {
        self.mfa_recovery_codes_remaining = Some(remaining);
        self
    }

    /// Build a `UserView` with an optional active avatar attached.
    #[must_use]
    pub fn with_avatar(user: &users::Model, avatar: Option<&user_avatars::Model>) -> Self {
        Self::with_avatar_and_ttl(user, avatar, DEFAULT_EMAIL_VERIFICATION_TTL_HOURS)
    }

    /// Build a `UserView` without querying/attaching an avatar (sets `avatar: None`).
    #[must_use]
    pub fn new(user: &users::Model) -> Self {
        Self::with_avatar(user, None)
    }
}

/// Active multi-device session item (`GET /api/v1/me/sessions`, Finding 35). Never exposes `token_hash`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ActiveSessionView {
    pub id: Uuid,
    pub auth_method: String,
    pub device_label: Option<String>,
    pub created_at: String,
    pub last_seen_at: String,
    pub expires_at: String,
    pub max_expires_at: String,
    pub is_current: bool,
    pub can_renew: bool,
}

impl ActiveSessionView {
    #[must_use]
    pub fn from_model(
        session: &crate::models::_entities::user_sessions::Model,
        current_session_id: i64,
    ) -> Self {
        Self {
            id: session.pid,
            auth_method: session.auth_method.clone(),
            device_label: session.device_label.clone(),
            created_at: rfc3339(session.created_at),
            last_seen_at: rfc3339(session.last_seen_at),
            expires_at: rfc3339(session.expires_at),
            max_expires_at: rfc3339(session.max_expires_at),
            is_current: session.id == current_session_id,
            can_renew: session.expires_at < session.max_expires_at,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ActiveSessionsListResponse {
    pub data: Vec<ActiveSessionView>,
    #[ts(type = "number")]
    pub sliding_renewal_threshold_seconds: u64,
}

/// Safe public view of a registered passkey (`GET /api/v1/me/passkeys`, Finding 35).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct PasskeyView {
    pub id: Uuid,
    pub credential_id: String,
    pub nickname: String,
    pub provider_name: Option<String>,
    pub backup_eligible: bool,
    pub backup_state: bool,
    pub transports: Vec<String>,
    pub last_used_at: Option<String>,
    pub created_at: String,
}

impl PasskeyView {
    #[must_use]
    pub fn from_model(model: &crate::models::_entities::user_passkeys::Model) -> Self {
        let transports =
            serde_json::from_value::<Vec<String>>(model.transports.clone()).unwrap_or_default();
        Self {
            id: model.pid,
            credential_id: model.credential_id_b64url.clone(),
            nickname: model.nickname.clone(),
            provider_name: model.provider_name().map(str::to_string),
            backup_eligible: model.backup_eligible,
            backup_state: model.backup_state,
            transports,
            last_used_at: model.last_used_at.map(rfc3339),
            created_at: rfc3339(model.created_at),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct PasskeysListResponse {
    pub data: Vec<PasskeyView>,
    pub rp_id: String,
    pub user_id_b64url: String,
}
