//! Attendee participation service (design 6.11, 8.6.6, 8.7, 8.12, 9.5, 9.10).
//!
//! Global lock order (5.6, 6.11.8):
//! `events FOR UPDATE` -> `event_participations FOR UPDATE` -> `attendee_applications FOR UPDATE`
//! -> `users FOR SHARE` (sorted ascending by `id`) -> outbox insert (leaf; hooked in R4).
//!
//! Only `approve_in_tx` transitions `pending -> registered` and increments `events.registered_count`.
//! Historical `rejected`/`cancelled` rows are never reactivated; re-applying inserts new rows.

use chrono::{DateTime, FixedOffset, Utc};
use sea_orm::DatabaseTransaction;

use crate::{
    errors::AppError,
    models::event_participations::{self, RegistrationStatus},
};

mod apply;
mod cancel;
mod queries;
mod review;
mod validation;

pub(crate) use apply::check_attendee_conflicts;
pub use apply::{
    apply, apply_in_tx, apply_in_tx_with_outbox, apply_with_answers,
    apply_with_answers_in_tx_with_outbox,
};
pub(crate) use cancel::deactivate_attendee_participation_in_tx;
pub use cancel::{cancel, cancel_in_tx, cancel_in_tx_full, cancel_with_application};
pub use queries::{
    admin_get_application, admin_list_applications, audit_extras, can_reject_application,
    compute_approve_block_reason, compute_review_hints, get_mine, get_mine_with_application,
    list_attendees, list_attendees_v14, list_attendees_v14_with_event, list_mine,
    list_mine_with_applications, parse_time_filter,
    AdminApplicationRow, AdminQueueFilter, AdminQueueSort, ApproveBlockReason,
    AttendeeApplicationRow, AttendeeFilter, AttendeeRow, AttendeeSummary, MyApplicationRow,
    MyRegistrationFilter, MySort, TimeFilter,
};
pub(crate) use queries::{apply_event_time_filter, source_submission_pids};
pub(crate) use review::lock_application_for_review;
pub use review::{
    approve, approve_in_tx, approve_in_tx_with_outbox, approve_v110,
    approve_with_priority_in_tx_with_outbox, batch_review, batch_review_in_tx,
    batch_review_in_tx_with_outbox, reject, reject_in_tx, reject_in_tx_full,
    reject_in_tx_with_outbox, AttendeeReviewOutcome, BatchDecision, BatchReviewItemOutcome,
    BatchReviewOutcome,
};
pub(crate) use validation::{
    normalize_reason, normalize_reason_for_field, normalize_required_review_note, not_open_reason,
    parse_optional_event_id, sorted_unique_pair,
};

pub(crate) async fn guarded_transition_attendee(
    tx: &DatabaseTransaction,
    participation_id: i64,
    from_status: RegistrationStatus,
    to_status: RegistrationStatus,
    cancelled_at: Option<DateTime<Utc>>,
    now: DateTime<FixedOffset>,
) -> Result<event_participations::Model, AppError> {
    event_participations::Model::guarded_transition_attendee(
        tx,
        participation_id,
        from_status,
        to_status,
        cancelled_at,
        now,
    )
    .await
}
