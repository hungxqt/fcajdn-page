//! Admin event check-in admission and attendance history endpoints (`API-71`, `API-72`, plan §3):
//! - `POST /api/v1/admin/events/{event_id}/check-ins`
//! - `GET /api/v1/admin/events/{event_id}/check-ins`
//! - `GET /api/v1/admin/events/{event_id}/check-in/guests`
//! - `POST /api/v1/admin/events/{event_id}/check-in/participations/{participation_id}`
//! - `GET /api/v1/admin/events/{event_id}/check-ins/progress`

use std::{sync::Arc, time::Instant};

use loco_rs::prelude::{
    debug_handler, format, get, post, AppContext, Path, Response, Result, Routes, State,
};
use serde::Deserialize;
use uuid::Uuid;
use validator::Validate;

use crate::{
    errors::AppError,
    extractors::{
        current_user::StaffOrAdmin,
        listing::lenient_u64,
        valid_json::{ValidJson, ValidQuery},
    },
    models::{
        event_check_ins::{
            AdmitReceipt, CheckInMethod, Model as CheckInModel, SyncCheckInItemInput,
            SyncOutcomeKind, CHECK_IN_DEFAULT_PAGE_SIZE,
        },
        event_participations::ParticipationType,
        event_tickets::{normalize_ticket_id, parse_ticket_qr, MAX_CHECK_IN_SYNC_BATCH},
    },
    services::{analytics::CommunityImpactCache, http_rate_limit, realtime},
    views::{
        check_ins::{
            CheckInGuestsResponse, CheckInHistoryResponse, CheckInPackResponse,
            CheckInProgressView, CheckInResponseView, SyncCheckInsResponse,
        },
        tickets::with_no_store,
    },
};

const fn default_page() -> u64 {
    1
}

const fn default_check_in_page_size() -> u64 {
    CHECK_IN_DEFAULT_PAGE_SIZE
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

fn parse_role_filter(
    raw: Option<&str>,
) -> std::result::Result<Option<ParticipationType>, AppError> {
    match raw {
        None => Ok(None),
        Some("attendee") => Ok(Some(ParticipationType::Attendee)),
        Some("speaker") => Ok(Some(ParticipationType::Speaker)),
        Some("co_speaker") => Ok(Some(ParticipationType::CoSpeaker)),
        Some(_) => Err(AppError::validation(
            "type",
            "invalid_type",
            "The type value must be attendee, speaker, or co_speaker.",
        )),
    }
}

/// Discriminated request body for `POST /api/v1/admin/events/{event_id}/check-ins` (`API-71`).
///
/// Intentionally omits `Debug` so raw `qr_payload` / `ticket_id` values cannot be formatted into logs.
#[derive(Deserialize)]
#[serde(tag = "method", rename_all = "snake_case", deny_unknown_fields)]
pub enum CheckInParams {
    Qr { qr_payload: String },
    Manual { ticket_id: String },
}

impl Validate for CheckInParams {
    fn validate(&self) -> std::result::Result<(), validator::ValidationErrors> {
        Ok(())
    }
}

impl CheckInParams {
    fn into_normalized(self) -> std::result::Result<(String, CheckInMethod), AppError> {
        match self {
            Self::Qr { qr_payload } => {
                let code = parse_ticket_qr(&qr_payload)?;
                Ok((code, CheckInMethod::Qr))
            }
            Self::Manual { ticket_id } => {
                let code = normalize_ticket_id(&ticket_id)?;
                Ok((code, CheckInMethod::Manual))
            }
        }
    }
}

/// Query parameters for `GET /api/v1/admin/events/{event_id}/check-ins` (`API-72`).
#[derive(Debug, Deserialize, Validate)]
pub struct CheckInHistoryQuery {
    #[serde(rename = "type")]
    pub role_type: Option<String>,
    pub cursor: Option<String>,
    #[serde(default = "default_page", deserialize_with = "lenient_u64")]
    #[validate(range(
        min = 1,
        max = 1_000_000,
        message = "page must be between 1 and 1000000."
    ))]
    pub page: u64,
    #[serde(
        default = "default_check_in_page_size",
        deserialize_with = "lenient_u64"
    )]
    #[validate(range(min = 1, max = 100, message = "page_size must be between 1 and 100."))]
    pub page_size: u64,
}

