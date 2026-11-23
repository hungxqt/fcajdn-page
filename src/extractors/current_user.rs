//! Authentication extractors (design 7.4): `CurrentUser`, `OptionalUser`, `RequireAdmin`.
//!
//! Loco's `JWTWithUser` verifies signature and `exp` and loads the user by `pid`. On top of that
//! this module checks the revocation counter `tv`, the account status, and builds the `Actor`.

use axum::{
    extract::{FromRef, FromRequestParts},
    http::{header::AUTHORIZATION, request::Parts},
};
use loco_rs::{app::AppContext, controller::extractor::auth::JWTWithUser, Error};

use crate::{
    authz::{AccountStatus, Actor, Role},
    errors::AppError,
    models::{email_ownership_policies, users},
};

/// An authenticated, active user whose token has not been revoked.
pub struct CurrentUser {
    pub actor: Actor,
    pub user: users::Model,
}

/// Public routes that behave differently for a signed-in viewer. No `Authorization` header means
/// guest; a header that does not pass `CurrentUser` is an error, never a silent downgrade.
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
        let JWTWithUser { claims, user } =
            JWTWithUser::<users::Model>::from_request_parts(parts, state).await?;

        // Missing, non-integer or stale `tv`: the token was revoked (or never carried one).
        let tv = claims.claims.get("tv").and_then(serde_json::Value::as_i64);
        if tv != Some(i64::from(user.token_version)) {
            return Err(AppError::Unauthorized.into());
        }
        match user.account_status().map_err(Error::from)? {
            AccountStatus::Active => {}
            AccountStatus::Suspended => return Err(AppError::AccountSuspended.into()),
            AccountStatus::Deactivated => return Err(AppError::AccountDeactivated.into()),
        }
        let actor = user.to_actor().map_err(Error::from)?;
        Ok(Self { actor, user })
    }
}

impl<S> FromRequestParts<S> for OptionalUser
where
    AppContext: FromRef<S>,
    S: Send + Sync,
{
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        if !parts.headers.contains_key(AUTHORIZATION) {
            return Ok(Self(None));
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
        if current.actor.role != Role::Admin {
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
        if current.actor.status != AccountStatus::Active
            || current.user.email_verified_at.is_none()
        {
            return Err(AppError::Forbidden.into());
        }
        Ok(Self(current))
    }
}
