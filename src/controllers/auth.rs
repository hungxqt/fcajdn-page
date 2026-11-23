//! Authentication endpoints #1 to #7 (design 8.3). Handlers parse, call `services::identity`
//! and render; no business rules live here.

use axum::{http::StatusCode, Json as AxumJson};
use loco_rs::prelude::*;
use serde::Deserialize;
use validator::Validate;

use crate::{
    extractors::{
        current_user::CurrentUser,
        valid_json::{normalized_email, ValidJson},
    },
    models::users::{RegisterParams, PASSWORD_MAX_LENGTH, PASSWORD_MIN_LENGTH},
    services::{identity, totp_mfa},
    views::auth::{LoginOutcomeResponse, LoginResponse, MessageResponse},
};

const REGISTER_MESSAGE: &str =
    "If the email is valid, verification instructions have been sent to the inbox.";
const RESEND_MESSAGE: &str =
    "If the account exists and is unverified, a verification email has been sent.";
const FORGOT_MESSAGE: &str =
    "If the account exists, password reset instructions have been sent to the inbox.";

#[derive(Deserialize, Validate)]
pub struct VerifyEmailParams {
    #[validate(length(min = 1, max = 256))]
    pub token: String,
}

#[derive(Deserialize, Validate)]
pub struct EmailParams {
    #[serde(deserialize_with = "normalized_email")]
    #[validate(email(message = "The email address is invalid."), length(max = 254))]
    pub email: String,
}

/// No `Debug` derive: holds a password.
#[derive(Deserialize, Validate)]
pub struct LoginParams {
    #[serde(deserialize_with = "normalized_email")]
    #[validate(length(min = 1, max = 254))]
    pub email: String,
    #[validate(length(min = 1, max = 128))]
    pub password: String,
}

/// No `Debug` derive: holds an MFA login challenge token and second-factor secret.
#[derive(Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct LoginMfaParams {
    #[validate(length(min = 1, max = 256))]
    pub mfa_challenge_token: String,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub recovery_code: Option<String>,
}

/// No `Debug` derive: holds a password.
#[derive(Deserialize, Validate)]
pub struct ResetParams {
    #[validate(length(min = 1, max = 256))]
    pub token: String,
    #[validate(length(
        min = PASSWORD_MIN_LENGTH,
        max = PASSWORD_MAX_LENGTH,
        message = "The password must be between 12 and 128 characters."
    ))]
    pub password: String,
}

fn accepted(message: &str) -> Result<Response> {
    Ok((
        StatusCode::ACCEPTED,
        AxumJson(MessageResponse::new(message)),
    )
        .into_response())
}

/// `POST /api/v1/auth/register` (#1). Same `202` whether or not the email is registered.
#[debug_handler]
async fn register(
    State(ctx): State<AppContext>,
    ValidJson(params): ValidJson<RegisterParams>,
) -> Result<Response> {
    identity::register(&ctx, &params).await?;
    accepted(REGISTER_MESSAGE)
}

/// `POST /api/v1/auth/verify-email` (#2).
#[debug_handler]
async fn verify_email(
    State(ctx): State<AppContext>,
    ValidJson(params): ValidJson<VerifyEmailParams>,
) -> Result<Response> {
    identity::verify_email(&ctx, &params.token).await?;
    format::json(MessageResponse::new("email_verified"))
}

/// `POST /api/v1/auth/resend-verification` (#3). Always `202`.
#[debug_handler]
async fn resend_verification(
    State(ctx): State<AppContext>,
    ValidJson(params): ValidJson<EmailParams>,
) -> Result<Response> {
    identity::request_verification_resend(&ctx, &params.email).await?;
    accepted(RESEND_MESSAGE)
}

/// `POST /api/v1/auth/login` (#4).
#[debug_handler]
async fn login(
    State(ctx): State<AppContext>,
    ValidJson(params): ValidJson<LoginParams>,
) -> Result<Response> {
    let outcome = identity::login(&ctx, &params.email, &params.password).await?;
    format::render()
        .header("Cache-Control", "no-store")
        .json(LoginOutcomeResponse::new(&outcome))
}

/// `POST /api/v1/auth/login/mfa` (`API-112`).
#[debug_handler]
async fn login_mfa(
    State(ctx): State<AppContext>,
    ValidJson(params): ValidJson<LoginMfaParams>,
) -> Result<Response> {
    let result = totp_mfa::login_mfa(
        &ctx,
        &params.mfa_challenge_token,
        params.code.as_deref(),
        params.recovery_code.as_deref(),
    )
    .await?;
    format::render().header("Cache-Control", "no-store").json(
        LoginResponse::new(&result.session)
            .with_mfa_recovery_codes_remaining(result.recovery_codes_remaining),
    )
}

/// `POST /api/v1/auth/forgot-password` (#5). Always `202`.
#[debug_handler]
async fn forgot_password(
    State(ctx): State<AppContext>,
    ValidJson(params): ValidJson<EmailParams>,
) -> Result<Response> {
    identity::request_password_reset(&ctx, &params.email).await?;
    accepted(FORGOT_MESSAGE)
}

/// `POST /api/v1/auth/reset-password` (#6).
#[debug_handler]
async fn reset_password(
    State(ctx): State<AppContext>,
    ValidJson(params): ValidJson<ResetParams>,
) -> Result<Response> {
    identity::reset_password(&ctx, &params.token, &params.password).await?;
    format::json(MessageResponse::new("password_reset"))
}

/// `POST /api/v1/auth/logout-all` (#7).
#[debug_handler]
async fn logout_all(State(ctx): State<AppContext>, current: CurrentUser) -> Result<Response> {
    identity::logout_all(&ctx, &current.actor).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/auth")
        .add("/register", post(register))
        .add("/verify-email", post(verify_email))
        .add("/resend-verification", post(resend_verification))
        .add("/login", post(login))
        .add("/login/mfa", post(login_mfa))
        .add("/forgot-password", post(forgot_password))
        .add("/reset-password", post(reset_password))
        .add("/logout-all", post(logout_all))
}
