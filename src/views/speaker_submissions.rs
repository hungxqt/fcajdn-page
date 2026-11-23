//! Speaker submission views (design 8.8, 8.9).
//! All timestamps are RFC 3339 UTC. All IDs are UUIDs.
//! Private fields are strictly scoped by view type.

use std::collections::BTreeMap;

use chrono::Utc;
use serde::Serialize;
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    errors::AppError,
    models::{
        _entities::{
            event_participations, events, speaker_submission_files, speaker_submissions, users,
        },
        event_participations as participation_model,
        events::EventStatus,
        speaker_profiles,
        speaker_submission_fallbacks::{IntentStatus, Model as FallbackModel},
    },
    services::speaker_submissions::FallbackSnapshot,
    views::common::rfc3339,
};

/// Presentation file metadata returned inside submission views and upload completion (design 8.8.1).
#[derive(Debug, Clone, Serialize, TS)]
pub struct SubmissionFileView {
    pub id: Uuid,
    #[ts(type = "'pending' | 'active' | 'superseded' | 'rejected' | 'expired' | 'deleted'")]
    pub status: String,
    pub original_filename: String,
    pub file_kind: String,
    pub content_type: String,
    #[ts(type = "number | null")]
    pub size_bytes: Option<i64>,
    pub completed_at: Option<String>,
}

impl SubmissionFileView {
    #[must_use]
    pub fn new(file: &speaker_submission_files::Model) -> Self {
        Self {
            id: file.pid,
            status: file.status.clone(),
            original_filename: file.original_filename.clone(),
            file_kind: file.file_kind.clone(),
            content_type: file.content_type.clone(),
            size_bytes: file.size_bytes,
            completed_at: file.completed_at.map(rfc3339),
        }
    }
}

/// Presigned PUT upload target metadata (API-26).
#[derive(Debug, Serialize, TS)]
pub struct UploadTargetView {
    pub method: String,
    pub url: String,
    #[ts(type = "Record<string, string>")]
    pub headers: BTreeMap<String, String>,
    pub expires_at: String,
}

/// Presigned upload initiation response (API-26, 201 Created).
#[derive(Debug, Serialize, TS)]
pub struct InitUploadView {
    pub file: SubmissionFileView,
    pub upload: UploadTargetView,
}

/// Presigned download URL response (API-29, API-42).
#[derive(Debug, Serialize, TS)]
pub struct DownloadUrlView {
    pub url: String,
    pub download_url: String,
    pub expires_at: String,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct SubmissionEventView {
    pub id: Uuid,
    pub title: String,
    #[ts(type = "'draft' | 'published' | 'cancelled' | 'completed'")]
    pub status: String,
    pub starts_at: String,
    pub ends_at: String,
    pub timezone: String,
}

impl SubmissionEventView {
    #[must_use]
    pub fn new(event: &events::Model) -> Self {
        Self {
            id: event.pid,
            title: event.title.clone(),
            status: event.status.clone(),
            starts_at: rfc3339(event.starts_at),
            ends_at: rfc3339(event.ends_at),
            timezone: event.timezone.clone(),
        }
    }
}

/// Compute `effective_status` for a speaker submission row, failing on corrupt DB statuses.
///
/// # Errors
/// `AppError::Internal` if `event.status` or `part.status` holds an unrecognized enum variant.
pub fn compute_speaker_effective_status(
    part: &event_participations::Model,
    event: &events::Model,
) -> Result<String, AppError> {
    let event_status = event.status_enum()?;
    let part_status: participation_model::SpeakerParticipationStatus = part.status.parse()?;
    Ok(participation_model::effective_status_for_participation(
        "speaker",
        part_status.as_str(),
        event_status,
    )
    .to_string())
}

fn speaker_effective_status_or_warn(
    part: &event_participations::Model,
    event: &events::Model,
) -> String {
    match compute_speaker_effective_status(part, event) {
        Ok(status) => status,
        Err(err) => {
            tracing::warn!(
                event_pid = %event.pid,
                raw_event_status = %event.status,
                raw_participation_status = %part.status,
                error = %err,
                "unrecognized status while rendering speaker submission view"
            );
            participation_model::effective_status_for_participation(
                "speaker",
                &part.status,
                EventStatus::Draft,
            )
            .to_string()
        }
    }
}

/// Attendee fallback block of a speaker submission (design 8.8.1, D6). Always present; a
/// submission without a fallback row is `requested: false` with everything else `null`.
/// `reason` is private: only the owner and Admin views carry this struct.
#[derive(Debug, Clone, Serialize, TS)]
pub struct AttendeeFallbackView {
    pub requested: bool,
    pub reason: Option<String>,
    #[ts(
        type = "'requested' | 'cancelled' | 'superseded_approved' | 'activated' | 'unavailable' | null"
    )]
    pub intent_status: Option<String>,
    pub effective_status: Option<String>,
    pub outcome_reason: Option<String>,
    pub requested_at: Option<String>,
    pub resolved_at: Option<String>,
    pub activated_registration_id: Option<Uuid>,
    #[ts(type = "'waitlisted' | 'pending' | 'registered' | 'rejected' | 'cancelled' | null")]
    pub activated_participation_status: Option<String>,
    pub answers: Vec<crate::views::intake_questions::ApplicationAnswerView>,
}

