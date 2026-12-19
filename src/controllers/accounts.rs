//! Browser account group endpoints (Multi-account Switch level B, ADR-multi-account 3.5).
//! Handlers parse, call one `services::account_sessions` function and render; every response
//! carries `Cache-Control: no-store` and `Vary: Cookie`. The group cookie is cleared only through
//! `cookies::attach_group_clear`, which needs a verified group deletion (INV-12).

use axum::{
    extract::Extension,
    http::{header, HeaderMap},
    Json as AxumJson,
};
use loco_rs::{
    controller::middleware::{remote_ip::RemoteIP, request_id::LocoRequestId},
    prelude::*,
};
use serde::Deserialize;
use validator::Validate;

use crate::{
    controllers::auth::attach_no_store_vary_cookie,
    errors::AppError,
    extractors::{
        current_user::CurrentUser,
        valid_json::{OptionalValidJson, ValidJson},
    },
    middleware::auth_security::AuthenticatedSession,
    models::{_entities::user_sessions, users},
    services::{
        account_sessions::{self, AuditContext, Gate},
        cookies,
        moderation::extract_request_id,
    },
    settings::AppSettings,
    views::{
        accounts::{
            AccountListResponse, AccountMemberView, LogoutAllAccountsResponse, RegroupResponse,
            RemoveAccountResponse, SwitchAccountResponse,
        },
        users::UserView,
    },
};

/// `{ "account_id": UUID }` for switch and remove.
#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct AccountIdParams {
    pub account_id: Uuid,
}

/// Absent or `{}` for logout-all and regroup.
#[derive(Debug, Default, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct EmptyParams {}

/// The request's valid session: the one the CSRF layer verified, else the session cookie.
async fn request_session(
    ctx: &AppContext,
    headers: &HeaderMap,
    verified: Option<Extension<AuthenticatedSession>>,
) -> Result<Option<(user_sessions::Model, users::Model)>, AppError> {
    if let Some(Extension(verified)) = verified {
        return Ok(Some((verified.session, verified.user)));
    }
    account_sessions::find_valid_request_session(ctx, headers).await
}

fn audit_context(
    settings: &AppSettings,
    headers: &HeaderMap,
    ip: RemoteIP,
    maybe_req_id: Option<Extension<LocoRequestId>>,
) -> AuditContext {
    AuditContext::from_request(settings, headers, ip, extract_request_id(maybe_req_id))
}

/// Clear the step-up, OAuth bind and MFA-pending cookies the request carried.
fn clear_flow_cookies(
    response: &mut Response,
    headers: &HeaderMap,
    settings: &AppSettings,
) -> Result<(), AppError> {
    let secure = settings.auth_session.cookie_secure;
    for name in [
        settings.google_oauth.effective_step_up_cookie_name(secure),
        settings.google_oauth.effective_bind_cookie_name(secure),
        settings
            .google_oauth
            .effective_mfa_pending_cookie_name(secure),
    ] {
        cookies::attach_clear_cookie_if_present(response, headers, name, &settings.auth_session)?;
    }
    Ok(())
}

/// `GET /api/v1/auth/accounts`: the accounts signed in on this browser.
#[debug_handler]
async fn list(State(ctx): State<AppContext>, ip: RemoteIP, headers: HeaderMap) -> Result<Response> {
    let session = request_session(&ctx, &headers, None).await?;
    let entries = match account_sessions::list(&ctx, &headers, ip, session).await? {
        Gate::Done(entries) => entries,
        Gate::Limited(resp) => return Ok(resp),
    };
    let body = AccountListResponse {
        enabled: true,
        limit: u8::try_from(crate::models::account_session_group_members::MAX_ACCOUNTS_PER_GROUP)
            .unwrap_or(5),
        accounts: entries.iter().map(AccountMemberView::from_entry).collect(),
    };
    let mut response = AxumJson(body).into_response();
    attach_no_store_vary_cookie(response.headers_mut());
    Ok(response)
}

/// `POST /api/v1/auth/accounts/switch`: make member `account_id` the active account.
#[debug_handler]
async fn switch(
    State(ctx): State<AppContext>,
    ip: RemoteIP,
    headers: HeaderMap,
    maybe_req_id: Option<Extension<LocoRequestId>>,
    verified: Option<Extension<AuthenticatedSession>>,
    ValidJson(params): ValidJson<AccountIdParams>,
) -> Result<Response> {
    let settings = AppSettings::get(&ctx)?;
    let audit = audit_context(&settings, &headers, ip, maybe_req_id);
    let session = request_session(&ctx, &headers, verified).await?;
    let outcome =
        match account_sessions::switch(&ctx, &headers, ip, &audit, session, params.account_id)
            .await?
        {
            Gate::Done(outcome) => outcome,
            Gate::Limited(resp) => return Ok(resp),
        };
    let body = SwitchAccountResponse {
        user: UserView::with_avatar_and_ttl(
            &outcome.user,
            outcome.avatar.as_ref(),
            settings.auth.email_verification_ttl_hours,
        ),
        csrf_token: outcome.csrf_token,
        expires_in: outcome.expires_in,
        account: AccountMemberView::from_entry(&outcome.account),
    };
    let mut response = AxumJson(body).into_response();
    if let Some(token) = &outcome.session_token {
        let cookie = cookies::build_set_cookie(
            &settings.auth_session.cookie_name,
            token.expose(),
            &settings.auth_session.cookie_path,
            settings.auth_session.cookie_secure,
            settings.auth_session.cookie_same_site,
            outcome.expires_in,
        )?;
        response.headers_mut().append(header::SET_COOKIE, cookie);
        clear_flow_cookies(&mut response, &headers, &settings)?;
    }
    if let Some(group_token) = &outcome.group_token {
        cookies::attach_group_cookie(&mut response, &settings.auth_session, group_token)?;
    }
    attach_no_store_vary_cookie(response.headers_mut());
    Ok(response)
}

