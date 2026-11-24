use serde::{Deserialize, Serialize};

use super::users::UserView;
use crate::services::identity::LoginResult;

/// Non-secret session response returned by login, change-password, and confirm-email-change.
/// Authentication material stays strictly in the HttpOnly session cookie (`Set-Cookie`).
#[derive(Debug, Serialize, Deserialize)]
pub struct LoginResponse {
    pub user: UserView,
    pub expires_in: u64,
    pub csrf_token: String,
}

impl LoginResponse {
    #[must_use]
    pub fn new(result: &LoginResult) -> Self {
        Self {
            user: UserView::with_avatar(&result.user, result.avatar.as_ref()),
            expires_in: result.expires_in,
            csrf_token: result.csrf_token.clone(),
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CsrfTokenResponse {
    pub csrf_token: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct MessageResponse {
    pub message: String,
}

impl MessageResponse {
    #[must_use]
    pub fn new(message: &str) -> Self {
        Self {
            message: message.to_string(),
        }
    }
}
