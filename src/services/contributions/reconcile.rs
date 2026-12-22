//! The reconciler (design 4.5): it compares the verified state of each source with the ledger and
//! plans the difference. Live hooks, the backfill, the repair task and the admin operations that
//! touch presence tiers all plan through this module.
//!
//! Writers call it inside one READ COMMITTED transaction, in this order (design 4.3):
//! [`EventLocks`], `contribution_ledger_state::lock_for_write`, the plan (sources are read after
//! the lock), then [`apply`]. [`run_events`] and [`run_topics`] do exactly that.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use chrono::{DateTime, FixedOffset};
use sea_orm::{
    AccessMode, ColumnTrait, ConnectionTrait, DatabaseConnection, DatabaseTransaction, DbBackend,
    DbErr, EntityTrait, IsolationLevel, QueryFilter, QueryOrder, Statement, TransactionTrait,
    Value,
};
use serde::Serialize;
use uuid::Uuid;

use super::{
    evidence_sources::{self, EventBatchSources, EventSource},
    locks::EventLocks,
    rules::RuleTimeline,
    ContributionChangeSet, ContributionKind, EntryType, Origin, SourceType, SystemReason,
    PUBLIC_ELIGIBILITY_SQL,
};
use crate::{
    errors::AppError,
    models::{
        _entities::contribution_entries,
        contribution_entries::{insert_batch, NewEntry},
        contribution_ledger_state,
    },
};

/// Why a source earns nothing (backfill and report statistics, design 4.9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SkipReason {
    EventNotCompleted,
    NoCheckIn,
    SpeakerNoShow,
    AnonymousQuestion,
    SelfVerified,
    NoApprovalEvidence,
    KindDisabled,
    AdminSticky,
}

impl SkipReason {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::EventNotCompleted => "event_not_completed",
            Self::NoCheckIn => "no_check_in",
            Self::SpeakerNoShow => "speaker_no_show",
            Self::AnonymousQuestion => "anonymous_question",
            Self::SelfVerified => "self_verified",
            Self::NoApprovalEvidence => "no_approval_evidence",
            Self::KindDisabled => "kind_disabled",
            Self::AdminSticky => "admin_sticky",
        }
    }
}

/// Per-kind plan statistics.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct KindStats {
    pub awards: u64,
    pub award_points: i64,
    pub reversals: u64,
    pub reversal_points: i64,
    pub already_correct: u64,
    pub skipped: BTreeMap<String, u64>,
}

/// Plan statistics: per kind, the members affected, and events skipped because they are not
/// completed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct PlanStats {
    pub kinds: BTreeMap<String, KindStats>,
    pub members_affected: BTreeSet<i64>,
    pub events_not_completed: u64,
}

impl PlanStats {
    fn kind(&mut self, kind: ContributionKind) -> &mut KindStats {
        self.kinds.entry(kind.as_str().to_string()).or_default()
    }

    fn skip(&mut self, kind: ContributionKind, reason: SkipReason) {
        *self
            .kind(kind)
            .skipped
            .entry(reason.as_str().to_string())
            .or_default() += 1;
    }

    /// Count of `reason` skips for `kind`.
    #[must_use]
    pub fn skipped(&self, kind: ContributionKind, reason: SkipReason) -> u64 {
        self.kinds
            .get(kind.as_str())
            .and_then(|k| k.skipped.get(reason.as_str()))
            .copied()
            .unwrap_or(0)
    }

    fn record_row(&mut self, row: &NewEntry) {
        self.members_affected.insert(row.member_user_id);
        let stats = self.kind(row.kind);
        if row.entry_type == EntryType::Reversal {
            stats.reversals += 1;
            stats.reversal_points += i64::from(row.points);
        } else {
            stats.awards += 1;
            stats.award_points += i64::from(row.points);
        }
    }
}

/// The rows a writer will insert, in deterministic order, and their statistics.
///
/// Award rows carry no `system_reason`; [`apply`] sets it and the origin from [`ApplyOptions`].
#[derive(Debug, Clone, Default)]
pub struct Plan {
    pub rows: Vec<NewEntry>,
    pub stats: PlanStats,
}

impl Plan {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    fn push(&mut self, row: NewEntry) {
        self.stats.record_row(&row);
        self.rows.push(row);
    }

    fn sort(&mut self) {
        self.rows.sort_by(|a, b| {
            (
                a.member_user_id,
                a.kind,
                a.source_id,
                a.entry_type == EntryType::Award,
            )
                .cmp(&(
                    b.member_user_id,
                    b.kind,
                    b.source_id,
                    b.entry_type == EntryType::Award,
                ))
        });
    }

    /// Append another plan's rows and statistics (one writer planning events and topics together).
    pub fn extend(&mut self, other: Self) {
        for row in other.rows {
            self.push(row);
        }
        for (kind, stats) in other.stats.kinds {
            let mine = self.stats.kinds.entry(kind).or_default();
            mine.already_correct += stats.already_correct;
            for (reason, n) in stats.skipped {
                *mine.skipped.entry(reason).or_default() += n;
            }
        }
        self.stats.events_not_completed += other.stats.events_not_completed;
    }
}

/// How [`apply`] stamps the planned rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ApplyOptions {
    pub origin: Origin,
    /// `system_reason` of new awards.
    pub award_reason: SystemReason,
    /// When set, replaces the planner's reason on reversals (`backfill`, `reconcile_repair`).
    pub reversal_reason: Option<SystemReason>,
    pub backfill_run_id: Option<i64>,
}

impl ApplyOptions {
    /// A live hook: system rows, awards with the hook's reason, reversals with the planner's
    /// reason (`source_invalidated` or `tier_superseded`).
    #[must_use]
    pub const fn hook(reason: SystemReason) -> Self {
        Self {
            origin: Origin::System,
            award_reason: reason,
            reversal_reason: None,
            backfill_run_id: None,
        }
    }