/// `POST /api/v1/auth/accounts/remove`: remove member `account_id` from this browser.
#[debug_handler]
async fn remove(
    State(ctx): State<AppContext>,
    ip: RemoteIP,
    headers: HeaderMap,
    maybe_req_id: Option<Extension<LocoRequestId>>,
    verified: Option<Extension<AuthenticatedSession>>,
    ValidJson(params): ValidJson<AccountIdParams>,
) -> Result<Response> {
    let settings = AppSettings::get(&ctx)?;
    let audit = audit_context(&settings, &headers, ip, maybe_req_id);
    let session = request_session(&ctx, &headers, verified).await?;
    let outcome =
        match account_sessions::remove(&ctx, &headers, ip, &audit, session, params.account_id)
            .await?
        {
            Gate::Done(outcome) => outcome,
            Gate::Limited(resp) => return Ok(resp),
        };
    let mut response = AxumJson(RemoveAccountResponse {
        signed_out: outcome.signed_out,
        remaining: outcome.remaining,
    })
    .into_response();
    if outcome.signed_out {
        cookies::attach_clear_session_cookie(&mut response, &settings.auth_session)?;
        clear_flow_cookies(&mut response, &headers, &settings)?;
    }
    if let Some(deleted) = &outcome.deleted_group {
        cookies::attach_group_clear(&mut response, &settings.auth_session, deleted)?;
    }
    attach_no_store_vary_cookie(response.headers_mut());
    Ok(response)
}

/// `POST /api/v1/auth/accounts/logout-all`: sign out of every account on this browser.
#[debug_handler]
async fn logout_all(
    State(ctx): State<AppContext>,
    ip: RemoteIP,
    headers: HeaderMap,
    maybe_req_id: Option<Extension<LocoRequestId>>,
    verified: Option<Extension<AuthenticatedSession>>,
    OptionalValidJson(_params): OptionalValidJson<EmptyParams>,
) -> Result<Response> {
    let settings = AppSettings::get(&ctx)?;
    let audit = audit_context(&settings, &headers, ip, maybe_req_id);
    let session = request_session(&ctx, &headers, verified).await?;
    let outcome =
        match account_sessions::logout_all_accounts(&ctx, &headers, ip, &audit, session).await? {
            Gate::Done(outcome) => outcome,
            Gate::Limited(resp) => return Ok(resp),
        };
    let mut response = AxumJson(LogoutAllAccountsResponse {
        signed_out: true,
        remaining: outcome.remaining,
    })
    .into_response();
    cookies::attach_clear_session_cookie(&mut response, &settings.auth_session)?;
    clear_flow_cookies(&mut response, &headers, &settings)?;
    if let Some(deleted) = &outcome.deleted_group {
        cookies::attach_group_clear(&mut response, &settings.auth_session, deleted)?;
    }
    attach_no_store_vary_cookie(response.headers_mut());
    Ok(response)
}

/// `POST /api/v1/auth/accounts/regroup`: leave an account group whose token this browser lost.
#[debug_handler]
async fn regroup(
    State(ctx): State<AppContext>,
    ip: RemoteIP,
    headers: HeaderMap,
    maybe_req_id: Option<Extension<LocoRequestId>>,
    current: CurrentUser,
    OptionalValidJson(_params): OptionalValidJson<EmptyParams>,
) -> Result<Response> {
    let settings = AppSettings::get(&ctx)?;
    let audit = audit_context(&settings, &headers, ip, maybe_req_id);
    let regrouped =
        match account_sessions::regroup(&ctx, &headers, &audit, &current.session).await? {
            Gate::Done(regrouped) => regrouped,
            Gate::Limited(resp) => return Ok(resp),
        };
    let mut response = AxumJson(RegroupResponse { regrouped }).into_response();
    attach_no_store_vary_cookie(response.headers_mut());
    Ok(response)
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/auth/accounts")
        .add("", get(list))
        .add("/switch", post(switch))
        .add("/remove", post(remove))
        .add("/logout-all", post(logout_all))
        .add("/regroup", post(regroup))
}
