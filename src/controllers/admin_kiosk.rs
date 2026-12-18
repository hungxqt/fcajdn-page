//! Admin Kiosk Mode configuration, session lock/unlock, masked guest lookup,
//! and Name Badge Export endpoints (`P3-F02-T05`).

use std::str::FromStr;

use axum::{
    http::{header, StatusCode},
    response::IntoResponse,
    Json as AxumJson,
};
use loco_rs::prelude::*;
use serde::Deserialize;
use uuid::Uuid;
use validator::Validate;

use crate::{
    authz::EventStaffRole,
    errors::AppError,
    extractors::{
        current_user::StaffOrAdmin,
        listing::lenient_u64,
        valid_json::{ValidJson, ValidQuery},
    },
    models::event_kiosk_configs::BadgeLayout,
    services::{
        check_in_kiosk::{
            self, kiosk_masked_lookup, lock_kiosk_session, unlock_kiosk_session,
            upsert_kiosk_config, KioskUnlockCredential,
        },
        http_rate_limit::{self, RateLimitScope},
        name_badges::{export_badges, BadgeExportFilter, BadgeRoleKind, DEFAULT_BADGE_PAGE_SIZE},
        realtime::{self, ControlSignal, EventAudience, RealtimeModule},
    },
    views::{
        kiosk::{
            BadgeRosterResponse, KioskConfigView, KioskLockResponse, KioskLookupItemView,
            KioskLookupResponse, UnlockKioskRequest, UpsertKioskConfigRequest,
        },
        tickets::with_no_store,
    },
};

const fn default_badge_page() -> u64 {
    1
}

const fn default_badge_page_size() -> u64 {
    DEFAULT_BADGE_PAGE_SIZE
}

#[derive(Debug, Deserialize, Validate)]
struct KioskLookupQuery {
    #[serde(default)]
    q: String,
}

#[derive(Debug, Deserialize, Validate)]
struct BadgeRosterQuery {
    role: Option<String>,
    checked_in: Option<bool>,
    participation_id: Option<Uuid>,
    check_in_id: Option<Uuid>,
    include_secondary: Option<bool>,
    layout: Option<String>,
    #[serde(default = "default_badge_page", deserialize_with = "lenient_u64")]
    page: u64,
    #[serde(default = "default_badge_page_size", deserialize_with = "lenient_u64")]
    page_size: u64,
}

fn parse_event_pid(raw: &str) -> std::result::Result<Uuid, AppError> {
    Uuid::parse_str(raw).map_err(|_| {
        AppError::validation(
            "event_id",
            "invalid_event_id",
            "The event_id value is invalid.",
        )
    })
}

fn parse_unlock_credential(
    req: UnlockKioskRequest,
) -> std::result::Result<KioskUnlockCredential, AppError> {
    match req.method.as_str() {
        "pin" => {
            if req.password.is_some() {
                return Err(AppError::validation(
                    "password",
                    "unexpected_field",
                    "Do not include password when unlocking by PIN.",
                ));
            }
            let pin = req.pin.ok_or_else(|| {
                AppError::validation("pin", "required", "Enter the 6 to 8 digit kiosk exit PIN.")
            })?;
            Ok(KioskUnlockCredential::Pin(pin))
        }
        "password" => {
            if req.pin.is_some() {
                return Err(AppError::validation(
                    "pin",
                    "unexpected_field",
                    "Do not include pin when unlocking by password.",
                ));
            }
            let password = req.password.ok_or_else(|| {
                AppError::validation(
                    "password",
                    "required",
                    "Enter your account password to unlock the kiosk.",
                )
            })?;
            Ok(KioskUnlockCredential::Password(password))
        }
        _ => Err(AppError::validation(
            "method",
            "invalid_method",
            "Unlock method must be pin or password.",
        )),
    }
}

fn map_unlock_error(err: AppError) -> loco_rs::Result<Response> {
    if let AppError::KioskUnlockCooldown {
        retry_after_seconds,
    } = err
    {
        let secs = retry_after_seconds.max(1);
        let body = serde_json::json!({
            "error": err.code(),
            "description": err.description(),
            "errors": { "retry_after_seconds": secs },
        });
        let mut resp = (StatusCode::TOO_MANY_REQUESTS, AxumJson(body)).into_response();
        resp.headers_mut().insert(
            header::RETRY_AFTER,
            header::HeaderValue::from_str(&secs.to_string())
                .unwrap_or_else(|_| header::HeaderValue::from_static("300")),
        );
        return Ok(resp);
    }
    Err(err.into())
}

/// `GET /api/v1/admin/events/{event_id}/kiosk/config`.
#[debug_handler]
async fn get_config(
    State(ctx): State<AppContext>,
    StaffOrAdmin(admin): StaffOrAdmin,
    Path(event_id): Path<String>,
) -> Result<Response> {
    let event_pid = parse_event_pid(&event_id)?;
    let snapshot = check_in_kiosk::get_kiosk_config(
        &ctx.db,
        &admin.actor,
        admin.user.token_version,
        event_pid,
        admin.session.kiosk_locked_event_id,
    )
    .await?;
    format::json(KioskConfigView::from(snapshot))
}

