//! Live Polls & Mini-Quizzes request and response contracts (`P2-F01`, `ts-rs`).

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;
use validator::Validate;

use crate::{
    extractors::valid_json::{
        double_option, multi_line_nonempty_double_option, multi_line_nonempty_opt, single_line,
        single_line_present,
    },
    models::event_polls::{
        PollEligibilityMode, PollKind, PollOptionInput, PollResultsVisibility, PollStatus,
    },
};

const fn default_true() -> bool {
    true
}

/// Request body for `POST /api/v1/admin/events/{event_id}/polls`.
#[derive(Debug, Clone, Deserialize, Validate, TS)]
#[serde(deny_unknown_fields)]
pub struct CreateEventPollParams {
    #[serde(deserialize_with = "single_line")]
    pub question: String,
    #[ts(optional)]
    #[serde(default, deserialize_with = "multi_line_nonempty_opt")]
    pub description: Option<String>,
    #[ts(optional, type = "string | null")]
    #[serde(default)]
    pub submission_id: Option<Uuid>,
    pub poll_kind: PollKind,
    #[ts(optional)]
    #[serde(default)]
    pub allow_multiple: Option<bool>,
    #[ts(optional)]
    #[serde(default)]
    pub max_selections: Option<i16>,
    #[ts(optional)]
    #[serde(default)]
    pub eligibility_mode: PollEligibilityMode,
    #[ts(optional)]
    #[serde(default = "default_true")]
    pub is_anonymous: bool,
    #[ts(optional)]
    #[serde(default)]
    pub results_visibility: PollResultsVisibility,
    #[ts(optional)]
    #[serde(default)]
    pub allow_vote_change: bool,
    #[ts(optional)]
    #[serde(default, deserialize_with = "multi_line_nonempty_opt")]
    pub explanation: Option<String>,
    #[ts(optional)]
    #[serde(default)]
    pub display_order: i16,
    pub options: Vec<PollOptionInput>,
}

/// Request body for `PATCH /api/v1/admin/events/{event_id}/polls/{poll_id}`.
#[derive(Debug, Clone, Default, Deserialize, Validate, TS)]
#[serde(deny_unknown_fields)]
pub struct UpdateEventPollParams {
    #[ts(optional)]
    #[serde(default, deserialize_with = "single_line_present")]
    pub question: Option<String>,
    #[ts(optional, type = "string | null")]
    #[serde(default, deserialize_with = "multi_line_nonempty_double_option")]
    pub description: Option<Option<String>>,
    #[ts(optional, type = "string | null")]
    #[serde(default, deserialize_with = "double_option")]
    pub submission_id: Option<Option<Uuid>>,
    #[ts(optional)]
    #[serde(default)]
    pub poll_kind: Option<PollKind>,
    #[ts(optional)]
    #[serde(default)]
    pub allow_multiple: Option<bool>,
    #[ts(optional, type = "number | null")]
    #[serde(default, deserialize_with = "double_option")]
    pub max_selections: Option<Option<i16>>,
    #[ts(optional)]
    #[serde(default)]
    pub eligibility_mode: Option<PollEligibilityMode>,
    #[ts(optional)]
    #[serde(default)]
    pub is_anonymous: Option<bool>,
    #[ts(optional)]
    #[serde(default)]
    pub results_visibility: Option<PollResultsVisibility>,
    #[ts(optional)]
    #[serde(default)]
    pub allow_vote_change: Option<bool>,
    #[ts(optional, type = "string | null")]
    #[serde(default, deserialize_with = "multi_line_nonempty_double_option")]
    pub explanation: Option<Option<String>>,
    #[ts(optional)]
    #[serde(default)]
    pub display_order: Option<i16>,
    #[ts(optional)]
    #[serde(default)]
    pub options: Option<Vec<PollOptionInput>>,
}

/// Request body for `POST /api/v1/events/{event_id}/polls/{poll_id}/vote`.
#[derive(Debug, Clone, Deserialize, Validate, TS)]
#[serde(deny_unknown_fields)]
pub struct CastPollVoteParams {
    #[ts(type = "Array<string>")]
    pub option_ids: Vec<Uuid>,
}

/// Participant-safe poll option view (`is_correct` withheld until `answer_revealed_at` is set;
/// aggregate counts withheld when `results_visible == false`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct PublicEventPollOptionView {
    #[ts(type = "string")]
    pub id: Uuid,
    pub label: String,
    pub display_order: i16,
    #[ts(type = "number | null")]
    pub vote_count: Option<i64>,
    pub vote_pct: Option<f64>,
    pub is_correct: Option<bool>,
}

