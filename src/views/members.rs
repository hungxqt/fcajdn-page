//! Response and request DTOs for public member community profiles and owner settings (`P4-F01`).

use std::str::FromStr;

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;
use validator::Validate;

use crate::{
    errors::AppError,
    extractors::valid_json::multi_line_nonempty_double_option,
    views::{common::PageMeta, speaker_submissions::SharedSlideProgramView},
};

/// Per-section visibility toggles for a member's public community profile (`P4-F01`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct MemberProfileVisibilityView {
    pub show_bio_and_tags: bool,
    pub show_professional_info: bool,
    pub show_links: bool,
    pub show_attendance_history: bool,
    pub show_speaking_history: bool,
    pub show_certificates: bool,
    pub show_badges: bool,
    pub show_volunteering: bool,
}

/// Optional read-only prefill suggestions mined from existing speaker/account fields (`P4-F01-T04`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct LegacySpeakerImportSuggestionView {
    pub headline: Option<String>,
    pub bio: Option<String>,
    pub expertise: Vec<String>,
    pub technical_interests: Vec<String>,
}

/// Owner-only configuration view returned by `GET` and `PATCH /api/v1/me/member-profile`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct MemberProfileSettingsView {
    pub public_profile_enabled: bool,
    pub public_url: String,
    pub member_bio: Option<String>,
    pub interest_tags: Vec<String>,
    pub expertise_tags: Vec<String>,
    pub visibility: MemberProfileVisibilityView,
    pub technical_interests: Vec<String>,
    pub legacy_import_suggestion: Option<LegacySpeakerImportSuggestionView>,
    /// Stored community leaderboard opt-in (kept while the public profile is off, design 3.9).
    pub leaderboard_opt_in: bool,
    /// The community leaderboard runtime switch; the settings UI hides the opt-in while it is off.
    pub leaderboard_available: bool,
}

/// Nested visibility patch inside `PATCH /api/v1/me/member-profile`.
#[derive(Debug, Default, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct MemberVisibilityPatchParams {
    #[ts(optional)]
    #[serde(default)]
    pub show_bio_and_tags: Option<bool>,
    #[ts(optional)]
    #[serde(default)]
    pub show_professional_info: Option<bool>,
    #[ts(optional)]
    #[serde(default)]
    pub show_links: Option<bool>,
    #[ts(optional)]
    #[serde(default)]
    pub show_attendance_history: Option<bool>,
    #[ts(optional)]
    #[serde(default)]
    pub show_speaking_history: Option<bool>,
    #[ts(optional)]
    #[serde(default)]
    pub show_certificates: Option<bool>,
    #[ts(optional)]
    #[serde(default)]
    pub show_badges: Option<bool>,
    #[ts(optional)]
    #[serde(default)]
    pub show_volunteering: Option<bool>,
}

/// Request body of `PATCH /api/v1/me/member-profile`.
#[derive(Debug, Default, Deserialize, Validate, TS)]
#[serde(deny_unknown_fields)]
pub struct UpdateMemberProfileParams {
    #[ts(optional)]
    #[serde(default)]
    pub public_profile_enabled: Option<bool>,
    #[ts(optional, type = "string | null")]
    #[serde(default, deserialize_with = "multi_line_nonempty_double_option")]
    pub member_bio: Option<Option<String>>,
    #[ts(optional)]
    #[serde(default)]
    pub interest_tags: Option<Vec<String>>,
    #[ts(optional)]
    #[serde(default)]
    pub expertise_tags: Option<Vec<String>>,
    #[ts(optional)]
    #[serde(default)]
    pub visibility: Option<MemberVisibilityPatchParams>,
    /// Community leaderboard opt-in. `true` needs a public profile (already on, or turned on in
    /// the same request); `false` is always accepted (design 5.2).
    #[ts(optional)]
    #[serde(default)]
    pub leaderboard_opt_in: Option<bool>,
}

/// Opt-in public professional summary (`school_name` is intentionally omitted).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct MemberProfessionalInfoView {
    pub occupation_status: Option<String>,
    pub job_title: Option<String>,
    pub company_name: Option<String>,
    pub cloud_experience_band: Option<String>,
}

/// Opt-in public external links (`facebook_url` is intentionally excluded).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct MemberLinksView {
    pub github_url: Option<String>,
    pub linkedin_url: Option<String>,
    pub website_url: Option<String>,
}

