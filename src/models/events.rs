//! Event model (design 6.6). Content rules live in the request DTOs; the database CHECK
//! constraints are the last line of defence.

use std::str::FromStr;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_clone_title_from() {
        assert_eq!(
            Model::default_clone_title_from("FCAJ Sharing #12"),
            "FCAJ Sharing #12 (copy)"
        );
        // 193 chars + the 7-character suffix = 200.
        let long_title = "a".repeat(193);
        assert_eq!(
            Model::default_clone_title_from(&long_title),
            format!("{long_title} (copy)")
        );
        // 194 chars should be truncated.
        let too_long_title = "a".repeat(194);
        assert_eq!(
            Model::default_clone_title_from(&too_long_title),
            format!("{} (copy)", "a".repeat(193))
        );
        // Multibyte characters remain intact.
        let vietnamese = "First special event";
        assert_eq!(
            Model::default_clone_title_from(vietnamese),
            format!("{vietnamese} (copy)")
        );
    }

    fn base() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-12-20T09:00:00Z")
            .unwrap()
            .to_utc()
    }

    fn schedule() -> EventSchedule {
        let starts_at = base();
        EventSchedule {
            registration_opens_at: Some(starts_at - Duration::days(10)),
            registration_closes_at: Some(starts_at - Duration::days(4)),
            starts_at,
            speaker_applications_enabled: true,
            speaker_application_closes_at: Some(starts_at - Duration::days(6)),
        }
    }

    /// `(field, code)` pairs of a `validation_failed` error.
    fn violations(err: &AppError) -> Vec<(String, String)> {
        let AppError::ValidationFailed(value) = err else {
            panic!("expected validation_failed, got {err:?}");
        };
        let mut out = Vec::new();
        for (field, items) in value.as_object().expect("object") {
            for item in items.as_array().expect("array") {
                out.push((field.clone(), item["code"].as_str().unwrap().to_string()));
            }
        }
        out.sort();
        out
    }

    fn event_model(status: &str, starts_at: DateTime<Utc>, ends_at: DateTime<Utc>) -> Model {
        let now = base().fixed_offset();
        Model {
            id: 1,
            pid: Uuid::nil(),
            title: "Event".into(),
            description: "d".into(),
            starts_at: starts_at.fixed_offset(),
            ends_at: ends_at.fixed_offset(),
            timezone: "Asia/Ho_Chi_Minh".into(),
            location_type: "online".into(),
            venue_name: None,
            venue_address: None,
            online_url: None,
            capacity: 10,
            registered_count: 0,
            registration_closes_at: None,
            speaker_id: None,
            created_by: 1,
            status: status.into(),
            published_at: Some(now),
            cancelled_at: None,
            cancellation_reason: None,
            completed_at: None,
            created_at: now,
            updated_at: now,
            speaker_applications_enabled: false,
            speaker_application_closes_at: None,
            speaker_materials_closes_at: None,
            max_speakers: None,
            approved_speaker_count: 0,
            schedule_revision: 0,
            venue_capacity_limit: 10,
            banner_version: 0,
            registration_opens_at: None,
            selection_criteria_note: None,
            finalized_at: None,
            finalized_by: None,
            finalize_reminder_sent_at: None,
            recap_markdown: None,
            recording_url: None,
            series_id: None,
            topic_tags: Vec::new(),
            qa_enabled: true,
            qa_require_check_in: false,
            rsvp_reconfirmation_enabled: true,
            rsvp_reconfirmation_lead_hours: 48,
            rsvp_reconfirmation_auto_release_enabled: false,
            rsvp_reconfirmation_deadline_hours: None,
            networking_directory_enabled: true,
            live_engagement_enabled: true,
        }
    }

    #[test]
    fn live_interaction_window_opens_with_check_in_and_closes_at_the_end() {
        let starts_at = base();
        let ends_at = starts_at + Duration::hours(3);
        let event = event_model("published", starts_at, ends_at);
        assert_eq!(
            event.live_interaction_opens_at(),
            starts_at - Duration::hours(2)
        );

        let before = starts_at - Duration::hours(2) - Duration::seconds(1);
        assert_eq!(
            event.live_interaction_closed_reason(before),
            Some("not_started")
        );
        assert!(!event.is_live_interaction_open(before));
        assert!(matches!(
            event.ensure_live_interaction_open(before),
            Err(AppError::LiveInteractionClosed {
                reason: "not_started"
            })
        ));

        for inside in [
            starts_at - Duration::hours(2),
            starts_at,
            ends_at - Duration::seconds(1),
        ] {
            assert_eq!(event.live_interaction_closed_reason(inside), None);
            assert!(event.is_live_interaction_open(inside));
            assert!(event.ensure_live_interaction_open(inside).is_ok());
        }

        assert_eq!(event.live_interaction_closed_reason(ends_at), Some("ended"));
        assert!(matches!(
            event.ensure_live_interaction_open(ends_at),
            Err(AppError::LiveInteractionClosed { reason: "ended" })
        ));

        // Only a published event reports the window as open; the flags are the callers' concern.
        let completed = event_model("completed", starts_at, ends_at);
        assert!(!completed.is_live_interaction_open(starts_at));
    }

    #[test]
    fn schedule_accepts_the_curated_relations() {
        assert!(validate_schedule(&schedule()).is_ok());
        // closes == starts is allowed (`registration_closes_at <= starts_at`).
        let mut s = schedule();
        s.registration_closes_at = Some(s.starts_at);
        s.speaker_application_closes_at = Some(s.starts_at);
        assert!(validate_schedule(&s).is_ok());
        // Speaker deadline equal to the attendee deadline is allowed (`<=`).
        let mut s = schedule();
        s.speaker_application_closes_at = s.registration_closes_at;
        assert!(validate_schedule(&s).is_ok());
        // Every field is optional.
        let mut s = schedule();
        s.registration_opens_at = None;
        s.registration_closes_at = None;
        s.speaker_application_closes_at = None;
        assert!(validate_schedule(&s).is_ok());
    }

    #[test]
    fn schedule_rejects_open_not_before_close() {
        let mut s = schedule();
        s.registration_opens_at = s.registration_closes_at;
        let err = validate_schedule(&s).unwrap_err();
        assert_eq!(
            violations(&err),
            vec![(
                "registration_opens_at".to_string(),
                "not_before_registration_closes_at".to_string()
            )]
        );
        s.registration_opens_at = Some(s.registration_closes_at.unwrap() + Duration::hours(1));
        assert!(validate_schedule(&s).is_err());
    }

    #[test]
    fn schedule_rejects_close_after_start() {
        let mut s = schedule();
        s.registration_closes_at = Some(s.starts_at + Duration::minutes(1));
        s.speaker_application_closes_at = None;
        let err = validate_schedule(&s).unwrap_err();
        assert_eq!(
            violations(&err),
            vec![(
                "registration_closes_at".to_string(),
                "deadline_after_start".to_string()
            )]
        );
    }

    #[test]
    fn schedule_rejects_speaker_deadline_after_attendee_deadline_only_when_enabled() {
        let mut s = schedule();
        s.speaker_application_closes_at =
            Some(s.registration_closes_at.unwrap() + Duration::seconds(1));
        let err = validate_schedule(&s).unwrap_err();
        assert_eq!(
            violations(&err),
            vec![(
                "speaker_application_closes_at".to_string(),
                "after_registration_closes_at".to_string()
            )]
        );
        // Disabled speakers: the relation is not enforced.
        s.speaker_applications_enabled = false;
        assert!(validate_schedule(&s).is_ok());
        // Without an attendee deadline there is nothing to compare with.
        s.speaker_applications_enabled = true;
        s.registration_closes_at = None;
        assert!(validate_schedule(&s).is_ok());
    }

    #[test]
    fn venue_capacity_limit_must_cover_the_target() {
        assert!(validate_venue_capacity_limit(50, 50).is_ok());
        assert!(validate_venue_capacity_limit(50, 80).is_ok());
        assert!(validate_venue_capacity_limit(1, 100_000).is_ok());
        let err = validate_venue_capacity_limit(50, 49).unwrap_err();
        assert_eq!(
            violations(&err),
            vec![(
                "venue_capacity_limit".to_string(),
                "below_capacity".to_string()
            )]
        );
        let err = validate_venue_capacity_limit(5, 0).unwrap_err();
        assert!(violations(&err)
            .iter()
            .any(|(f, c)| f == "venue_capacity_limit" && c == "range"));
        let err = validate_venue_capacity_limit(5, 100_001).unwrap_err();
        assert!(violations(&err)
            .iter()
            .any(|(f, c)| f == "venue_capacity_limit" && c == "range"));
    }

    fn counts() -> CapacityCounts {
        CapacityCounts {
            capacity: 10,
            registered_count: 8,
            venue_capacity_limit: 15,
            approved_speaker_count: 2,
            max_speakers: Some(3),
        }
    }

    #[test]
    fn warnings_are_empty_while_everything_fits() {
        // 8 + 2 = 10 <= N; 8 + 2 + 2 = 12 <= 15.
        let w = capacity_warnings(&counts(), 2, 0);
        assert_eq!(w, CapacityWarnings::default());
        assert!(w.is_empty());
        assert!(w.codes().is_empty());
    }

    #[test]
    fn over_target_is_reported_independently_of_the_room() {
        let w = capacity_warnings(&counts(), 3, 0);
        assert!(w.over_target);
        assert!(!w.over_room);
        assert!(!w.over_speaker_limit);
        assert_eq!(w.codes(), vec!["over_target"]);
    }

    #[test]
    fn over_room_counts_registered_attendees_and_approved_speakers() {
        // 8 + 5 + 2 = 15 is exactly the limit: allowed.
        assert!(!capacity_warnings(&counts(), 5, 0).over_room);
        // 8 + 6 + 2 = 16 > 15.
        let w = capacity_warnings(&counts(), 6, 0);
        assert!(w.over_room);
        assert!(w.over_target);
        assert_eq!(w.codes(), vec!["over_target", "over_room"]);
        // Speakers use room seats too: 8 + 0 + 2 + 6 > 15.
        let mut c = counts();
        c.max_speakers = None;
        let w = capacity_warnings(&c, 0, 6);
        assert!(w.over_room);
        assert!(!w.over_target);
    }

    #[test]
    fn over_speaker_limit_only_with_a_maximum() {
        // 2 + 1 = 3 <= 3.
        assert!(!capacity_warnings(&counts(), 0, 1).over_speaker_limit);
        // 2 + 2 = 4 > 3.
        let w = capacity_warnings(&counts(), 0, 2);
        assert!(w.over_speaker_limit);
        assert_eq!(w.codes(), vec!["over_speaker_limit"]);
        let mut c = counts();
        c.max_speakers = None;
        assert!(!capacity_warnings(&c, 0, 50).over_speaker_limit);
    }

    #[test]
    fn speaker_approval_net_of_the_freed_attendee_seat() {
        // The speaker was a registered attendee: -1 attendee, +1 speaker keeps the room total.
        let mut c = counts();
        c.registered_count = 8;
        c.venue_capacity_limit = 10; // 8 + 2 = 10 is full
        let w = capacity_warnings(&c, -1, 1);
        assert!(!w.over_room);
        assert!(!w.over_target, "a freed seat can never trigger over_target");
        // Without a freed seat the same approval would overflow the room.
        assert!(capacity_warnings(&c, 0, 1).over_room);
    }

    #[test]
    fn nothing_incoming_never_warns() {
        let mut c = counts();
        c.registered_count = 40; // already far over the target and the room
        assert!(capacity_warnings(&c, 0, 0).is_empty());
    }
}

