//! Admin contribution endpoints (ADR-057, design 4.7) under `/api/v1/admin/contributions`.
//!
//! Every route uses `RequireAdmin` (active, verified admin, MFA policy); the capability is checked
//! inside the service transaction on every request. Writes take the step-up proof from
//! `X-Step-Up-Token` or the step-up cookie, and answer `Idempotency-Replayed: true` on a replay.
//! The evidence upload carries its own 10 MiB body limits and 413 code; the download streams the
//! file as an attachment.

use axum::{
    body::Body,
    extract::{DefaultBodyLimit, Request},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::IntoResponse,
};
use loco_rs::prelude::{
    debug_handler, format, get, post, AppContext, Path, Response, Result, Routes, State,
};
use serde::Deserialize;
use serde_json::json;
use tower_http::limit::RequestBodyLimitLayer;
use validator::Validate;

use crate::{
    errors::AppError,
    extractors::{
        current_user::{CurrentUser, RequireAdmin},
        listing::PageParams,
        valid_json::{single_line_opt, ValidJson, ValidQuery},
    },
    services::{
        contributions::{
            admin::{
                self, BulkBody, CreditSourceBody, EntryBody, RescoreBody, ReverseBody, RuleBody,
                WriteActor, WriteOutcome,
            },
            admin_reads::{self, OperationFilter},
            evidence::{self, EVIDENCE_MAX_BODY_BYTES},
        },
        cookies, step_up,
    },
    settings::AppSettings,
    views::tickets::with_no_store,
};

#[derive(Debug, Deserialize, Validate)]
pub struct PageQuery {
    #[serde(flatten)]
    #[validate(nested)]
    pub page: PageParams,
}

#[derive(Debug, Deserialize, Validate)]
pub struct MemberSearchQuery {
    #[serde(default, deserialize_with = "single_line_opt")]
    pub q: Option<String>,
    #[serde(flatten)]
    #[validate(nested)]
    pub page: PageParams,
}

#[derive(Debug, Deserialize, Validate)]
pub struct SourcesQuery {
    #[serde(default, deserialize_with = "single_line_opt")]
    pub event_id: Option<String>,
}

#[derive(Debug, Deserialize, Validate)]
pub struct OperationsQuery {
    #[serde(default, rename = "type", deserialize_with = "single_line_opt")]
    pub operation_type: Option<String>,
    #[serde(default, deserialize_with = "single_line_opt")]
    pub member_id: Option<String>,
    #[serde(default, deserialize_with = "single_line_opt")]
    pub actor_id: Option<String>,
    #[serde(flatten)]
    #[validate(nested)]
    pub page: PageParams,
}

#[derive(Debug, Deserialize, Validate)]
pub struct CandidatesQuery {
    #[serde(default, deserialize_with = "single_line_opt")]
    pub role: Option<String>,
    #[serde(default, deserialize_with = "single_line_opt")]
    pub q: Option<String>,
    #[serde(flatten)]
    #[validate(nested)]
    pub page: PageParams,
}

/// The step-up proof of a write: the `X-Step-Up-Token` header or the step-up cookie.
fn step_up_token(ctx: &AppContext, headers: &HeaderMap) -> Result<Option<String>> {
    let settings = AppSettings::get(ctx)?;
    Ok(step_up::extract_step_up_token(headers, None, &settings)?)
}

fn actor<'a>(current: &CurrentUser, step_up_token: Option<&'a str>) -> WriteActor<'a> {
    WriteActor {
        user_id: current.user.id,
        token_version: current.user.token_version,
        session_id: current.session.id,
        step_up_token,
    }
}