/// Summary counters on a public member profile (`null` when the corresponding section is hidden).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct MemberProfileSummaryView {
    #[ts(type = "number | null")]
    pub events_attended_count: Option<usize>,
    #[ts(type = "number | null")]
    pub talks_given_count: Option<usize>,
    #[ts(type = "number | null")]
    pub volunteers_completed_count: Option<usize>,
    #[ts(type = "number | null")]
    pub certificates_count: Option<usize>,
    #[ts(type = "number | null")]
    pub badges_earned_count: Option<usize>,
}

/// One completed event attendance entry (`checked_in` only, never sub-minute check-in timestamps).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct MemberAttendanceItemView {
    pub event_id: Uuid,
    pub event_title: String,
    pub event_starts_at: String,
    pub event_ends_at: String,
    pub checked_in: bool,
}

/// One approved public talk or accepted co-speaker credit on a `published` or `completed` event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct MemberTalkItemView {
    pub submission_id: Uuid,
    #[ts(type = "'speaker' | 'co_speaker'")]
    pub role: String,
    pub topic_title: String,
    pub tags: Vec<String>,
    pub event_id: Uuid,
    pub event_title: String,
    pub event_starts_at: String,
    pub event_ends_at: String,
    pub shared_slide: Option<SharedSlideProgramView>,
}

/// One completed volunteer contribution on a `published` or `completed` event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct MemberVolunteerItemView {
    pub assignment_id: Uuid,
    pub role_title: String,
    pub event_id: Uuid,
    pub event_title: String,
    pub event_starts_at: String,
    pub event_ends_at: String,
}

/// One verified certificate issued for a `published` or `completed` event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct MemberCertificateItemView {
    pub id: Uuid,
    pub certificate_code: String,
    #[ts(type = "'attendee' | 'speaker'")]
    pub role_kind: String,
    pub event_id: Uuid,
    pub event_title: String,
    pub topic_title: Option<String>,
    pub issued_at: String,
    pub verify_url: String,
}

/// One earned community badge on the member's profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct MemberBadgeItemView {
    pub id: Uuid,
    pub slug: String,
    pub name: String,
    pub description: String,
    pub icon_key: String,
    pub awarded_at: String,
    pub event_id: Option<Uuid>,
}

/// Container of gated activity sections on `MemberProfileView` (`null` when hidden by toggle).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct MemberProfileSectionsView {
    pub attendance_history: Option<Vec<MemberAttendanceItemView>>,
    pub speaking_history: Option<Vec<MemberTalkItemView>>,
    pub volunteer_history: Option<Vec<MemberVolunteerItemView>>,
    pub certificates: Option<Vec<MemberCertificateItemView>>,
    pub badges: Option<Vec<MemberBadgeItemView>>,
}

/// Public (or owner-preview) member community profile returned by `GET /api/v1/members/{member_id}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct MemberProfileView {
    pub id: Uuid,
    pub name: String,
    pub headline: Option<String>,
    pub avatar_url: Option<String>,
    pub member_since: String,
    pub is_owner: bool,
    pub is_owner_preview: bool,
    pub public_profile_enabled: bool,
    pub member_bio: Option<String>,
    pub interest_tags: Option<Vec<String>>,
    pub expertise_tags: Option<Vec<String>>,
    pub visibility: Option<MemberProfileVisibilityView>,
    pub professional_info: Option<MemberProfessionalInfoView>,
    pub links: Option<MemberLinksView>,
    pub speaker_portfolio_url: Option<String>,
    pub summary: MemberProfileSummaryView,
    pub sections: MemberProfileSectionsView,
}

/// Paginated section tabs for `GET /api/v1/members/{member_id}/activity`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum MemberActivityTab {
    Attendance,
    Speaking,
    Volunteering,
    Certificates,
    Badges,
}

impl FromStr for MemberActivityTab {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim() {
            "attendance" => Ok(Self::Attendance),
            "speaking" => Ok(Self::Speaking),
            "volunteering" => Ok(Self::Volunteering),
            "certificates" => Ok(Self::Certificates),
            "badges" => Ok(Self::Badges),
            _ => Err(AppError::validation(
                "tab",
                "invalid_choice",
                "tab must be one of attendance, speaking, volunteering, certificates, badges.",
            )),
        }
    }
}

/// Paginated activity slice returned by `GET /api/v1/members/{member_id}/activity`.
#[derive(Debug, Serialize, TS)]
pub struct MemberProfileActivityPageView {
    pub tab: MemberActivityTab,
    pub attendance: Option<Vec<MemberAttendanceItemView>>,
    pub speaking: Option<Vec<MemberTalkItemView>>,
    pub volunteering: Option<Vec<MemberVolunteerItemView>>,
    pub certificates: Option<Vec<MemberCertificateItemView>>,
    pub badges: Option<Vec<MemberBadgeItemView>>,
    pub meta: PageMeta,
}
