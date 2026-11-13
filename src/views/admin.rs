//! Admin-only views (design 7.12, PLAN 1.6).

use serde::{Deserialize, Serialize};

use crate::{
    models::_entities::users,
    views::{common::rfc3339, users::UserView},
};

/// A user as an admin sees it: every `UserView` field plus the status audit fields. Never carries
/// the numeric id, password hash, api key, tokens, `token_version` or lockout counters.
/// Registration and managed-event counts arrive with Phases 3/4 (adding fields is non-breaking).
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
    #[must_use]
    pub fn new(user: &users::Model) -> Self {
        Self {
            base: UserView::new(user),
            status_reason: user.status_reason.clone(),
            status_changed_at: user.status_changed_at.map(rfc3339),
            last_login_at: user.last_login_at.map(rfc3339),
            email_verified_at: user.email_verified_at.map(rfc3339),
        }
    }
}
