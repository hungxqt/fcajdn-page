//! Strict-allowlist DTOs (`ts-rs` exported) for the Attendee Networking Directory (`P2-F02`).
//!
//! Security boundary: `DirectoryMemberView` MUST NEVER include `email`, `facebook_url`,
//! `website_url`, `school_name`, `checked_in_at`, `registration_id`, or other private fields.

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;

use crate::models::profile_links::ProfilePlatform;
use crate::models::{
    _entities::event_directory_opt_ins,
    _entities::users,
    event_directory_opt_ins::{DirectoryFacetSummaryRow, DirectoryMemberRow, DirectoryTagCountRow},
    tags::CANONICAL_AWS_FOCUS_TAGS,
};
use crate::views::common::{rfc3339, PageMeta};

#[must_use]
pub fn tag_display_label(slug: &str) -> String {
    for (canonical_slug, label) in CANONICAL_AWS_FOCUS_TAGS {
        if *canonical_slug == slug {
            return (*label).to_string();
        }
    }
    slug.to_string()
}

fn non_empty_trimmed(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct DirectoryTagCountView {
    pub slug: String,
    pub label: String,
    #[ts(type = "number")]
    pub count: u64,
}

impl From<DirectoryTagCountRow> for DirectoryTagCountView {
    fn from(row: DirectoryTagCountRow) -> Self {
        let label = tag_display_label(&row.tag);
        Self {
            slug: row.tag,
            label,
            count: u64::try_from(row.count.max(0)).unwrap_or(0),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct DirectoryFacetsView {
    #[ts(type = "number")]
    pub total_opted_in: u64,
    #[ts(type = "number")]
    pub speaker_count: u64,
    #[ts(type = "number")]
    pub attendee_count: u64,
    #[ts(type = "number")]
    pub student_count: u64,
    #[ts(type = "number")]
    pub working_count: u64,
    #[ts(type = "number")]
    pub exp_lt_1_count: u64,
    #[ts(type = "number")]
    pub exp_1_3_count: u64,
    #[ts(type = "number")]
    pub exp_3_5_count: u64,
    #[ts(type = "number")]
    pub exp_gt_5_count: u64,
    pub tags: Vec<DirectoryTagCountView>,
}

impl DirectoryFacetsView {
    #[must_use]
    pub fn from_rows(summary: DirectoryFacetSummaryRow, tags: Vec<DirectoryTagCountRow>) -> Self {
        let to_u64 = |v: i64| u64::try_from(v.max(0)).unwrap_or(0);
        Self {
            total_opted_in: to_u64(summary.total_opted_in),
            speaker_count: to_u64(summary.speaker_count),
            attendee_count: to_u64(summary.attendee_count),
            student_count: to_u64(summary.student_count),
            working_count: to_u64(summary.working_count),
            exp_lt_1_count: to_u64(summary.exp_lt_1_count),
            exp_1_3_count: to_u64(summary.exp_1_3_count),
            exp_3_5_count: to_u64(summary.exp_3_5_count),
            exp_gt_5_count: to_u64(summary.exp_gt_5_count),
            tags: tags.into_iter().map(DirectoryTagCountView::from).collect(),
        }
    }
}

/// Strictly allowlisted member card exposed inside an event's directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct DirectoryMemberView {
    #[ts(type = "string")]
    pub member_id: Uuid,
    pub name: String,
    pub has_avatar: bool,
    #[ts(type = "number")]
    pub avatar_version: i64,
    pub role_badges: Vec<String>,
    pub headline: Option<String>,
    pub job_title: Option<String>,
    pub company_name: Option<String>,
    pub occupation_status: Option<String>,
    pub cloud_experience_band: Option<String>,
    pub linkedin_url: Option<String>,
    pub github_url: Option<String>,
    pub focus_tags: Vec<String>,
    pub networking_note: Option<String>,
}

impl From<DirectoryMemberRow> for DirectoryMemberView {
    fn from(row: DirectoryMemberRow) -> Self {
        let role_badges = crate::models::event_directory_opt_ins::badges_from_flags(
            row.is_speaker,
            row.is_co_speaker,
            row.is_attendee,
        );
        let focus_tags =
            serde_json::from_value::<Vec<String>>(row.focus_tags_json).unwrap_or_default();
        Self {
            member_id: row.member_pid,
            name: row.name,
            has_avatar: row.has_avatar,
            avatar_version: row.avatar_version,
            role_badges,
            headline: row.headline,
            job_title: row.job_title,
            company_name: row.company_name,
            occupation_status: row.occupation_status,
            cloud_experience_band: row.cloud_experience_band,
            linkedin_url: row.linkedin_url,
            github_url: row.github_url,
            focus_tags,
            networking_note: row.networking_note,
        }
    }
}

/// Preview of the caller's own profile fields rendered inside the directory consent modal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct DirectoryProfilePreviewView {
    pub name: String,
    pub has_avatar: bool,
    #[ts(type = "number")]
    pub avatar_version: i64,
    pub role_badges: Vec<String>,
    pub headline: Option<String>,
    pub job_title: Option<String>,
    pub company_name: Option<String>,
    pub occupation_status: Option<String>,
    pub cloud_experience_band: Option<String>,
    pub has_linkedin_url: bool,
    pub has_github_url: bool,
    pub linkedin_url: Option<String>,
    pub github_url: Option<String>,
    pub technical_interests: Vec<String>,
}

impl DirectoryProfilePreviewView {
    #[must_use]
    pub fn from_user(user: &users::Model, has_avatar: bool, role_badges: Vec<String>) -> Self {
        let linkedin_url = ProfilePlatform::LinkedIn.href(user.linkedin_url.as_deref());
        let github_url = non_empty_trimmed(user.github_url.as_deref());
        Self {
            name: user.name.clone(),
            has_avatar: has_avatar && user.avatar_version > 0,
            avatar_version: user.avatar_version,
            role_badges,
            headline: non_empty_trimmed(user.headline.as_deref()),
            job_title: non_empty_trimmed(user.job_title.as_deref()),
            company_name: non_empty_trimmed(user.company_name.as_deref()),
            occupation_status: user.occupation_status.clone(),
            cloud_experience_band: user.cloud_experience_band.clone(),
            has_linkedin_url: linkedin_url.is_some(),
            has_github_url: github_url.is_some(),
            linkedin_url,
            github_url,
            technical_interests: user.technical_interests.clone(),
        }
    }
}

/// Caller's opt-in state for a single event's Attendee Networking Directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct DirectoryConsentView {
    #[ts(type = "string")]
    pub event_id: Uuid,
    pub directory_enabled: bool,
    pub can_opt_in: bool,
    pub opted_in: bool,
    pub show_linkedin: bool,
    pub show_github: bool,
    pub focus_tags: Vec<String>,
    pub networking_note: Option<String>,
    pub opted_in_at: Option<String>,
    pub withdrawn_at: Option<String>,
    pub updated_at: Option<String>,
    pub profile_preview: DirectoryProfilePreviewView,
}

impl DirectoryConsentView {
    #[must_use]
    pub fn from_opt_in(
        event_pid: Uuid,
        directory_enabled: bool,
        can_opt_in: bool,
        row: Option<&event_directory_opt_ins::Model>,
        profile_preview: DirectoryProfilePreviewView,
    ) -> Self {
        match row {
            Some(opt) => Self {
                event_id: event_pid,
                directory_enabled,
                can_opt_in,
                opted_in: opt.opted_in,
                show_linkedin: opt.opted_in && opt.show_linkedin,
                show_github: opt.show_github,
                focus_tags: opt.focus_tags.clone(),
                networking_note: opt.networking_note.clone(),
                opted_in_at: opt.opted_in_at.map(rfc3339),
                withdrawn_at: opt.withdrawn_at.map(rfc3339),
                updated_at: Some(rfc3339(opt.updated_at)),
                profile_preview,
            },
            None => Self {
                event_id: event_pid,
                directory_enabled,
                can_opt_in,
                opted_in: false,
                show_linkedin: profile_preview.has_linkedin_url,
                show_github: true,
                focus_tags: profile_preview.technical_interests.clone(),
                networking_note: None,
                opted_in_at: None,
                withdrawn_at: None,
                updated_at: None,
                profile_preview,
            },
        }
    }
}

/// Paginated response of `GET /api/v1/events/{event_id}/directory`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct DirectoryListResponse {
    #[ts(type = "string")]
    pub event_id: Uuid,
    pub directory_enabled: bool,
    pub data: Vec<DirectoryMemberView>,
    pub meta: PageMeta,
    pub facets: DirectoryFacetsView,
    pub my_consent: DirectoryConsentView,
}

/// Curated tag suggestion exposed via `GET /api/v1/tags/suggestions`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct TagSuggestionView {
    pub slug: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct TagSuggestionsResponse {
    pub tags: Vec<TagSuggestionView>,
}
