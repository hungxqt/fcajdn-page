//! Admin-only views (design 7.12, PLAN 1.6).

use chrono::{DateTime, FixedOffset, SecondsFormat};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::models::_entities::users;

fn rfc3339(t: &DateTime<FixedOffset>) -> String {
    t.to_utc().to_rfc3339_opts(SecondsFormat::Secs, true)
}

/// A user as an admin sees it: every `UserView` field plus the status audit fields. Never carries
/// the numeric id, password hash, api key, tokens, `token_version` or lockout counters.
/// Registration and managed-event counts arrive with Phases 3/4 (adding fields is non-breaking).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdminUserView {
    pub id: Uuid,
    pub email: String,
    pub name: String,
    pub role: String,
    pub status: String,
    pub email_verified: bool,
    pub created_at: String,
    pub status_reason: Option<String>,
    pub status_changed_at: Option<String>,
    pub last_login_at: Option<String>,
    pub email_verified_at: Option<String>,
}

impl AdminUserView {
    #[must_use]
    pub fn new(user: &users::Model) -> Self {
        Self {
            id: user.pid,
            email: user.email.clone(),
            name: user.name.clone(),
            role: user.role.clone(),
            status: user.status.clone(),
            email_verified: user.email_verified_at.is_some(),
            created_at: rfc3339(&user.created_at),
            status_reason: user.status_reason.clone(),
            status_changed_at: user.status_changed_at.as_ref().map(rfc3339),
            last_login_at: user.last_login_at.as_ref().map(rfc3339),
            email_verified_at: user.email_verified_at.as_ref().map(rfc3339),
        }
    }
}