/// Render a write's outcome: `Idempotency-Replayed: true` on a replay; a new operation clears
/// the consumed step-up cookie.
fn respond(ctx: &AppContext, headers: &HeaderMap, outcome: WriteOutcome) -> Result<Response> {
    let settings = AppSettings::get(ctx)?;
    let mut render = format::render().header("Cache-Control", "no-store");
    if outcome.replayed {
        render = render.header("Idempotency-Replayed", "true");
    }
    let mut response = render.json(outcome.result)?;
    if !outcome.replayed {
        let cookie = settings
            .google_oauth
            .effective_step_up_cookie_name(settings.auth_session.cookie_secure);
        cookies::attach_clear_cookie_if_present(
            &mut response,
            headers,
            cookie,
            &settings.auth_session,
        )?;
    }
    Ok(response)
}

/// `GET /access`: the caller's capabilities (any admin).
#[debug_handler]
async fn access(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
) -> Result<Response> {
    format::json(admin_reads::access_view(&ctx, admin.user.id).await?)
}

#[debug_handler]
async fn holders(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
) -> Result<Response> {
    let data = admin_reads::holders(&ctx, admin.user.id).await?;
    format::json(json!({ "data": data }))
}

#[debug_handler]
async fn members(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    ValidQuery(query): ValidQuery<MemberSearchQuery>,
) -> Result<Response> {
    format::json(admin_reads::members(&ctx, admin.user.id, query.q.as_deref(), &query.page).await?)
}

#[debug_handler]
async fn member_summary(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(member_id): Path<String>,
) -> Result<Response> {
    format::json(admin_reads::member_summary(&ctx, admin.user.id, &member_id).await?)
}

#[debug_handler]
async fn member_entries(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(member_id): Path<String>,
    ValidQuery(query): ValidQuery<PageQuery>,
) -> Result<Response> {
    format::json(admin_reads::member_entries(&ctx, admin.user.id, &member_id, &query.page).await?)
}

#[debug_handler]
async fn member_sources(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(member_id): Path<String>,
    ValidQuery(query): ValidQuery<SourcesQuery>,
) -> Result<Response> {
    let data =
        admin_reads::member_sources(&ctx, admin.user.id, &member_id, query.event_id.as_deref())
            .await?;
    format::json(json!({ "data": data }))
}

#[debug_handler]
async fn record_entry(
    State(ctx): State<AppContext>,
    headers: HeaderMap,
    RequireAdmin(admin): RequireAdmin,
    Path(member_id): Path<String>,
    ValidJson(body): ValidJson<EntryBody>,
) -> Result<Response> {
    let token = step_up_token(&ctx, &headers)?;
    let outcome =
        admin::record_entry(&ctx, actor(&admin, token.as_deref()), &member_id, &body).await?;
    respond(&ctx, &headers, outcome)
}

#[debug_handler]
async fn credit_source(
    State(ctx): State<AppContext>,
    headers: HeaderMap,
    RequireAdmin(admin): RequireAdmin,
    Path(member_id): Path<String>,
    ValidJson(body): ValidJson<CreditSourceBody>,
) -> Result<Response> {
    let token = step_up_token(&ctx, &headers)?;
    let outcome =
        admin::credit_source(&ctx, actor(&admin, token.as_deref()), &member_id, &body).await?;
    respond(&ctx, &headers, outcome)
}

#[debug_handler]
async fn reverse_entry(
    State(ctx): State<AppContext>,
    headers: HeaderMap,
    RequireAdmin(admin): RequireAdmin,
    Path(entry_id): Path<String>,
    ValidJson(body): ValidJson<ReverseBody>,
) -> Result<Response> {
    let token = step_up_token(&ctx, &headers)?;
    let outcome =
        admin::reverse_entry(&ctx, actor(&admin, token.as_deref()), &entry_id, &body).await?;
    respond(&ctx, &headers, outcome)
}

#[debug_handler]
async fn replace_entry(
    State(ctx): State<AppContext>,
    headers: HeaderMap,
    RequireAdmin(admin): RequireAdmin,
    Path(entry_id): Path<String>,
    ValidJson(body): ValidJson<EntryBody>,
) -> Result<Response> {
    let token = step_up_token(&ctx, &headers)?;
    let outcome =
        admin::replace_entry(&ctx, actor(&admin, token.as_deref()), &entry_id, &body).await?;
    respond(&ctx, &headers, outcome)
}