/// `PUT /api/v1/admin/events/{event_id}/kiosk/config`.
#[debug_handler]
async fn put_config(
    State(ctx): State<AppContext>,
    StaffOrAdmin(admin): StaffOrAdmin,
    Path(event_id): Path<String>,
    ValidJson(params): ValidJson<UpsertKioskConfigRequest>,
) -> Result<Response> {
    let event_pid = parse_event_pid(&event_id)?;
    let snapshot = upsert_kiosk_config(
        &ctx.db,
        &admin.actor,
        admin.user.token_version,
        event_pid,
        params.into(),
        admin.session.kiosk_locked_event_id,
    )
    .await?;
    realtime::publish_event_scoped(
        &ctx,
        RealtimeModule::CheckIn,
        event_pid,
        format!("event:{event_pid}:checkins"),
        EventAudience::EventStaff {
            event_pid,
            min_role: EventStaffRole::CheckInStaff,
        },
    );
    realtime::notify_audit_logged(&ctx);
    format::json(KioskConfigView::from(snapshot))
}

/// `POST /api/v1/admin/events/{event_id}/kiosk/lock`.
#[debug_handler]
async fn lock_session(
    State(ctx): State<AppContext>,
    StaffOrAdmin(admin): StaffOrAdmin,
    Path(event_id): Path<String>,
) -> Result<Response> {
    let event_pid = parse_event_pid(&event_id)?;
    let outcome = lock_kiosk_session(
        &ctx.db,
        &admin.actor,
        admin.user.token_version,
        admin.session.id,
        event_pid,
    )
    .await?;
    realtime::publish_control(&ctx, ControlSignal::InvalidateSession(admin.session.id));
    realtime::notify_audit_logged(&ctx);
    format::json(KioskLockResponse::from(outcome))
}

/// `POST /api/v1/admin/events/{event_id}/kiosk/unlock`.
#[debug_handler]
async fn unlock_session(
    State(ctx): State<AppContext>,
    StaffOrAdmin(admin): StaffOrAdmin,
    Path(event_id): Path<String>,
    ValidJson(params): ValidJson<UnlockKioskRequest>,
) -> Result<Response> {
    let event_pid = parse_event_pid(&event_id)?;
    if let Some(resp) =
        http_rate_limit::check_user_scope(&ctx, admin.actor.id, RateLimitScope::KioskPinVerify)
            .await?
    {
        return Ok(resp);
    }
    let credential = parse_unlock_credential(params)?;
    match unlock_kiosk_session(
        &ctx.db,
        &admin.actor,
        admin.user.token_version,
        admin.session.id,
        event_pid,
        credential,
    )
    .await
    {
        Ok(()) => {
            realtime::publish_control(&ctx, ControlSignal::InvalidateSession(admin.session.id));
            realtime::notify_audit_logged(&ctx);
            format::json(serde_json::json!({ "unlocked": true }))
        }
        Err(err) => map_unlock_error(err),
    }
}

/// `GET /api/v1/admin/events/{event_id}/kiosk/lookup?q=...`.
#[debug_handler]
async fn lookup_guests(
    State(ctx): State<AppContext>,
    StaffOrAdmin(admin): StaffOrAdmin,
    Path(event_id): Path<String>,
    ValidQuery(query): ValidQuery<KioskLookupQuery>,
) -> Result<Response> {
    let event_pid = parse_event_pid(&event_id)?;
    if let Some(resp) =
        http_rate_limit::check_user_scope(&ctx, admin.actor.id, RateLimitScope::KioskLookup).await?
    {
        return Ok(resp);
    }
    let rows = kiosk_masked_lookup(
        &ctx.db,
        &admin.actor,
        admin.user.token_version,
        event_pid,
        &query.q,
    )
    .await?;
    format::json(KioskLookupResponse {
        data: rows.into_iter().map(KioskLookupItemView::from).collect(),
    })
}

/// `GET /api/v1/admin/events/{event_id}/badges`.
#[debug_handler]
async fn export_event_badges(
    State(ctx): State<AppContext>,
    StaffOrAdmin(admin): StaffOrAdmin,
    Path(event_id): Path<String>,
    ValidQuery(query): ValidQuery<BadgeRosterQuery>,
) -> Result<Response> {
    let event_pid = parse_event_pid(&event_id)?;
    if query.participation_id.is_none() && query.check_in_id.is_none() {
        if let Some(resp) =
            http_rate_limit::check_user_scope(&ctx, admin.actor.id, RateLimitScope::BadgeExport)
                .await?
        {
            return Ok(resp);
        }
    }
    let role = query
        .role
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(BadgeRoleKind::from_str)
        .transpose()?;
    let layout = query
        .layout
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(BadgeLayout::from_str)
        .transpose()?;

    let filter = BadgeExportFilter {
        role,
        checked_in: query.checked_in,
        participation_id: query.participation_id,
        check_in_id: query.check_in_id,
        include_secondary: query.include_secondary.unwrap_or(true),
        layout,
        page: query.page,
        page_size: query.page_size,
    };

    let outcome = export_badges(
        &ctx.db,
        &admin.actor,
        admin.user.token_version,
        event_pid,
        admin.session.kiosk_locked_event_id,
        &filter,
    )
    .await?;
    format::json(BadgeRosterResponse::from(outcome))
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/admin/events")
        .add(
            "/{event_id}/kiosk/config",
            get(get_config)
                .put(put_config)
                .layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/kiosk/lock",
            post(lock_session).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/kiosk/unlock",
            post(unlock_session).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/kiosk/lookup",
            get(lookup_guests).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/badges",
            get(export_event_badges).layer(axum::middleware::map_response(with_no_store)),
        )
}
