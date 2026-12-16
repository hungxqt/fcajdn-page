//! Attendee participation service (design 6.11, 8.6.6, 8.7, 8.12, 9.5, 9.10).
//!
//! Global lock order (5.6, 6.11.8):
//! `events FOR UPDATE` -> `event_participations FOR UPDATE` -> `attendee_applications FOR UPDATE`
//! -> `users FOR SHARE` (sorted ascending by `id`) -> outbox insert (leaf; hooked in R4).
//!
//! Only `approve_in_tx` transitions `pending -> registered` and increments `events.registered_count`.
//! Historical `rejected`/`cancelled` rows are never reactivated; re-applying inserts new rows.

mod admin_actions;
mod apply;
mod cancel;
mod finalize;
mod queries;
mod review;
mod validation;

pub use admin_actions::{
    lift_participation_restriction, manual_add, revoke, revoke_with_expected_status_and_request_id,
    revoke_with_request_id, LiftRestrictionOutcome,
};
pub use apply::{
    apply, apply_in_tx, apply_in_tx_with_outbox, apply_with_answers,
    apply_with_answers_and_attribution, apply_with_answers_and_attribution_in_tx_with_outbox,
    apply_with_answers_in_tx_with_outbox,
};
pub(crate) use cancel::deactivate_attendee_participation_in_tx;
pub use cancel::{cancel, cancel_in_tx, cancel_with_application, cancel_with_reason};
pub use finalize::{finalize, preview as finalize_preview, FinalizePreview, FinalizeResult};
pub(crate) use queries::apply_event_time_filter;
pub(crate) use queries::load_active_restriction_rows;
pub use queries::{
    admin_get_application, admin_list_applications, admin_review_row, can_reject_application,
    compute_approve_block_reason, compute_review_hints, export_registrations_csv, get_mine,
    get_mine_with_application, list_attendees, list_attendees_v14, list_attendees_v14_with_event,
    list_mine, list_mine_with_applications, parse_time_filter, ActiveRestrictionRow,
    AdminApplicationRow, AdminQueueFilter, AdminQueueSort, ApproveBlockReason,
    AttendeeApplicationRow, AttendeeFilter, AttendeeRow, AttendeeSummary, ModerationBlockReason,
    MyApplicationRow, MyRegistrationFilter, MySort, TimeFilter,
};
pub use review::{
    approve, approve_confirmed, approve_confirmed_in_tx_with_outbox, approve_in_tx,
    approve_in_tx_with_outbox, batch_review, batch_review_in_tx, batch_review_in_tx_with_outbox,
    batch_review_in_tx_with_outbox_and_request_id, batch_review_with_request_id, reject,
    reject_in_tx, reject_in_tx_with_outbox, reject_in_tx_with_outbox_and_request_id,
    reject_with_expected_status_and_request_id, reject_with_request_id, AttendeeReviewOutcome,
    BatchDecision, BatchReviewItemOutcome, BatchReviewOutcome,
};
pub(crate) use validation::{normalize_reason_for_field, sorted_unique_pair};
