use std::fmt;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{accounts::MultiAccountBootstrapView, users::UserView};
use crate::services::{
    identity::{LoginOutcome, LoginResult},
    totp_mfa::{TotpEnableResult, TotpSetupDetails},
};

/// Non-secret session response returned by login, change-password, and confirm-email-change.
/// Authentication material stays strictly in the HttpOnly session cookie (`Set-Cookie`).
#[derive(Debug, Serialize, Deserialize, TS)]
pub struct LoginResponse {
    pub user: UserView,
    #[ts(type = "number")]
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
/// Authentication material stays strictly in the HttpOnly session cookie (`Set-Cookie`).
/// Custom `Debug` masks `recovery_codes`.
#[derive(Serialize, Deserialize, TS)]
pub struct TotpEnableResponse {
    pub user: UserView,
    #[ts(type = "number")]
    pub expires_in: u64,
    pub csrf_token: String,
    pub recovery_codes: Vec<String>,
}

impl TotpEnableResponse {
    #[must_use]
    pub fn from_result(result: &TotpEnableResult) -> Self {
        let user = UserView::with_avatar(&result.session.user, result.session.avatar.as_ref())
            .with_mfa_recovery_codes_remaining(result.recovery_codes_remaining);
        Self {
            user,
            expires_in: result.session.expires_in,
            csrf_token: result.session.csrf_token.clone(),
            recovery_codes: result.recovery_codes.expose().to_vec(),
        }
    }
}

impl fmt::Debug for TotpEnableResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TotpEnableResponse")
            .field("expires_in", &self.expires_in)
            .field("user", &self.user)
            .field("recovery_codes", &"***")
            .finish()
    }
}

#[derive(Debug, Serialize, Deserialize, TS)]
pub struct CsrfTokenResponse {
    pub csrf_token: String,
}

/// Consolidated session & CSRF initialization response returned by `GET /api/v1/auth/bootstrap`.
///
/// Always paired with `Cache-Control: no-store` and `Vary: Cookie`. Never exposes internal session
/// identifiers or authentication secrets; `attempt_matched` is only included when the caller
/// provides `X-Login-Attempt-Id` during ambiguous login recovery.
#[derive(Debug, Serialize, Deserialize, TS)]
pub struct AuthBootstrapResponse {
    pub authenticated: bool,
    pub user: Option<UserView>,
    pub csrf_token: String,
    #[serde(default)]
    pub google_oauth_enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub attempt_matched: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub mfa_pending: Option<bool>,
    #[serde(default)]
    pub kiosk_locked_event_id: Option<uuid::Uuid>,
    /// Multi-account Switch state of this browser (ADR-multi-account 3.7).
    #[serde(default)]
    pub multi_account: MultiAccountBootstrapView,
    /// Seconds until the session's `expires_at` (authenticated responses only).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "number")]
    pub session_expires_in: Option<u64>,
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

/// Response of `POST /api/v1/auth/renew` (Finding 35).
#[derive(Debug, Serialize, Deserialize, TS)]
pub struct SessionRenewResponse {
    pub user: UserView,
    #[ts(type = "number")]
    pub expires_in: u64,
    pub csrf_token: String,
    pub expires_at: String,
    pub max_expires_at: String,
    pub can_renew: bool,
}

/// Response of `POST /api/v1/me/passkeys/register/options` (Finding 35).
#[derive(Debug, Serialize, Deserialize, TS)]
pub struct PasskeyRegistrationOptionsResponse {
    pub challenge_id: uuid::Uuid,
    #[ts(type = "Record<string, unknown>")]
    pub options: serde_json::Value,
}

/// Response of `POST /api/v1/auth/passkeys/login/options` (Finding 35).
#[derive(Debug, Serialize, Deserialize, TS)]
pub struct PasskeyAuthenticationOptionsResponse {
    pub challenge_id: uuid::Uuid,
    #[ts(type = "Record<string, unknown>")]
    pub options: serde_json::Value,
}

/// Response of `POST /api/v1/auth/oauth/google/start`, `/me/oauth/google/link/start`, and
/// `/me/step-up/google/start`.
#[derive(Debug, Serialize, Deserialize, TS)]
pub struct OAuthStartResponse {
    pub authorize_url: String,
}

/// Safe metadata describing an active linked OAuth provider identity (`GET /api/v1/me/security-methods`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct LinkedOAuthIdentityView {
    pub id: uuid::Uuid,
    #[ts(type = "'google'")]
    pub provider: String,
    pub email: Option<String>,
    pub email_verified: bool,
    pub hosted_domain: Option<String>,
    pub linked_at: String,
    pub last_authenticated_at: Option<String>,
}

/// Summary of the signed-in user's authentication factors & credential removal safety (`GET /api/v1/me/security-methods`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct SecurityMethodsView {
    pub has_password: bool,
    pub passkey_count: usize,
    pub mfa_enabled: bool,
    pub google_oauth_enabled: bool,
    pub google: Option<LinkedOAuthIdentityView>,
    pub can_remove_password: bool,
    pub can_unlink_google: bool,
}

/// Response of `POST /api/v1/me/step-up/verify` and `/me/step-up/passkey/finish`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct StepUpProofResponse {
    pub proof_id: uuid::Uuid,
    #[ts(type = "'password' | 'passkey' | 'google_oauth' | 'totp' | 'recovery_code'")]
    pub method: String,
    pub action: String,
    #[ts(type = "number")]
    pub expires_in: u64,
}

/// Response of `GET /api/v1/me/step-up/status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct StepUpStatusResponse {
    pub active: bool,
    #[ts(type = "'password' | 'passkey' | 'google_oauth' | 'totp' | 'recovery_code' | null")]
    pub method: Option<String>,
    pub action: Option<String>,
    #[ts(type = "number | null")]
    pub expires_in: Option<i64>,
}

/// Response of `POST /api/v1/me/step-up/passkey/options`.
#[derive(Debug, Serialize, Deserialize, TS)]
pub struct StepUpPasskeyOptionsResponse {
    pub challenge_id: uuid::Uuid,
    #[ts(type = "Record<string, unknown>")]
    pub options: serde_json::Value,
}
