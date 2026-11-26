//! Unified policy-driven step-up authentication service (`user_step_up_proofs`).
//!
//! Short-lived, single-use, session-, token_version-, action-, and parameter-bound proofs
//! unifying password, WebAuthn (`UV = true`), and fresh Google OIDC (`auth_time`) re-auth.

use axum::http::HeaderMap;
use chrono::Duration;
use loco_rs::app::AppContext;
use sea_orm::{ActiveModelTrait, ActiveValue::Set, DatabaseTransaction};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;
use validator::ValidateEmail as _;

use crate::{
    errors::AppError,
    models::{
        _entities::user_step_up_proofs, _entities::users, user_oauth_identities, user_passkeys,
        user_sessions, user_step_up_proofs::ActiveModel,
    },
    services::{cookies, identity, tokens},
    settings::AppSettings,
};

pub const HEADER_STEP_UP_TOKEN: &str = "x-step-up-token";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepUpAction {
    PasswordSet,
    PasswordChange,
    PasswordRemove,
    OauthLink,
    OauthUnlink,
    PasskeyRegister,
    PasskeyDelete,
    TotpSetup,
    TotpDisable,
    EmailOwnershipRequest,
    EmailChangeRequest,
    AccountDeactivate,
    DataExport,
    AdminSecurityAction,
}

impl StepUpAction {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PasswordSet => "password_set",
            Self::PasswordChange => "password_change",
            Self::PasswordRemove => "password_remove",
            Self::OauthLink => "oauth_link",
            Self::OauthUnlink => "oauth_unlink",
            Self::PasskeyRegister => "passkey_register",
            Self::PasskeyDelete => "passkey_delete",
            Self::TotpSetup => "totp_setup",
            Self::TotpDisable => "totp_disable",
            Self::EmailOwnershipRequest => "email_ownership_request",
            Self::EmailChangeRequest => "email_change_request",
            Self::AccountDeactivate => "account_deactivate",
            Self::DataExport => "data_export",
            Self::AdminSecurityAction => "admin_security_action",
        }
    }

    pub fn parse_input(raw: &str) -> Result<Self, AppError> {
        match raw.trim() {
            "password_set" => Ok(Self::PasswordSet),
            "password_change" => Ok(Self::PasswordChange),
            "password_remove" => Ok(Self::PasswordRemove),
            "oauth_link" => Ok(Self::OauthLink),
            "oauth_unlink" => Ok(Self::OauthUnlink),
            "passkey_register" => Ok(Self::PasskeyRegister),
            "passkey_delete" => Ok(Self::PasskeyDelete),
            "totp_setup" => Ok(Self::TotpSetup),
            "totp_disable" => Ok(Self::TotpDisable),
            "email_ownership_request" => Ok(Self::EmailOwnershipRequest),
            "email_change_request" => Ok(Self::EmailChangeRequest),
            "account_deactivate" => Ok(Self::AccountDeactivate),
            "data_export" => Ok(Self::DataExport),
            "admin_security_action" => Ok(Self::AdminSecurityAction),
            _ => Err(AppError::validation(
                "action",
                "invalid_step_up_action",
                "The requested step-up action is invalid.",
            )),
        }
    }

    /// Primary verification factors permitted for this action given the user's configured
    /// credentials and server feature flags.
    #[must_use]
    pub fn allowed_methods(
        self,
        has_password: bool,
        has_passkey: bool,
        has_google: bool,
        google_oauth_enabled: bool,
    ) -> Vec<&'static str> {
        let mut methods = Vec::with_capacity(3);
        match self {
            Self::PasswordChange => {
                if has_password {
                    methods.push("password");
                }
            }
            Self::PasswordSet => {
                if has_passkey {
                    methods.push("passkey");
                }
                if has_google && google_oauth_enabled {
                    methods.push("google_oauth");
                }
            }
            Self::OauthLink => {
                if has_password {
                    methods.push("password");
                }
                if has_passkey {
                    methods.push("passkey");
                }
            }
            Self::PasswordRemove
            | Self::OauthUnlink
            | Self::PasskeyRegister
            | Self::PasskeyDelete
            | Self::TotpSetup
            | Self::TotpDisable
            | Self::EmailOwnershipRequest
            | Self::EmailChangeRequest
            | Self::AccountDeactivate
            | Self::DataExport
            | Self::AdminSecurityAction => {
                if has_password {
                    methods.push("password");
                }
                if has_passkey {
                    methods.push("passkey");
                }
                if has_google && google_oauth_enabled {
                    methods.push("google_oauth");
                }
            }
        }
        methods
    }

    #[must_use]
    pub fn is_method_allowed(
        self,
        method: StepUpMethod,
        has_password: bool,
        has_passkey: bool,
        has_google: bool,
        google_oauth_enabled: bool,
    ) -> bool {
        self.allowed_methods(has_password, has_passkey, has_google, google_oauth_enabled)
            .contains(&method.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepUpMethod {
    Password,
    Passkey,
    GoogleOauth,
}

impl StepUpMethod {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Password => "password",
            Self::Passkey => "passkey",
            Self::GoogleOauth => "google_oauth",
        }
    }

    pub fn from_db(raw: &str) -> Result<Self, AppError> {
        match raw {
            "password" => Ok(Self::Password),
            "passkey" => Ok(Self::Passkey),
            "google_oauth" => Ok(Self::GoogleOauth),
            _ => Err(AppError::StepUpInvalid),
        }
    }
}

