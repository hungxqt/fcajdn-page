//! Protected owner ticket endpoint (`API-70`, plan §3):
//! `GET /api/v1/me/participations/{participation_id}/ticket`.

use loco_rs::prelude::{
    debug_handler, format, get, AppContext, Path, Response, Result, Routes, State,
};
use uuid::Uuid;

use crate::{
    errors::AppError,
    extractors::current_user::CurrentUser,
    models::event_tickets::Model as TicketModel,
    views::tickets::{with_no_store, TicketView},
};

/// `GET /api/v1/me/participations/{participation_id}/ticket` (`API-70`).
///
/// Returns `404 not_found` for malformed, nonexistent, or another user's participation
/// (even for admin callers), `409 ticket_not_issued` for the caller's own non-admissible
/// participation when no ticket has been issued yet, and lazily backfills a durable ticket
/// if an approved (`attendee/registered` or `speaker/approved`) participation lacks one.
#[debug_handler]
async fn show(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(participation_id): Path<String>,
) -> Result<Response> {
    let pid = Uuid::parse_str(&participation_id).map_err(|_| AppError::NotFound)?;
    let bundle = TicketModel::find_own_ticket_bundle(&ctx.db, pid, current.actor.id).await?;
    let view = TicketView::from_bundle(&bundle, &current.user)?;
    format::json(view)
}

pub fn routes() -> Routes {
    Routes::new().prefix("/api/v1/me/participations").add(
        "/{participation_id}/ticket",
        get(show).layer(axum::middleware::map_response(with_no_store)),
    )
}