    /// The backfill's apply batches.
    #[must_use]
    pub const fn backfill(run_id: i64) -> Self {
        Self {
            origin: Origin::Backfill,
            award_reason: SystemReason::Backfill,
            reversal_reason: Some(SystemReason::Backfill),
            backfill_run_id: Some(run_id),
        }
    }

    /// The repair task.
    #[must_use]
    pub const fn repair() -> Self {
        Self {
            origin: Origin::System,
            award_reason: SystemReason::ReconcileRepair,
            reversal_reason: Some(SystemReason::ReconcileRepair),
            backfill_run_id: None,
        }
    }
}

type SourceKey = (SourceType, i64, ContributionKind);

/// Ledger state of one source key (design 4.5, "Decision per source key").
#[derive(Debug, Clone, Copy)]
enum KeyState<'a> {
    Active(&'a contribution_entries::Model, Origin),
    ReversedBySystem(&'a contribution_entries::Model),
    Sticky(&'a contribution_entries::Model),
}

impl KeyState<'_> {
    fn next_generation(state: Option<&Self>) -> i32 {
        match state {
            Some(Self::Active(a, _) | Self::ReversedBySystem(a)) => {
                a.source_generation.unwrap_or(0) + 1
            }
            _ => 1,
        }
    }
}

fn source_key(row: &contribution_entries::Model) -> Option<SourceKey> {
    Some((
        SourceType::parse(row.source_type.as_deref()?)?,
        row.source_id?,
        ContributionKind::parse(&row.kind)?,
    ))
}

/// Index the ledger rows by source key: the latest award (highest generation) and who reversed it.
fn key_states(ledger: &[contribution_entries::Model]) -> BTreeMap<SourceKey, KeyState<'_>> {
    let mut reversed_by: HashMap<i64, Origin> = HashMap::new();
    for row in ledger {
        if let (Some(target), Some(origin)) = (row.reverses_entry_id, Origin::parse(&row.origin)) {
            reversed_by.insert(target, origin);
        }
    }
    let mut latest: BTreeMap<SourceKey, &contribution_entries::Model> = BTreeMap::new();
    for row in ledger {
        if row.entry_type != EntryType::Award.as_str() {
            continue;
        }
        let Some(key) = source_key(row) else { continue };
        let newer = latest
            .get(&key)
            .is_none_or(|cur| row.source_generation > cur.source_generation);
        if newer {
            latest.insert(key, row);
        }
    }
    latest
        .into_iter()
        .map(|(key, award)| {
            let state = match reversed_by.get(&award.id) {
                None => KeyState::Active(
                    award,
                    Origin::parse(&award.origin).unwrap_or(Origin::System),
                ),
                Some(Origin::Admin) => KeyState::Sticky(award),
                Some(_) => KeyState::ReversedBySystem(award),
            };
            (key, state)
        })
        .collect()
}

/// An award the verified source state entitles the member to.
#[derive(Debug, Clone)]
struct Desired {
    member_user_id: i64,
    points: i32,
    rule_id: Option<i64>,
    event: Option<(i64, Uuid, String)>,
    contributed_at: DateTime<FixedOffset>,
}

fn title_snapshot(title: &str) -> String {
    title.chars().take(300).collect()
}

fn award_row(key: SourceKey, desired: &Desired, generation: i32) -> NewEntry {
    let (source_type, source_id, kind) = key;
    NewEntry {
        pid: None,
        member_user_id: desired.member_user_id,
        entry_type: EntryType::Award,
        kind,
        points: desired.points,
        source_type: Some(source_type),
        source_id: Some(source_id),
        source_generation: Some(generation),
        event_id: desired.event.as_ref().map(|e| e.0),
        event_pid: desired.event.as_ref().map(|e| e.1),
        event_title_snapshot: desired.event.as_ref().map(|e| title_snapshot(&e.2)),
        contributed_at: desired.contributed_at,
        public_description: None,
        internal_reason: None,
        system_reason: None,
        origin: Origin::System,
        created_by_user_id: None,
        operation_id: None,
        rule_id: desired.rule_id,
        reverses_entry_id: None,
        replaces_entry_id: None,
        backfill_run_id: None,
    }
}

/// Apply the decision table of design 4.5 to one source key.
fn decide(
    plan: &mut Plan,
    key: SourceKey,
    state: Option<&KeyState<'_>>,
    desired: Option<&Desired>,
    reversal_reason: SystemReason,
) -> Result<(), DbErr> {
    match (desired, state) {
        (Some(d), None | Some(KeyState::ReversedBySystem(_))) => {
            let generation = KeyState::next_generation(state);
            plan.push(award_row(key, d, generation));
        }
        (Some(_), Some(KeyState::Active(..))) => plan.stats.kind(key.2).already_correct += 1,
        (Some(_), Some(KeyState::Sticky(_))) => plan.stats.skip(key.2, SkipReason::AdminSticky),
        (None, Some(KeyState::Active(award, Origin::System | Origin::Backfill))) => {
            plan.push(NewEntry::reversal_of(
                award,
                Origin::System,
                Some(reversal_reason),
            )?);
        }
        (None, _) => {}
    }
    Ok(())
}

fn rule_points(
    timeline: &RuleTimeline,
    kind: ContributionKind,
    at: DateTime<FixedOffset>,
) -> Option<(i32, Option<i64>)> {
    let rule = timeline.rule_at(kind, at)?;
    rule.award_points().map(|points| (points, rule.id))
}

/// Plan every member of the given events (event completion, the backfill, repair).
///
/// # Errors
/// A database error.
pub async fn plan_events<C: ConnectionTrait>(
    db: &C,
    event_ids: &[i64],
    timeline: &RuleTimeline,
) -> Result<Plan, DbErr> {
    let sources = evidence_sources::load_events(db, event_ids).await?;
    plan_loaded_events(&sources, timeline, None)
}