impl AttendeeFallbackView {
    /// The block of a submission that never opted in.
    #[must_use]
    pub fn none() -> Self {
        Self {
            requested: false,
            reason: None,
            intent_status: None,
            effective_status: None,
            outcome_reason: None,
            requested_at: None,
            resolved_at: None,
            activated_registration_id: None,
            activated_participation_status: None,
            answers: Vec::new(),
        }
    }

    /// Derive the block: a still `requested` intent on a `cancelled`/`completed`/started event is
    /// shown as `unavailable` with the matching `outcome_reason`, otherwise the stored values.
    #[must_use]
    pub fn build(
        fallback: Option<&FallbackModel>,
        activated: Option<&event_participations::Model>,
        event: &events::Model,
    ) -> Self {
        let Some(fb) = fallback else {
            return Self::none();
        };
        let still_requested = fb.intent_status == IntentStatus::Requested.as_str();
        let derived_reason = if still_requested {
            match event.status.as_str() {
                "cancelled" => Some("event_cancelled"),
                "completed" => Some("event_completed"),
                _ if Utc::now() >= event.starts_at => Some("event_started"),
                _ => None,
            }
        } else {
            None
        };
        let (effective_status, outcome_reason) = match derived_reason {
            Some(reason) => (
                IntentStatus::Unavailable.as_str().to_string(),
                Some(reason.to_string()),
            ),
            None => (fb.intent_status.clone(), fb.outcome_reason.clone()),
        };
        Self {
            requested: still_requested,
            reason: Some(fb.attendee_reason.clone()),
            intent_status: Some(fb.intent_status.clone()),
            effective_status: Some(effective_status),
            outcome_reason,
            requested_at: Some(rfc3339(fb.requested_at)),
            resolved_at: fb.resolved_at.map(rfc3339),
            activated_registration_id: activated.map(|p| p.pid),
            activated_participation_status: activated.map(|p| p.status.clone()),
            answers: Vec::new(),
        }
    }

    /// Build from the snapshot a service call returned.
    #[must_use]
    pub fn from_snapshot(snapshot: &FallbackSnapshot, event: &events::Model) -> Self {
        Self::build(
            snapshot.fallback.as_ref(),
            snapshot.activated_participation.as_ref(),
            event,
        )
    }

    /// Attach pre-loaded fallback intake answers (`Finding 29`).
    #[must_use]
    pub fn with_answers(
        mut self,
        answers: Vec<crate::views::intake_questions::ApplicationAnswerView>,
    ) -> Self {
        self.answers = answers;
        self
    }
}

/// Admin queue summary of the fallback block (API-38, design 8.9): no `reason`.
#[derive(Debug, Clone, Serialize, TS)]
pub struct AttendeeFallbackSummaryView {
    pub requested: bool,
    #[ts(
        type = "'requested' | 'cancelled' | 'superseded_approved' | 'activated' | 'unavailable' | null"
    )]
    pub intent_status: Option<String>,
    pub effective_status: Option<String>,
    pub outcome_reason: Option<String>,
    pub activated_registration_id: Option<Uuid>,
}