use chrono::{DateTime, Duration, Utc};
use loco_rs::{model::query::PageResponse, prelude::*};
use sea_orm::{
    sea_query::{Expr, NullOrdering},
    DatabaseTransaction, DbBackend, FromQueryResult, Order, QuerySelect, Statement,
    TransactionTrait, Value,
};
use serde_json::json;
use uuid::Uuid;

pub use super::_entities::events::{self, ActiveModel, Column, Entity, Model};
use crate::{
    errors::AppError,
    extractors::listing::{invalid_sort, PageParams},
    models::event_tickets::CHECK_IN_EARLY_HOURS,
    services::fetch_page,
};

pub const MAX_OVERLAP_DAYS: i64 = 62;
pub const CAPACITY_MIN: i32 = 1;
pub const CAPACITY_MAX: i32 = 100_000;
/// Room limits share the capacity range (`ck_events_venue_capacity_limit_range`).
pub const VENUE_CAPACITY_LIMIT_MIN: i32 = 1;
pub const VENUE_CAPACITY_LIMIT_MAX: i32 = 100_000;
/// `selection_criteria_note` is free text, reference only (`ck_events_selection_criteria_note`).
pub const SELECTION_CRITERIA_NOTE_MAX_LENGTH: usize = 2000;

/// The time fields whose relations the curated model constrains (plan 2.1):
/// `registration_opens_at < registration_closes_at <= starts_at`, and, while speakers are
/// enabled, `speaker_application_closes_at <= registration_closes_at`. The same rules are
/// enforced by `ck_events_registration_window`, `ck_events_deadlines` and
/// `ck_events_speaker_deadline_order`.
#[derive(Debug, Clone, Copy)]
pub struct EventSchedule {
    pub registration_opens_at: Option<DateTime<Utc>>,
    pub registration_closes_at: Option<DateTime<Utc>>,
    pub starts_at: DateTime<Utc>,
    pub speaker_applications_enabled: bool,
    pub speaker_application_closes_at: Option<DateTime<Utc>>,
}

/// Check the schedule relations.
///
/// # Errors
/// `validation_failed` listing every broken relation under its field, each with a specific code:
/// `not_before_registration_closes_at`, `deadline_after_start`, `after_registration_closes_at`.
pub fn validate_schedule(schedule: &EventSchedule) -> Result<(), AppError> {
    let mut fields = serde_json::Map::new();
    let mut push = |field: &str, code: &str, message: &str| {
        fields
            .entry(field.to_string())
            .or_insert_with(|| json!([]))
            .as_array_mut()
            .expect("array")
            .push(json!({ "code": code, "message": message }));
    };
    if let (Some(opens), Some(closes)) = (
        schedule.registration_opens_at,
        schedule.registration_closes_at,
    ) {
        if opens >= closes {
            push(
                "registration_opens_at",
                "not_before_registration_closes_at",
                "Registration opening time must be before the closing time.",
            );
        }
    }
    if schedule
        .registration_closes_at
        .is_some_and(|closes| closes > schedule.starts_at)
    {
        push(
            "registration_closes_at",
            "deadline_after_start",
            "The registration closing time must not be after the event start time.",
        );
    }
    if schedule.speaker_applications_enabled {
        if let (Some(speaker), Some(closes)) = (
            schedule.speaker_application_closes_at,
            schedule.registration_closes_at,
        ) {
            if speaker > closes {
                push(
                    "speaker_application_closes_at",
                    "after_registration_closes_at",
                    "The speaker proposal deadline must not be after the attendee registration deadline.",
                );
            }
        }
    }
    if fields.is_empty() {
        Ok(())
    } else {
        Err(AppError::ValidationFailed(serde_json::Value::Object(
            fields,
        )))
    }
}

/// `venue_capacity_limit` is required and must cover the public target `capacity`.
///
/// # Errors
/// `validation_failed` on `venue_capacity_limit` with code `range` or `below_capacity`.
pub fn validate_venue_capacity_limit(capacity: i32, limit: i32) -> Result<(), AppError> {
    if !(VENUE_CAPACITY_LIMIT_MIN..=VENUE_CAPACITY_LIMIT_MAX).contains(&limit) {
        return Err(AppError::validation(
            "venue_capacity_limit",
            "range",
            "The room capacity limit must be between 1 and 100,000.",
        ));
    }
    if limit < capacity {
        return Err(AppError::validation(
            "venue_capacity_limit",
            "below_capacity",
            "The room capacity limit must not be lower than the target capacity.",
        ));
    }
    Ok(())
}