/// Plan one member of one event: the presence tier plus the member's other sourced kinds.
///
/// # Errors
/// A database error.
pub async fn plan_member_event<C: ConnectionTrait>(
    db: &C,
    member_user_id: i64,
    event_id: i64,
    timeline: &RuleTimeline,
) -> Result<Plan, DbErr> {
    let sources = evidence_sources::load_events(db, &[event_id]).await?;
    plan_loaded_events(&sources, timeline, Some(member_user_id))
}

/// Plan every member of `event_ids` as if the `pending` rows were already in the ledger, under
/// `timeline`. Admin operations that change a presence tier (reverse, replace, credit source,
/// re-score) re-plan with it in their own transaction, before inserting (FR-PTS-14). The caller
/// keeps the rows it is responsible for.
///
/// # Errors
/// A database error.
pub async fn plan_events_with_pending<C: ConnectionTrait>(
    db: &C,
    event_ids: &[i64],
    timeline: &RuleTimeline,
    pending: &[contribution_entries::Model],
) -> Result<Plan, DbErr> {
    let mut sources = evidence_sources::load_events(db, event_ids).await?;
    sources.ledger.extend(pending.iter().cloned());
    plan_loaded_events(&sources, timeline, None)
}

fn plan_loaded_events(
    sources: &EventBatchSources,
    timeline: &RuleTimeline,
    member: Option<i64>,
) -> Result<Plan, DbErr> {
    let states = key_states(&sources.ledger);
    let event_by_pid: HashMap<Uuid, i64> = sources.events.values().map(|e| (e.pid, e.id)).collect();
    let mut plan = Plan::default();
    for event in sources.events.values() {
        if !event.is_completed() {
            plan.stats.events_not_completed += 1;
            continue;
        }
        let event_keys: Vec<(SourceKey, &KeyState<'_>, i64)> = states
            .iter()
            .filter_map(|(key, state)| {
                let row = match state {
                    KeyState::Active(row, _)
                    | KeyState::ReversedBySystem(row)
                    | KeyState::Sticky(row) => *row,
                };
                let row_event = row.event_pid.and_then(|pid| event_by_pid.get(&pid))?;
                (*row_event == event.id && member.is_none_or(|m| m == row.member_user_id))
                    .then_some((*key, state, row.member_user_id))
            })
            .collect();
        plan_event(
            &mut plan,
            sources,
            event,
            &event_keys,
            &states,
            timeline,
            member,
        )?;
    }
    plan.sort();
    Ok(plan)
}

#[allow(clippy::too_many_lines)]
fn plan_event(
    plan: &mut Plan,
    sources: &EventBatchSources,
    event: &EventSource,
    event_keys: &[(SourceKey, &KeyState<'_>, i64)],
    states: &BTreeMap<SourceKey, KeyState<'_>>,
    timeline: &RuleTimeline,
    member: Option<i64>,
) -> Result<(), DbErr> {
    let wanted = |user_id: i64| member.is_none_or(|m| m == user_id);
    let event_ref = Some((event.id, event.pid, event.title.clone()));
    let uses_door = sources.uses_door_check_in(event.id);
    let mut desired: BTreeMap<SourceKey, Desired> = BTreeMap::new();
    let mut all_keys: BTreeSet<SourceKey> = BTreeSet::new();
    let is_sticky = |key: &SourceKey| matches!(states.get(key), Some(KeyState::Sticky(_)));

    // Presence tier, per member (design 3.2 rule 1, 4.5).
    let mut members: BTreeSet<i64> = BTreeSet::new();
    members.extend(
        sources
            .check_ins
            .iter()
            .filter(|c| c.event_id == event.id)
            .map(|c| c.user_id),
    );
    members.extend(
        sources
            .talks
            .iter()
            .filter(|t| t.event_id == event.id)
            .map(|t| t.user_id),
    );
    members.extend(
        event_keys
            .iter()
            .filter(|(key, _, _)| key.2.is_presence_tier())
            .map(|(_, _, m)| *m),
    );
    // The presence tier each member holds: None for an active admin-origin presence award,
    // otherwise the rank of the desired tier.
    let mut presence_held: BTreeMap<i64, Option<usize>> = BTreeMap::new();
    for user_id in members.into_iter().filter(|u| wanted(*u)) {
        let admin_presence = event_keys.iter().any(|(key, state, m)| {
            *m == user_id
                && key.2.is_presence_tier()
                && matches!(state, KeyState::Active(_, Origin::Admin))
        });
        if admin_presence {
            presence_held.insert(user_id, None);
            continue;
        }
        let mut candidates: Vec<(SourceKey, DateTime<FixedOffset>, bool)> = Vec::new();
        for kind in ContributionKind::PRESENCE_TIERS {
            match kind {
                ContributionKind::SpeakerTalk | ContributionKind::CoSpeakerTalk => {
                    let main = kind == ContributionKind::SpeakerTalk;
                    for talk in sources.talks.iter().filter(|t| {
                        t.event_id == event.id && t.user_id == user_id && t.main_speaker == main
                    }) {
                        let no_show = uses_door
                            && talk.has_ticket
                            && !sources.has_check_in(event.id, user_id);
                        candidates.push((
                            (SourceType::EventParticipation, talk.id, kind),
                            event.starts_at,
                            no_show,
                        ));
                    }
                }
                _ => {
                    for check_in in sources
                        .check_ins
                        .iter()
                        .filter(|c| c.event_id == event.id && c.user_id == user_id)
                    {
                        candidates.push((
                            (SourceType::EventCheckIn, check_in.id, kind),
                            check_in.checked_in_at,
                            false,
                        ));
                    }
                }
            }
        }
        for (key, at, no_show) in candidates {
            all_keys.insert(key);
            if is_sticky(&key) {
                plan.stats.skip(key.2, SkipReason::AdminSticky);
                continue;
            }
            if no_show {
                plan.stats.skip(key.2, SkipReason::SpeakerNoShow);
                continue;
            }
            let Some((points, rule_id)) = rule_points(timeline, key.2, at) else {
                plan.stats.skip(key.2, SkipReason::KindDisabled);
                continue;
            };
            desired.insert(
                key,
                Desired {
                    member_user_id: user_id,
                    points,
                    rule_id,
                    event: event_ref.clone(),
                    contributed_at: at,
                },
            );
            presence_held.insert(user_id, key.2.presence_rank());
            break;
        }
    }

    // Volunteer tasks (design 3.2 rule 2).
    for volunteer in sources
        .volunteers
        .iter()
        .filter(|v| v.event_id == event.id && wanted(v.user_id))
    {
        let key = (
            SourceType::VolunteerAssignment,
            volunteer.id,
            ContributionKind::VolunteerTask,
        );
        all_keys.insert(key);
        if is_sticky(&key) {
            plan.stats.skip(key.2, SkipReason::AdminSticky);
        } else if volunteer
            .confirmed_by
            .is_none_or(|by| by == volunteer.user_id)
        {
            plan.stats.skip(key.2, SkipReason::SelfVerified);
        } else if let Some((points, rule_id)) = rule_points(timeline, key.2, event.starts_at) {
            desired.insert(
                key,
                Desired {
                    member_user_id: volunteer.user_id,
                    points,
                    rule_id,
                    event: event_ref.clone(),
                    contributed_at: event.starts_at,
                },
            );
        } else {
            plan.stats.skip(key.2, SkipReason::KindDisabled);
        }
    }

    // Answered questions (design 3.1).
    for question in sources
        .questions
        .iter()
        .filter(|q| q.event_id == event.id && wanted(q.author_user_id))
    {
        let key = (
            SourceType::EventQuestion,
            question.id,
            ContributionKind::QaQuestion,
        );
        all_keys.insert(key);
        if is_sticky(&key) {
            plan.stats.skip(key.2, SkipReason::AdminSticky);
        } else if question.is_anonymous {
            plan.stats.skip(key.2, SkipReason::AnonymousQuestion);
        } else if question
            .answered_by
            .is_none_or(|by| by == question.author_user_id)
        {
            plan.stats.skip(key.2, SkipReason::SelfVerified);
        } else if let Some((points, rule_id)) = rule_points(timeline, key.2, question.created_at) {
            desired.insert(
                key,
                Desired {
                    member_user_id: question.author_user_id,
                    points,
                    rule_id,
                    event: event_ref.clone(),
                    contributed_at: question.created_at,
                },
            );
        } else {
            plan.stats.skip(key.2, SkipReason::KindDisabled);
        }
    }

    all_keys.extend(event_keys.iter().map(|(key, _, _)| *key));
    for key in all_keys {
        let state = states.get(&key);
        let d = desired.get(&key);
        let reason = if key.2.is_presence_tier() {
            let holder = d.map(|d| d.member_user_id).or_else(|| {
                event_keys
                    .iter()
                    .find(|(k, _, _)| *k == key)
                    .map(|(_, _, m)| *m)
            });
            let rank = key.2.presence_rank().unwrap_or(usize::MAX);
            match holder.and_then(|m| presence_held.get(&m)) {
                Some(None) => SystemReason::TierSuperseded,
                Some(Some(held)) if *held < rank => SystemReason::TierSuperseded,
                _ => SystemReason::SourceInvalidated,
            }
        } else {
            SystemReason::SourceInvalidated
        };
        decide(plan, key, state, d, reason)?;
    }
    Ok(())
}

/// Plan the given topics (design 3.1 topic rule). Topic awards have no event.
///
/// # Errors
/// A database error.
pub async fn plan_topics<C: ConnectionTrait>(
    db: &C,
    topic_ids: &[i64],
    timeline: &RuleTimeline,
) -> Result<Plan, DbErr> {
    let topics = evidence_sources::topic_approval(db, topic_ids).await?;
    let ledger = evidence_sources::load_topic_ledger(db, topic_ids).await?;
    let states = key_states(&ledger);
    let mut plan = Plan::default();
    for topic in &topics {
        let key = (
            SourceType::TopicRequest,
            topic.id,
            ContributionKind::TopicProposal,
        );
        let state = states.get(&key);
        let approved_status = matches!(
            topic.status.as_str(),
            "accepted_for_cfp" | "scheduled" | "archived"
        );
        let mut desired = None;
        if approved_status {
            if matches!(state, Some(KeyState::Sticky(_))) {
                plan.stats.skip(key.2, SkipReason::AdminSticky);
            } else if let Some(approval) = &topic.approval {
                if approval.approver_user_id == topic.author_user_id {
                    plan.stats.skip(key.2, SkipReason::SelfVerified);
                } else if let Some((points, rule_id)) =
                    rule_points(timeline, key.2, approval.approved_at)
                {
                    desired = Some(Desired {
                        member_user_id: topic.author_user_id,
                        points,
                        rule_id,
                        event: None,
                        contributed_at: approval.approved_at,
                    });
                } else {
                    plan.stats.skip(key.2, SkipReason::KindDisabled);
                }
            } else {
                plan.stats.skip(key.2, SkipReason::NoApprovalEvidence);
            }
        }
        decide(
            &mut plan,
            key,
            state,
            desired.as_ref(),
            SystemReason::SourceInvalidated,
        )?;
    }
    plan.sort();
    Ok(plan)
}

/// Members of `member_ids` who are publicly eligible (design 4.3 step 5), ascending.
///
/// # Errors
/// A database error.
pub async fn public_members<C: ConnectionTrait>(
    db: &C,
    member_ids: &[i64],
) -> Result<Vec<(i64, Uuid)>, DbErr> {
    if member_ids.is_empty() {
        return Ok(Vec::new());
    }
    let rows = db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            format!(
                "SELECT u.id, u.pid
                   FROM users u
                   LEFT JOIN member_leaderboard_settings s ON s.user_id = u.id
                  WHERE u.id = ANY($1::bigint[]) AND {PUBLIC_ELIGIBILITY_SQL}
                  ORDER BY u.id"
            ),
            vec![Value::from(member_ids.to_vec())],
        ))
        .await?;
    rows.into_iter()
        .map(|r| Ok((r.try_get("", "id")?, r.try_get("", "pid")?)))
        .collect()
}

/// Insert the plan's rows under the ledger lock the caller holds (design 4.3 steps 4-6).
///
/// Refuses any row whose `event_id` is not in `locks`, so a plan can never write for an event the
/// writer did not lock first. An empty plan writes nothing and does not bump the revision.
///
/// # Errors
/// `AppError::Internal` for a row of an unlocked event; a database error.
pub async fn apply(
    tx: &DatabaseTransaction,
    locks: &EventLocks,
    plan: &Plan,
    options: ApplyOptions,
) -> Result<ContributionChangeSet, AppError> {
    if plan.rows.is_empty() {
        return Ok(ContributionChangeSet::default());
    }
    if let Some(event_id) = unlocked_event(locks, plan) {
        return Err(AppError::Internal(format!(
            "contribution ledger row for event {event_id} without an event lock"
        )));
    }
    let rows: Vec<NewEntry> = plan
        .rows
        .iter()
        .cloned()
        .map(|mut row| {
            row.origin = options.origin;
            row.backfill_run_id = options.backfill_run_id;
            if row.entry_type == EntryType::Reversal {
                if let Some(reason) = options.reversal_reason {
                    row.system_reason = Some(reason);
                }
            } else {
                row.system_reason = Some(options.award_reason);
            }
            row
        })
        .collect();
    insert_rows(tx, &rows).await
}

/// The first planned row whose event the writer did not lock.
fn unlocked_event(locks: &EventLocks, plan: &Plan) -> Option<i64> {
    plan.rows
        .iter()
        .filter_map(|r| r.event_id)
        .find(|id| !locks.contains(*id))
}

/// Bump the revision and insert `rows` (already stamped). Shared with the admin operations.
///
/// # Errors
/// A database error.
pub async fn insert_rows(
    tx: &DatabaseTransaction,
    rows: &[NewEntry],
) -> Result<ContributionChangeSet, AppError> {
    if rows.is_empty() {
        return Ok(ContributionChangeSet::default());
    }
    let mut member_ids: Vec<i64> = rows.iter().map(|r| r.member_user_id).collect();
    member_ids.sort_unstable();
    member_ids.dedup();
    let public = public_members(tx, &member_ids).await?;
    let revisions = contribution_ledger_state::Model::bump(tx, !public.is_empty()).await?;
    insert_batch(tx, rows, revisions.revision).await?;
    let mut event_pids: Vec<Uuid> = rows.iter().filter_map(|r| r.event_pid).collect();
    event_pids.sort_unstable();
    event_pids.dedup();
    Ok(ContributionChangeSet {
        revision: revisions.revision,
        public_revision: revisions.public_revision,
        member_ids,
        event_pids,
        public_member_ids: public.iter().map(|(id, _)| *id).collect(),
        public_member_pids: public.iter().map(|(_, pid)| *pid).collect(),
        rows_written: rows.len(),
    })
}

/// Which members of an event batch to plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventScope {
    AllMembers,
    Member(i64),
}