/// `POST /api/v1/admin/events/{event_id}/check-ins` (`API-71`).
///
/// Returns `201 Created` for a new admission and `200 OK` (`already_checked_in`) for an existing
/// attendance row, preserving the original receipt. Operational logs record only `event_id`,
/// `result`, and `duration_ms` — never ticket codes, QR payloads, credentials, or participant names.
#[debug_handler]
async fn create(
    State(ctx): State<AppContext>,
    StaffOrAdmin(admin): StaffOrAdmin,
    Path(event_id): Path<String>,
    ValidJson(params): ValidJson<CheckInParams>,
) -> Result<Response> {
    let started = Instant::now();
    let event_pid = parse_event_pid(&event_id)?;

    // Reject already-throttled invalid-credential scanners before any DB lock or credential probe.
    if let Some(resp) =
        http_rate_limit::peek_check_in_invalid_gate(&ctx, event_pid, admin.actor.id).await?
    {
        return Ok(resp);
    }

    let (ticket_code, method) = match params.into_normalized() {
        Ok(parsed) => parsed,
        Err(err) => {
            if let Some(resp) =
                http_rate_limit::record_check_in_invalid(&ctx, event_pid, admin.actor.id).await?
            {
                return Ok(resp);
            }
            return Err(err.into());
        }
    };

    // Unlocked credential & scoped authorization check (`Finding 28`): unknown ticket codes record
    // invalid attempts and return `404` / `429` without taking an `events FOR UPDATE` lock.
    let exists = CheckInModel::precheck_credential_exists_unlocked(
        &ctx.db,
        &admin.actor,
        admin.user.token_version,
        event_pid,
        &ticket_code,
    )
    .await?;
    if !exists {
        if let Some(resp) =
            http_rate_limit::record_check_in_invalid(&ctx, event_pid, admin.actor.id).await?
        {
            return Ok(resp);
        }
        return Err(AppError::TicketNotFound.into());
    }

    let receipt = CheckInModel::admit_for_view(
        &ctx.db,
        &admin.actor,
        admin.user.token_version,
        event_pid,
        &ticket_code,
        method,
    )
    .await?;

    if receipt.outcome.is_new() {
        if let Some(cache) = ctx.shared_store.get::<Arc<CommunityImpactCache>>() {
            cache.invalidate().await;
        }
        realtime::notify_check_in_recorded(&ctx, event_pid, &[receipt.participant.id]);
    }

    render_receipt(event_pid, started, &receipt)
}

fn render_receipt(event_pid: Uuid, started: Instant, receipt: &AdmitReceipt) -> Result<Response> {
    let status = if receipt.outcome.is_new() { 201 } else { 200 };
    let result_code = receipt.outcome.result_str();
    let view = CheckInResponseView::from_receipt(receipt)?;

    tracing::info!(
        event_id = %event_pid,
        result = result_code,
        duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        "admin check-in completed"
    );

    format::render().status(status).json(view)
}

#[derive(Deserialize, Validate)]
struct CheckInGuestQuery {
    q: String,
}

#[debug_handler]
async fn search_guests(
    State(ctx): State<AppContext>,
    StaffOrAdmin(admin): StaffOrAdmin,
    Path(event_id): Path<String>,
    ValidQuery(query): ValidQuery<CheckInGuestQuery>,
) -> Result<Response> {
    let event_pid = parse_event_pid(&event_id)?;
    let guests = CheckInModel::search_guests(
        &ctx.db,
        &admin.actor,
        admin.user.token_version,
        event_pid,
        &query.q,
    )
    .await?;
    format::json(CheckInGuestsResponse::from_rows(
        guests,
        admin.actor.is_admin(),
    ))
}

