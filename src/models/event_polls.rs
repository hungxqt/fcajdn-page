//! Live Poll & Mini-Quiz domain model (`event_polls`, `P2-F01`).

use std::{collections::BTreeSet, str::FromStr};

use loco_rs::prelude::DateTimeWithTimeZone;
use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseTransaction, DbBackend, EntityTrait, PaginatorTrait,
    QueryFilter, QueryOrder, QuerySelect, Statement,
};
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;

pub use super::_entities::event_polls::{self, ActiveModel, Column, Entity, Model};
use crate::{
    errors::AppError,
    extractors::valid_json::{clean_multi_line, clean_single_line},
};

pub type EventPolls = Entity;

pub const POLL_QUESTION_MIN_LEN: usize = 3;
pub const POLL_QUESTION_MAX_LEN: usize = 300;
pub const POLL_DESCRIPTION_MAX_LEN: usize = 600;
pub const POLL_EXPLANATION_MAX_LEN: usize = 500;
pub const POLL_OPTION_LABEL_MIN_LEN: usize = 1;
pub const POLL_OPTION_LABEL_MAX_LEN: usize = 160;
pub const POLL_MIN_OPTIONS: usize = 2;
pub const POLL_MAX_OPTIONS: usize = 10;
pub const POLL_MIN_MULTI_SELECTIONS: i16 = 2;
pub const POLL_MAX_SELECTIONS: i16 = 10;
pub const MAX_POLLS_PER_EVENT: u64 = 50;
pub const MAX_POLL_DISPLAY_ORDER: i16 = 10_000;

impl sea_orm::ActiveModelBehavior for ActiveModel {}

/// Kind of live interaction item (`single_choice`, `multi_choice`, or `quiz`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum PollKind {
    SingleChoice,
    MultiChoice,
    Quiz,
}

impl PollKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SingleChoice => "single_choice",
            Self::MultiChoice => "multi_choice",
            Self::Quiz => "quiz",
        }
    }
}

impl FromStr for PollKind {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "single_choice" => Ok(Self::SingleChoice),
            "multi_choice" => Ok(Self::MultiChoice),
            "quiz" => Ok(Self::Quiz),
            _ => Err(AppError::validation(
                "poll_kind",
                "invalid",
                "Poll kind must be single_choice, multi_choice, or quiz.",
            )),
        }
    }
}

/// Who is allowed to vote on a poll.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum PollEligibilityMode {
    #[default]
    ConfirmedParticipants,
    CheckedInOnly,
    Authenticated,
}

impl PollEligibilityMode {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ConfirmedParticipants => "confirmed_participants",
            Self::CheckedInOnly => "checked_in_only",
            Self::Authenticated => "authenticated",
        }
    }
}

impl FromStr for PollEligibilityMode {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "confirmed_participants" => Ok(Self::ConfirmedParticipants),
            "checked_in_only" => Ok(Self::CheckedInOnly),
            "authenticated" => Ok(Self::Authenticated),
            _ => Err(AppError::validation(
                "eligibility_mode",
                "invalid",
                "Eligibility mode must be confirmed_participants, checked_in_only, or authenticated.",
            )),
        }
    }
}

/// When aggregate results become visible to non-organizer viewers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum PollResultsVisibility {
    #[default]
    Live,
    AfterVote,
    AfterClose,
}

impl PollResultsVisibility {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Live => "live",
            Self::AfterVote => "after_vote",
            Self::AfterClose => "after_close",
        }
    }
}

impl FromStr for PollResultsVisibility {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "live" => Ok(Self::Live),
            "after_vote" => Ok(Self::AfterVote),
            "after_close" => Ok(Self::AfterClose),
            _ => Err(AppError::validation(
                "results_visibility",
                "invalid",
                "Results visibility must be live, after_vote, or after_close.",
            )),
        }
    }
}

/// Poll lifecycle status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum PollStatus {
    Draft,
    Open,
    Closed,
    Archived,
}

impl PollStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Open => "open",
            Self::Closed => "closed",
            Self::Archived => "archived",
        }
    }
}