/// Lock, plan and apply the given events in one step. The caller already holds `locks` on them.
///
/// # Errors
/// See [`contribution_ledger_state::Model::lock_for_write`] and [`apply`].
pub async fn run_events(
    tx: &DatabaseTransaction,
    locks: &EventLocks,
    event_ids: &[i64],
    scope: EventScope,
    options: ApplyOptions,
) -> Result<(ContributionChangeSet, PlanStats), AppError> {
    contribution_ledger_state::Model::lock_for_write(tx, locks).await?;
    let timeline = RuleTimeline::load(tx).await?;
    let locked: Vec<i64> = event_ids
        .iter()
        .copied()
        .filter(|id| locks.contains(*id))
        .collect();
    let plan = match scope {
        EventScope::AllMembers => plan_events(tx, &locked, &timeline).await?,
        EventScope::Member(member) => {
            let mut plan = Plan::default();
            for event_id in &locked {
                plan.extend(plan_member_event(tx, member, *event_id, &timeline).await?);
            }
            plan.sort();
            plan
        }
    };
    let changes = apply(tx, locks, &plan, options).await?;
    Ok((changes, plan.stats))
}

/// Lock, plan and apply the given topics in one step.
///
/// # Errors
/// See [`run_events`].
pub async fn run_topics(
    tx: &DatabaseTransaction,
    topic_ids: &[i64],
    options: ApplyOptions,
) -> Result<(ContributionChangeSet, PlanStats), AppError> {
    let locks = EventLocks::default();
    contribution_ledger_state::Model::lock_for_write(tx, &locks).await?;
    let timeline = RuleTimeline::load(tx).await?;
    let plan = plan_topics(tx, topic_ids, &timeline).await?;
    let changes = apply(tx, &locks, &plan, options).await?;
    Ok((changes, plan.stats))
}

