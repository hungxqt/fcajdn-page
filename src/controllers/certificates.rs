//! Attendance & speaker certificates (`Finding 27`, `API-130..131`).

use std::str::FromStr;

use axum::http::StatusCode;
use loco_rs::{
    controller::middleware::remote_ip::RemoteIP,
    prelude::{
        debug_handler, format, get, post, AppContext, Path, Response, Result, Routes, State,
    },
};
use serde::Deserialize;
use uuid::Uuid;
use validator::{Validate, ValidationError};

use crate::{
    extractors::{
        current_user::CurrentUser, listing::MeCollectionPageParams, valid_json::ValidQuery,
    },
    models::event_certificates::{CertificateRoleKind, Model as CertificateModel},
    services::{
        http_rate_limit::{self, RateLimitScope},
        realtime::{self, EventAudience, RealtimeModule},
    },
    views::{
        certificates::{CertificateOwnerView, CertificatePublicView},
        common::ListResponse,
        tickets::with_no_store,
    },
};

fn validate_role_kind_filter(raw: &str) -> std::result::Result<(), ValidationError> {
    if matches!(raw.trim(), "attendee" | "speaker") {
        Ok(())
    } else {
        let mut err = ValidationError::new("invalid_role_kind");
        err.message = Some("role_kind must be 'attendee' or 'speaker'.".into());
        Err(err)
    }
}

fn validate_event_pid_filter(raw: &str) -> std::result::Result<(), ValidationError> {
    if Uuid::parse_str(raw.trim()).is_ok() {
        Ok(())
    } else {
        let mut err = ValidationError::new("invalid_event_id");
        err.message = Some("event_id must be a valid UUID.".into());
        Err(err)
    }
}

#[derive(Debug, Default, Deserialize, Validate)]
pub struct MyCertificatesQuery {
    #[validate(custom(function = "validate_role_kind_filter"))]
    pub role_kind: Option<String>,
    #[validate(custom(function = "validate_event_pid_filter"))]
    pub event_id: Option<String>,
    #[serde(flatten)]
    #[validate(nested)]
    pub page: MeCollectionPageParams,
}

/// `GET /api/v1/me/certificates` (`P1-F02`).
///
/// Lists paginated verified certificates owned by the authenticated caller (`BL-06`), ordered
/// newest-first with optional `role_kind` and `event_id` filters.
#[debug_handler]
async fn list_mine(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    ValidQuery(query): ValidQuery<MyCertificatesQuery>,
) -> Result<Response> {
    let role_kind = query
        .role_kind
        .as_deref()
        .map(str::trim)
        .map(CertificateRoleKind::from_str)
        .transpose()?;
    let event_pid = query
        .event_id
        .as_deref()
        .map(str::trim)
        .map(Uuid::parse_str)
        .transpose()
        .map_err(|e| crate::errors::AppError::Internal(e.to_string()))?;

    let page = CertificateModel::list_for_owner(
        &ctx.db,
        &current.actor,
        role_kind,
        event_pid,
        query.page.to_page_params(),
    )
    .await?;
    let body = ListResponse::from_page(page, |r| {
        CertificateOwnerView::from_models(&r.certificate, r.participation_pid, &r.event)
    });
    format::render()
        .header("Cache-Control", "no-store")
        .json(body)
}

/// `POST /api/v1/me/participations/{participation_id}/certificate` (`API-130`).
///
/// Idempotently mints (`201 Created` + `Location`) or retrieves (`200 OK`) an append-only
/// verified attendance or speaker certificate for a `completed` event (`BL-06` owner-only).
#[debug_handler]
async fn mint_or_get(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(participation_id): Path<String>,
) -> Result<Response> {
    let outcome =
        CertificateModel::mint_or_get_for_owner(&ctx, &current.actor, &participation_id).await?;
    if outcome.created {
        realtime::publish(
            &ctx,
            RealtimeModule::AttendeeRegistration,
            "me:tickets",
            EventAudience::User(current.actor.id),
        );
        realtime::publish(
            &ctx,
            RealtimeModule::Community,
            format!("member:{}", current.actor.pid),
            EventAudience::Public,
        );
        realtime::publish(
            &ctx,
            RealtimeModule::Community,
            "me:profile",
            EventAudience::User(current.actor.id),
        );
    }
    let view = CertificateOwnerView::from_models(
        &outcome.certificate,
        outcome.participation_pid,
        &outcome.event,
    );
    let response = if outcome.created {
        format::render()
            .status(StatusCode::CREATED)
            .header(
                "Location",
                format!("/api/v1/certificates/{}", view.certificate_code),
            )
            .header("Cache-Control", "no-store")
            .json(view)?
    } else {
        format::render()
            .header("Cache-Control", "no-store")
            .json(view)?
    };
    Ok(response)
}

/// `GET /api/v1/certificates/{certificate_code}` (`API-131`, public PII-free verification).
#[debug_handler]
async fn verify_public(
    State(ctx): State<AppContext>,
    ip: RemoteIP,
    Path(certificate_code): Path<String>,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_ip_scope(&ctx, ip, RateLimitScope::CertificateVerifyIp).await?
    {
        return Ok(resp);
    }
    let record = CertificateModel::verify_public_by_code(&ctx.db, &certificate_code).await?;
    format::render()
        .header("Cache-Control", "no-store")
        .json(CertificatePublicView::from_models(
            &record.certificate,
            &record.event,
        ))
}

pub fn me_routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/me")
        .add(
            "/certificates",
            get(list_mine).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/participations/{participation_id}/certificate",
            post(mint_or_get).layer(axum::middleware::map_response(with_no_store)),
        )
}

pub fn public_routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/certificates")
        .add("/{certificate_code}", get(verify_public))
}
