//! Per-event Organizer Prep Checklist tasks (`P3-F04`): task status lifecycle, overdue
//! calculation, completion summary aggregation, and event cloning with shifted due dates.

use chrono::{DateTime, Utc};
use loco_rs::model::ModelResult;
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ColumnTrait, DatabaseTransaction, EntityTrait, QueryFilter,
    QueryOrder,
};
use serde::{Deserialize, Serialize};
use std::str::FromStr;
use ts_rs::TS;
use uuid::Uuid;

use crate::models::_entities::{event_prep_tasks, events};

impl sea_orm::ActiveModelBehavior for event_prep_tasks::ActiveModel {}

pub const MAX_EVENT_PREP_TASKS: usize = 150;

/// Status of an event operational prep task (`P3-F04`).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum PrepTaskStatus {
    Todo,
    InProgress,
    Done,
    Skipped,
}

impl PrepTaskStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Todo => "todo",
            Self::InProgress => "in_progress",
            Self::Done => "done",
            Self::Skipped => "skipped",
        }
    }

    #[must_use]
    pub const fn is_open(self) -> bool {
        matches!(self, Self::Todo | Self::InProgress)
    }
}

impl FromStr for PrepTaskStatus {
    type Err = &'static str;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "todo" => Ok(Self::Todo),
            "in_progress" => Ok(Self::InProgress),
            "done" => Ok(Self::Done),
            "skipped" => Ok(Self::Skipped),
            _ => Err("unknown prep task status"),
        }
    }
}

/// Summary counters calculated across an event's prep checklist tasks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrepSummaryMetrics {
    pub total_tasks: i32,
    pub actionable_tasks: i32,
    pub todo_count: i32,
    pub in_progress_count: i32,
    pub done_count: i32,
    pub skipped_count: i32,
    pub overdue_count: i32,
    pub completion_pct: i32,
}

/// Returns `true` iff a prep task is currently open (`todo`/`in_progress`) and strictly past `due_at`.
#[must_use]
pub fn is_task_overdue(
    status: PrepTaskStatus,
    due_at: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
) -> bool {
    status.is_open() && due_at.is_some_and(|due| due < now)
}

/// Aggregates completion progress and overdue counters, excluding `skipped` tasks from the
/// completion denominator and returning `0%` when `actionable_tasks == 0`.
#[must_use]
pub fn summarize_tasks<I>(items: I, now: DateTime<Utc>) -> PrepSummaryMetrics
where
    I: IntoIterator<Item = (PrepTaskStatus, Option<DateTime<Utc>>)>,
{
    let mut total = 0_i32;
    let mut todo = 0_i32;
    let mut in_progress = 0_i32;
    let mut done = 0_i32;
    let mut skipped = 0_i32;
    let mut overdue = 0_i32;

    for (status, due_at) in items {
        total += 1;
        match status {
            PrepTaskStatus::Todo => todo += 1,
            PrepTaskStatus::InProgress => in_progress += 1,
            PrepTaskStatus::Done => done += 1,
            PrepTaskStatus::Skipped => skipped += 1,
        }
        if is_task_overdue(status, due_at, now) {
            overdue += 1;
        }
    }

    let actionable = total - skipped;
    let completion_pct = if actionable == 0 {
        0
    } else {
        (done * 100) / actionable
    };

    PrepSummaryMetrics {
        total_tasks: total,
        actionable_tasks: actionable,
        todo_count: todo,
        in_progress_count: in_progress,
        done_count: done,
        skipped_count: skipped,
        overdue_count: overdue,
        completion_pct,
    }
}

/// Shifts a source task's `due_at` by `target_starts_at - source_starts_at` for event cloning.
#[must_use]
pub fn shift_due_at(
    due_at: Option<DateTime<Utc>>,
    source_starts_at: DateTime<Utc>,
    target_starts_at: DateTime<Utc>,
) -> Option<DateTime<Utc>> {
    let orig = due_at?;
    let delta = target_starts_at.signed_duration_since(source_starts_at);
    orig.checked_add_signed(delta)
}