/// Event deletion (design 3.9, 4.5): reverse every active award of the event that has a source
/// key, whatever its origin, with `system_reason = 'event_deleted'`. Runs after
/// `hard_delete_with_relations_in_tx`, so the FK already set `event_id` to NULL on these rows and
/// the reversals copy NULL. Awards without a source and adjustments stay.
///
/// # Errors
/// A database error (a lock timeout answers 503); the caller's deletion fails as a whole.
pub async fn on_event_deleted(
    tx: &DatabaseTransaction,
    event_pid: Uuid,
) -> Result<ContributionChangeSet, AppError> {
    // Safe without the ledger lock: every writer that adds rows for this event holds the event
    // row lock first, and this transaction holds the event `FOR UPDATE` until commit.
    let any = tx
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT EXISTS (
               SELECT 1 FROM contribution_entries
                WHERE event_pid = $1 AND source_type IS NOT NULL
             ) AS any",
            [event_pid.into()],
        ))
        .await?
        .map(|r| r.try_get::<bool>("", "any"))
        .transpose()?
        .unwrap_or(false);
    if !any {
        return Ok(ContributionChangeSet::default());
    }
    let locks = EventLocks::default();
    contribution_ledger_state::Model::lock_for_write(tx, &locks).await?;
    let ledger = contribution_entries::Entity::find()
        .filter(contribution_entries::Column::EventPid.eq(event_pid))
        .filter(contribution_entries::Column::SourceType.is_not_null())
        .order_by_asc(contribution_entries::Column::Id)
        .all(tx)
        .await?;
    let mut plan = Plan::default();
    for row in active_awards(&ledger) {
        plan.push(NewEntry::reversal_of(
            row,
            Origin::System,
            Some(SystemReason::EventDeleted),
        )?);
    }
    plan.sort();
    let options = ApplyOptions {
        origin: Origin::System,
        award_reason: SystemReason::EventDeleted,
        reversal_reason: Some(SystemReason::EventDeleted),
        backfill_run_id: None,
    };
    apply(tx, &locks, &plan, options).await
}