/// Validate and canonicalize `resource_scope` for step-up proof issuance so proofs never
/// carry spoofed or wildcard scopes (`HIGH-1`).
///
/// # Errors
/// Returns `AppError::ValidationFailed` if a required scope is missing/malformed or conflicts with
/// fixed action semantics.
pub fn canonicalize_resource_scope(
    action: StepUpAction,
    raw_scope: Option<&str>,
) -> Result<Option<String>, AppError> {
    let trimmed = raw_scope.map(str::trim).filter(|s| !s.is_empty());
    match action {
        StepUpAction::PasswordSet | StepUpAction::PasswordRemove => {
            if let Some(val) = trimmed {
                if val != "password" {
                    return Err(AppError::validation(
                        "resource_scope",
                        "invalid_resource_scope",
                        "Resource scope does not match the requested action.",
                    ));
                }
            }
            Ok(Some("password".to_string()))
        }
        StepUpAction::OauthLink | StepUpAction::OauthUnlink => {
            if let Some(val) = trimmed {
                if val != "google" {
                    return Err(AppError::validation(
                        "resource_scope",
                        "invalid_resource_scope",
                        "Resource scope does not match the requested action.",
                    ));
                }
            }
            Ok(Some("google".to_string()))
        }
        StepUpAction::AccountDeactivate => {
            if let Some(val) = trimmed {
                if val != "account" {
                    return Err(AppError::validation(
                        "resource_scope",
                        "invalid_resource_scope",
                        "Resource scope does not match the requested action.",
                    ));
                }
            }
            Ok(Some("account".to_string()))
        }
        StepUpAction::DataExport => {
            if let Some(val) = trimmed {
                if val != "data_export" {
                    return Err(AppError::validation(
                        "resource_scope",
                        "invalid_resource_scope",
                        "Resource scope does not match the requested action.",
                    ));
                }
            }
            Ok(Some("data_export".to_string()))
        }
        StepUpAction::PasskeyDelete => {
            let Some(val) = trimmed else {
                return Err(AppError::validation(
                    "resource_scope",
                    "required",
                    "A target passkey identifier is required.",
                ));
            };
            let parsed = Uuid::parse_str(val).map_err(|_| {
                AppError::validation(
                    "resource_scope",
                    "invalid_uuid",
                    "Passkey resource scope must be a valid UUID.",
                )
            })?;
            Ok(Some(parsed.to_string()))
        }
        StepUpAction::EmailChangeRequest => {
            let Some(val) = trimmed else {
                return Err(AppError::validation(
                    "resource_scope",
                    "required",
                    "Target email address is required for email change step-up.",
                ));
            };
            let normalized = val.to_ascii_lowercase();
            if normalized.contains('\0') || normalized.len() > 254 || !normalized.validate_email() {
                return Err(AppError::validation(
                    "resource_scope",
                    "email",
                    "Email change resource scope must be a valid email address.",
                ));
            }
            Ok(Some(normalized))
        }
        StepUpAction::PasswordChange
        | StepUpAction::PasskeyRegister
        | StepUpAction::TotpSetup
        | StepUpAction::TotpDisable
        | StepUpAction::EmailOwnershipRequest
        | StepUpAction::AdminSecurityAction => {
            if trimmed.is_some() {
                return Err(AppError::validation(
                    "resource_scope",
                    "invalid_resource_scope",
                    "This action does not accept a resource scope.",
                ));
            }
            Ok(None)
        }
    }
}