impl FromStr for PollStatus {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "draft" => Ok(Self::Draft),
            "open" => Ok(Self::Open),
            "closed" => Ok(Self::Closed),
            "archived" => Ok(Self::Archived),
            _ => Err(AppError::Internal(format!("unknown poll status `{s}`"))),
        }
    }
}

/// Raw option payload submitted by organizers during poll creation or draft edits.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct PollOptionInput {
    pub label: String,
    #[serde(default)]
    pub is_correct: bool,
}

/// Normalized option ready for persistence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NormalizedPollOption {
    pub label: String,
    pub display_order: i16,
    pub is_correct: bool,
}

/// Validate and normalize a poll question (`3..=300` chars, single line).
///
/// # Errors
/// Returns `400 validation_failed` on control characters or out-of-range length.
pub fn validate_poll_question(raw: &str) -> Result<String, AppError> {
    let normalized = clean_single_line(raw).map_err(|_| {
        AppError::validation(
            "question",
            "invalid_characters",
            "Poll question must be a single line without control characters.",
        )
    })?;
    let trimmed = normalized.trim().to_string();
    let len = trimmed.chars().count();
    if !(POLL_QUESTION_MIN_LEN..=POLL_QUESTION_MAX_LEN).contains(&len) {
        return Err(AppError::validation(
            "question",
            "length",
            "Poll question must be between 3 and 300 characters.",
        ));
    }
    Ok(trimmed)
}

/// Validate and normalize an optional poll description (`<= 600` chars, multi-line safe).
///
/// # Errors
/// Returns `400 validation_failed` on NUL bytes or excessive length.
pub fn validate_poll_description(raw: Option<&str>) -> Result<Option<String>, AppError> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    let normalized = clean_multi_line(raw).map_err(|_| {
        AppError::validation(
            "description",
            "invalid_characters",
            "Poll description contains invalid characters.",
        )
    })?;
    let trimmed = normalized.trim().to_string();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().count() > POLL_DESCRIPTION_MAX_LEN {
        return Err(AppError::validation(
            "description",
            "length",
            "Poll description must not exceed 600 characters.",
        ));
    }
    Ok(Some(trimmed))
}

/// Validate and normalize an optional quiz explanation (`<= 500` chars, allowed only for `quiz`).
///
/// # Errors
/// Returns `400 validation_failed` on NUL bytes, excessive length, or non-quiz poll kind.
pub fn validate_poll_explanation(
    raw: Option<&str>,
    kind: PollKind,
) -> Result<Option<String>, AppError> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    let normalized = clean_multi_line(raw).map_err(|_| {
        AppError::validation(
            "explanation",
            "invalid_characters",
            "Quiz explanation contains invalid characters.",
        )
    })?;
    let trimmed = normalized.trim().to_string();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if kind != PollKind::Quiz {
        return Err(AppError::validation(
            "explanation",
            "invalid",
            "Explanations are only supported on quiz polls.",
        ));
    }
    if trimmed.chars().count() > POLL_EXPLANATION_MAX_LEN {
        return Err(AppError::validation(
            "explanation",
            "length",
            "Quiz explanation must not exceed 500 characters.",
        ));
    }
    Ok(Some(trimmed))
}

/// Validate poll `display_order` (`0..=10_000`).
///
/// # Errors
/// Returns `400 validation_failed` if out of range.
pub fn validate_poll_display_order(display_order: i16) -> Result<i16, AppError> {
    if !(0..=MAX_POLL_DISPLAY_ORDER).contains(&display_order) {
        return Err(AppError::validation(
            "display_order",
            "range",
            "Display order must be between 0 and 10,000.",
        ));
    }
    Ok(display_order)
}

