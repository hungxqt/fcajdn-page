use std::fmt;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::users::UserView;
use crate::services::{
    identity::{LoginOutcome, LoginResult},
    totp_mfa::{TotpEnableResult, TotpSetupDetails},
};

/// Response of login and change-password (design 8.3.4).
#[derive(Debug, Serialize, Deserialize, TS)]
pub struct LoginResponse {
    pub access_token: String,
    pub token_type: String,
    #[ts(type = "number")]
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

    #[must_use]
    pub fn with_mfa_recovery_codes_remaining(mut self, remaining: u32) -> Self {
        self.user = self.user.with_mfa_recovery_codes_remaining(remaining);
        self
    }
}

/// Discriminated response of `POST /api/v1/auth/login` (`API-04`) supporting two-step TOTP/recovery MFA.
#[derive(Debug, Serialize, Deserialize, TS)]
#[serde(tag = "status")]
pub enum LoginOutcomeResponse {
    #[serde(rename = "authenticated")]
    Authenticated(Box<LoginResponse>),
    #[serde(rename = "mfa_required")]
    MfaRequired {
        mfa_challenge_token: String,
        #[ts(type = "number")]
        expires_in: u64,
    },
}

impl LoginOutcomeResponse {
    #[must_use]
    pub fn new(outcome: &LoginOutcome) -> Self {
        match outcome {
            LoginOutcome::Authenticated(res) => {
                Self::Authenticated(Box::new(LoginResponse::new(res)))
            }
            LoginOutcome::MfaRequired {
                mfa_challenge_token,
                expires_in,
            } => Self::MfaRequired {
                mfa_challenge_token: mfa_challenge_token.clone(),
                expires_in: *expires_in,
            },
        }
    }
}

/// Response of `POST /api/v1/me/mfa/totp/setup` (`API-113`).
///
/// Custom `Debug` masks `otpauth_uri`, `secret_base32`, and `manual_entry_key`.
#[derive(Serialize, Deserialize, TS)]
pub struct TotpSetupResponse {
    pub otpauth_uri: String,
    pub secret_base32: String,
    pub manual_entry_key: String,
    pub issuer: String,
    pub account_name: String,
    pub algorithm: String,
    pub digits: u32,
    #[ts(type = "number")]
    pub period: i64,
}

impl From<TotpSetupDetails> for TotpSetupResponse {
    fn from(details: TotpSetupDetails) -> Self {
        Self {
            otpauth_uri: details.otpauth_uri,
            secret_base32: details.secret_base32,
            manual_entry_key: details.manual_entry_key,
            issuer: details.issuer,
            account_name: details.account_name,
            algorithm: details.algorithm.to_string(),
            digits: details.digits,
            period: details.period,
        }
    }
}

impl fmt::Debug for TotpSetupResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TotpSetupResponse")
            .field("issuer", &self.issuer)
            .field("account_name", &self.account_name)
            .field("algorithm", &self.algorithm)
            .field("digits", &self.digits)
            .field("period", &self.period)
            .field("secret_base32", &"***")
            .finish()
    }
}

/// Response of `POST /api/v1/me/mfa/totp/enable` (`API-114`).
///
/// Custom `Debug` masks `access_token` and `recovery_codes`.
#[derive(Serialize, Deserialize, TS)]
pub struct TotpEnableResponse {
    pub access_token: String,
    pub token_type: String,
    #[ts(type = "number")]
    pub expires_in: u64,
    pub user: UserView,
    pub recovery_codes: Vec<String>,
}

impl TotpEnableResponse {
    #[must_use]
    pub fn from_result(result: TotpEnableResult) -> Self {
        let user = UserView::with_avatar(&result.session.user, result.session.avatar.as_ref())
            .with_mfa_recovery_codes_remaining(result.recovery_codes_remaining);
        Self {
            access_token: result.session.access_token,
            token_type: "Bearer".to_string(),
            expires_in: result.session.expires_in,
            user,
            recovery_codes: result.recovery_codes.into_vec(),
        }
    }
}

impl fmt::Debug for TotpEnableResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TotpEnableResponse")
            .field("token_type", &self.token_type)
            .field("expires_in", &self.expires_in)
            .field("user", &self.user)
            .field("recovery_codes", &"***")
            .finish()
    }
}

#[derive(Debug, Serialize, Deserialize, TS)]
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