/// Hash an optional action target resource identifier (`passkey_pid`, `email`, etc.) into a
/// canonical 64-char SHA-256 hex digest for DB parameter binding.
#[must_use]
pub fn hash_resource_scope(resource: Option<&str>) -> Option<String> {
    let trimmed = resource.map(str::trim).filter(|s| !s.is_empty())?;
    let mut hasher = Sha256::new();
    hasher.update(b"step_up_resource_v1:");
    hasher.update(trimmed.as_bytes());
    Some(hex::encode(hasher.finalize()))
}

/// Extract step-up proof token from explicit field, `X-Step-Up-Token` header, or HttpOnly cookie.
/// Rejects duplicate cookie smuggling.
///
/// # Errors
/// Returns `AppError::StepUpInvalid` when a duplicate step-up cookie header is observed.
pub fn extract_step_up_token(
    headers: &HeaderMap,
    explicit_token: Option<&str>,
    settings: &AppSettings,
) -> Result<Option<String>, AppError> {
    if let Some(tok) = explicit_token.map(str::trim).filter(|s| !s.is_empty()) {
        if tok.len() > 256 {
            return Err(AppError::StepUpInvalid);
        }
        return Ok(Some(tok.to_string()));
    }
    if let Some(hdr) = headers
        .get(HEADER_STEP_UP_TOKEN)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if hdr.len() > 256 {
            return Err(AppError::StepUpInvalid);
        }
        return Ok(Some(hdr.to_string()));
    }
    let cookie_name = settings
        .google_oauth
        .effective_step_up_cookie_name(settings.auth_session.cookie_secure);
    match cookies::read_cookie(headers, cookie_name) {
        Ok(Some(v)) if !v.trim().is_empty() => Ok(Some(v.trim().to_string())),
        Ok(_) => Ok(None),
        Err(cookies::CookieReadError::Duplicate) => Err(AppError::StepUpInvalid),
    }
}

/// Query user capability flags needed to compute allowed step-up methods.
///
/// # Errors
/// Database errors.
pub async fn user_allowed_methods(
    ctx: &AppContext,
    user: &users::Model,
    action: StepUpAction,
) -> Result<(bool, usize, bool, Vec<&'static str>), AppError> {
    let settings = AppSettings::get(ctx)?;
    let has_password = user.password.is_some();
    let passkey_count = user_passkeys::Model::count_active_for_user(&ctx.db, user.id).await?;
    let google_identity = user_oauth_identities::Model::find_active_for_user_provider(
        &ctx.db,
        user.id,
        user_oauth_identities::PROVIDER_GOOGLE,
    )
    .await?;
    let has_google = google_identity.is_some();
    let allowed = action.allowed_methods(
        has_password,
        passkey_count > 0,
        has_google,
        settings.google_oauth.enabled,
    );
    Ok((has_password, passkey_count, has_google, allowed))
}