/// Awards in `ledger` that no row reverses.
fn active_awards(
    ledger: &[contribution_entries::Model],
) -> impl Iterator<Item = &contribution_entries::Model> {
    let reversed: BTreeSet<i64> = ledger.iter().filter_map(|r| r.reverses_entry_id).collect();
    ledger
        .iter()
        .filter(move |r| r.entry_type == EntryType::Award.as_str() && !reversed.contains(&r.id))
}

/// Begin the one `REPEATABLE READ READ ONLY` transaction a dry-run or report batch plans in
/// (design 4.9, AC 49), and assert that the server applied both settings: the planner runs
/// several loader statements, and only one snapshot shows a hook's source change and its ledger
/// rows together.
///
/// # Errors
/// A database error, or `AppError::Internal` when the settings did not take effect.
pub async fn begin_planning_snapshot(
    db: &DatabaseConnection,
) -> Result<DatabaseTransaction, AppError> {
    let tx = db
        .begin_with_config(
            Some(IsolationLevel::RepeatableRead),
            Some(AccessMode::ReadOnly),
        )
        .await?;
    assert_planning_snapshot(&tx).await?;
    Ok(tx)
}

/// Fail unless `tx` runs in `REPEATABLE READ` and read-only.
///
/// # Errors
/// `AppError::Internal` for any other transaction; a database error.
pub async fn assert_planning_snapshot(tx: &DatabaseTransaction) -> Result<(), AppError> {
    let row = tx
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            "SELECT current_setting('transaction_isolation') AS isolation,
                    current_setting('transaction_read_only') AS read_only",
        ))
        .await?
        .ok_or_else(|| AppError::Internal("transaction settings unreadable".into()))?;
    let isolation: String = row.try_get("", "isolation")?;
    let read_only: String = row.try_get("", "read_only")?;
    if isolation == "repeatable read" && read_only == "on" {
        Ok(())
    } else {
        Err(AppError::Internal(format!(
            "planning snapshot must be REPEATABLE READ READ ONLY, got {isolation} read_only={read_only}"
        )))
    }
}

/// Number of active sourced awards whose `event_pid` matches no event (report mode).
///
/// # Errors
/// A database error.
pub async fn orphan_award_count<C: ConnectionTrait>(db: &C) -> Result<i64, DbErr> {
    let row = db
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            "SELECT COUNT(*)::bigint AS n
               FROM contribution_entries e
              WHERE e.entry_type = 'award'
                AND e.source_type IS NOT NULL
                AND e.event_pid IS NOT NULL
                AND NOT EXISTS (SELECT 1 FROM events ev WHERE ev.pid = e.event_pid)
                AND NOT EXISTS (SELECT 1 FROM contribution_entries r WHERE r.reverses_entry_id = e.id)",
        ))
        .await?;
    row.map_or(Ok(0), |r| r.try_get("", "n"))
}

/// Active sourced awards whose `event_pid` matches no event (the orphan sweep, design 4.5).
///
/// # Errors
/// A database error.
pub async fn orphan_awards<C: ConnectionTrait>(
    db: &C,
    limit: u64,
) -> Result<Vec<contribution_entries::Model>, DbErr> {
    let rows = db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT e.id
               FROM contribution_entries e
              WHERE e.entry_type = 'award'
                AND e.source_type IS NOT NULL
                AND e.event_pid IS NOT NULL
                AND NOT EXISTS (SELECT 1 FROM events ev WHERE ev.pid = e.event_pid)
                AND NOT EXISTS (SELECT 1 FROM contribution_entries r WHERE r.reverses_entry_id = e.id)
              ORDER BY e.id
              LIMIT $1",
            [i64::try_from(limit).unwrap_or(i64::MAX).into()],
        ))
        .await?;
    let ids: Vec<i64> = rows
        .iter()
        .map(|r| r.try_get::<i64>("", "id"))
        .collect::<Result<_, _>>()?;
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    contribution_entries::Entity::find()
        .filter(contribution_entries::Column::Id.is_in(ids))
        .order_by_asc(contribution_entries::Column::Id)
        .all(db)
        .await
}

#[cfg(test)]
mod tests {
    use chrono::{TimeZone, Utc};

    use super::*;
    use crate::services::contributions::{
        evidence_sources::{CheckInSource, QuestionSource, TalkSource, VolunteerSource},
        rules::RuleVersion,
    };

