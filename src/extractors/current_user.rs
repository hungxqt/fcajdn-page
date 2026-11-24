//! Cookie-backed authentication extractors: `CurrentUser`, `OptionalUser`, `RequireAdmin`.
//!
//! Authentication relies exclusively on the HttpOnly session cookie validated against `user_sessions`
//! in PostgreSQL (no `Authorization: Bearer` JWT fallback for browser/API endpoints).

use axum::{
    extract::{FromRef, FromRequestParts},
    http::request::Parts,
};
use loco_rs::{app::AppContext, Error};

use crate::{
    authz::{AccountStatus, Actor, Role},
    errors::AppError,
    middleware::auth_security::AuthenticatedSession,
    models::{
        _entities::{user_sessions, users},
        email_ownership_policies, user_sessions as session_model,
    },
    services::{
        cookies::{self, CookieReadError},
        tokens,
    },
    settings::AppSettings,
};

/// An authenticated, active user whose backend session is active and not revoked/expired.
pub struct CurrentUser {
    pub actor: Actor,
    pub user: users::Model,
    pub session: user_sessions::Model,
}

/// Public routes that adjust output for a signed-in viewer. Absent session cookie means guest;
/// a session cookie that is invalid, expired, revoked, or belongs to a non-active user is an
/// explicit error, never a silent downgrade.
pub struct OptionalUser(pub Option<CurrentUser>);

/// `CurrentUser` whose role is `admin`.
pub struct RequireAdmin(pub CurrentUser);

impl<S> FromRequestParts<S> for CurrentUser
where
    AppContext: FromRef<S>,
    S: Send + Sync,
{
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let ctx = AppContext::from_ref(state);
        let (session, user) = if let Some(prevalidated) =
            parts.extensions.get::<AuthenticatedSession>().cloned()
        {
            (prevalidated.session, prevalidated.user)
        } else {
            let settings = AppSettings::get(&ctx)?;
            let raw = match cookies::read_cookie(&parts.headers, &settings.auth_session.cookie_name)
            {
                Ok(Some(v)) if !v.is_empty() => v,
                Ok(_) | Err(CookieReadError::Duplicate) => {
                    return Err(AppError::Unauthorized.into())
                }
            };
            let token_hash = tokens::hash(&raw);
            let Some((session, user)) =
                session_model::find_active_with_user_by_token_hash(&ctx.db, &token_hash)
                    .await
                    .map_err(Error::from)?
            else {
                return Err(AppError::Unauthorized.into());
            };
            session_model::touch_last_seen_if_stale(&ctx.db, session.id).await;
            (session, user)
        };

        match user.account_status().map_err(Error::from)? {
            AccountStatus::Active => {}
            AccountStatus::Suspended => return Err(AppError::AccountSuspended.into()),
            AccountStatus::Deactivated => return Err(AppError::AccountDeactivated.into()),
        }
        let actor = user.to_actor().map_err(Error::from)?;
        Ok(Self {
            actor,
            user,
            session,
        })
    }
}

impl<S> FromRequestParts<S> for OptionalUser
where
    AppContext: FromRef<S>,
    S: Send + Sync,
{
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let ctx = AppContext::from_ref(state);
        let settings = AppSettings::get(&ctx)?;
        match cookies::read_cookie(&parts.headers, &settings.auth_session.cookie_name) {
            Ok(None) => return Ok(Self(None)),
            Ok(Some(_)) | Err(CookieReadError::Duplicate) => {}
        }
        Ok(Self(Some(
            CurrentUser::from_request_parts(parts, state).await?,
        )))
    }
}

impl<S> FromRequestParts<S> for RequireAdmin
where
    AppContext: FromRef<S>,
    S: Send + Sync,
{
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let current = CurrentUser::from_request_parts(parts, state).await?;
        if !current.actor.is_admin() {
            return Err(AppError::Forbidden.into());
        }
        let ctx = AppContext::from_ref(state);
        let policy = email_ownership_policies::Model::load_effective(&ctx.db)
            .await
            .map_err(|e| Error::from(AppError::from(e)))?;
        if policy.require_mfa_for_admins && current.user.mfa_enabled_at.is_none() {
            return Err(AppError::AdminMfaEnrollmentRequired.into());
        }
        Ok(Self(current))
    }
}

/// Authenticated caller who is either a global active `Admin` (subject to admin 2FA policy) or an
/// active email-verified `User` eligible to hold scoped per-event staff privileges (`check_in_staff`
/// or `co_organizer`).
pub struct StaffOrAdmin(pub CurrentUser);

impl<S> FromRequestParts<S> for StaffOrAdmin
where
    AppContext: FromRef<S>,
    S: Send + Sync,
{
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let current = CurrentUser::from_request_parts(parts, state).await?;
        let ctx = AppContext::from_ref(state);
        if current.actor.role == Role::Admin {
            let policy = email_ownership_policies::Model::load_effective(&ctx.db)
                .await
                .map_err(|e| Error::from(AppError::from(e)))?;
            if policy.require_mfa_for_admins && current.user.mfa_enabled_at.is_none() {
                return Err(AppError::AdminMfaEnrollmentRequired.into());
            }
            return Ok(Self(current));
        }
        if current.actor.status != AccountStatus::Active || current.user.email_verified_at.is_none()
        {
            return Err(AppError::Forbidden.into());
        }
        Ok(Self(current))
    }
}