/// The counters a capacity warning needs. Capacity is advisory: approvals are never blocked,
/// the API answers `409 confirmation_required` with these warnings instead (`INV-07`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CapacityCounts {
    /// Public target `N` (`events.capacity`).
    pub capacity: i32,
    pub registered_count: i32,
    pub venue_capacity_limit: i32,
    pub approved_speaker_count: i32,
    pub max_speakers: Option<i32>,
}

/// Soft limits an action would exceed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CapacityWarnings {
    pub over_target: bool,
    pub over_room: bool,
    pub over_speaker_limit: bool,
}

impl CapacityWarnings {
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        !(self.over_target || self.over_room || self.over_speaker_limit)
    }

    /// Stable warning codes in API order: `over_target`, `over_room`, `over_speaker_limit`.
    #[must_use]
    pub fn codes(&self) -> Vec<&'static str> {
        let mut codes = Vec::new();
        if self.over_target {
            codes.push("over_target");
        }
        if self.over_room {
            codes.push("over_room");
        }
        if self.over_speaker_limit {
            codes.push("over_speaker_limit");
        }
        codes
    }
}

/// Shared warnings helper for approve, manual add and speaker approval (plan 2.1).
///
/// `incoming_attendees` may be negative (a speaker approval frees the person's registered
/// seat); `incoming_speakers` is `1` for a speaker approval.
/// - `over_target`: `incoming_attendees > 0` and `registered + incoming > capacity`.
/// - `over_room`: the room total grows (`incoming_attendees + incoming_speakers > 0`) and
///   `registered + incoming_attendees + approved_speakers + incoming_speakers > limit`.
/// - `over_speaker_limit`: `incoming_speakers > 0`, a maximum is set and
///   `approved_speakers + incoming_speakers > max_speakers`.
#[must_use]
pub fn capacity_warnings(
    counts: &CapacityCounts,
    incoming_attendees: i32,
    incoming_speakers: i32,
) -> CapacityWarnings {
    let registered = i64::from(counts.registered_count);
    let attendees = i64::from(incoming_attendees);
    let speakers = i64::from(incoming_speakers);
    let approved = i64::from(counts.approved_speaker_count);
    CapacityWarnings {
        over_target: incoming_attendees > 0 && registered + attendees > i64::from(counts.capacity),
        over_room: attendees + speakers > 0
            && registered + attendees + approved + speakers
                > i64::from(counts.venue_capacity_limit),
        over_speaker_limit: incoming_speakers > 0
            && counts
                .max_speakers
                .is_some_and(|max| approved + speakers > i64::from(max)),
    }
}

/// Ticket gating reconciliation (§19.3.10): tickets must exist only for confirmed participations.
/// The count must be `0` on a healthy database.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TicketGatingReport {
    pub premature_tickets_on_unconfirmed_rows: i64,
}

impl TicketGatingReport {
    #[must_use]
    pub const fn is_clean(&self) -> bool {
        self.premature_tickets_on_unconfirmed_rows == 0
    }
}

pub(crate) const PUBLIC_STATUSES: [&str; 3] = [
    EventStatus::Published.as_str(),
    EventStatus::Completed.as_str(),
    EventStatus::Cancelled.as_str(),
];

/// Which list a filter is for (E11).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListScope {
    /// `GET /events`: no drafts, defaults to upcoming published events.
    Public,
    /// `GET /admin/events`: every status, no defaults.
    Own,
}

#[derive(Debug, Clone)]
pub struct OrphanedSubmissionFileObject {
    pub file_pid: Uuid,
    pub object_key: String,
}

/// Result of [`Model::complete_past_with_outbox`]: transitioned count plus newly queued outbox IDs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CompletedEventsOutcome {
    pub completed_count: u64,
    pub outbox_event_ids: Vec<i64>,
    pub completed_event_pids: Vec<Uuid>,
    /// Ledger rows the contribution hook wrote; publish after commit.
    pub contribution_changes: crate::services::contributions::ContributionChangeSet,
}

#[derive(Debug, Clone)]
pub struct CloneEventInput {
    pub title: Option<String>,
    pub starts_at: DateTime<Utc>,
    pub ends_at: Option<DateTime<Utc>>,
    pub include_prep_checklist: bool,
    pub include_sponsors: bool,
    pub include_volunteer_roles: bool,
}

/// Requested status selection on an event listing query.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EventStatusSelection {
    #[default]
    AnyInternal,
    Exact(EventStatus),
    AllPublic,
}

/// How `from` and `to` filter event timestamps on a listing query.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EventDateMode {
    #[default]
    Starts,
    Overlap,
}

impl EventDateMode {
    /// `starts` (default) or `overlap`.
    ///
    /// # Errors
    /// `validation_failed` on `date_mode` for any other value.
    pub fn parse(value: Option<&str>) -> Result<Self, AppError> {
        match value {
            None | Some("starts") => Ok(Self::Starts),
            Some("overlap") => Ok(Self::Overlap),
            Some(_) => Err(AppError::validation(
                "date_mode",
                "invalid_date_mode",
                "The date_mode value is invalid.",
            )),
        }
    }
}

/// `sort` of the event lists. `id` is always the tiebreak.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EventSort {
    #[default]
    StartsAtAsc,
    StartsAtDesc,
    PublishedAtAsc,
    PublishedAtDesc,
    CheckInPriority,
}

impl EventSort {
    /// `starts_at` (default), `-starts_at`, `published_at` or `-published_at`.
    ///
    /// # Errors
    /// `validation_failed` on `sort` for any other value.
    pub fn parse(value: Option<&str>) -> Result<Self, AppError> {
        match value {
            None | Some("starts_at") => Ok(Self::StartsAtAsc),
            Some("-starts_at") => Ok(Self::StartsAtDesc),
            Some("published_at") => Ok(Self::PublishedAtAsc),
            Some("-published_at") => Ok(Self::PublishedAtDesc),
            Some(_) => Err(invalid_sort()),
        }
    }
}