/// Participant/public poll view returned by `GET /api/v1/events/{event_id}/polls` and `vote`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct PublicEventPollView {
    #[ts(type = "string")]
    pub id: Uuid,
    #[ts(type = "string")]
    pub event_id: Uuid,
    #[ts(type = "string | null")]
    pub submission_id: Option<Uuid>,
    pub session_title: Option<String>,
    pub question: String,
    pub description: Option<String>,
    pub poll_kind: PollKind,
    pub allow_multiple: bool,
    pub max_selections: i16,
    pub eligibility_mode: PollEligibilityMode,
    pub is_anonymous: bool,
    pub results_visibility: PollResultsVisibility,
    pub allow_vote_change: bool,
    pub status: PollStatus,
    pub opened_at: Option<String>,
    pub closed_at: Option<String>,
    pub answer_revealed_at: Option<String>,
    pub explanation: Option<String>,
    pub viewer_can_vote: bool,
    pub viewer_ineligible_reason: Option<String>,
    #[ts(type = "Array<string>")]
    pub my_selected_option_ids: Vec<Uuid>,
    pub my_vote_is_correct: Option<bool>,
    pub results_visible: bool,
    #[ts(type = "number | null")]
    pub total_voters: Option<i64>,
    pub options: Vec<PublicEventPollOptionView>,
}

/// Public/participant list payload returned with conditional `ETag`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct EventPollsListView {
    #[ts(type = "string")]
    pub event_id: Uuid,
    pub event_title: String,
    pub polls: Vec<PublicEventPollView>,
    pub recommended_poll_interval_ms: u32,
}

/// Vote submission acknowledgement returning the refreshed single poll and new `ETag`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CastPollVoteResponseView {
    pub idempotent_replay: bool,
    pub vote_updated: bool,
    pub poll: PublicEventPollView,
}

/// Organizer poll option view (always includes `is_correct` and live vote counts).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AdminEventPollOptionView {
    #[ts(type = "string")]
    pub id: Uuid,
    pub label: String,
    pub display_order: i16,
    pub is_correct: bool,
    #[ts(type = "number")]
    pub vote_count: i64,
    pub vote_pct: f64,
}

/// Full organizer poll view with analytics and lifecycle timestamps.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AdminEventPollView {
    #[ts(type = "string")]
    pub id: Uuid,
    #[ts(type = "string")]
    pub event_id: Uuid,
    #[ts(type = "string | null")]
    pub submission_id: Option<Uuid>,
    pub session_title: Option<String>,
    pub question: String,
    pub description: Option<String>,
    pub poll_kind: PollKind,
    pub allow_multiple: bool,
    pub max_selections: i16,
    pub eligibility_mode: PollEligibilityMode,
    pub is_anonymous: bool,
    pub results_visibility: PollResultsVisibility,
    pub allow_vote_change: bool,
    pub explanation: Option<String>,
    pub status: PollStatus,
    pub display_order: i16,
    #[ts(type = "number")]
    pub state_version: i64,
    pub opened_at: Option<String>,
    pub closed_at: Option<String>,
    pub answer_revealed_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    #[ts(type = "number")]
    pub total_voters: i64,
    pub participation_rate_pct: f64,
    #[ts(type = "number | null")]
    pub quiz_correct_voters: Option<i64>,
    pub quiz_accuracy_pct: Option<f64>,
    pub options: Vec<AdminEventPollOptionView>,
}

/// Event-level rollup metrics displayed in Live Ops & Presenter views.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AdminEventPollsAnalyticsSummaryView {
    #[ts(type = "number")]
    pub total_polls_count: i64,
    #[ts(type = "number")]
    pub open_polls_count: i64,
    #[ts(type = "number")]
    pub closed_polls_count: i64,
    #[ts(type = "number")]
    pub unique_voters_count: i64,
    #[ts(type = "number")]
    pub total_vote_submissions: i64,
    #[ts(type = "number")]
    pub confirmed_participants_count: i64,
    #[ts(type = "number")]
    pub checked_in_participants_count: i64,
    pub overall_participation_rate_pct: f64,
}

/// Response of `GET /api/v1/admin/events/{event_id}/polls`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AdminEventPollsOverviewView {
    #[ts(type = "string")]
    pub event_id: Uuid,
    pub event_title: String,
    pub event_status: String,
    pub recommended_poll_interval_ms: u32,
    pub analytics: AdminEventPollsAnalyticsSummaryView,
    pub polls: Vec<AdminEventPollView>,
}

/// Individual voter entry for non-anonymous polls (`is_anonymous = false`). Never contains email.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct PollIdentifiedVoterView {
    #[ts(type = "string")]
    pub user_id: Uuid,
    pub name: String,
    pub participation_role: String,
    #[ts(type = "Array<string>")]
    pub selected_option_ids: Vec<Uuid>,
    pub voted_at: String,
}

/// Paginated voter breakdown returned by `GET /api/v1/admin/events/{event_id}/polls/{poll_id}/voters`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct PollVotersListView {
    #[ts(type = "string")]
    pub poll_id: Uuid,
    #[ts(type = "number")]
    pub total: i64,
    #[ts(type = "number")]
    pub page: i64,
    #[ts(type = "number")]
    pub per_page: i64,
    pub voters: Vec<PollIdentifiedVoterView>,
}
