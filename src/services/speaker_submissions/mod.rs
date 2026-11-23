//! Speaker proposal submission, author self-management, and admin review workflows
//! (design 6.6, 6.11.3, 8.8, 8.9, 9.7).
//!
//! Lock order:
//! `events FOR UPDATE` -> `event_participations FOR UPDATE` -> `speaker_submissions FOR UPDATE`
//! -> `speaker_submission_fallbacks FOR UPDATE` -> `attendee_applications` -> `users FOR SHARE`.
//! The v1.7 attendee fallback (design 2.6.1, 9.13.2) lives in `speaker_submission_fallbacks`: it
//! never consumes capacity and only becomes an attendee row when the speaker submission is
//! rejected (API-41, D4).
//! Self-review prevention: An admin who submitted a proposal cannot approve, reject, revoke, or
//! request changes on it.

use uuid::Uuid;

use crate::errors::AppError;

mod admin_review;
mod fallback;
mod proposals;
mod queries;

pub use admin_review::{
    admin_approve, admin_reject, admin_request_changes, admin_revoke,
    admin_update_schedule_and_sharing, AdminScheduleAndSharingPatch,
};
pub use fallback::{
    build_fallback_view, load_fallback_answers_map, load_fallback_view_data, FallbackSnapshot,
};
pub use proposals::{
    edit_pending_proposal, resubmit_proposal, submit_proposal, update_owner_resources,
    update_owner_slide_sharing, withdraw_proposal, NewProposalInput, SpeakerResourcesPatch,
    UpdateProposalInput,
};
pub use queries::{
    admin_get, admin_list, get_mine, list_mine, load_active_file, load_active_files_map,
    AdminSubmissionsFilter, MySubmissionsFilter, MySubmissionsSort,
};

pub(super) fn parse_pid(raw: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(raw).map_err(|_| AppError::NotFound)
}