/// Apply the check-in desk's ordering before pagination, including on queries joined to events.
pub(crate) fn order_by_check_in_priority<Q: QueryOrder>(query: Q) -> Q {
    let opens_at = format!(r#""events"."starts_at" - interval '{CHECK_IN_EARLY_HOURS} hours'"#);
    let eligible = format!(
        r#""events"."status" = 'published' AND "events"."ends_at" > {opens_at} AND "events"."ends_at" > CURRENT_TIMESTAMP"#
    );
    // In PostgreSQL CURRENT_TIMESTAMP is a single instant throughout the transaction.
    query
        .order_by_asc(Expr::cust(format!(
            "CASE WHEN {eligible} THEN CASE WHEN {opens_at} <= CURRENT_TIMESTAMP THEN 0 ELSE 1 END ELSE 2 END"
        )))
        .order_by_asc(Expr::cust(format!(
            "CASE WHEN {eligible} THEN {opens_at} END"
        )))
        .order_by_desc(Column::StartsAt)
        .order_by_desc(Column::Id)
}

/// Validate and normalize up to 10 lowercase event topic tags (`ck_events_topic_tags`).
pub fn sanitize_event_topic_tags(raw: Vec<String>) -> Result<Vec<String>, AppError> {
    let mut cleaned: Vec<String> = Vec::with_capacity(raw.len());
    for entry in raw {
        let trimmed = entry.trim().to_ascii_lowercase();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.contains(['\r', '\n']) {
            return Err(AppError::validation(
                "topic_tags",
                "invalid_tag",
                "Topic tag must be 2 to 50 lowercase characters without line breaks.",
            ));
        }
        let len = trimmed.chars().count();
        if !(2..=50).contains(&len) {
            return Err(AppError::validation(
                "topic_tags",
                "invalid_tag",
                "Topic tag must be 2 to 50 lowercase characters without line breaks.",
            ));
        }
        if !cleaned.iter().any(|existing| existing == &trimmed) {
            cleaned.push(trimmed);
        }
    }
    if cleaned.len() > 10 {
        return Err(AppError::validation(
            "topic_tags",
            "too_many_tags",
            "An event can have at most 10 topic tags.",
        ));
    }
    Ok(cleaned)
}

/// Query parameters as received (strings), before parsing.
#[derive(Debug, Default)]
pub struct RawEventFilter {
    pub status: Option<String>,
    pub date_mode: Option<String>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub location_type: Option<String>,
    pub q: Option<String>,
    pub sort: Option<String>,
    pub series: Option<String>,
    pub tag: Option<String>,
}

/// Parsed filters of an event list.
#[derive(Debug, Default)]
pub struct EventFilter {
    pub status: EventStatusSelection,
    pub date_mode: EventDateMode,
    pub from: Option<DateTime<Utc>>,
    pub to: Option<DateTime<Utc>>,
    pub location_type: Option<LocationType>,
    /// Raw search text (2-100 chars); escaped when the query is built.
    pub q: Option<String>,
    pub folded_pattern: Option<String>,
    pub sort: EventSort,
    pub series: Option<String>,
    pub tag: Option<String>,
}

fn invalid_status() -> AppError {
    AppError::validation("status", "invalid_status", "The status value is invalid.")
}

fn parse_time(field: &str, raw: Option<&str>) -> Result<Option<DateTime<Utc>>, AppError> {
    raw.map(|v| {
        DateTime::parse_from_rfc3339(v)
            .map(|t| t.to_utc())
            .map_err(|_| {
                AppError::validation(
                    field,
                    "invalid_datetime",
                    "The value must use RFC 3339 format.",
                )
            })
    })
    .transpose()
}

fn validate_overlap_bounds(
    from: Option<DateTime<Utc>>,
    to: Option<DateTime<Utc>>,
) -> Result<(DateTime<Utc>, DateTime<Utc>), AppError> {
    let (from, to) = match (from, to) {
        (None, None) => {
            return Err(AppError::ValidationFailed(json!({
                "from": [{ "code": "required", "message": "The from parameter is required when date_mode=overlap." }],
                "to": [{ "code": "required", "message": "The to parameter is required when date_mode=overlap." }],
            })));
        }
        (None, Some(_)) => {
            return Err(AppError::validation(
                "from",
                "required",
                "The from parameter is required when date_mode=overlap.",
            ));
        }
        (Some(_), None) => {
            return Err(AppError::validation(
                "to",
                "required",
                "The to parameter is required when date_mode=overlap.",
            ));
        }
        (Some(from), Some(to)) => (from, to),
    };
    if to <= from {
        return Err(AppError::validation(
            "to",
            "invalid_date_range",
            "The to value must be after from.",
        ));
    }
    if to.signed_duration_since(from) > Duration::days(MAX_OVERLAP_DAYS) {
        return Err(AppError::validation(
            "to",
            "range_too_large",
            "The overlap period must not exceed 62 days.",
        ));
    }
    Ok((from, to))
}

impl EventFilter {
    /// Parse and apply the listing rules for `scope`.
    ///
    /// # Errors
    /// `validation_failed` on `status` (unknown, `draft` on the public list, or `all` on the
    /// admin list), `date_mode`, `from`, `to`, `location_type`, or `sort`.
    pub fn parse(scope: ListScope, raw: RawEventFilter) -> Result<Self, AppError> {
        let status = match (scope, raw.status.as_deref()) {
            (ListScope::Public, None) => EventStatusSelection::Exact(EventStatus::Published),
            (ListScope::Public, Some("all")) => EventStatusSelection::AllPublic,
            (ListScope::Public, Some("draft")) => return Err(invalid_status()),
            (ListScope::Public, Some(v)) => {
                EventStatusSelection::Exact(EventStatus::from_str(v).map_err(|_| invalid_status())?)
            }
            (ListScope::Own, None) => EventStatusSelection::AnyInternal,
            (ListScope::Own, Some("all")) => return Err(invalid_status()),
            (ListScope::Own, Some(v)) => {
                EventStatusSelection::Exact(EventStatus::from_str(v).map_err(|_| invalid_status())?)
            }
        };
        let date_mode = EventDateMode::parse(raw.date_mode.as_deref())?;
        let mut from = parse_time("from", raw.from.as_deref())?;
        let mut to = parse_time("to", raw.to.as_deref())?;
        match date_mode {
            EventDateMode::Starts => {
                if scope == ListScope::Public
                    && from.is_none()
                    && status == EventStatusSelection::Exact(EventStatus::Published)
                {
                    from = Some(Utc::now());
                }
            }
            EventDateMode::Overlap => {
                let (valid_from, valid_to) = validate_overlap_bounds(from, to)?;
                from = Some(valid_from);
                to = Some(valid_to);
            }
        }
        let location_type = raw
            .location_type
            .as_deref()
            .map(|v| {
                LocationType::from_str(v).map_err(|_| {
                    AppError::validation(
                        "location_type",
                        "invalid_location_type",
                        "The location_type value is invalid.",
                    )
                })
            })
            .transpose()?;

        let (q, folded_pattern) = if let Some(q) = raw.q {
            let (folded, _) = crate::extractors::listing::parse_vn_search_patterns(&q)?;
            (Some(q), Some(folded))
        } else {
            (None, None)
        };

        let series = raw
            .series
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_ascii_lowercase());
        let tag = raw
            .tag
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_ascii_lowercase());

        Ok(Self {
            status,
            date_mode,
            from,
            to,
            location_type,
            q,
            folded_pattern,
            sort: match (scope, raw.sort.as_deref()) {
                (ListScope::Own, Some("check_in_priority")) => EventSort::CheckInPriority,
                (_, sort) => EventSort::parse(sort)?,
            },
            series,
            tag,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventStatus {
    Draft,
    Published,
    Cancelled,
    Completed,
}

impl EventStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Published => "published",
            Self::Cancelled => "cancelled",
            Self::Completed => "completed",
        }
    }
}

impl FromStr for EventStatus {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "draft" => Ok(Self::Draft),
            "published" => Ok(Self::Published),
            "cancelled" => Ok(Self::Cancelled),
            "completed" => Ok(Self::Completed),
            other => Err(AppError::Internal(format!(
                "unknown event status in database: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocationType {
    InPerson,
    Online,
    Hybrid,
}

impl LocationType {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InPerson => "in_person",
            Self::Online => "online",
            Self::Hybrid => "hybrid",
        }
    }
}

impl FromStr for LocationType {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "in_person" => Ok(Self::InPerson),
            "online" => Ok(Self::Online),
            "hybrid" => Ok(Self::Hybrid),
            other => Err(AppError::Internal(format!(
                "unknown location type in database: {other}"
            ))),
        }
    }
}

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {
    async fn before_save<C>(self, _db: &C, insert: bool) -> Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        let mut this = self;
        if insert {
            this.pid = ActiveValue::Set(Uuid::new_v4());
        } else {
            // V3: nothing else maintains `updated_at`.
            this.updated_at = ActiveValue::Set(chrono::Utc::now().into());
        }
        Ok(this)
    }
}

impl Model {
    pub const CLONE_TITLE_SUFFIX: &'static str = " (copy)";

    pub fn default_clone_title_from(source_title: &str) -> String {
        let cleaned = crate::extractors::valid_json::clean_single_line(source_title)
            .unwrap_or_else(|_| source_title.trim().to_string());
        let suffix_chars = Self::CLONE_TITLE_SUFFIX.chars().count(); // 10
        let max_base_chars =
            (crate::controllers::events::TITLE_MAX as usize).saturating_sub(suffix_chars); // 190
        let base: String = cleaned
            .chars()
            .take(max_base_chars)
            .collect::<String>()
            .trim_end()
            .to_string();
        if base.is_empty() {
            "Event copy".to_string()
        } else {
            format!("{base}{}", Self::CLONE_TITLE_SUFFIX)
        }
    }

    pub fn default_clone_title(&self) -> String {
        Self::default_clone_title_from(&self.title)
    }

