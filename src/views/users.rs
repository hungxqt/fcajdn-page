use chrono::SecondsFormat;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::models::_entities::users;

/// Public view of a user. Never carries the numeric id, password hash, api key, tokens or
/// lockout counters (design 7.12).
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
}

impl UserView {
    #[must_use]
    pub fn new(user: &users::Model) -> Self {
        Self {
            id: user.pid,
            email: user.email.clone(),
            name: user.name.clone(),
            role: user.role.clone(),
            status: user.status.clone(),
            email_verified: user.email_verified_at.is_some(),
            created_at: user
                .created_at
                .to_utc()
                .to_rfc3339_opts(SecondsFormat::Secs, true),
        }
    }
}
