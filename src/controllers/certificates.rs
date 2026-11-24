//! Attendance & speaker certificates (`Finding 27`, `API-130..131`).

use axum::http::StatusCode;
use loco_rs::{
    controller::middleware::remote_ip::RemoteIP,
    prelude::{
        debug_handler, format, get, post, AppContext, Path, Response, Result, Routes, State,
    },
};

use crate::{
    extractors::current_user::CurrentUser,
    models::event_certificates::Model as CertificateModel,
    services::http_rate_limit::{self, RateLimitScope},
    views::certificates::{CertificateOwnerView, CertificatePublicView},
};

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
        .prefix("/api/v1/me/participations")
        .add("/{participation_id}/certificate", post(mint_or_get))
}

pub fn public_routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/certificates")
        .add("/{certificate_code}", get(verify_public))
}
