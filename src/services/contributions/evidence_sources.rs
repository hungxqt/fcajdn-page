//! Batch loaders of verified source state (design 3.1, 4.5). One statement per source per batch,
//! never one per member. Callers that write read these after the ledger lock; dry runs and reports
//! read them inside one `REPEATABLE READ READ ONLY` transaction.

use std::collections::BTreeMap;

use chrono::{DateTime, FixedOffset};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbBackend, DbErr, EntityTrait, QueryFilter, QueryOrder,
    Statement, Value,
};
use uuid::Uuid;

use crate::models::_entities::contribution_entries;

/// A completed (or not) event of the batch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventSource {
    pub id: i64,
    pub pid: Uuid,
    pub title: String,
    pub status: String,
    pub starts_at: DateTime<FixedOffset>,
}

impl EventSource {
    #[must_use]
    pub fn is_completed(&self) -> bool {
        self.status == "completed"
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckInSource {
    pub id: i64,
    pub event_id: i64,
    pub user_id: i64,
    pub checked_in_at: DateTime<FixedOffset>,
}

/// An approved `speaker` or `co_speaker` participation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TalkSource {
    pub id: i64,
    pub event_id: i64,
    pub user_id: i64,
    /// `true` for `speaker`, `false` for `co_speaker`.
    pub main_speaker: bool,
    pub has_ticket: bool,
}

/// A `completed` volunteer assignment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VolunteerSource {
    pub id: i64,
    pub event_id: i64,
    pub user_id: i64,
    pub confirmed_by: Option<i64>,
}

/// An `answered` question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestionSource {
    pub id: i64,
    pub event_id: i64,
    pub author_user_id: i64,
    pub answered_by: Option<i64>,
    pub is_anonymous: bool,
    pub created_at: DateTime<FixedOffset>,
}

/// Everything the planner needs for a set of events.
#[derive(Debug, Clone, Default)]
pub struct EventBatchSources {
    pub events: BTreeMap<i64, EventSource>,
    pub check_ins: Vec<CheckInSource>,
    pub talks: Vec<TalkSource>,
    pub volunteers: Vec<VolunteerSource>,
    pub questions: Vec<QuestionSource>,
    /// Ledger rows with a source key that name one of the events (by `event_pid`).
    pub ledger: Vec<contribution_entries::Model>,
}

impl EventBatchSources {
    /// The event used door check-in: it has at least one check-in row.
    #[must_use]
    pub fn uses_door_check_in(&self, event_id: i64) -> bool {
        self.check_ins.iter().any(|c| c.event_id == event_id)
    }

    #[must_use]
    pub fn has_check_in(&self, event_id: i64, user_id: i64) -> bool {
        self.check_ins
            .iter()
            .any(|c| c.event_id == event_id && c.user_id == user_id)
    }
}

/// Load the batch's events and their verified sources and sourced ledger rows.
///
/// # Errors
/// A database error.
pub async fn load_events<C: ConnectionTrait>(
    db: &C,
    event_ids: &[i64],
) -> Result<EventBatchSources, DbErr> {
    let mut ids = event_ids.to_vec();
    ids.sort_unstable();
    ids.dedup();
    let mut out = EventBatchSources::default();
    if ids.is_empty() {
        return Ok(out);
    }
    let ids_value = || Value::from(ids.clone());

    for row in db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT id, pid, title, status, starts_at FROM events WHERE id = ANY($1::bigint[])",
            vec![ids_value()],
        ))
        .await?
    {
        let event = EventSource {
            id: row.try_get("", "id")?,
            pid: row.try_get("", "pid")?,
            title: row.try_get("", "title")?,
            status: row.try_get("", "status")?,
            starts_at: row.try_get("", "starts_at")?,
        };
        out.events.insert(event.id, event);
    }
    if out.events.is_empty() {
        return Ok(out);
    }

    for row in db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT id, event_id, user_id, checked_in_at
               FROM event_check_ins
              WHERE event_id = ANY($1::bigint[])
              ORDER BY id",
            vec![ids_value()],
        ))
        .await?
    {
        out.check_ins.push(CheckInSource {
            id: row.try_get("", "id")?,
            event_id: row.try_get("", "event_id")?,
            user_id: row.try_get("", "user_id")?,
            checked_in_at: row.try_get("", "checked_in_at")?,
        });
    }

    for row in db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT ep.id, ep.event_id, ep.user_id, ep.participation_type,
                    EXISTS (SELECT 1 FROM event_tickets t WHERE t.participation_id = ep.id) AS has_ticket
               FROM event_participations ep
              WHERE ep.event_id = ANY($1::bigint[])
                AND ep.participation_type IN ('speaker', 'co_speaker')
                AND ep.status = 'approved'
              ORDER BY ep.id",
            vec![ids_value()],
        ))
        .await?
    {
        let participation_type: String = row.try_get("", "participation_type")?;
        out.talks.push(TalkSource {
            id: row.try_get("", "id")?,
            event_id: row.try_get("", "event_id")?,
            user_id: row.try_get("", "user_id")?,
            main_speaker: participation_type == "speaker",
            has_ticket: row.try_get("", "has_ticket")?,
        });
    }

    for row in db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT id, event_id, user_id, confirmed_by
               FROM event_volunteer_assignments
              WHERE event_id = ANY($1::bigint[]) AND status = 'completed'
              ORDER BY id",
            vec![ids_value()],
        ))
        .await?
    {
        out.volunteers.push(VolunteerSource {
            id: row.try_get("", "id")?,
            event_id: row.try_get("", "event_id")?,
            user_id: row.try_get("", "user_id")?,
            confirmed_by: row.try_get("", "confirmed_by")?,
        });
    }

    for row in db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT id, event_id, author_user_id, answered_by, is_anonymous, created_at
               FROM event_questions
              WHERE event_id = ANY($1::bigint[]) AND status = 'answered'
              ORDER BY id",
            vec![ids_value()],
        ))
        .await?
    {
        out.questions.push(QuestionSource {
            id: row.try_get("", "id")?,
            event_id: row.try_get("", "event_id")?,
            author_user_id: row.try_get("", "author_user_id")?,
            answered_by: row.try_get("", "answered_by")?,
            is_anonymous: row.try_get("", "is_anonymous")?,
            created_at: row.try_get("", "created_at")?,
        });
    }

    let pids: Vec<Uuid> = out.events.values().map(|e| e.pid).collect();
    out.ledger = contribution_entries::Entity::find()
        .filter(contribution_entries::Column::EventPid.is_in(pids))
        .filter(contribution_entries::Column::SourceType.is_not_null())
        .order_by_asc(contribution_entries::Column::Id)
        .all(db)
        .await?;
    Ok(out)
}

