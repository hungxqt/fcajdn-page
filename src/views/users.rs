use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    models::{
        _entities::{user_avatars, users},
        email_ownership_policies::EmailOwnershipPolicy,
    },
    views::common::rfc3339,
};

/// Public metadata for an active user avatar (design 8.13). Never exposes `object_key` or `sha256`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AvatarView {
    pub id: Uuid,
    pub url: String,
    pub content_type: String,
    pub width: i32,
    pub height: i32,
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmailOwnershipView {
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountVerificationView {
    pub status: String,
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AvatarUploadStatusView {
    pub attempt_id: Uuid,
    pub status: String,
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmailOwnershipPolicyView {
    pub require_email_ownership_for_password_reset: bool,
    pub require_email_ownership_for_event_emails: bool,
}

impl EmailOwnershipPolicyView {
    #[must_use]
    pub const fn from_policy(policy: EmailOwnershipPolicy) -> Self {
        Self {
            require_email_ownership_for_password_reset: policy
                .require_email_ownership_for_password_reset,
            require_email_ownership_for_event_emails: policy
                .require_email_ownership_for_event_emails,
        }
    }
}

/// Public view of a user. Never carries the numeric id, password hash, api key, tokens or
/// lockout counters (design 7.12, 8.13).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserView {
    /// The `pid`.
    pub id: Uuid,
    pub email: String,
    pub name: String,
    pub role: String,
    pub status: String,
    pub email_verified: bool,
    /// RFC 3339, UTC, `Z` suffix.
    pub created_at: String,
    pub email_ownership: EmailOwnershipView,
    pub verification: AccountVerificationView,
    /// Decimal string representation of `users.avatar_version` to avoid JS precision loss.
    pub avatar_version: String,
    pub avatar: Option<AvatarView>,
}

impl UserView {
    /// Build a `UserView` with an optional active avatar attached.
    #[must_use]
    pub fn with_avatar(user: &users::Model, avatar: Option<&user_avatars::Model>) -> Self {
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
            avatar_version: user.avatar_version.to_string(),
            avatar: avatar.and_then(|a| AvatarView::from_model(user.pid, a)),
        }
    }

    /// Build a `UserView` without querying/attaching an avatar (sets `avatar: None`).
    #[must_use]
    pub fn new(user: &users::Model) -> Self {
        Self::with_avatar(user, None)
    }
}