#[debug_handler]
async fn bulk_candidates(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(event_id): Path<String>,
    ValidQuery(query): ValidQuery<CandidatesQuery>,
) -> Result<Response> {
    format::json(
        admin_reads::bulk_candidates(
            &ctx,
            admin.user.id,
            &event_id,
            query.role.as_deref(),
            query.q.as_deref(),
            &query.page,
        )
        .await?,
    )
}

#[debug_handler]
async fn bulk_preview(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(event_id): Path<String>,
    ValidJson(body): ValidJson<BulkBody>,
) -> Result<Response> {
    format::json(admin::bulk_preview(&ctx, admin.user.id, &event_id, &body).await?)
}

#[debug_handler]
async fn bulk_award(
    State(ctx): State<AppContext>,
    headers: HeaderMap,
    RequireAdmin(admin): RequireAdmin,
    Path(event_id): Path<String>,
    ValidJson(body): ValidJson<BulkBody>,
) -> Result<Response> {
    let token = step_up_token(&ctx, &headers)?;
    let outcome =
        admin::bulk_award(&ctx, actor(&admin, token.as_deref()), &event_id, &body).await?;
    respond(&ctx, &headers, outcome)
}

#[debug_handler]
async fn negative_balances(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    ValidQuery(query): ValidQuery<PageQuery>,
) -> Result<Response> {
    format::json(admin_reads::negative_balances(&ctx, admin.user.id, &query.page).await?)
}

#[debug_handler]
async fn operations(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    ValidQuery(query): ValidQuery<OperationsQuery>,
) -> Result<Response> {
    let filter = OperationFilter {
        operation_type: query.operation_type.as_deref(),
        member_pid: query.member_id.as_deref(),
        actor_pid: query.actor_id.as_deref(),
    };
    format::json(admin_reads::operations(&ctx, admin.user.id, &filter, &query.page).await?)
}

#[debug_handler]
async fn runs(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    ValidQuery(query): ValidQuery<PageQuery>,
) -> Result<Response> {
    format::json(admin_reads::runs(&ctx, admin.user.id, &query.page).await?)
}

#[debug_handler]
async fn queue(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
) -> Result<Response> {
    format::json(admin_reads::queue(&ctx, admin.user.id).await?)
}

#[debug_handler]
async fn rules(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
) -> Result<Response> {
    let data = admin_reads::rules(&ctx, admin.user.id).await?;
    format::json(json!({ "data": data }))
}

#[debug_handler]
async fn create_rule(
    State(ctx): State<AppContext>,
    headers: HeaderMap,
    RequireAdmin(admin): RequireAdmin,
    ValidJson(body): ValidJson<RuleBody>,
) -> Result<Response> {
    let token = step_up_token(&ctx, &headers)?;
    let outcome = admin::create_rule_version(&ctx, actor(&admin, token.as_deref()), &body).await?;
    respond(&ctx, &headers, outcome)
}

#[debug_handler]
async fn rescore_preview(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    ValidJson(body): ValidJson<RescoreBody>,
) -> Result<Response> {
    format::json(admin::rescore_preview(&ctx, admin.user.id, &body).await?)
}

#[debug_handler]
async fn rescore(
    State(ctx): State<AppContext>,
    headers: HeaderMap,
    RequireAdmin(admin): RequireAdmin,
    ValidJson(body): ValidJson<RescoreBody>,
) -> Result<Response> {
    let token = step_up_token(&ctx, &headers)?;
    let outcome = admin::rescore_apply(&ctx, actor(&admin, token.as_deref()), &body).await?;
    respond(&ctx, &headers, outcome)
}