    pub fn build_cloned_draft(
        &self,
        actor_id: i64,
        input: CloneEventInput,
        now: DateTime<Utc>,
    ) -> Result<ActiveModel, AppError> {
        if input.starts_at <= now {
            return Err(AppError::validation(
                "starts_at",
                "starts_in_past",
                "The start time must be in the future.",
            ));
        }

        let source_start = self.starts_at.to_utc();
        let source_end = self.ends_at.to_utc();
        let source_duration = source_end.signed_duration_since(source_start);
        if source_duration <= chrono::Duration::zero() {
            return Err(AppError::Internal("invalid_duration".to_string()));
        }

        let new_ends_at = if let Some(custom_ends_at) = input.ends_at {
            if custom_ends_at <= input.starts_at {
                return Err(AppError::validation(
                    "ends_at",
                    "after_starts_at",
                    "The end time must be after the start time.",
                ));
            }
            custom_ends_at
        } else {
            input
                .starts_at
                .checked_add_signed(source_duration)
                .ok_or_else(|| {
                    AppError::validation("ends_at", "timestamp_overflow", "Time value overflow.")
                })?
        };

        let mut am = ActiveModel {
            title: Set(input.title.unwrap_or_else(|| self.default_clone_title())),
            description: Set(self.description.clone()),
            starts_at: Set(input.starts_at.into()),
            ends_at: Set(new_ends_at.into()),
            timezone: Set(self.timezone.clone()),
            location_type: Set(self.location_type.clone()),
            venue_name: Set(self.venue_name.clone()),
            venue_address: Set(self.venue_address.clone()),
            online_url: Set(self.online_url.clone()),
            capacity: Set(self.capacity),
            venue_capacity_limit: Set(self.venue_capacity_limit),
            registered_count: Set(0),
            speaker_applications_enabled: Set(self.speaker_applications_enabled),
            max_speakers: Set(self.max_speakers),
            approved_speaker_count: Set(0),
            schedule_revision: Set(0),
            banner_version: Set(0),
            recap_markdown: Set(None),
            recording_url: Set(None),
            series_id: Set(self.series_id),
            topic_tags: Set(self.topic_tags.clone()),
            qa_enabled: Set(self.qa_enabled),
            qa_require_check_in: Set(self.qa_require_check_in),
            rsvp_reconfirmation_enabled: Set(self.rsvp_reconfirmation_enabled),
            rsvp_reconfirmation_lead_hours: Set(self.rsvp_reconfirmation_lead_hours),
            rsvp_reconfirmation_auto_release_enabled: Set(
                self.rsvp_reconfirmation_auto_release_enabled
            ),
            rsvp_reconfirmation_deadline_hours: Set(self.rsvp_reconfirmation_deadline_hours),
            networking_directory_enabled: Set(self.networking_directory_enabled),
            live_engagement_enabled: Set(self.live_engagement_enabled),
            created_by: Set(actor_id),
            status: Set("draft".to_string()),
            ..Default::default()
        };

        let shift_deadline = |source_dl: Option<chrono::DateTime<chrono::FixedOffset>>| -> Result<Option<DateTime<Utc>>, AppError> {
            source_dl
                .map(|source_dl| {
                    let source_dl_utc = source_dl.to_utc();
                    let offset = source_start.signed_duration_since(source_dl_utc);
                    input.starts_at.checked_sub_signed(offset).ok_or_else(|| {
                        AppError::validation(
                            "starts_at",
                            "timestamp_overflow",
                            "Time value overflow.",
                        )
                    })
                })
                .transpose()
        };

        if let Some(reg) = shift_deadline(self.registration_closes_at)? {
            am.registration_closes_at = Set(Some(reg.min(input.starts_at).into()));
        }
        if let Some(spk) = shift_deadline(self.speaker_application_closes_at)? {
            am.speaker_application_closes_at = Set(Some(spk.min(input.starts_at).into()));
        }
        if let Some(mat) = shift_deadline(self.speaker_materials_closes_at)? {
            am.speaker_materials_closes_at =
                Set(Some(mat.min(input.starts_at).min(new_ends_at).into()));
        }

        Ok(am)
    }

    /// Persist post-event knowledge hub `recap_markdown` and/or `recording_url` updates without
    /// altering `schedule_revision` (`Finding 27`, `API-128`).
    pub async fn update_recap_fields<C: ConnectionTrait>(
        self,
        db: &C,
        recap_markdown: Option<Option<String>>,
        recording_url: Option<Option<String>>,
        now: DateTimeWithTimeZone,
    ) -> ModelResult<Self> {
        use sea_orm::IntoActiveModel;
        let mut am = self.into_active_model();
        if let Some(val) = recap_markdown {
            am.recap_markdown = Set(val);
        }
        if let Some(val) = recording_url {
            am.recording_url = Set(val);
        }
        am.updated_at = Set(now);
        Ok(am.update(db).await?)
    }

    /// The event's status as an enum.
    ///
    /// # Errors
    ///
    /// `AppError::Internal` when the stored status is unknown.
    pub fn status_enum(&self) -> Result<EventStatus, AppError> {
        self.status.parse()
    }

    /// The counters a soft-limit warning needs (`over_target`, `over_room`, `over_speaker_limit`).
    #[must_use]
    pub const fn capacity_counts(&self) -> CapacityCounts {
        CapacityCounts {
            capacity: self.capacity,
            registered_count: self.registered_count,
            venue_capacity_limit: self.venue_capacity_limit,
            approved_speaker_count: self.approved_speaker_count,
            max_speakers: self.max_speakers,
        }
    }

    /// The event's location type as an enum.
    ///
    /// # Errors
    ///
    /// `AppError::Internal` when the stored location type is unknown.
    pub fn location_type_enum(&self) -> Result<LocationType, AppError> {
        self.location_type.parse()
    }