/// The approval that a topic award rests on (design 3.1): the first `topic_request.moderated`
/// audit row with `to_status` in (`accepted_for_cfp`, `scheduled`) after the latest one with
/// `to_status = 'open'`, or since creation when there is none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopicApproval {
    pub approved_at: DateTime<FixedOffset>,
    pub approver_user_id: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopicSource {
    pub id: i64,
    pub pid: Uuid,
    pub author_user_id: i64,
    pub status: String,
    pub approval: Option<TopicApproval>,
}

/// Topics and their approval, for live hooks, the backfill and the repair task alike.
///
/// # Errors
/// A database error.
pub async fn topic_approval<C: ConnectionTrait>(
    db: &C,
    topic_ids: &[i64],
) -> Result<Vec<TopicSource>, DbErr> {
    let mut ids = topic_ids.to_vec();
    ids.sort_unstable();
    ids.dedup();
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let rows = db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT t.id, t.pid, t.author_user_id, t.status,
                    appr.created_at AS approved_at, appr.actor_user_id AS approver_user_id
               FROM community_topic_requests t
               LEFT JOIN LATERAL (
                 SELECT a.created_at, a.id
                   FROM admin_audit_logs a
                  WHERE a.target_type = 'topic_request'
                    AND a.target_pid = t.pid
                    AND a.action = 'topic_request.moderated'
                    AND a.metadata ->> 'to_status' = 'open'
                  ORDER BY a.created_at DESC, a.id DESC
                  LIMIT 1
               ) last_open ON TRUE
               LEFT JOIN LATERAL (
                 SELECT a.created_at, a.actor_user_id
                   FROM admin_audit_logs a
                  WHERE a.target_type = 'topic_request'
                    AND a.target_pid = t.pid
                    AND a.action = 'topic_request.moderated'
                    AND a.metadata ->> 'to_status' IN ('accepted_for_cfp', 'scheduled')
                    AND (last_open.id IS NULL
                         OR (a.created_at, a.id) > (last_open.created_at, last_open.id))
                  ORDER BY a.created_at ASC, a.id ASC
                  LIMIT 1
               ) appr ON TRUE
              WHERE t.id = ANY($1::bigint[])
              ORDER BY t.id",
            vec![Value::from(ids)],
        ))
        .await?;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let approved_at: Option<DateTime<FixedOffset>> = row.try_get("", "approved_at")?;
        let approver: Option<i64> = row.try_get("", "approver_user_id")?;
        out.push(TopicSource {
            id: row.try_get("", "id")?,
            pid: row.try_get("", "pid")?,
            author_user_id: row.try_get("", "author_user_id")?,
            status: row.try_get("", "status")?,
            approval: approved_at
                .zip(approver)
                .map(|(approved_at, approver_user_id)| TopicApproval {
                    approved_at,
                    approver_user_id,
                }),
        });
    }
    Ok(out)
}

/// Ledger rows of the given topics (awards and their reversals).
///
/// # Errors
/// A database error.
pub async fn load_topic_ledger<C: ConnectionTrait>(
    db: &C,
    topic_ids: &[i64],
) -> Result<Vec<contribution_entries::Model>, DbErr> {
    if topic_ids.is_empty() {
        return Ok(Vec::new());
    }
    contribution_entries::Entity::find()
        .filter(contribution_entries::Column::SourceType.eq("topic_request"))
        .filter(contribution_entries::Column::SourceId.is_in(topic_ids.to_vec()))
        .order_by_asc(contribution_entries::Column::Id)
        .all(db)
        .await
}