/// Resolve and validate `(allow_multiple, max_selections)` against `kind` and `option_count`.
///
/// # Errors
/// Returns `400 validation_failed` if selection flags or bounds violate domain invariants.
pub fn resolve_selection_bounds(
    kind: PollKind,
    requested_allow_multiple: Option<bool>,
    requested_max_selections: Option<i16>,
    option_count: usize,
) -> Result<(bool, i16), AppError> {
    let allow_multiple = match (kind, requested_allow_multiple) {
        (PollKind::SingleChoice, Some(true)) => {
            return Err(AppError::validation(
                "allow_multiple",
                "invalid",
                "Single-choice polls cannot allow multiple selections.",
            ));
        }
        (PollKind::SingleChoice, _) => false,
        (PollKind::MultiChoice, Some(false)) => {
            return Err(AppError::validation(
                "allow_multiple",
                "invalid",
                "Multi-choice polls must allow multiple selections.",
            ));
        }
        (PollKind::MultiChoice, _) => true,
        (PollKind::Quiz, Some(flag)) => flag,
        (PollKind::Quiz, None) => false,
    };

    if !allow_multiple {
        if let Some(max) = requested_max_selections {
            if max != 1 {
                return Err(AppError::validation(
                    "max_selections",
                    "range",
                    "Single-selection polls must have max_selections equal to 1.",
                ));
            }
        }
        return Ok((false, 1));
    }

    let capped_options =
        i16::try_from(option_count.min(usize::try_from(POLL_MAX_SELECTIONS).unwrap_or(10)))
            .map_err(|_| {
                AppError::validation(
                    "options",
                    "range",
                    "Poll must have between 2 and 10 options.",
                )
            })?;
    let max_selections = requested_max_selections.unwrap_or(capped_options);
    if !(POLL_MIN_MULTI_SELECTIONS..=capped_options).contains(&max_selections) {
        return Err(AppError::validation(
            "max_selections",
            "range",
            "Multi-selection limit must be between 2 and the number of options (up to 10).",
        ));
    }
    Ok((true, max_selections))
}

/// Validate and normalize poll options (`2..=10` distinct labels + quiz answer-key checks).
///
/// # Errors
/// Returns `400 validation_failed` on count, label length, duplicates, or invalid quiz keys.
pub fn validate_poll_options(
    kind: PollKind,
    options: &[PollOptionInput],
) -> Result<Vec<NormalizedPollOption>, AppError> {
    if !(POLL_MIN_OPTIONS..=POLL_MAX_OPTIONS).contains(&options.len()) {
        return Err(AppError::validation(
            "options",
            "range",
            "A poll must have between 2 and 10 options.",
        ));
    }

    let mut seen_labels = BTreeSet::new();
    let mut normalized = Vec::with_capacity(options.len());
    let mut correct_count = 0_usize;

    for (idx, item) in options.iter().enumerate() {
        let label = clean_single_line(&item.label).map_err(|_| {
            AppError::validation(
                "options",
                "invalid_characters",
                "Poll option labels must be single-line without control characters.",
            )
        })?;
        let trimmed = label.trim().to_string();
        let len = trimmed.chars().count();
        if !(POLL_OPTION_LABEL_MIN_LEN..=POLL_OPTION_LABEL_MAX_LEN).contains(&len) {
            return Err(AppError::validation(
                "options",
                "length",
                "Each poll option label must be between 1 and 160 characters.",
            ));
        }
        let dedupe_key = trimmed.to_lowercase();
        if !seen_labels.insert(dedupe_key) {
            return Err(AppError::validation(
                "options",
                "duplicate",
                "Poll option labels must be distinct.",
            ));
        }
        if item.is_correct {
            if kind != PollKind::Quiz {
                return Err(AppError::validation(
                    "options",
                    "invalid",
                    "Only quiz polls may mark options as correct.",
                ));
            }
            correct_count += 1;
        }
        let display_order = i16::try_from(idx).map_err(|_| {
            AppError::validation("options", "range", "Poll option index out of range.")
        })?;
        normalized.push(NormalizedPollOption {
            label: trimmed,
            display_order,
            is_correct: item.is_correct,
        });
    }

    if kind == PollKind::Quiz {
        if correct_count == 0 || correct_count >= normalized.len() {
            return Err(AppError::validation(
                "options",
                "quiz_answer_key",
                "Quiz polls must mark at least one, and not all, options as correct.",
            ));
        }
    }

    Ok(normalized)
}