impl From<&AttendeeFallbackView> for AttendeeFallbackSummaryView {
    fn from(full: &AttendeeFallbackView) -> Self {
        Self {
            requested: full.requested,
            intent_status: full.intent_status.clone(),
            effective_status: full.effective_status.clone(),
            outcome_reason: full.outcome_reason.clone(),
            activated_registration_id: full.activated_registration_id,
        }
    }
}

/// View of a speaker proposal for its author (API-21 to API-25, API-74).
#[derive(Debug, Serialize, TS)]
pub struct SpeakerSubmissionView {
    pub id: Uuid,
    pub participation_id: Uuid,
    pub event: SubmissionEventView,
    pub topic_title: String,
    pub topic_description: Option<String>,
    pub speaker_bio: Option<String>,
    pub tags: Vec<String>,
    pub estimated_duration_minutes: Option<i32>,
    pub notes_to_admin: Option<String>,
    #[ts(
        type = "'pending' | 'revision_requested' | 'approved' | 'rejected' | 'withdrawn' | 'revoked'"
    )]
    pub status: String,
    pub effective_status: String,
    pub review_note: Option<String>,
    pub attendee_fallback: AttendeeFallbackView,
    pub can_edit: bool,
    pub can_manage_files: bool,
    pub file: Option<SubmissionFileView>,
    pub session_starts_at: Option<String>,
    pub session_ends_at: Option<String>,
    pub session_room: Option<String>,
    pub display_order: i32,
    pub speaker_share_slides: bool,
    pub admin_share_slides_approved: bool,
    pub slides_shared_publicly: bool,
    pub recording_url: Option<String>,
    pub repo_url: Option<String>,
    pub resources_locked_by_admin: bool,
    pub submitted_at: String,
    pub reviewed_at: Option<String>,
    pub updated_at: String,
}

impl SpeakerSubmissionView {
    #[must_use]
    pub fn new(
        sub: &speaker_submissions::Model,
        part: &event_participations::Model,
        event: &events::Model,
    ) -> Self {
        let now = Utc::now();
        let deadline = event
            .speaker_application_closes_at
            .unwrap_or(event.starts_at)
            .to_utc();
        let window_open =
            event.status == "published" && event.speaker_applications_enabled && now < deadline;
        let can_edit = match part.status.as_str() {
            "pending" => window_open,
            "revision_requested" => event.status == "published" && now < event.starts_at.to_utc(),
            _ => false,
        };

        let materials_deadline = event
            .speaker_materials_closes_at
            .unwrap_or(event.starts_at)
            .to_utc();
        let can_manage_files = matches!(
            part.status.as_str(),
            "pending" | "revision_requested" | "approved"
        ) && event.status == "published"
            && now < materials_deadline;

        let effective_status = speaker_effective_status_or_warn(part, event);

        Self {
            id: sub.pid,
            participation_id: part.pid,
            event: SubmissionEventView::new(event),
            topic_title: sub.topic_title.clone(),
            topic_description: sub.topic_description.clone(),
            speaker_bio: sub.speaker_bio.clone(),
            tags: sub.tags.clone(),
            estimated_duration_minutes: sub.estimated_duration_minutes,
            notes_to_admin: sub.notes_to_admin.clone(),
            status: part.status.clone(),
            effective_status,
            review_note: sub.review_note.clone(),
            attendee_fallback: AttendeeFallbackView::none(),
            can_edit,
            can_manage_files,
            file: None,
            session_starts_at: sub.session_starts_at.map(rfc3339),
            session_ends_at: sub.session_ends_at.map(rfc3339),
            session_room: sub.session_room.clone(),
            display_order: sub.display_order,
            speaker_share_slides: sub.speaker_share_slides,
            admin_share_slides_approved: sub.admin_share_slides_approved,
            slides_shared_publicly: false,
            recording_url: sub.recording_url.clone(),
            repo_url: sub.repo_url.clone(),
            resources_locked_by_admin: sub.resources_locked_by_admin,
            submitted_at: rfc3339(sub.submitted_at),
            reviewed_at: sub.reviewed_at.map(rfc3339),
            updated_at: rfc3339(sub.updated_at),
        }
    }

