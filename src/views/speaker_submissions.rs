//! Speaker submission views (design 8.8, 8.9).
//! All timestamps are RFC 3339 UTC. All IDs are UUIDs.
//! Private fields are strictly scoped by view type.

use std::collections::BTreeMap;

use chrono::Utc;
use serde::Serialize;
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
    },
    views::common::rfc3339,
};

/// Presentation file metadata returned inside submission views and upload completion (design 8.8.1).
#[derive(Debug, Clone, Serialize)]
pub struct SubmissionFileView {
    pub id: Uuid,
    pub status: String,
    pub original_filename: String,
    pub file_kind: String,
    pub content_type: String,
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
#[derive(Debug, Serialize)]
pub struct UploadTargetView {
    pub method: String,
    pub url: String,
    pub headers: BTreeMap<String, String>,
    pub expires_at: String,
}

/// Presigned upload initiation response (API-26, 201 Created).
#[derive(Debug, Serialize)]
pub struct InitUploadView {
    pub file: SubmissionFileView,
    pub upload: UploadTargetView,
}

/// Presigned download URL response (API-29, API-42).
#[derive(Debug, Serialize)]
pub struct DownloadUrlView {
    pub url: String,
    pub download_url: String,
    pub expires_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SubmissionEventView {
    pub id: Uuid,
    pub title: String,
    pub status: String,
    pub starts_at: String,
}

impl SubmissionEventView {
    #[must_use]
    pub fn new(event: &events::Model) -> Self {
        Self {
            id: event.pid,
            title: event.title.clone(),
            status: event.status.clone(),
            starts_at: rfc3339(event.starts_at),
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

/// View of a speaker proposal for its author (API-21 to API-25).
#[derive(Debug, Serialize)]
pub struct SpeakerSubmissionView {
    pub id: Uuid,
    pub event: SubmissionEventView,
    pub topic_title: String,
    pub topic_description: Option<String>,
    pub speaker_bio: Option<String>,
    pub tags: Vec<String>,
    pub estimated_duration_minutes: Option<i32>,
    pub notes_to_admin: Option<String>,
    pub status: String,
    pub effective_status: String,
    pub review_note: Option<String>,
    pub can_edit: bool,
    pub can_manage_files: bool,
    pub file: Option<SubmissionFileView>,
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
        let can_edit = part.status == "pending" && window_open;

        let materials_deadline = event
            .speaker_materials_closes_at
            .unwrap_or(event.starts_at)
            .to_utc();
        let can_manage_files = matches!(part.status.as_str(), "pending" | "approved")
            && event.status == "published"
            && now < materials_deadline;

        let effective_status = speaker_effective_status_or_warn(part, event);

        Self {
            id: sub.pid,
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
            can_edit,
            can_manage_files,
            file: None,
            submitted_at: rfc3339(sub.submitted_at),
            reviewed_at: sub.reviewed_at.map(rfc3339),
            updated_at: rfc3339(sub.updated_at),
        }
    }

    #[must_use]
    pub fn with_file(mut self, file: Option<&speaker_submission_files::Model>) -> Self {
        self.file = file.map(SubmissionFileView::new);
        self
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ApplicantView {
    pub id: Uuid,
    pub name: String,
    pub email: String,
    pub headline: Option<String>,
    pub bio: Option<String>,
}

impl ApplicantView {
    #[must_use]
    pub fn new(user: &users::Model, profile: Option<&speaker_profiles::Model>) -> Self {
        Self {
            id: user.pid,
            name: user.name.clone(),
            email: user.email.clone(),
            headline: profile.map(|p| p.headline.clone()),
            bio: profile.map(|p| p.bio.clone()),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ReviewerView {
    pub id: Uuid,
    pub name: String,
}

/// Detailed admin view of a speaker submission (API-39, API-40, API-41).
#[derive(Debug, Serialize)]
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
    pub status: String,
    pub effective_status: String,
    pub reviewed_by: Option<ReviewerView>,
    pub reviewed_at: Option<String>,
    pub review_note: Option<String>,
    pub file: Option<SubmissionFileView>,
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
            file: None,
            submitted_at: rfc3339(sub.submitted_at),
            updated_at: rfc3339(sub.updated_at),
        }
    }

    #[must_use]
    pub fn with_file(mut self, file: Option<&speaker_submission_files::Model>) -> Self {
        self.file = file.map(SubmissionFileView::new);
        self
    }
}

/// Summary admin view of a speaker submission in queue (API-38).
#[derive(Debug, Serialize)]
pub struct AdminSpeakerSubmissionSummaryView {
    pub id: Uuid,
    pub event: SubmissionEventView,
    pub applicant: ApplicantView,
    pub topic_title: String,
    pub tags: Vec<String>,
    pub status: String,
    pub effective_status: String,
    pub has_file: bool,
    pub submitted_at: String,
    pub reviewed_at: Option<String>,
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
            submitted_at: rfc3339(sub.submitted_at),
            reviewed_at: sub.reviewed_at.map(rfc3339),
        }
    }

    #[must_use]
    pub fn with_has_file(mut self, has_file: bool) -> Self {
        self.has_file = has_file;
        self
    }
}

/// Public speaker view in event program (API-16).
/// Strips email, notes_to_admin, review_note, file downloads.
#[derive(Debug, Serialize)]
pub struct PublicProgramSpeakerView {
    pub id: Uuid,
    pub name: String,
    pub bio: Option<String>,
}

/// Public program item view (API-16).
#[derive(Debug, Serialize)]
pub struct PublicProgramItemView {
    pub submission_id: Uuid,
    pub topic_title: String,
    pub topic_description: Option<String>,
    pub tags: Vec<String>,
    pub estimated_duration_minutes: Option<i32>,
    pub speaker: PublicProgramSpeakerView,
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
            registered_count: 0,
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
}