    /// `SELECT ... FOR UPDATE` by public id. `None` when no such event exists.
    ///
    /// Lock order (design 5.6): `events` -> `users` (ascending id). Take this lock before any
    /// `users` row lock.
    ///
    /// # Errors
    ///
    /// A DB error, including `55P03` when `lock_timeout` expires.
    pub async fn find_by_pid_for_update(
        tx: &DatabaseTransaction,
        pid: Uuid,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::Pid.eq(pid))
            .lock_exclusive()
            .one(tx)
            .await?)
    }

    /// Counter reconciliation (design 19.3): events whose `registered_count` differs from the
    /// number of `registered` rows. Returns `(event pid, registered_count, actual)`; an empty
    /// result means the invariant holds. Reads only, no locks.
    /// Counter reconciliation (design 19.3): events whose `registered_count` differs from the
    /// number of `registered` attendee rows. Returns `(event pid, registered_count, actual)`.
    ///
    /// # Errors
    ///
    /// A DB error.
    pub async fn registration_counter_mismatches<C: ConnectionTrait>(
        db: &C,
    ) -> ModelResult<Vec<(Uuid, i32, i64)>> {
        let rows = db
            .query_all_raw(sea_orm::Statement::from_string(
                db.get_database_backend(),
                "SELECT e.pid, e.registered_count, \
                        COUNT(r.id) FILTER (WHERE r.participation_type = 'attendee' AND r.status = 'registered') AS actual \
                 FROM events e \
                 LEFT JOIN event_participations r ON r.event_id = e.id \
                 GROUP BY e.id \
                 HAVING e.registered_count <> COUNT(r.id) FILTER (WHERE r.participation_type = 'attendee' AND r.status = 'registered') \
                 ORDER BY e.id",
            ))
            .await?;
        rows.iter()
            .map(|row| {
                Ok((
                    row.try_get::<Uuid>("", "pid")?,
                    row.try_get::<i32>("", "registered_count")?,
                    row.try_get::<i64>("", "actual")?,
                ))
            })
            .collect::<Result<Vec<_>, DbErr>>()
            .map_err(Into::into)
    }

    /// Counter reconciliation (design 19.3): events whose `approved_speaker_count` differs from the
    /// number of `approved` speaker rows. Returns `(event pid, approved_speaker_count, actual)`.
    ///
    /// # Errors
    ///
    /// A DB error.
    pub async fn speaker_counter_mismatches<C: ConnectionTrait>(
        db: &C,
    ) -> ModelResult<Vec<(Uuid, i32, i64)>> {
        let rows = db
            .query_all_raw(sea_orm::Statement::from_string(
                db.get_database_backend(),
                "SELECT e.pid, e.approved_speaker_count, \
                        COUNT(p.id) FILTER (WHERE p.participation_type = 'speaker' AND p.status = 'approved') AS actual \
                 FROM events e \
                 LEFT JOIN event_participations p ON p.event_id = e.id \
                 GROUP BY e.id \
                 HAVING e.approved_speaker_count <> COUNT(p.id) FILTER (WHERE p.participation_type = 'speaker' AND p.status = 'approved') \
                 ORDER BY e.id",
            ))
            .await?;
        rows.iter()
            .map(|row| {
                Ok((
                    row.try_get::<Uuid>("", "pid")?,
                    row.try_get::<i32>("", "approved_speaker_count")?,
                    row.try_get::<i64>("", "actual")?,
                ))
            })
            .collect::<Result<Vec<_>, DbErr>>()
            .map_err(Into::into)
    }

    /// Increment `events.approved_speaker_count = approved_speaker_count + 1` inside a locking tx.
    ///
    /// # Errors
    /// A database error.
    pub async fn bump_approved_speaker_count<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
    ) -> Result<(), AppError> {
        Entity::update_many()
            .col_expr(
                Column::ApprovedSpeakerCount,
                sea_orm::ExprTrait::add(Expr::col(Column::ApprovedSpeakerCount), 1),
            )
            .col_expr(Column::UpdatedAt, Expr::cust("now()"))
            .filter(Column::Id.eq(event_id))
            .exec(db)
            .await?;
        Ok(())
    }

    /// Decrement `events.approved_speaker_count = approved_speaker_count - 1` guarded `> 0`.
    ///
    /// # Errors
    /// Returns `AppError::Internal` on counter underflow or a database error.
    pub async fn drop_approved_speaker_count<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
    ) -> Result<(), AppError> {
        let result = Entity::update_many()
            .col_expr(
                Column::ApprovedSpeakerCount,
                sea_orm::ExprTrait::sub(Expr::col(Column::ApprovedSpeakerCount), 1),
            )
            .col_expr(Column::UpdatedAt, Expr::cust("now()"))
            .filter(Column::Id.eq(event_id))
            .filter(Column::ApprovedSpeakerCount.gt(0))
            .exec(db)
            .await?;
        if result.rows_affected == 0 {
            return Err(AppError::Internal(format!(
                "approved_speaker_count underflow on event id {event_id}"
            )));
        }
        Ok(())
    }

    /// Find an event by public UUID without acquiring row locks.
    ///
    /// # Errors
    /// A database error.
    pub async fn find_by_pid<C: ConnectionTrait>(db: &C, pid: Uuid) -> ModelResult<Option<Self>> {
        Ok(Entity::find().filter(Column::Pid.eq(pid)).one(db).await?)
    }

    /// Increment `registered_count` for one newly registered attendee.
    ///
    /// # Errors
    /// A database error.
    pub async fn bump_registered_count<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
    ) -> Result<(), AppError> {
        Self::bump_registered_count_by(db, event_id, 1).await
    }

    /// Increment `registered_count` by `delta` newly registered attendees.
    ///
    /// # Errors
    /// A database error.
    pub async fn bump_registered_count_by<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        delta: i32,
    ) -> Result<(), AppError> {
        Entity::update_many()
            .col_expr(
                Column::RegisteredCount,
                sea_orm::ExprTrait::add(Expr::col(Column::RegisteredCount), delta),
            )
            .col_expr(Column::UpdatedAt, Expr::cust("now()"))
            .filter(Column::Id.eq(event_id))
            .exec(db)
            .await?;
        Ok(())
    }

    /// Decrement `registered_count`, guarded `> 0`.
    ///
    /// # Errors
    /// Returns `AppError::Internal` on counter underflow or a DB error.
    pub async fn drop_registered_count<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
    ) -> Result<(), AppError> {
        let result = Entity::update_many()
            .col_expr(
                Column::RegisteredCount,
                sea_orm::ExprTrait::sub(Expr::col(Column::RegisteredCount), 1),
            )
            .col_expr(Column::UpdatedAt, Expr::cust("now()"))
            .filter(Column::Id.eq(event_id))
            .filter(Column::RegisteredCount.gt(0))
            .exec(db)
            .await?;
        if result.rows_affected == 0 {
            return Err(AppError::Internal(format!(
                "registered_count underflow on event id {event_id}"
            )));
        }
        Ok(())
    }

    /// Whether the event is still in its pre-start live window (`status IN ('draft', 'published')`
    /// and `now < starts_at`, design `FR-FAIR-03`).
    #[must_use]
    pub fn is_live_window(&self, now: DateTime<Utc>) -> bool {
        matches!(self.status.as_str(), "draft" | "published") && now < self.starts_at.to_utc()
    }

    /// Whether the event is `published` and has not yet reached `starts_at` (`FR-FAIR-06`).
    #[must_use]
    pub fn is_live_published(&self, now: DateTime<Utc>) -> bool {
        self.status == "published" && now < self.starts_at.to_utc()
    }

    /// Whether the event's pre-start participation window has expired or closed (`API-85`).
    #[must_use]
    pub fn is_expired_at(&self, now: DateTime<Utc>) -> bool {
        !self.is_live_window(now)
    }

    /// When live interactions open: the moment check-in opens,
    /// `CHECK_IN_EARLY_HOURS` before the start.
    #[must_use]
    pub fn live_interaction_opens_at(&self) -> DateTime<Utc> {
        self.starts_at.to_utc()
            - Duration::hours(crate::models::event_tickets::CHECK_IN_EARLY_HOURS)
    }

    /// Why live interactions (Q&A posting and upvotes, poll votes, reactions, presence) refuse
    /// input at `now`: `not_started` before check-in opens, `ended` once the event has ended, or
    /// `None` inside the window. The publish status and the organizer flags are checked by the
    /// callers on top of this single window.
    #[must_use]
    pub fn live_interaction_closed_reason(&self, now: DateTime<Utc>) -> Option<&'static str> {
        if now < self.live_interaction_opens_at() {
            Some("not_started")
        } else if now >= self.ends_at.to_utc() {
            Some("ended")
        } else {
            None
        }
    }

    /// `Ok` while live interactions accept input at `now`.
    ///
    /// # Errors
    /// `live_interaction_closed` with the reason from [`Self::live_interaction_closed_reason`].
    pub fn ensure_live_interaction_open(&self, now: DateTime<Utc>) -> Result<(), AppError> {
        match self.live_interaction_closed_reason(now) {
            Some(reason) => Err(AppError::LiveInteractionClosed { reason }),
            None => Ok(()),
        }
    }

    /// Published and inside the live window: what public views report as "open for input".
    #[must_use]
    pub fn is_live_interaction_open(&self, now: DateTime<Utc>) -> bool {
        self.status == "published" && self.live_interaction_closed_reason(now).is_none()
    }

    /// Effective physical venue ceiling (`min(global_max, venue_capacity_limit)`; the column is NOT NULL).
    #[must_use]
    pub fn effective_venue_limit(&self, global_max: i32) -> i32 {
        self.venue_capacity_limit.min(global_max)
    }

    /// Mark every published event whose `ends_at <= now()` as `completed` (design `5.13.2`).
    ///
    /// Locks the matching `events` rows in ascending `id` order (`FOR UPDATE SKIP LOCKED`).
    ///
    /// # Errors
    ///
    /// A DB error.
    /// Transitions every `published` event whose `ends_at` is in the past to `completed` inside a
    /// bounded lock transaction and atomically records `event.post_event_followup` outbox rows for
    /// the newly transitioned events only (never backfilling historical completed events).
    ///
    /// # Errors
    /// Propagates any database transaction error.
    pub async fn complete_past<C>(db: &C) -> ModelResult<u64>
    where
        C: ConnectionTrait + TransactionTrait<Transaction = DatabaseTransaction>,
    {
        let outcome = Self::complete_past_with_outbox(db).await?;
        Ok(outcome.completed_count)
    }

    /// Transitions past `published` events to `completed`, archives linked topic requests, records
    /// atomic post-event follow-up outbox rows, and returns the inserted outbox IDs for
    /// best-effort post-commit worker enqueueing.
    ///
    /// # Errors
    /// Propagates any database transaction error.
    pub async fn complete_past_with_outbox<C>(db: &C) -> ModelResult<CompletedEventsOutcome>
    where
        C: ConnectionTrait + TransactionTrait<Transaction = DatabaseTransaction>,
    {
        let tx = db.begin().await?;
        tx.execute_unprepared("SET LOCAL lock_timeout = '3s'")
            .await?;

        let rows = tx
            .query_all_raw(Statement::from_string(
                DbBackend::Postgres,
                "SELECT id FROM events
                  WHERE status = 'published' AND ends_at <= now()
                  ORDER BY id ASC
                  FOR UPDATE SKIP LOCKED",
            ))
            .await?;
        let event_ids: Vec<i64> = rows
            .iter()
            .map(|r| r.try_get::<i64>("", "id"))
            .collect::<Result<Vec<_>, DbErr>>()?;

        if event_ids.is_empty() {
            tx.commit().await?;
            return Ok(CompletedEventsOutcome::default());
        }

        let updated_rows = tx
            .query_all_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "UPDATE events
                    SET status = 'completed',
                        completed_at = now(),
                        updated_at = now()
                  WHERE id = ANY($1::bigint[])
                    AND status = 'published'
                 RETURNING id, pid",
                vec![Value::from(event_ids)],
            ))
            .await?;

        let transitioned: Vec<(i64, Uuid)> = updated_rows
            .iter()
            .map(|r| Ok((r.try_get::<i64>("", "id")?, r.try_get::<Uuid>("", "pid")?)))
            .collect::<Result<Vec<_>, DbErr>>()?;
        let completed_count = u64::try_from(transitioned.len()).unwrap_or(u64::MAX);

        if transitioned.is_empty() {
            tx.commit().await?;
            return Ok(CompletedEventsOutcome::default());
        }

        let transitioned_ids: Vec<i64> = transitioned.iter().map(|(id, _)| *id).collect();
        let completed_event_pids: Vec<Uuid> = transitioned.iter().map(|(_, pid)| *pid).collect();
        crate::models::community_topic_requests::Model::archive_for_completed_events(
            &tx,
            &transitioned_ids,
        )
        .await?;
        for &eid in &transitioned_ids {
            crate::models::chatops_endpoints::deactivate_for_event(&tx, eid, "event_completed")
                .await?;
        }

        let mut outbox_event_ids = Vec::with_capacity(transitioned.len());
        for (event_id, event_pid) in transitioned {
            if let Some(outbox_id) = crate::models::outbox_events::insert_event_post_event_followup(
                &tx, event_id, event_pid,
            )
            .await?
            {
                outbox_event_ids.push(outbox_id);
            }
        }

        // Points for the verified activities of the completed events (ADR-057). The hook runs in
        // a savepoint; a failure leaves a repair marker and the completion still commits.
        let contribution_changes =
            crate::services::contributions::hooks::on_events_completed(&tx, &transitioned_ids)
                .await?;

        tx.commit().await?;
        Ok(CompletedEventsOutcome {
            completed_count,
            outbox_event_ids,
            completed_event_pids,
            contribution_changes,
        })
    }

    /// Ticket gating reconciliation check (§19.3.10): no ticket may belong to a `pending`
    /// participation.
    ///
    /// # Errors
    /// A DB error.
    pub async fn reconcile_ticket_gating<C: ConnectionTrait>(
        db: &C,
    ) -> ModelResult<TicketGatingReport> {
        #[derive(Debug, FromQueryResult)]
        struct GatingRow {
            premature_tickets_on_unconfirmed_rows: i64,
        }

        let row = GatingRow::find_by_statement(Statement::from_string(
            DbBackend::Postgres,
            "SELECT
               (SELECT COUNT(*)
                  FROM event_tickets et
                  JOIN event_participations ep ON ep.id = et.participation_id
                 WHERE ep.status = 'pending') AS premature_tickets_on_unconfirmed_rows",
        ))
        .one(db)
        .await?
        .ok_or_else(|| {
            ModelError::Message("ticket gating reconciliation query returned no row".into())
        })?;

        Ok(TicketGatingReport {
            premature_tickets_on_unconfirmed_rows: row.premature_tickets_on_unconfirmed_rows,
        })
    }

    /// Fetch one page of events matching `scope` and `filter`.
    ///
    /// Under `ListScope::Public`, rejects `AnyInternal` and `Exact(Draft)` and enforces the
    /// public status allowlist independently at the query boundary. Overlap bounds are validated
    /// before executing any query.
    ///
    /// # Errors
    /// `validation_failed` when `filter` violates `scope` or overlap range rules, or database
    /// errors.
    pub async fn find_list_page<C: ConnectionTrait>(
        db: &C,
        scope: ListScope,
        filter: EventFilter,
        page: &PageParams,
    ) -> Result<PageResponse<Self>, AppError> {
        let mut select = Entity::find();
        match scope {
            ListScope::Public => {
                if filter.sort == EventSort::CheckInPriority {
                    return Err(invalid_sort());
                }
                match filter.status {
                    EventStatusSelection::AnyInternal
                    | EventStatusSelection::Exact(EventStatus::Draft) => {
                        return Err(invalid_status());
                    }
                    EventStatusSelection::AllPublic => {}
                    EventStatusSelection::Exact(status) => {
                        select = select.filter(Column::Status.eq(status.as_str()));
                    }
                }
                // Always enforce the public allowlist at the model query boundary.
                select = select.filter(Column::Status.is_in(PUBLIC_STATUSES));
            }
            ListScope::Own => match filter.status {
                EventStatusSelection::AnyInternal => {}
                EventStatusSelection::AllPublic => return Err(invalid_status()),
                EventStatusSelection::Exact(status) => {
                    select = select.filter(Column::Status.eq(status.as_str()));
                }
            },
        }
        match filter.date_mode {
            EventDateMode::Starts => {
                if let Some(from) = filter.from {
                    select = select.filter(Column::StartsAt.gte(from.fixed_offset()));
                }
                if let Some(to) = filter.to {
                    select = select.filter(Column::StartsAt.lt(to.fixed_offset()));
                }
            }
            EventDateMode::Overlap => {
                let (from, to) = validate_overlap_bounds(filter.from, filter.to)?;
                select = select
                    .filter(Column::StartsAt.lt(to.fixed_offset()))
                    .filter(Column::EndsAt.gt(from.fixed_offset()));
            }
        }
        if let Some(kind) = filter.location_type {
            select = select.filter(Column::LocationType.eq(kind.as_str()));
        }
        if let Some(series_filter) = filter.series.as_deref() {
            if let Ok(pid) = Uuid::parse_str(series_filter) {
                select = select.filter(Expr::cust_with_values(
                    "EXISTS (SELECT 1 FROM event_series es WHERE es.id = events.series_id AND es.pid = $1::uuid)",
                    [Value::from(pid)],
                ));
            } else {
                select = select.filter(Expr::cust_with_values(
                    "EXISTS (SELECT 1 FROM event_series es WHERE es.id = events.series_id AND es.slug = $1::text)",
                    [Value::from(series_filter.to_string())],
                ));
            }
        }
        if let Some(tag_filter) = filter.tag.as_deref() {
            select = select.filter(Expr::cust_with_values(
                "events.topic_tags @> array_append('{}'::text[], $1::text)",
                [Value::from(tag_filter.to_string())],
            ));
        }
        if let Some(folded_pattern) = filter.folded_pattern.as_deref() {
            select = select.filter(Expr::cust_with_values(
                r#"(
                    public.f_vn_fold("events"."title") LIKE $1 ESCAPE chr(92)
                    OR public.f_vn_fold(COALESCE("events"."venue_name", '')) LIKE $1 ESCAPE chr(92)
                    OR EXISTS (
                        SELECT 1
                        FROM "event_participations" ep
                        INNER JOIN "speaker_submissions" ss ON ss."participation_id" = ep."id"
                        INNER JOIN "users" u ON u."id" = ep."user_id"
                        WHERE ep."event_id" = "events"."id"
                          AND ep."participation_type" = 'speaker'
                          AND ep."status" = 'approved'
                          AND (
                              public.f_vn_fold(ss."topic_title") LIKE $1 ESCAPE chr(92)
                              OR public.f_vn_fold(u."name") LIKE $1 ESCAPE chr(92)
                              OR EXISTS (
                                  SELECT 1
                                  FROM unnest(ss."tags") AS tag
                                  WHERE public.f_vn_fold(tag) LIKE $1 ESCAPE chr(92)
                              )
                          )
                    )
                )"#,
                [folded_pattern.to_string()],
            ));
        }
        let select = match filter.sort {
            EventSort::StartsAtAsc => select
                .order_by_asc(Column::StartsAt)
                .order_by_asc(Column::Id),
            EventSort::StartsAtDesc => select
                .order_by_desc(Column::StartsAt)
                .order_by_desc(Column::Id),
            EventSort::PublishedAtAsc => select
                .order_by_with_nulls(Column::PublishedAt, Order::Asc, NullOrdering::Last)
                .order_by_asc(Column::Id),
            EventSort::PublishedAtDesc => select
                .order_by_with_nulls(Column::PublishedAt, Order::Desc, NullOrdering::Last)
                .order_by_desc(Column::Id),
            EventSort::CheckInPriority => order_by_check_in_priority(select),
        };
        fetch_page(db, select, page).await
    }

    /// Read-only public SEO projection for `GET /events/{event_id}` (Finding 17 §2.4).
    /// Strictly selects only public columns (`status IN ('published', 'completed', 'cancelled')`),
    /// never `online_url`, `cancellation_reason`, `speaker_id`, or `created_by`.
    ///
    /// # Errors
    /// A database error.
    pub async fn find_public_for_seo<C: ConnectionTrait>(
        db: &C,
        pid: Uuid,
    ) -> ModelResult<Option<PublicEventSeoRow>> {
        Ok(
            PublicEventSeoRow::find_by_statement(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT id, pid, title, description, starts_at, ends_at, timezone,
                    location_type, venue_name, venue_address, capacity, status, updated_at
               FROM events
              WHERE pid = $1
                AND status IN ('published', 'completed', 'cancelled')",
                [Value::from(pid)],
            ))
            .one(db)
            .await?,
        )
    }

    /// Read-only active cover banner lookup for `GET /events/{event_id}` (Finding 17 §2.4).
    /// Guards with `to_regclass('public.event_banners') IS NOT NULL` so environments or tests
    /// without `event_banners` return `Ok(None)` cleanly with zero SQL errors.
    ///
    /// # Errors
    /// A database error.
    pub async fn find_active_banner_for_seo<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
    ) -> ModelResult<Option<ActiveBannerSeoRow>> {
        #[derive(Debug, FromQueryResult)]
        struct PresentRow {
            present: bool,
        }

        let present = PresentRow::find_by_statement(Statement::from_string(
            DbBackend::Postgres,
            "SELECT to_regclass('public.event_banners') IS NOT NULL AS present",
        ))
        .one(db)
        .await?
        .is_some_and(|r| r.present);

        if !present {
            return Ok(None);
        }

        Ok(
            ActiveBannerSeoRow::find_by_statement(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT pid, width, height, content_type
               FROM event_banners
              WHERE event_id = $1
                AND status = 'active'
              LIMIT 1",
                [Value::from(event_id)],
            ))
            .one(db)
            .await?,
        )
    }

    /// Bounded, lock-free query for `GET /sitemap.xml` prioritizing `published` events first,
    /// then recent `completed`/`cancelled` events ordered by `starts_at DESC, id DESC`
    /// (Finding 17 §2.4). Strictly excludes `draft` events.
    ///
    /// # Errors
    /// A database error.
    pub async fn list_public_for_sitemap<C: ConnectionTrait>(
        db: &C,
        limit: usize,
    ) -> ModelResult<Vec<SitemapEventRow>> {
        let bounded_limit = i64::try_from(limit.clamp(1, 10_000)).unwrap_or(1_000);
        Ok(
            SitemapEventRow::find_by_statement(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT pid, updated_at
               FROM events
              WHERE status IN ('published', 'completed', 'cancelled')
              ORDER BY CASE WHEN status = 'published' THEN 0 ELSE 1 END ASC,
                       starts_at DESC,
                       id DESC
              LIMIT $1",
                [Value::from(bounded_limit)],
            ))
            .all(db)
            .await?,
        )
    }

    /// Hard-delete an event and all dependent records in a single transaction via
    /// `public.f_hard_delete_event(bigint)`. Callers must hold `events FOR UPDATE` and retire any
    /// event banners first, then best-effort purge returned submission file keys after commit.
    ///
    /// # Errors
    /// Database errors.
    pub async fn hard_delete_with_relations_in_tx(
        tx: &DatabaseTransaction,
        event_id: i64,
    ) -> Result<Vec<OrphanedSubmissionFileObject>, DbErr> {
        let rows = tx
            .query_all_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT file_pid, object_key FROM public.f_hard_delete_event($1::bigint)",
                [event_id.into()],
            ))
            .await?;

        let mut files = Vec::with_capacity(rows.len());
        for row in rows {
            files.push(OrphanedSubmissionFileObject {
                file_pid: row.try_get::<Uuid>("", "file_pid")?,
                object_key: row.try_get::<String>("", "object_key")?,
            });
        }
        Ok(files)
    }
}