    #[must_use]
    pub fn with_file(mut self, file: Option<&speaker_submission_files::Model>) -> Self {
        self.file = file.map(SubmissionFileView::new);
        self.slides_shared_publicly = self.status == "approved"
            && self.file.as_ref().is_some_and(|f| f.status == "active")
            && self.speaker_share_slides
            && self.admin_share_slides_approved;
        self
    }

    #[must_use]
    pub fn with_fallback(mut self, fallback: AttendeeFallbackView) -> Self {
        self.attendee_fallback = fallback;
        self
    }
}

fn non_empty_trimmed(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct ApplicantView {
    pub id: Uuid,
    pub name: String,
    pub email: String,
    pub headline: Option<String>,
    pub bio: Option<String>,
    pub github_url: Option<String>,
    pub linkedin_url: Option<String>,
    pub website_url: Option<String>,
}

impl ApplicantView {
    #[must_use]
    pub fn new(user: &users::Model, profile: Option<&speaker_profiles::Model>) -> Self {
        Self {
            id: user.pid,
            name: user.name.clone(),
            email: user.email.clone(),
            headline: non_empty_trimmed(user.headline.as_deref())
                .or_else(|| profile.and_then(|p| non_empty_trimmed(Some(&p.headline)))),
            bio: non_empty_trimmed(user.default_speaker_bio.as_deref())
                .or_else(|| profile.and_then(|p| non_empty_trimmed(Some(&p.bio)))),
            github_url: user.github_url.clone(),
            linkedin_url: user.linkedin_url.clone(),
            website_url: user.website_url.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct ReviewerView {
    pub id: Uuid,
    pub name: String,
}

/// Detailed admin view of a speaker submission (API-39, API-40, API-41, API-73).
#[derive(Debug, Serialize, TS)]
pub struct AdminSpeakerSubmissionView {
    pub id: Uuid,
    pub event: SubmissionEventView,
    pub applicant: ApplicantView,
    pub topic_title: String,
    pub topic_description: Option<String>,
    pub speaker_bio: Option<String>,
    pub tags: Vec<String>,
    pub estimated_duration_minutes: Option<i32>,
    pub notes_to_admin: Option<String>,
    #[ts(
        type = "'pending' | 'revision_requested' | 'approved' | 'rejected' | 'withdrawn' | 'revoked'"
    )]
    pub status: String,
    pub effective_status: String,
    pub reviewed_by: Option<ReviewerView>,
    pub reviewed_at: Option<String>,
    pub review_note: Option<String>,
    pub attendee_fallback: AttendeeFallbackView,
    pub file: Option<SubmissionFileView>,
    pub session_starts_at: Option<String>,
    pub session_ends_at: Option<String>,
    pub session_room: Option<String>,
    pub display_order: i32,
    pub speaker_share_slides: bool,
    pub admin_share_slides_approved: bool,
    pub slides_shared_publicly: bool,
    pub recording_url: Option<String>,
    pub repo_url: Option<String>,
    pub resources_locked_by_admin: bool,
    pub submitted_at: String,
    pub updated_at: String,
}

impl AdminSpeakerSubmissionView {
    #[must_use]
    pub fn new(
        sub: &speaker_submissions::Model,
        part: &event_participations::Model,
        event: &events::Model,
        applicant: &users::Model,
        applicant_profile: Option<&speaker_profiles::Model>,
        reviewer: Option<&users::Model>,
    ) -> Self {
        let effective_status = speaker_effective_status_or_warn(part, event);

        Self {
            id: sub.pid,
            event: SubmissionEventView::new(event),
            applicant: ApplicantView::new(applicant, applicant_profile),
            topic_title: sub.topic_title.clone(),
            topic_description: sub.topic_description.clone(),
            speaker_bio: sub.speaker_bio.clone(),
            tags: sub.tags.clone(),
            estimated_duration_minutes: sub.estimated_duration_minutes,
            notes_to_admin: sub.notes_to_admin.clone(),
            status: part.status.clone(),
            effective_status,
            reviewed_by: reviewer.map(|r| ReviewerView {
                id: r.pid,
                name: r.name.clone(),
            }),
            reviewed_at: sub.reviewed_at.map(rfc3339),
            review_note: sub.review_note.clone(),
            attendee_fallback: AttendeeFallbackView::none(),
            file: None,
            session_starts_at: sub.session_starts_at.map(rfc3339),
            session_ends_at: sub.session_ends_at.map(rfc3339),
            session_room: sub.session_room.clone(),
            display_order: sub.display_order,
            speaker_share_slides: sub.speaker_share_slides,
            admin_share_slides_approved: sub.admin_share_slides_approved,
            slides_shared_publicly: false,
            recording_url: sub.recording_url.clone(),
            repo_url: sub.repo_url.clone(),
            resources_locked_by_admin: sub.resources_locked_by_admin,
            submitted_at: rfc3339(sub.submitted_at),
            updated_at: rfc3339(sub.updated_at),
        }
    }

    #[must_use]
    pub fn with_file(mut self, file: Option<&speaker_submission_files::Model>) -> Self {
        self.file = file.map(SubmissionFileView::new);
        self.slides_shared_publicly = self.status == "approved"
            && self.file.as_ref().is_some_and(|f| f.status == "active")
            && self.speaker_share_slides
            && self.admin_share_slides_approved;
        self
    }

    #[must_use]
    pub fn with_fallback(mut self, fallback: AttendeeFallbackView) -> Self {
        self.attendee_fallback = fallback;
        self
    }
}

/// Summary admin view of a speaker submission in queue (API-38).
#[derive(Debug, Serialize, TS)]
pub struct AdminSpeakerSubmissionSummaryView {
    pub id: Uuid,
    pub event: SubmissionEventView,
    pub applicant: ApplicantView,
    pub topic_title: String,
    pub tags: Vec<String>,
    #[ts(
        type = "'pending' | 'revision_requested' | 'approved' | 'rejected' | 'withdrawn' | 'revoked'"
    )]
    pub status: String,
    pub effective_status: String,
    pub has_file: bool,
    pub session_starts_at: Option<String>,
    pub session_ends_at: Option<String>,
    pub session_room: Option<String>,
    pub slides_shared_publicly: bool,
    pub has_resources: bool,
    pub attendee_fallback: AttendeeFallbackSummaryView,
    pub submitted_at: String,
    pub reviewed_at: Option<String>,
    #[serde(skip)]
    both_share_flags: bool,
}

