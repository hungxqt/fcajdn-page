//! Browser account group views (Multi-account Switch, ADR-multi-account 3.5.4). They never carry
//! session pids, tokens, IP data or device labels.

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;

use super::{common::rfc3339, users::UserView};
use crate::services::account_sessions::{AccountEntry, MultiAccountFlagSnapshot};

/// The account a member row names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AccountUserBriefView {
    /// The user's `pid`.
    pub id: Uuid,
    pub name: String,
    pub email: String,
    #[ts(type = "'user' | 'admin'")]
    pub role: String,
}

/// One account of this browser (`GET /api/v1/auth/accounts`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AccountMemberView {
    /// The member `pid` (`account_id`); `null` for an active session that is not a member.
    pub id: Option<Uuid>,
    pub user: AccountUserBriefView,
    pub active: bool,
    #[ts(type = "'active' | 'ready' | 'reauth_required' | 'unavailable'")]
    pub state: String,
    #[ts(type = "'session_ended' | 'locked' | 'privileged' | 'suspended' | 'deactivated' | null")]
    pub reason: Option<String>,
    pub privileged: bool,
    /// RFC 3339, UTC.
    pub added_at: Option<String>,
    /// RFC 3339, UTC.
    pub last_active_at: Option<String>,
}

impl AccountMemberView {
    #[must_use]
    pub fn from_entry(entry: &AccountEntry) -> Self {
        Self {
            id: entry.member_pid,
            user: AccountUserBriefView {
                id: entry.user.pid,
                name: entry.user.name.clone(),
                email: entry.user.email.clone(),
                role: entry.user.role.clone(),
            },
            active: entry.active,
            state: entry.state.as_str().to_string(),
            reason: entry.reason.map(ToString::to_string),
            privileged: entry.privileged,
            added_at: entry.added_at.map(rfc3339),
            last_active_at: entry.last_active_at.map(rfc3339),
        }
    }
}

/// Response of `GET /api/v1/auth/accounts`: active account first, then most recently active.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AccountListResponse {
    pub enabled: bool,
    pub limit: u8,
    pub accounts: Vec<AccountMemberView>,
}

/// Response of `POST /api/v1/auth/accounts/switch`. The session stays in the HttpOnly cookie.
#[derive(Debug, Serialize, Deserialize, TS)]
pub struct SwitchAccountResponse {
    pub user: UserView,
    pub csrf_token: String,
    #[ts(type = "number")]
    pub expires_in: u64,
    pub account: AccountMemberView,
}

/// Response of `POST /api/v1/auth/accounts/remove`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct RemoveAccountResponse {
    /// The removed account was the active one; this browser is now signed out of it.
    pub signed_out: bool,
    pub remaining: u8,
}

/// Response of `POST /api/v1/auth/accounts/logout-all`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct LogoutAllAccountsResponse {
    pub signed_out: bool,
    /// `0` after the whole group was signed out; `null` when the group could not be verified
    /// (bootstrap, then repeat once if it still reports `account_count`).
    pub remaining: Option<u8>,
}

/// Response of `POST /api/v1/auth/accounts/regroup`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct RegroupResponse {
    pub regrouped: bool,
}

/// `multi_account` block of `GET /api/v1/auth/bootstrap`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct MultiAccountBootstrapView {
    pub enabled: bool,
    /// Members of the browser's group, only when the presented group token is valid.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub account_count: Option<u8>,
    /// `true` when a group cookie is present but invalid and the session is a group member.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub out_of_sync: Option<bool>,
}

/// Response of `GET/PATCH /api/v1/admin/settings/multi-account`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdminMultiAccountSettingsView {
    pub enabled: bool,
    /// RFC 3339, UTC; `null` when the flag row does not exist (off).
    pub updated_at: Option<String>,
}

impl AdminMultiAccountSettingsView {
    #[must_use]
    pub fn from_snapshot(snapshot: &MultiAccountFlagSnapshot) -> Self {
        Self {
            enabled: snapshot.enabled,
            updated_at: snapshot.updated_at.map(rfc3339),
        }
    }
}