#[debug_handler]
async fn admit_participation(
    State(ctx): State<AppContext>,
    StaffOrAdmin(admin): StaffOrAdmin,
    Path((event_id, participation_id)): Path<(String, String)>,
) -> Result<Response> {
    let started = Instant::now();
    let event_pid = parse_event_pid(&event_id)?;
    crate::models::event_kiosk_configs::Model::ensure_manual_lookup_allowed_when_locked(
        &ctx.db,
        event_pid,
        admin.session.kiosk_locked_event_id,
    )
    .await?;
    if let Some(resp) =
        http_rate_limit::peek_check_in_invalid_gate(&ctx, event_pid, admin.actor.id).await?
    {
        return Ok(resp);
    }

    let participation_pid = match Uuid::parse_str(&participation_id) {
        Ok(pid) => pid,
        Err(_) => {
            if let Some(resp) =
                http_rate_limit::record_check_in_invalid(&ctx, event_pid, admin.actor.id).await?
            {
                return Ok(resp);
            }
            return Err(AppError::validation(
                "participation_id",
                "invalid_participation_id",
                "The participation_id value is invalid.",
            )
            .into());
        }
    };

    let exists = CheckInModel::precheck_participation_exists_unlocked(
        &ctx.db,
        &admin.actor,
        admin.user.token_version,
        event_pid,
        participation_pid,
    )
    .await?;
    if !exists {
        if let Some(resp) =
            http_rate_limit::record_check_in_invalid(&ctx, event_pid, admin.actor.id).await?
        {
            return Ok(resp);
        }
        return Err(AppError::NotFound.into());
    }

    let receipt = CheckInModel::admit_participation_for_view(
        &ctx.db,
        &admin.actor,
        admin.user.token_version,
        event_pid,
        participation_pid,
    )
    .await?;
    if receipt.outcome.is_new() {
        if let Some(cache) = ctx.shared_store.get::<Arc<CommunityImpactCache>>() {
            cache.invalidate().await;
        }
        realtime::notify_check_in_recorded(&ctx, event_pid, &[receipt.participant.id]);
    }
    render_receipt(event_pid, started, &receipt)
}

/// `GET /api/v1/admin/events/{event_id}/check-ins` (`API-72`).
#[debug_handler]
async fn index(
    State(ctx): State<AppContext>,
    StaffOrAdmin(admin): StaffOrAdmin,
    Path(event_id): Path<String>,
    ValidQuery(query): ValidQuery<CheckInHistoryQuery>,
) -> Result<Response> {
    let event_pid = parse_event_pid(&event_id)?;
    let role_filter = parse_role_filter(query.role_type.as_deref())?;
    let (rows, meta, next_cursor, summary) = CheckInModel::list_for_event_with_cursor_scoped(
        &ctx.db,
        &admin.actor,
        event_pid,
        role_filter,
        query.page,
        query.page_size,
        query.cursor.as_deref(),
    )
    .await?;
    format::json(CheckInHistoryResponse::from_cursor_and_summary(
        rows,
        meta,
        next_cursor,
        summary,
        admin.actor.is_admin(),
    ))
}

/// `GET /api/v1/admin/events/{event_id}/check-ins/progress`.
#[debug_handler]
async fn progress(
    State(ctx): State<AppContext>,
    StaffOrAdmin(admin): StaffOrAdmin,
    Path(event_id): Path<String>,
) -> Result<Response> {
    let event_pid = parse_event_pid(&event_id)?;
    let progress = CheckInModel::progress_for_event(&ctx.db, &admin.actor, event_pid).await?;
    format::json(CheckInProgressView::from(progress))
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncCheckInMethod {
    Qr,
    Manual,
}

impl From<SyncCheckInMethod> for CheckInMethod {
    fn from(m: SyncCheckInMethod) -> Self {
        match m {
            SyncCheckInMethod::Qr => Self::Qr,
            SyncCheckInMethod::Manual => Self::Manual,
        }
    }
}

/// One offline capture uploaded to `POST /api/v1/admin/events/{event_id}/check-ins/sync` (`API-135`).
/// Intentionally omits `Debug`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SyncCheckInEntryParams {
    pub ticket_id: String,
    pub method: SyncCheckInMethod,
    pub scanned_at: String,
}

