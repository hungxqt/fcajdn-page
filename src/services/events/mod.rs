//! Event write and read services (design 2.4, 5.6, 7.10, 8.6, 9.4).
//!
//! Lock order: event `FOR UPDATE`, then `users` `FOR SHARE` ascending by id (actor and optional speaker).
//! Create locks `actor` (and optional `speaker`) in `users FOR SHARE` ascending by id. Every service checks its policy itself, on values
//! read from the locked rows, before it looks at the event's state (404/403 come before 409/400).
//!
//! Publish writes the `event.published` outbox row in the same transaction (design 10.4.4) and
//! enqueues the dispatch job after the commit.

use uuid::Uuid;

use crate::errors::AppError;

pub use crate::models::events::{
    CloneEventInput, EventDateMode, EventFilter, EventSort, EventStatusSelection, ListScope,
    RawEventFilter,
};

mod lifecycle;
mod queries;
mod validation;

pub use lifecycle::{
    adjust_capacity, admin_increase_capacity, apply_capacity_adjustment_in_tx, cancel, clone_event,
    create, delete, get_intake_questions, publish, publish_in_tx, put_intake_questions, update,
    update_recap, EventRecapPatch, Guarded,
};
pub use queries::{
    build_capacity_breakdown, compute_admin_event_counts, export_calendar_ics,
    get_capacity_breakdown, get_for_viewer, list_admin, list_admin_with_pending_counts,
    list_public, load_admin_event_counts, pending_application_count_for_admin, public_program,
    waitlist_figures_for_admin, AdminEventCounts, AdminEventRow, EventCapacityBreakdown,
    EventWithContext, PublicProgramRow, PublicProgramSharedSlide, RECENT_CAPACITY_AUDITS_LIMIT,
};
pub use validation::{EventPatch, LocationInput, NewEvent};

pub(super) fn parse_pid(raw: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(raw).map_err(|_| AppError::NotFound)
}
