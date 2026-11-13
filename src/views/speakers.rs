//! Speaker application and profile views (design 8.5, PLAN 1.6). Ids are `pid` UUIDs, times are
//! RFC 3339 UTC with a `Z` suffix, absent values are `null` (never omitted).

use chrono::{DateTime, FixedOffset, SecondsFormat};
use serde::Serialize;
use serde_json::Value;
use uuid::Uuid;

use crate::models::_entities::{speaker_applications, speaker_profiles, users};

fn rfc3339(t: DateTime<FixedOffset>) -> String {
    t.to_utc().to_rfc3339_opts(SecondsFormat::Secs, true)
}

#[derive(Debug, Serialize)]
pub struct SpeakerApplicationView {
    pub id: Uuid,
    pub status: String,
    pub headline: String,
    pub bio: String,
    pub expertise: Vec<String>,
    pub links: Value,
    pub motivation: Option<String>,
    pub review_note: Option<String>,
    pub reviewed_at: Option<String>,
    pub created_at: String,
}

impl SpeakerApplicationView {
    #[must_use]
    pub fn new(app: &speaker_applications::Model) -> Self {
        Self {
            id: app.pid,
            status: app.status.clone(),
            headline: app.headline.clone(),
            bio: app.bio.clone(),
            expertise: app.expertise.clone(),
            links: app.links.clone(),
            motivation: app.motivation.clone(),
            review_note: app.review_note.clone(),
            reviewed_at: app.reviewed_at.map(rfc3339),
            created_at: rfc3339(app.created_at),
        }
    }
}

/// The applicant as an admin sees them: this is the one place the email is exposed.
#[derive(Debug, Serialize)]
pub struct ApplicantView {
    pub id: Uuid,
    pub name: String,
    pub email: String,
}

#[derive(Debug, Serialize)]
pub struct ReviewerView {
    pub id: Uuid,
    pub name: String,
}

#[derive(Debug, Serialize)]
pub struct AdminSpeakerApplicationView {
    #[serde(flatten)]
    pub application: SpeakerApplicationView,
    pub applicant: ApplicantView,
    pub reviewed_by: Option<ReviewerView>,
}

impl AdminSpeakerApplicationView {
    #[must_use]
    pub fn new(
        app: &speaker_applications::Model,
        applicant: &users::Model,
        reviewer: Option<&users::Model>,
    ) -> Self {
        Self {
            application: SpeakerApplicationView::new(app),
            applicant: ApplicantView {
                id: applicant.pid,
                name: applicant.name.clone(),
                email: applicant.email.clone(),
            },
            reviewed_by: reviewer.map(|r| ReviewerView {
                id: r.pid,
                name: r.name.clone(),
            }),
        }
    }
}

/// The speaker's own profile (`/me/speaker-profile`).
#[derive(Debug, Serialize)]
pub struct SpeakerProfileView {
    pub headline: String,
    pub bio: String,
    pub expertise: Vec<String>,
    pub links: Value,
    pub created_at: String,
    pub updated_at: String,
}

impl SpeakerProfileView {
    #[must_use]
    pub fn new(profile: &speaker_profiles::Model) -> Self {
        Self {
            headline: profile.headline.clone(),
            bio: profile.bio.clone(),
            expertise: profile.expertise.clone(),
            links: profile.links.clone(),
            created_at: rfc3339(profile.created_at),
            updated_at: rfc3339(profile.updated_at),
        }
    }
}

/// `GET /speakers/{user_id}`: no email, no numeric ids (design 7.12).
#[derive(Debug, Serialize)]
pub struct PublicSpeakerView {
    pub id: Uuid,
    pub name: String,
    pub headline: String,
    pub bio: String,
    pub expertise: Vec<String>,
    pub links: Value,
    pub is_active_speaker: bool,
}

impl PublicSpeakerView {
    #[must_use]
    pub fn new(user: &users::Model, profile: &speaker_profiles::Model) -> Self {
        Self {
            id: user.pid,
            name: user.name.clone(),
            headline: profile.headline.clone(),
            bio: profile.bio.clone(),
            expertise: profile.expertise.clone(),
            links: profile.links.clone(),
            is_active_speaker: user.role == "speaker",
        }
    }
}