    fn t(day: u32) -> DateTime<FixedOffset> {
        Utc.with_ymd_and_hms(2026, 3, day, 10, 0, 0)
            .unwrap()
            .fixed_offset()
    }

    fn timeline() -> RuleTimeline {
        let seed = [
            (ContributionKind::EventAttendance, 10),
            (ContributionKind::QaQuestion, 2),
            (ContributionKind::TopicProposal, 5),
            (ContributionKind::CoSpeakerTalk, 30),
            (ContributionKind::SpeakerTalk, 50),
            (ContributionKind::VolunteerTask, 25),
        ];
        RuleTimeline::from_versions(
            seed.iter()
                .enumerate()
                .map(|(i, (kind, points))| RuleVersion {
                    id: Some(i64::try_from(i).unwrap() + 1),
                    pid: None,
                    kind: *kind,
                    points: Some(*points),
                    enabled: true,
                    effective_from: Utc
                        .with_ymd_and_hms(2000, 1, 1, 0, 0, 0)
                        .unwrap()
                        .fixed_offset(),
                })
                .collect(),
        )
    }

    fn event(status: &str) -> EventSource {
        EventSource {
            id: 1,
            pid: Uuid::from_u128(100),
            title: "Meetup".to_string(),
            status: status.to_string(),
            starts_at: t(1),
        }
    }

    fn batch() -> EventBatchSources {
        let mut sources = EventBatchSources::default();
        sources.events.insert(1, event("completed"));
        sources
    }

    fn award(
        id: i64,
        member: i64,
        kind: &str,
        source: (&str, i64),
        origin: &str,
    ) -> contribution_entries::Model {
        contribution_entries::Model {
            id,
            pid: Uuid::new_v4(),
            member_user_id: member,
            entry_type: "award".to_string(),
            kind: kind.to_string(),
            points: 10,
            source_type: Some(source.0.to_string()),
            source_id: Some(source.1),
            source_generation: Some(1),
            event_id: Some(1),
            event_pid: Some(Uuid::from_u128(100)),
            event_title_snapshot: Some("Meetup".to_string()),
            contributed_at: t(1),
            recorded_at: t(2),
            public_description: None,
            internal_reason: None,
            system_reason: Some("event_completed".to_string()),
            origin: origin.to_string(),
            created_by_user_id: None,
            operation_id: None,
            rule_id: Some(1),
            reverses_entry_id: None,
            replaces_entry_id: None,
            backfill_run_id: None,
            revision: 1,
        }
    }

    fn kinds_of(plan: &Plan) -> Vec<(i64, &'static str, &'static str)> {
        plan.rows
            .iter()
            .map(|r| (r.member_user_id, r.kind.as_str(), r.entry_type.as_str()))
            .collect()
    }

    #[test]
    fn presence_tier_prefers_the_main_speaker_and_skips_no_shows() {
        let mut sources = batch();
        // Member 10: main speaker with a check-in -> speaker_talk only.
        // Member 11: co-speaker with a ticket but no check-in at a door event -> nothing.
        // Member 12: attendee -> attendance.
        sources.talks = vec![
            TalkSource {
                id: 1,
                event_id: 1,
                user_id: 10,
                main_speaker: true,
                has_ticket: true,
            },
            TalkSource {
                id: 2,
                event_id: 1,
                user_id: 11,
                main_speaker: false,
                has_ticket: true,
            },
        ];
        sources.check_ins = vec![
            CheckInSource {
                id: 5,
                event_id: 1,
                user_id: 10,
                checked_in_at: t(1),
            },
            CheckInSource {
                id: 6,
                event_id: 1,
                user_id: 12,
                checked_in_at: t(1),
            },
        ];
        let plan = plan_loaded_events(&sources, &timeline(), None).unwrap();
        assert_eq!(
            kinds_of(&plan),
            vec![
                (10, "speaker_talk", "award"),
                (12, "event_attendance", "award")
            ]
        );
        assert_eq!(
            plan.stats
                .skipped(ContributionKind::CoSpeakerTalk, SkipReason::SpeakerNoShow),
            1
        );
        let speaker = &plan.rows[0];
        assert_eq!(speaker.points, 50);
        assert_eq!(speaker.contributed_at, t(1));
        assert_eq!(speaker.source_generation, Some(1));
    }

    #[test]
    fn talks_need_no_check_in_when_the_event_never_used_the_door() {
        let mut sources = batch();
        sources.talks = vec![TalkSource {
            id: 1,
            event_id: 1,
            user_id: 10,
            main_speaker: false,
            has_ticket: true,
        }];
        let plan = plan_loaded_events(&sources, &timeline(), None).unwrap();
        assert_eq!(kinds_of(&plan), vec![(10, "co_speaker_talk", "award")]);
    }

    #[test]
    fn a_higher_tier_supersedes_an_active_system_attendance_award() {
        let mut sources = batch();
        sources.talks = vec![TalkSource {
            id: 1,
            event_id: 1,
            user_id: 10,
            main_speaker: true,
            has_ticket: true,
        }];
        sources.check_ins = vec![CheckInSource {
            id: 5,
            event_id: 1,
            user_id: 10,
            checked_in_at: t(1),
        }];
        sources.ledger = vec![award(
            1,
            10,
            "event_attendance",
            ("event_check_in", 5),
            "system",
        )];
        let plan = plan_loaded_events(&sources, &timeline(), None).unwrap();
        assert_eq!(
            kinds_of(&plan),
            vec![
                (10, "event_attendance", "reversal"),
                (10, "speaker_talk", "award")
            ]
        );
        assert_eq!(
            plan.rows[0].system_reason,
            Some(SystemReason::TierSuperseded)
        );
        assert_eq!(plan.rows[0].reverses_entry_id, Some(1));
    }

