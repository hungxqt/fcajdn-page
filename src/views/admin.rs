//! Admin-only views (design 7.12, PLAN 1.6).

use serde::{Deserialize, Serialize};

use crate::{
    models::_entities::users,
    views::{common::rfc3339, users::UserView},
};

/// A user as an admin sees it: every `UserView` field plus the status audit fields. Never carries
/// the numeric id, password hash, api key, tokens, `token_version` or lockout counters.
/// Counts live on [`AdminUserDetailView`] (detail only).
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

/// `GET /admin/users/{id}`: the admin view plus `speaker_submission_count` (all speaker
/// participations, any status), `registration_count` (all attendee participations, any status),
/// and `pending_application_count` (attendee participations currently `pending`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdminUserDetailView {
    #[serde(flatten)]
    pub base: AdminUserView,
    pub speaker_submission_count: u64,
    pub registration_count: u64,
    pub pending_application_count: u64,
}

impl AdminUserDetailView {
    #[must_use]
    pub fn new(
        user: &users::Model,
        speaker_submission_count: u64,
        registration_count: u64,
        pending_application_count: u64,
    ) -> Self {
        Self {
            base: AdminUserView::new(user),
            speaker_submission_count,
            registration_count,
            pending_application_count,
        }
    }
}