impl AdminSpeakerSubmissionSummaryView {
    #[must_use]
    pub fn new(
        sub: &speaker_submissions::Model,
        part: &event_participations::Model,
        event: &events::Model,
        applicant: &users::Model,
        applicant_profile: Option<&speaker_profiles::Model>,
    ) -> Self {
        let effective_status = speaker_effective_status_or_warn(part, event);

        Self {
            id: sub.pid,
            event: SubmissionEventView::new(event),
            applicant: ApplicantView::new(applicant, applicant_profile),
            topic_title: sub.topic_title.clone(),
            tags: sub.tags.clone(),
            status: part.status.clone(),
            effective_status,
            has_file: false,
            session_starts_at: sub.session_starts_at.map(rfc3339),
            session_ends_at: sub.session_ends_at.map(rfc3339),
            session_room: sub.session_room.clone(),
            slides_shared_publicly: false,
            has_resources: sub.recording_url.is_some() || sub.repo_url.is_some(),
            attendee_fallback: AttendeeFallbackSummaryView::from(&AttendeeFallbackView::none()),
            submitted_at: rfc3339(sub.submitted_at),
            reviewed_at: sub.reviewed_at.map(rfc3339),
            both_share_flags: sub.speaker_share_slides && sub.admin_share_slides_approved,
        }
    }

    #[must_use]
    pub fn with_has_file(mut self, has_file: bool) -> Self {
        self.has_file = has_file;
        self.slides_shared_publicly =
            self.status == "approved" && has_file && self.both_share_flags;
        self
    }

    #[must_use]
    pub fn with_fallback(mut self, fallback: &AttendeeFallbackView) -> Self {
        self.attendee_fallback = AttendeeFallbackSummaryView::from(fallback);
        self
    }
}