    #[test]
    fn admin_presence_awards_and_sticky_reversals_win() {
        let mut sources = batch();
        sources.check_ins = vec![
            CheckInSource {
                id: 5,
                event_id: 1,
                user_id: 10,
                checked_in_at: t(1),
            },
            CheckInSource {
                id: 6,
                event_id: 1,
                user_id: 11,
                checked_in_at: t(1),
            },
        ];
        sources.talks = vec![TalkSource {
            id: 1,
            event_id: 1,
            user_id: 10,
            main_speaker: true,
            has_ticket: false,
        }];
        let mut admin_credit = award(1, 10, "event_attendance", ("event_check_in", 5), "admin");
        admin_credit.created_by_user_id = Some(99);
        let system = award(2, 11, "event_attendance", ("event_check_in", 6), "system");
        let mut admin_reversal = award(3, 11, "event_attendance", ("event_check_in", 6), "admin");
        admin_reversal.entry_type = "reversal".to_string();
        admin_reversal.points = -10;
        admin_reversal.source_generation = None;
        admin_reversal.reverses_entry_id = Some(2);
        sources.ledger = vec![admin_credit, system, admin_reversal];
        let plan = plan_loaded_events(&sources, &timeline(), None).unwrap();
        assert!(plan.is_empty(), "{:?}", kinds_of(&plan));
        assert_eq!(
            plan.stats
                .skipped(ContributionKind::EventAttendance, SkipReason::AdminSticky),
            1
        );
    }

    #[test]
    fn questions_and_volunteers_follow_their_verification_rules() {
        let mut sources = batch();
        sources.questions = vec![
            QuestionSource {
                id: 1,
                event_id: 1,
                author_user_id: 10,
                answered_by: Some(99),
                is_anonymous: false,
                created_at: t(2),
            },
            QuestionSource {
                id: 2,
                event_id: 1,
                author_user_id: 11,
                answered_by: Some(99),
                is_anonymous: true,
                created_at: t(2),
            },
            QuestionSource {
                id: 3,
                event_id: 1,
                author_user_id: 12,
                answered_by: Some(12),
                is_anonymous: false,
                created_at: t(2),
            },
        ];
        sources.volunteers = vec![VolunteerSource {
            id: 1,
            event_id: 1,
            user_id: 13,
            confirmed_by: Some(99),
        }];
        let plan = plan_loaded_events(&sources, &timeline(), None).unwrap();
        assert_eq!(
            kinds_of(&plan),
            vec![
                (10, "qa_question", "award"),
                (13, "volunteer_task", "award")
            ]
        );
        assert_eq!(plan.rows[0].contributed_at, t(2));
        assert_eq!(
            plan.stats
                .skipped(ContributionKind::QaQuestion, SkipReason::AnonymousQuestion),
            1
        );
        assert_eq!(
            plan.stats
                .skipped(ContributionKind::QaQuestion, SkipReason::SelfVerified),
            1
        );
    }

    #[test]
    fn a_reopened_question_is_reversed_and_re_awarded_with_the_next_generation() {
        let mut sources = batch();
        let mut first = award(1, 10, "qa_question", ("event_question", 1), "system");
        first.points = 2;
        sources.ledger = vec![first.clone()];
        let plan = plan_loaded_events(&sources, &timeline(), None).unwrap();
        assert_eq!(kinds_of(&plan), vec![(10, "qa_question", "reversal")]);
        assert_eq!(
            plan.rows[0].system_reason,
            Some(SystemReason::SourceInvalidated)
        );

        let mut reversal = first.clone();
        reversal.id = 2;
        reversal.entry_type = "reversal".to_string();
        reversal.points = -2;
        reversal.source_generation = None;
        reversal.reverses_entry_id = Some(1);
        sources.ledger = vec![first, reversal];
        sources.questions = vec![QuestionSource {
            id: 1,
            event_id: 1,
            author_user_id: 10,
            answered_by: Some(99),
            is_anonymous: false,
            created_at: t(1),
        }];
        let plan = plan_loaded_events(&sources, &timeline(), None).unwrap();
        assert_eq!(kinds_of(&plan), vec![(10, "qa_question", "award")]);
        assert_eq!(plan.rows[0].source_generation, Some(2));
    }

    #[test]
    fn events_that_are_not_completed_plan_nothing() {
        let mut sources = EventBatchSources::default();
        sources.events.insert(1, event("published"));
        sources.check_ins = vec![CheckInSource {
            id: 5,
            event_id: 1,
            user_id: 10,
            checked_in_at: t(1),
        }];
        let plan = plan_loaded_events(&sources, &timeline(), None).unwrap();
        assert!(plan.is_empty());
        assert_eq!(plan.stats.events_not_completed, 1);
    }

    #[test]
    fn member_scope_plans_only_that_member() {
        let mut sources = batch();
        sources.check_ins = vec![
            CheckInSource {
                id: 5,
                event_id: 1,
                user_id: 10,
                checked_in_at: t(1),
            },
            CheckInSource {
                id: 6,
                event_id: 1,
                user_id: 11,
                checked_in_at: t(1),
            },
        ];
        let plan = plan_loaded_events(&sources, &timeline(), Some(11)).unwrap();
        assert_eq!(kinds_of(&plan), vec![(11, "event_attendance", "award")]);
    }

    #[test]
    fn apply_refuses_rows_for_events_without_a_lock() {
        let mut sources = batch();
        sources.check_ins = vec![CheckInSource {
            id: 5,
            event_id: 1,
            user_id: 10,
            checked_in_at: t(1),
        }];
        let plan = plan_loaded_events(&sources, &timeline(), None).unwrap();
        assert_eq!(plan.rows.len(), 1);
        // `apply` runs this guard before any statement.
        let locks = EventLocks::held_for_update(&[2]);
        let err = unlocked_event(&locks, &plan).expect("refused");
        assert_eq!(err, 1);
        assert!(unlocked_event(&EventLocks::held_for_update(&[1]), &plan).is_none());
    }
}
