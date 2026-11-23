//! Admin event check-in admission and attendance history endpoints (`API-71`, `API-72`, plan §3):
//! - `POST /api/v1/admin/events/{event_id}/check-ins`
//! - `GET /api/v1/admin/events/{event_id}/check-ins`

use std::time::Instant;

use loco_rs::prelude::{
    debug_handler, format, post, AppContext, Path, Response, Result, Routes, State,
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
        event_check_ins::{CheckInMethod, Model as CheckInModel, CHECK_IN_DEFAULT_PAGE_SIZE},
        event_participations::ParticipationType,
        event_tickets::{normalize_ticket_id, parse_ticket_qr},
    },
    views::{
        check_ins::{CheckInHistoryResponse, CheckInResponseView},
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
            "Giá trị event_id không hợp lệ.",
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
        Some(_) => Err(AppError::validation(
            "type",
            "invalid_type",
            "Giá trị type chỉ chấp nhận attendee hoặc speaker.",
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
    let (ticket_code, method) = params.into_normalized()?;

    let receipt = CheckInModel::admit_for_view(
        &ctx.db,
        &admin.actor,
        admin.user.token_version,
        event_pid,
        &ticket_code,
        method,
    )
    .await?;

    let status = if receipt.outcome.is_new() { 201 } else { 200 };
    let result_code = receipt.outcome.result_str();
    let view = CheckInResponseView::from_receipt(&receipt)?;

    tracing::info!(
        event_id = %event_pid,
        result = result_code,
        duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        "admin check-in completed"
    );

    format::render().status(status).json(view)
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
    )?)
}

pub fn routes() -> Routes {
    Routes::new().prefix("/api/v1/admin/events").add(
        "/{event_id}/check-ins",
        post(create)
            .get(index)
            .layer(axum::middleware::map_response(with_no_store)),
    )
}