/// Public speaker view in event program (API-16).
/// Strips email, notes_to_admin, review_note, file downloads.
#[derive(Debug, Serialize, TS)]
pub struct PublicProgramSpeakerView {
    pub id: Uuid,
    pub name: String,
    pub headline: Option<String>,
    pub bio: Option<String>,
    pub avatar_url: Option<String>,
    pub github_url: Option<String>,
    pub linkedin_url: Option<String>,
    pub website_url: Option<String>,
    pub has_portfolio: bool,
}

/// Shared slide metadata exposed on `API-16` once unlocked (`now >= event.starts_at` and two-party
/// opt-in on an active file). Never exposes `object_key` or presigned URLs.
#[derive(Debug, Clone, Serialize, TS)]
pub struct SharedSlideProgramView {
    pub original_filename: String,
    pub file_kind: String,
    #[ts(type = "number")]
    pub size_bytes: i64,
    pub can_download: bool,
}

/// Public program item view (API-16).
#[derive(Debug, Serialize, TS)]
pub struct PublicProgramItemView {
    pub submission_id: Uuid,
    pub topic_title: String,
    pub topic_description: Option<String>,
    pub tags: Vec<String>,
    pub estimated_duration_minutes: Option<i32>,
    pub session_starts_at: Option<String>,
    pub session_ends_at: Option<String>,
    pub session_room: Option<String>,
    pub display_order: i32,
    pub speaker: PublicProgramSpeakerView,
    pub shared_slide: Option<SharedSlideProgramView>,
    pub recording_url: Option<String>,
    pub repo_url: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;

    fn sample_event(status: &str) -> events::Model {
        let now = Utc::now().with_timezone(&FixedOffset::east_opt(0).expect("utc"));
        events::Model {
            id: 1,
            pid: Uuid::new_v4(),
            title: "Sample".to_string(),
            description: "Desc".to_string(),
            starts_at: now,
            ends_at: now,
            timezone: "UTC".to_string(),
            location_type: "online".to_string(),
            venue_name: None,
            venue_address: None,
            online_url: Some("https://example.test".to_string()),
            capacity: 10,
            venue_capacity_limit: None,
            registered_count: 0,
            general_registered_count: 0,
            extra_registered_count: 0,
            allocated_extra_count: 0,
            registration_closes_at: None,
            cancellation_deadline: None,
            speaker_applications_enabled: true,
            speaker_application_closes_at: None,
            speaker_materials_closes_at: None,
            max_speakers: None,
            approved_speaker_count: 0,
            speaker_id: None,
            created_by: 1,
            status: status.to_string(),
            published_at: None,
            cancelled_at: None,
            cancellation_reason: None,
            completed_at: None,
            schedule_revision: 0,
            banner_version: 0,
            recap_markdown: None,
            recording_url: None,
            created_at: now,
            updated_at: now,
        }
    }

    fn sample_part(status: &str) -> event_participations::Model {
        let now = Utc::now().with_timezone(&FixedOffset::east_opt(0).expect("utc"));
        event_participations::Model {
            id: 1,
            pid: Uuid::new_v4(),
            event_id: 1,
            user_id: 2,
            participation_type: "speaker".to_string(),
            status: status.to_string(),
            capacity_source: None,
            registered_at: now,
            cancelled_at: None,
            created_at: now,
            updated_at: now,
        }
    }

    #[test]
    fn compute_speaker_effective_status_derives_terminal_states_and_rejects_corrupt_values() {
        assert_eq!(
            compute_speaker_effective_status(&sample_part("pending"), &sample_event("published"))
                .expect("valid"),
            "pending"
        );
        assert_eq!(
            compute_speaker_effective_status(&sample_part("pending"), &sample_event("completed"))
                .expect("valid"),
            "event_completed"
        );
        assert_eq!(
            compute_speaker_effective_status(&sample_part("approved"), &sample_event("cancelled"))
                .expect("valid"),
            "event_cancelled"
        );
        assert!(matches!(
            compute_speaker_effective_status(&sample_part("pending"), &sample_event("corrupt")),
            Err(AppError::Internal(_))
        ));
        assert!(matches!(
            compute_speaker_effective_status(&sample_part("corrupt"), &sample_event("published")),
            Err(AppError::Internal(_))
        ));
    }