/// Evaluate exact set match between a quiz's correct options and a voter's selected options.
#[must_use]
pub fn is_quiz_selection_correct(correct_option_ids: &[i64], selected_option_ids: &[i64]) -> bool {
    if correct_option_ids.is_empty() || correct_option_ids.len() != selected_option_ids.len() {
        return false;
    }
    let correct: BTreeSet<i64> = correct_option_ids.iter().copied().collect();
    let selected: BTreeSet<i64> = selected_option_ids.iter().copied().collect();
    correct == selected
}

impl Model {
    /// Parse the persisted `poll_kind`.
    ///
    /// # Errors
    /// Returns [`AppError::Internal`] if the database column holds an unexpected value.
    pub fn kind_enum(&self) -> Result<PollKind, AppError> {
        PollKind::from_str(&self.poll_kind).map_err(|_| {
            AppError::Internal(format!(
                "unexpected event_polls.poll_kind `{}`",
                self.poll_kind
            ))
        })
    }

    /// Parse the persisted `eligibility_mode`.
    ///
    /// # Errors
    /// Returns [`AppError::Internal`] if the database column holds an unexpected value.
    pub fn eligibility_enum(&self) -> Result<PollEligibilityMode, AppError> {
        PollEligibilityMode::from_str(&self.eligibility_mode).map_err(|_| {
            AppError::Internal(format!(
                "unexpected event_polls.eligibility_mode `{}`",
                self.eligibility_mode
            ))
        })
    }

    /// Parse the persisted `results_visibility`.
    ///
    /// # Errors
    /// Returns [`AppError::Internal`] if the database column holds an unexpected value.
    pub fn results_visibility_enum(&self) -> Result<PollResultsVisibility, AppError> {
        PollResultsVisibility::from_str(&self.results_visibility).map_err(|_| {
            AppError::Internal(format!(
                "unexpected event_polls.results_visibility `{}`",
                self.results_visibility
            ))
        })
    }

    /// Parse the persisted `status`.
    ///
    /// # Errors
    /// Returns [`AppError::Internal`] if the database column holds an unexpected value.
    pub fn status_enum(&self) -> Result<PollStatus, AppError> {
        PollStatus::from_str(&self.status)
    }

