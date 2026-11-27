//! Speaker proposal submission, author self-management, and admin review workflows
//! (design 6.6, 6.11.3, 8.8, 8.9, 9.7).
//!
//! Lock order:
//! `events FOR UPDATE` -> `event_participations FOR UPDATE` -> `speaker_submissions FOR UPDATE`
//! -> `attendee_applications` -> `users FOR SHARE`.
//! Self-review prevention: An admin who submitted a proposal cannot approve, reject, revoke, or
//! request changes on it.

use uuid::Uuid;

use crate::errors::AppError;

mod admin_review;
pub mod co_speakers;
mod proposals;
mod queries;

pub use admin_review::{
    admin_approve, admin_approve_with_confirmation, admin_reject, admin_reject_with_request_id,
    admin_request_changes, admin_revoke, admin_revoke_with_request_id, admin_update_private_notes,
    admin_update_schedule_and_sharing, AdminScheduleAndSharingPatch,
};
pub(crate) use proposals::submit_proposal_with_attendee_answers;
pub use proposals::{
    edit_pending_proposal, resubmit_proposal, submit_proposal, update_owner_resources,
    update_owner_slide_sharing, withdraw_proposal, NewProposalInput, SpeakerResourcesPatch,
    UpdateProposalInput,
};
pub use queries::{
    admin_get, admin_list, compute_speaker_review_hints, get_mine, list_mine, load_active_file,
    load_active_files_map, load_submission_detail_extras, load_submission_summary_extras,
    AdminSubmissionsFilter, MySubmissionsFilter, MySubmissionsSort, SubmissionDetailExtras,
    SubmissionSummaryExtras,
};

pub(super) fn parse_pid(raw: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(raw).map_err(|_| AppError::NotFound)
}