/// Issue a short-lived, single-use `user_step_up_proofs` row bound to `(user, session, action, resource)`.
///
/// # Errors
/// Database errors.
#[allow(clippy::too_many_arguments)]
pub async fn issue_proof_in_conn<C: sea_orm::ConnectionTrait>(
    conn: &C,
    settings: &AppSettings,
    user_id: i64,
    session_id: i64,
    token_version: i32,
    method: StepUpMethod,
    action: StepUpAction,
    resource_hash: Option<String>,
) -> Result<(user_step_up_proofs::Model, tokens::RawToken, u64), AppError> {
    let (raw, digest) = tokens::generate();
    let ttl_secs = settings.step_up.proof_ttl_seconds;
    let now = identity::db_now(conn).await?;
    let expires_at = now + Duration::seconds(ttl_secs);
    let inserted = ActiveModel {
        proof_token_hash: Set(digest),
        user_id: Set(user_id),
        session_id: Set(session_id),
        token_version: Set(token_version),
        method: Set(method.as_str().to_string()),
        action: Set(action.as_str().to_string()),
        resource_hash: Set(resource_hash),
        expires_at: Set(expires_at),
        ..Default::default()
    }
    .insert(conn)
    .await?;
    let expires_in = u64::try_from(ttl_secs).unwrap_or(300);
    Ok((inserted, raw, expires_in))
}

/// Resolve the current authenticated session row ID for an active `(user_id, session_cookie)`
/// so issued step-up proofs bind tightly to the exact PostgreSQL `user_sessions.id`.
///
/// # Errors
/// Returns `AppError::Unauthorized` if session is missing/revoked/expired.
pub async fn require_current_session_id(
    ctx: &AppContext,
    headers: &HeaderMap,
    user_id: i64,
) -> Result<i64, AppError> {
    let settings = AppSettings::get(ctx)?;
    let Ok(Some(raw_session)) = cookies::read_cookie(headers, &settings.auth_session.cookie_name)
    else {
        return Err(AppError::Unauthorized);
    };
    let hash = tokens::hash(&raw_session);
    let Some((session, user)) =
        user_sessions::find_active_with_user_by_token_hash(&ctx.db, &hash).await?
    else {
        return Err(AppError::Unauthorized);
    };
    if session.user_id != user_id || user.id != user_id {
        return Err(AppError::Unauthorized);
    }
    Ok(session.id)
}

/// Verify an explicit local password and mint a single-use `user_step_up_proofs` row.
///
/// Enforces constant-time Argon2 verification outside any DB transaction plus `SEC-02` lockout.
///
/// # Errors
/// `Unauthorized`, `InvalidCredentials`, `AccountSuspended`, `AccountDeactivated`, `EmailNotVerified`,
/// or `ValidationFailed`.
pub async fn verify_password_and_issue_proof(
    ctx: &AppContext,
    headers: &HeaderMap,
    actor: &crate::authz::Actor,
    actor_tv: i32,
    action: StepUpAction,
    resource_scope: Option<&str>,
    current_password: &str,
) -> Result<(user_step_up_proofs::Model, tokens::RawToken, u64), AppError> {
    let settings = AppSettings::get(ctx)?;
    let session_id = require_current_session_id(ctx, headers, actor.id).await?;
    let verified_user =
        identity::verify_unlocked_actor_password(ctx, actor, actor_tv, current_password).await?;

    let (_, passkey_count, has_google, allowed) =
        user_allowed_methods(ctx, &verified_user, action).await?;
    let _ = (passkey_count, has_google);
    if !allowed.contains(&"password") {
        return Err(AppError::StepUpRequired {
            action: action.as_str(),
            allowed_methods: allowed,
            reason: "method_not_allowed_for_action",
        });
    }

    let resource_hash = hash_resource_scope(resource_scope);
    issue_proof_in_conn(
        &ctx.db,
        &settings,
        verified_user.id,
        session_id,
        verified_user.token_version,
        StepUpMethod::Password,
        action,
        resource_hash,
    )
    .await
}