/// Read-only public event SEO row (`GET /events/{event_id}`, Finding 17 §2.4).
/// Excludes `online_url`, `cancellation_reason`, `speaker_id`, and `created_by`.
#[derive(Debug, Clone, PartialEq, Eq, FromQueryResult)]
pub struct PublicEventSeoRow {
    pub id: i64,
    pub pid: Uuid,
    pub title: String,
    pub description: String,
    pub starts_at: DateTimeWithTimeZone,
    pub ends_at: DateTimeWithTimeZone,
    pub timezone: String,
    pub location_type: String,
    pub venue_name: Option<String>,
    pub venue_address: Option<String>,
    pub capacity: i32,
    pub status: String,
    pub updated_at: DateTimeWithTimeZone,
}

/// Read-only active event cover banner metadata for `OpenGraph` / `JSON-LD` (`Finding 17 §2.4`).
#[derive(Debug, Clone, PartialEq, Eq, FromQueryResult)]
pub struct ActiveBannerSeoRow {
    pub pid: Uuid,
    pub width: i32,
    pub height: i32,
    pub content_type: String,
}

/// Read-only public event row for `GET /sitemap.xml` (`Finding 17 §2.4`).
#[derive(Debug, Clone, PartialEq, Eq, FromQueryResult)]
pub struct SitemapEventRow {
    pub pid: Uuid,
    pub updated_at: DateTimeWithTimeZone,
}

impl ActiveModel {
    /// Transition a `draft` event to `published` (`API-35`).
    ///
    /// # Errors
    /// A database error.
    pub async fn mark_published<C: ConnectionTrait>(
        mut self,
        db: &C,
        now: DateTimeWithTimeZone,
    ) -> ModelResult<Model> {
        self.status = ActiveValue::Set(EventStatus::Published.as_str().to_string());
        self.published_at = ActiveValue::Set(Some(now));
        Ok(sea_orm::ActiveModelTrait::update(self, db).await?)
    }

    /// Transition a `published` event to `cancelled` (`API-34`).
    ///
    /// # Errors
    /// A database error.
    pub async fn mark_cancelled<C: ConnectionTrait>(
        mut self,
        db: &C,
        reason: String,
        now: DateTimeWithTimeZone,
    ) -> ModelResult<Model> {
        self.status = ActiveValue::Set(EventStatus::Cancelled.as_str().to_string());
        self.cancelled_at = ActiveValue::Set(Some(now));
        self.cancellation_reason = ActiveValue::Set(Some(reason));
        Ok(sea_orm::ActiveModelTrait::update(self, db).await?)
    }
}
