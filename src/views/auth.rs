use serde::{Deserialize, Serialize};

use super::users::UserView;
use crate::services::identity::LoginResult;

/// Response of login and change-password (design 8.3.4).
#[derive(Debug, Serialize, Deserialize)]
pub struct LoginResponse {
    pub access_token: String,
    pub token_type: String,
    pub expires_in: u64,
    pub user: UserView,
}

impl LoginResponse {
    #[must_use]
    pub fn new(result: &LoginResult) -> Self {
        Self {
            access_token: result.access_token.clone(),
            token_type: "Bearer".to_string(),
            expires_in: result.expires_in,
            user: UserView::with_avatar(&result.user, result.avatar.as_ref()),
        }
    }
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