/// Batch payload for `POST /api/v1/admin/events/{event_id}/check-ins/sync` (`API-135`).
/// Intentionally omits `Debug`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SyncCheckInsParams {
    pub entries: Vec<SyncCheckInEntryParams>,
}

impl Validate for SyncCheckInsParams {
    fn validate(&self) -> std::result::Result<(), validator::ValidationErrors> {
        if self.entries.is_empty() || self.entries.len() > MAX_CHECK_IN_SYNC_BATCH {
            let mut errs = validator::ValidationErrors::new();
            errs.add(
                "entries",
                validator::ValidationError::new("length")
                    .with_message("entries must contain between 1 and 500 items.".into()),
            );
            return Err(errs);
        }
        Ok(())
    }
}

/// `GET /api/v1/admin/events/{event_id}/check-in-pack` (`API-134`).
#[debug_handler]
async fn check_in_pack(
    State(ctx): State<AppContext>,
    StaffOrAdmin(admin): StaffOrAdmin,
    Path(event_id): Path<String>,
) -> Result<Response> {
    let event_pid = parse_event_pid(&event_id)?;
    let pack = CheckInModel::build_check_in_pack(
        &ctx.db,
        &admin.actor,
        admin.user.token_version,
        event_pid,
    )
    .await?;
    tracing::info!(
        event_id = %event_pid,
        entry_count = pack.entries.len(),
        "offline check-in pack downloaded"
    );
    format::json(CheckInPackResponse::from(pack))
}

/// `POST /api/v1/admin/events/{event_id}/check-ins/sync` (`API-135`).
#[debug_handler]
async fn sync_batch(
    State(ctx): State<AppContext>,
    StaffOrAdmin(admin): StaffOrAdmin,
    Path(event_id): Path<String>,
    ValidJson(params): ValidJson<SyncCheckInsParams>,
) -> Result<Response> {
    let started = Instant::now();
    let event_pid = parse_event_pid(&event_id)?;
    let entries: Vec<SyncCheckInItemInput> = params
        .entries
        .into_iter()
        .map(|item| SyncCheckInItemInput {
            ticket_id: item.ticket_id,
            method: item.method.into(),
            scanned_at: item.scanned_at,
        })
        .collect();
    let outcome = CheckInModel::sync_batch(
        &ctx.db,
        &admin.actor,
        admin.user.token_version,
        event_pid,
        entries,
    )
    .await?;
    if outcome.checked_in_count > 0 {
        if let Some(cache) = ctx.shared_store.get::<Arc<CommunityImpactCache>>() {
            cache.invalidate().await;
        }
        let mut user_ids: Vec<i64> = outcome
            .results
            .iter()
            .filter(|r| r.outcome == SyncOutcomeKind::CheckedIn)
            .filter_map(|r| r.receipt.as_ref().map(|rec| rec.participant.id))
            .collect();
        user_ids.sort_unstable();
        user_ids.dedup();
        realtime::notify_check_in_recorded(&ctx, event_pid, &user_ids);
    }
    for receipt in outcome.results.iter().filter_map(|r| r.receipt.as_ref()) {
        crate::services::contributions::realtime::publish_changes(
            &ctx,
            &receipt.contribution_changes,
        );
    }
    tracing::info!(
        event_id = %event_pid,
        checked_in_count = outcome.checked_in_count,
        already_checked_in_count = outcome.already_checked_in_count,
        conflict_count = outcome.conflict_count,
        duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        "offline check-ins synced"
    );
    format::json(SyncCheckInsResponse::from_outcome(outcome)?)
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/admin/events")
        .add(
            "/{event_id}/check-ins",
            post(create)
                .get(index)
                .layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/check-in/guests",
            get(search_guests).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/check-in/participations/{participation_id}",
            post(admit_participation).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/check-in-pack",
            get(check_in_pack).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/check-ins/progress",
            get(progress).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/check-ins/sync",
            post(sync_batch).layer(axum::middleware::map_response(with_no_store)),
        )
}