    #[test]
    fn owner_speaker_submission_view_exposes_participation_id_and_exact_keys() {
        let now = Utc::now().with_timezone(&FixedOffset::east_opt(0).expect("utc"));
        let event = sample_event("published");
        let part = sample_part("approved");
        let sub = speaker_submissions::Model {
            id: 10,
            pid: Uuid::new_v4(),
            participation_id: part.id,
            participation_type: "speaker".to_string(),
            topic_title: "Talk".to_string(),
            topic_description: None,
            speaker_bio: None,
            tags: Vec::new(),
            estimated_duration_minutes: None,
            notes_to_admin: None,
            reviewed_by: None,
            reviewed_at: None,
            review_note: None,
            session_starts_at: None,
            session_ends_at: None,
            session_room: None,
            display_order: 0,
            speaker_share_slides: false,
            admin_share_slides_approved: false,
            revision_count: 0,
            recording_url: None,
            repo_url: None,
            resources_locked_by_admin: false,
            submitted_at: now,
            created_at: now,
            updated_at: now,
        };

        let view = SpeakerSubmissionView::new(&sub, &part, &event);
        let val = serde_json::to_value(&view).expect("serialize SpeakerSubmissionView");
        assert_eq!(val["id"], sub.pid.to_string());
        assert_eq!(val["participation_id"], part.pid.to_string());
        assert_ne!(val["id"], val["participation_id"]);

        let mut keys: Vec<&str> = val
            .as_object()
            .expect("object")
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "admin_share_slides_approved",
                "attendee_fallback",
                "can_edit",
                "can_manage_files",
                "display_order",
                "effective_status",
                "estimated_duration_minutes",
                "event",
                "file",
                "id",
                "notes_to_admin",
                "participation_id",
                "recording_url",
                "repo_url",
                "resources_locked_by_admin",
                "review_note",
                "reviewed_at",
                "session_ends_at",
                "session_room",
                "session_starts_at",
                "slides_shared_publicly",
                "speaker_bio",
                "speaker_share_slides",
                "status",
                "submitted_at",
                "tags",
                "topic_description",
                "topic_title",
                "updated_at",
            ]
        );
    }

    #[test]
    fn speaker_submission_view_flags_handle_revision_requested_and_revoked() {
        let now = Utc::now().with_timezone(&FixedOffset::east_opt(0).expect("utc"));
        let mut closed_event = sample_event("published");
        closed_event.starts_at = now + chrono::Duration::hours(2);
        closed_event.ends_at = now + chrono::Duration::hours(4);
        closed_event.speaker_applications_enabled = false;
        closed_event.speaker_application_closes_at = Some(now - chrono::Duration::hours(1));

        let revision_part = sample_part("revision_requested");
        let revoked_part = sample_part("revoked");
        let sub = speaker_submissions::Model {
            id: 11,
            pid: Uuid::new_v4(),
            participation_id: revision_part.id,
            participation_type: "speaker".to_string(),
            topic_title: "Talk".to_string(),
            topic_description: None,
            speaker_bio: None,
            tags: Vec::new(),
            estimated_duration_minutes: None,
            notes_to_admin: None,
            reviewed_by: None,
            reviewed_at: Some(now),
            review_note: Some("Please add benchmarks".to_string()),
            session_starts_at: None,
            session_ends_at: None,
            session_room: None,
            display_order: 0,
            speaker_share_slides: false,
            admin_share_slides_approved: false,
            revision_count: 1,
            recording_url: None,
            repo_url: None,
            resources_locked_by_admin: false,
            submitted_at: now,
            created_at: now,
            updated_at: now,
        };

        let rev_view = SpeakerSubmissionView::new(&sub, &revision_part, &closed_event);
        assert!(rev_view.can_edit);
        assert!(rev_view.can_manage_files);
        assert_eq!(rev_view.effective_status, "revision_requested");

        let revoked_view = SpeakerSubmissionView::new(&sub, &revoked_part, &closed_event);
        assert!(!revoked_view.can_edit);
        assert!(!revoked_view.can_manage_files);
        assert_eq!(revoked_view.effective_status, "revoked");
    }
}