/// Consume a previously issued single-use `step_up_token` inside `tx`.
///
/// # Errors
/// Returns `AppError::StepUpInvalid` when no matching unconsumed/non-expired proof exists or
/// its method is no longer permitted for `action`.
pub async fn consume_proof_in_tx(
    tx: &DatabaseTransaction,
    settings: &AppSettings,
    user: &users::Model,
    session_id: i64,
    action: StepUpAction,
    resource_scope: Option<&str>,
    raw_step_up_token: &str,
) -> Result<StepUpMethod, AppError> {
    let token_hash = tokens::hash(raw_step_up_token);
    let resource_hash = hash_resource_scope(resource_scope);
    let Some(proof) = crate::models::user_step_up_proofs::Model::consume_matching_in_tx(
        tx,
        &token_hash,
        user.id,
        session_id,
        user.token_version,
        action.as_str(),
        resource_hash.as_deref(),
    )
    .await?
    else {
        return Err(AppError::StepUpInvalid);
    };

    let method = StepUpMethod::from_db(&proof.method)?;
    let passkey_count = user_passkeys::Model::count_active_for_user(tx, user.id).await?;
    let has_google = user_oauth_identities::Model::find_active_for_user_provider(
        tx,
        user.id,
        user_oauth_identities::PROVIDER_GOOGLE,
    )
    .await?
    .is_some();
    if !action.is_method_allowed(
        method,
        user.password.is_some(),
        passkey_count > 0,
        has_google,
        settings.google_oauth.enabled,
    ) {
        return Err(AppError::StepUpInvalid);
    }
    Ok(method)
}

/// Unified pre-check / consumption helper used by sensitive operations (`me/*`, `passkeys/*`,
/// `totp/*`, `oauth/*`):
/// - If a `step_up_token` (cookie / header / body) is supplied -> consumes it inside `tx`.
/// - Else if `preverified_password_user` is `Some(...)` (already verified via Argon2 outside `tx`)
///   and `locked_user.password == preverified.password` -> accepts inline password step-up.
/// - Otherwise -> returns `403 step_up_required` carrying `action` + `allowed_methods`.
///
/// # Errors
/// `StepUpInvalid`, `StepUpRequired`, or `InvalidCredentials`.
#[allow(clippy::too_many_arguments)]
pub async fn authorize_in_tx(
    tx: &DatabaseTransaction,
    settings: &AppSettings,
    locked_user: &users::Model,
    session_id: i64,
    action: StepUpAction,
    resource_scope: Option<&str>,
    raw_step_up_token: Option<&str>,
    preverified_password_user: Option<&users::Model>,
) -> Result<StepUpMethod, AppError> {
    if let Some(tok) = raw_step_up_token.filter(|s| !s.trim().is_empty()) {
        return consume_proof_in_tx(
            tx,
            settings,
            locked_user,
            session_id,
            action,
            resource_scope,
            tok,
        )
        .await;
    }

    if let Some(verified) = preverified_password_user {
        if locked_user.password.is_none() || locked_user.password != verified.password {
            return Err(AppError::InvalidCredentials);
        }
        return Ok(StepUpMethod::Password);
    }

    let passkey_count = user_passkeys::Model::count_active_for_user(tx, locked_user.id).await?;
    let has_google = user_oauth_identities::Model::find_active_for_user_provider(
        tx,
        locked_user.id,
        user_oauth_identities::PROVIDER_GOOGLE,
    )
    .await?
    .is_some();
    let allowed = action.allowed_methods(
        locked_user.password.is_some(),
        passkey_count > 0,
        has_google,
        settings.google_oauth.enabled,
    );
    Err(AppError::StepUpRequired {
        action: action.as_str(),
        allowed_methods: allowed,
        reason: "step_up_verification_required",
    })
}