/// Clones all prep checklist tasks from `source_event` into `target_event` inside the caller's
/// transaction (`P3-F04-T05`). Cloned tasks start fresh (`status = 'todo'`, unassigned, uncompleted)
/// with `due_at` shifted relative to `target_event.starts_at`.
pub async fn clone_for_event(
    tx: &DatabaseTransaction,
    source_event: &events::Model,
    target_event: &events::Model,
    actor_user_id: i64,
    now: DateTime<Utc>,
) -> ModelResult<usize> {
    let source_tasks = event_prep_tasks::Entity::find()
        .filter(event_prep_tasks::Column::EventId.eq(source_event.id))
        .order_by_asc(event_prep_tasks::Column::DisplayOrder)
        .order_by_asc(event_prep_tasks::Column::Id)
        .all(tx)
        .await?;

    let count = source_tasks.len();
    if count == 0 {
        return Ok(0);
    }

    let source_starts = source_event.starts_at.to_utc();
    let target_starts = target_event.starts_at.to_utc();
    let now_fixed = now.fixed_offset();

    for src in source_tasks {
        let shifted_due =
            shift_due_at(src.due_at.map(|d| d.to_utc()), source_starts, target_starts)
                .map(Into::into);
        event_prep_tasks::ActiveModel {
            pid: Set(Uuid::new_v4()),
            event_id: Set(target_event.id),
            source_template_id: Set(src.source_template_id),
            category: Set(src.category),
            title: Set(src.title),
            notes: Set(src.notes),
            status: Set(PrepTaskStatus::Todo.as_str().to_string()),
            assignee_user_id: Set(None),
            due_at: Set(shifted_due),
            display_order: Set(src.display_order),
            completed_at: Set(None),
            completed_by: Set(None),
            created_by: Set(actor_user_id),
            updated_by: Set(Some(actor_user_id)),
            created_at: Set(now_fixed),
            updated_at: Set(now_fixed),
            ..Default::default()
        }
        .insert(tx)
        .await?;
    }

    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn overdue_excludes_done_skipped_and_missing_due_dates() {
        let now = Utc
            .with_ymd_and_hms(2026, 12, 10, 12, 0, 0)
            .single()
            .unwrap();
        let past = Utc
            .with_ymd_and_hms(2026, 12, 9, 12, 0, 0)
            .single()
            .unwrap();
        let future = Utc
            .with_ymd_and_hms(2026, 12, 11, 12, 0, 0)
            .single()
            .unwrap();

        assert!(is_task_overdue(PrepTaskStatus::Todo, Some(past), now));
        assert!(is_task_overdue(PrepTaskStatus::InProgress, Some(past), now));
        assert!(!is_task_overdue(PrepTaskStatus::Todo, Some(now), now));
        assert!(!is_task_overdue(PrepTaskStatus::Todo, Some(future), now));
        assert!(!is_task_overdue(PrepTaskStatus::Todo, None, now));
        assert!(!is_task_overdue(PrepTaskStatus::Done, Some(past), now));
        assert!(!is_task_overdue(PrepTaskStatus::Skipped, Some(past), now));
    }

    #[test]
    fn summarize_tasks_handles_empty_and_all_skipped_without_div_by_zero() {
        let now = Utc
            .with_ymd_and_hms(2026, 12, 10, 12, 0, 0)
            .single()
            .unwrap();
        let empty = summarize_tasks(Vec::new(), now);
        assert_eq!(empty.total_tasks, 0);
        assert_eq!(empty.actionable_tasks, 0);
        assert_eq!(empty.completion_pct, 0);

        let all_skipped = summarize_tasks(
            [
                (PrepTaskStatus::Skipped, Some(now)),
                (PrepTaskStatus::Skipped, None),
            ],
            now,
        );
        assert_eq!(all_skipped.total_tasks, 2);
        assert_eq!(all_skipped.actionable_tasks, 0);
        assert_eq!(all_skipped.skipped_count, 2);
        assert_eq!(all_skipped.completion_pct, 0);
    }

    #[test]
    fn summarize_tasks_computes_floor_percentage_and_overdue_count() {
        let now = Utc
            .with_ymd_and_hms(2026, 12, 10, 12, 0, 0)
            .single()
            .unwrap();
        let past = Utc
            .with_ymd_and_hms(2026, 12, 8, 12, 0, 0)
            .single()
            .unwrap();
        let future = Utc
            .with_ymd_and_hms(2026, 12, 12, 12, 0, 0)
            .single()
            .unwrap();

        let summary = summarize_tasks(
            [
                (PrepTaskStatus::Done, Some(past)),
                (PrepTaskStatus::Todo, Some(past)),
                (PrepTaskStatus::InProgress, Some(future)),
                (PrepTaskStatus::Skipped, Some(past)),
            ],
            now,
        );
        assert_eq!(summary.total_tasks, 4);
        assert_eq!(summary.actionable_tasks, 3);
        assert_eq!(summary.done_count, 1);
        assert_eq!(summary.todo_count, 1);
        assert_eq!(summary.in_progress_count, 1);
        assert_eq!(summary.skipped_count, 1);
        assert_eq!(summary.overdue_count, 1);
        assert_eq!(summary.completion_pct, 33);
    }

    #[test]
    fn shift_due_at_preserves_lead_time_relative_to_event_start() {
        let src_start = Utc
            .with_ymd_and_hms(2026, 12, 10, 11, 0, 0)
            .single()
            .unwrap();
        let dst_start = Utc
            .with_ymd_and_hms(2027, 1, 10, 11, 0, 0)
            .single()
            .unwrap();
        let src_due = Utc
            .with_ymd_and_hms(2026, 12, 3, 11, 0, 0)
            .single()
            .unwrap();

        assert_eq!(shift_due_at(None, src_start, dst_start), None);
        assert_eq!(
            shift_due_at(Some(src_due), src_start, dst_start),
            Utc.with_ymd_and_hms(2027, 1, 3, 11, 0, 0).single()
        );
    }
}