    /// Find one poll scoped to an event by public UUID.
    ///
    /// # Errors
    /// Propagates database errors.
    pub async fn find_by_event_and_pid<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        poll_pid: Uuid,
    ) -> Result<Option<Self>, AppError> {
        Ok(Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::Pid.eq(poll_pid))
            .one(db)
            .await?)
    }

    /// Lock one poll row `FOR UPDATE` scoped to `event_id` and `poll_pid`.
    ///
    /// # Errors
    /// Propagates database errors including lock timeout.
    pub async fn find_by_event_and_pid_for_update(
        tx: &DatabaseTransaction,
        event_id: i64,
        poll_pid: Uuid,
    ) -> Result<Option<Self>, AppError> {
        Ok(Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::Pid.eq(poll_pid))
            .lock_exclusive()
            .one(tx)
            .await?)
    }

    /// List all polls for an event in organizer order (`display_order ASC, id ASC`).
    ///
    /// # Errors
    /// Propagates database errors.
    pub async fn list_all_for_event<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
    ) -> Result<Vec<Self>, AppError> {
        Ok(Entity::find()
            .filter(Column::EventId.eq(event_id))
            .order_by_asc(Column::DisplayOrder)
            .order_by_asc(Column::Id)
            .all(db)
            .await?)
    }

    /// List participant-visible polls (`status IN ('open', 'closed')`), ordered with open polls
    /// first (`display_order ASC, id ASC`).
    ///
    /// # Errors
    /// Propagates database errors.
    pub async fn list_participant_visible_for_event<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
    ) -> Result<Vec<Self>, AppError> {
        Ok(Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::Status.is_in(["open", "closed"]))
            .order_by_desc(Column::Status) // "open" > "closed" lexicographically
            .order_by_asc(Column::DisplayOrder)
            .order_by_asc(Column::Id)
            .all(db)
            .await?)
    }

    /// Count all non-deleted poll rows on an event (used to enforce `MAX_POLLS_PER_EVENT = 50`).
    ///
    /// # Errors
    /// Propagates database errors.
    pub async fn count_for_event<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
    ) -> Result<u64, AppError> {
        Ok(Entity::find()
            .filter(Column::EventId.eq(event_id))
            .count(db)
            .await?)
    }

    /// Atomically increment `state_version` and `updated_at` inside a transaction that already
    /// holds `FOR UPDATE` on the poll row.
    ///
    /// # Errors
    /// Propagates database errors.
    pub async fn bump_state_version_in_tx(
        tx: &DatabaseTransaction,
        poll_id: i64,
        now: DateTimeWithTimeZone,
    ) -> Result<(), AppError> {
        tx.execute(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE event_polls SET state_version = state_version + 1, updated_at = $2 WHERE id = $1",
            vec![poll_id.into(), now.into()],
        ))
        .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opt(label: &str, is_correct: bool) -> PollOptionInput {
        PollOptionInput {
            label: label.to_string(),
            is_correct,
        }
    }

    #[test]
    fn validates_option_count_bounds_and_uniqueness() {
        assert!(validate_poll_options(PollKind::SingleChoice, &[opt("Only one", false)]).is_err());

        let two = vec![opt("Option A", false), opt("Option B", false)];
        let parsed = validate_poll_options(PollKind::SingleChoice, &two).expect("2 options valid");
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].display_order, 0);
        assert_eq!(parsed[1].display_order, 1);

        let ten: Vec<_> = (1..=10).map(|i| opt(&format!("Opt {i}"), false)).collect();
        assert!(validate_poll_options(PollKind::MultiChoice, &ten).is_ok());

        let eleven: Vec<_> = (1..=11).map(|i| opt(&format!("Opt {i}"), false)).collect();
        assert!(validate_poll_options(PollKind::MultiChoice, &eleven).is_err());

        let dup = vec![opt(" Rust ", false), opt("rust", false)];
        assert!(validate_poll_options(PollKind::SingleChoice, &dup).is_err());
    }

    #[test]
    fn validates_quiz_answer_keys_and_non_quiz_rejection() {
        let no_correct = vec![opt("A", false), opt("B", false)];
        assert!(validate_poll_options(PollKind::Quiz, &no_correct).is_err());

        let all_correct = vec![opt("A", true), opt("B", true)];
        assert!(validate_poll_options(PollKind::Quiz, &all_correct).is_err());

        let valid_quiz = vec![opt("A", true), opt("B", false), opt("C", false)];
        assert!(validate_poll_options(PollKind::Quiz, &valid_quiz).is_ok());

        assert!(validate_poll_options(PollKind::SingleChoice, &valid_quiz).is_err());
        assert!(validate_poll_options(PollKind::MultiChoice, &valid_quiz).is_err());
    }

    #[test]
    fn validates_selection_bounds_and_exact_quiz_scoring() {
        assert_eq!(
            resolve_selection_bounds(PollKind::SingleChoice, None, None, 4).unwrap(),
            (false, 1)
        );
        assert!(resolve_selection_bounds(PollKind::SingleChoice, Some(true), None, 4).is_err());
        assert!(resolve_selection_bounds(PollKind::SingleChoice, Some(false), Some(2), 4).is_err());

        assert_eq!(
            resolve_selection_bounds(PollKind::MultiChoice, None, None, 4).unwrap(),
            (true, 4)
        );
        assert!(resolve_selection_bounds(PollKind::MultiChoice, Some(false), None, 4).is_err());
        assert!(resolve_selection_bounds(PollKind::MultiChoice, Some(true), Some(5), 4).is_err());
        assert!(resolve_selection_bounds(PollKind::MultiChoice, Some(true), Some(1), 4).is_err());

        assert_eq!(
            resolve_selection_bounds(PollKind::Quiz, Some(true), Some(2), 3).unwrap(),
            (true, 2)
        );

        assert!(is_quiz_selection_correct(&[10, 20], &[20, 10]));
        assert!(!is_quiz_selection_correct(&[10, 20], &[10]));
        assert!(!is_quiz_selection_correct(&[10, 20], &[10, 30]));
        assert!(!is_quiz_selection_correct(&[], &[10]));
    }
}