/// Route-scoped 413 mapper of the evidence upload: a body rejected by the route's limit layers
/// answers JSON `contribution_evidence_payload_too_large`, never the generic `payload_too_large`.
pub(crate) async fn evidence_payload_too_large_json_on_413(response: Response) -> Response {
    if response.status() != StatusCode::PAYLOAD_TOO_LARGE {
        return response;
    }
    let already_json = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| ct.contains("application/json"));
    if already_json {
        return response;
    }
    let err = AppError::ContributionEvidencePayloadTooLarge;
    (
        StatusCode::PAYLOAD_TOO_LARGE,
        axum::Json(json!({ "error": err.code(), "description": err.description() })),
    )
        .into_response()
}

/// `POST /evidence`: one pending evidence file (capability `manage`, no step-up).
#[debug_handler]
async fn upload_evidence(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    req: Request,
) -> Result<Response> {
    let view = evidence::upload(&ctx, &admin.user, req).await?;
    Ok((StatusCode::CREATED, axum::Json(view)).into_response())
}

/// `GET /evidence/{evidence_id}`: the file as an attachment (capability `view`).
#[debug_handler]
async fn download_evidence(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(evidence_id): Path<String>,
) -> Result<Response> {
    let file = evidence::download(&ctx, &admin.user, &evidence_id).await?;
    let disposition = file.content_disposition();
    let content_type = HeaderValue::from_str(&file.content_type)
        .map_err(|_| AppError::Internal("invalid stored evidence content type".into()))?;
    let mut response = Response::new(Body::from(file.bytes));
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, content_type);
    if let Ok(value) = HeaderValue::from_str(&disposition) {
        headers.insert(header::CONTENT_DISPOSITION, value);
    }
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'"),
    );
    Ok(response)
}

pub fn routes() -> Routes {
    let no_store = || axum::middleware::map_response(with_no_store);
    let upload_route = post(upload_evidence)
        .route_layer(DefaultBodyLimit::max(EVIDENCE_MAX_BODY_BYTES))
        .route_layer(RequestBodyLimitLayer::new(EVIDENCE_MAX_BODY_BYTES))
        .route_layer(axum::middleware::map_response(
            evidence_payload_too_large_json_on_413,
        ))
        .route_layer(axum::middleware::map_response(with_no_store));
    Routes::new()
        .prefix("/api/v1/admin/contributions")
        .add("/evidence", upload_route)
        .add("/evidence/{evidence_id}", get(download_evidence))
        .add("/access", get(access).layer(no_store()))
        .add("/holders", get(holders).layer(no_store()))
        .add("/members", get(members).layer(no_store()))
        .add(
            "/members/{member_id}",
            get(member_summary).layer(no_store()),
        )
        .add(
            "/members/{member_id}/entries",
            get(member_entries).post(record_entry).layer(no_store()),
        )
        .add(
            "/members/{member_id}/sources",
            get(member_sources).layer(no_store()),
        )
        .add(
            "/members/{member_id}/credit-source",
            post(credit_source).layer(no_store()),
        )
        .add(
            "/entries/{entry_id}/reverse",
            post(reverse_entry).layer(no_store()),
        )
        .add(
            "/entries/{entry_id}/replace",
            post(replace_entry).layer(no_store()),
        )
        .add(
            "/events/{event_id}/bulk-candidates",
            get(bulk_candidates).layer(no_store()),
        )
        .add(
            "/events/{event_id}/bulk-preview",
            post(bulk_preview).layer(no_store()),
        )
        .add(
            "/events/{event_id}/bulk-award",
            post(bulk_award).layer(no_store()),
        )
        .add(
            "/negative-balances",
            get(negative_balances).layer(no_store()),
        )
        .add("/operations", get(operations).layer(no_store()))
        .add("/runs", get(runs).layer(no_store()))
        .add("/queue", get(queue).layer(no_store()))
        .add("/rules", get(rules).post(create_rule).layer(no_store()))
        .add("/rescore/preview", post(rescore_preview).layer(no_store()))
        .add("/rescore", post(rescore).layer(no_store()))
}
