//! Poll vote submission domain model (`event_poll_vote_submissions`, `P2-F01`).

use std::collections::HashMap;

use loco_rs::prelude::DateTimeWithTimeZone;
use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseTransaction, DbBackend, EntityTrait, FromQueryResult,
    QueryFilter, Statement, Value,
};
use uuid::Uuid;

pub use super::_entities::event_poll_vote_submissions::{self, ActiveModel, Column, Entity, Model};
use crate::errors::AppError;

pub type EventPollVoteSubmissions = Entity;

impl sea_orm::ActiveModelBehavior for ActiveModel {}

/// Compact vote count and quiz accuracy rollup row per poll.
#[derive(Debug, Clone, FromQueryResult)]
pub struct PollSubmissionStatsRow {
    pub poll_id: i64,
    pub total_voters: i64,
    pub quiz_correct_voters: i64,
}

/// Identified voter row joined with active user and event participation details.
#[derive(Debug, Clone, FromQueryResult)]
pub struct PollIdentifiedVoterRow {
    pub submission_id: i64,
    pub user_pid: Uuid,
    pub user_name: String,
    pub user_status: String,
    pub participation_role: String,
    pub voted_at: DateTimeWithTimeZone,
}

impl Model {
    /// Load one user's submission for a poll, if present.
    ///
    /// # Errors
    /// Propagates database errors.
    pub async fn find_by_poll_and_user<C: ConnectionTrait>(
        db: &C,
        poll_id: i64,
        user_id: i64,
    ) -> Result<Option<Self>, AppError> {
        Ok(Entity::find()
            .filter(Column::PollId.eq(poll_id))
            .filter(Column::UserId.eq(user_id))
            .one(db)
            .await?)
    }

    /// List all submissions by `user_id` across the given `poll_ids`.
    ///
    /// # Errors
    /// Propagates database errors.
    pub async fn list_for_user_and_polls<C: ConnectionTrait>(
        db: &C,
        user_id: i64,
        poll_ids: &[i64],
    ) -> Result<Vec<Self>, AppError> {
        if poll_ids.is_empty() {
            return Ok(Vec::new());
        }
        Ok(Entity::find()
            .filter(Column::UserId.eq(user_id))
            .filter(Column::PollId.is_in(poll_ids.iter().copied()))
            .all(db)
            .await?)
    }

    /// Attempt an idempotent/race-safe insert into `event_poll_vote_submissions` using
    /// `ON CONFLICT (poll_id, user_id) DO NOTHING RETURNING id`.
    /// Returns `Some(submission_id)` if newly inserted, `None` on conflict.
    ///
    /// # Errors
    /// Propagates database errors.
    pub async fn try_insert_in_tx(
        tx: &DatabaseTransaction,
        poll_id: i64,
        event_id: i64,
        user_id: i64,
        is_correct: Option<bool>,
        now: DateTimeWithTimeZone,
    ) -> Result<Option<i64>, AppError> {
        #[derive(FromQueryResult)]
        struct InsertedId {
            id: i64,
        }
        let row = InsertedId::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "INSERT INTO event_poll_vote_submissions
                 (poll_id, event_id, user_id, vote_version, is_correct, created_at, updated_at)
             VALUES ($1, $2, $3, 1, $4, $5, $5)
             ON CONFLICT (poll_id, user_id) DO NOTHING
             RETURNING id",
            vec![
                poll_id.into(),
                event_id.into(),
                user_id.into(),
                is_correct.into(),
                now.into(),
            ],
        ))
        .one(tx)
        .await?;
        Ok(row.map(|r| r.id))
    }

    /// Increment `vote_version`, update `is_correct`, and stamp `updated_at` on an existing
    /// submission inside a vote-change transaction.
    ///
    /// # Errors
    /// Propagates database errors.
    pub async fn update_vote_in_tx(
        tx: &DatabaseTransaction,
        submission_id: i64,
        is_correct: Option<bool>,
        now: DateTimeWithTimeZone,
    ) -> Result<(), AppError> {
        tx.execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE event_poll_vote_submissions
                SET vote_version = vote_version + 1,
                    is_correct = $2,
                    updated_at = $3
              WHERE id = $1",
            vec![submission_id.into(), is_correct.into(), now.into()],
        ))
        .await?;
        Ok(())
    }

    /// Recompute `is_correct` for every submission of a quiz inside the reveal transaction so
    /// aggregate quiz accuracy reflects exact answer-key matching even if precomputed or modified.
    ///
    /// # Errors
    /// Propagates database errors.
    pub async fn recompute_quiz_correctness_in_tx(
        tx: &DatabaseTransaction,
        poll_id: i64,
    ) -> Result<(), AppError> {
        tx.execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "WITH correct_opts AS (
                 SELECT COALESCE(array_agg(id ORDER BY id), ARRAY[]::bigint[]) AS ids
                   FROM event_poll_options
                  WHERE poll_id = $1 AND is_correct = TRUE
             ),
             sub_opts AS (
                 SELECT s.id AS submission_id,
                        COALESCE(array_agg(vs.option_id ORDER BY vs.option_id)
                            FILTER (WHERE vs.option_id IS NOT NULL), ARRAY[]::bigint[]) AS ids
                   FROM event_poll_vote_submissions s
                   LEFT JOIN event_poll_vote_selections vs ON vs.submission_id = s.id
                  WHERE s.poll_id = $1
                  GROUP BY s.id
             )
             UPDATE event_poll_vote_submissions s
                SET is_correct = (so.ids = co.ids AND cardinality(co.ids) > 0)
               FROM sub_opts so, correct_opts co
              WHERE s.id = so.submission_id
                AND s.poll_id = $1",
            vec![poll_id.into()],
        ))
        .await?;
        Ok(())
    }

    /// Fetch `(total_voters, quiz_correct_voters)` per poll for a batch of polls.
    ///
    /// # Errors
    /// Propagates database errors.
    pub async fn stats_for_polls<C: ConnectionTrait>(
        db: &C,
        poll_ids: &[i64],
    ) -> Result<HashMap<i64, PollSubmissionStatsRow>, AppError> {
        if poll_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let rows = PollSubmissionStatsRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT poll_id,
                    COUNT(*)::bigint AS total_voters,
                    COUNT(*) FILTER (WHERE is_correct IS TRUE)::bigint AS quiz_correct_voters
               FROM event_poll_vote_submissions
              WHERE poll_id = ANY($1::bigint[])
              GROUP BY poll_id",
            vec![Value::from(poll_ids.to_vec())],
        ))
        .all(db)
        .await?;
        Ok(rows.into_iter().map(|r| (r.poll_id, r)).collect())
    }

    /// Count distinct users who voted in at least one poll for an event.
    ///
    /// # Errors
    /// Propagates database errors.
    pub async fn count_unique_voters_for_event<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
    ) -> Result<i64, AppError> {
        #[derive(FromQueryResult)]
        struct CountRow {
            count: i64,
        }
        let row = CountRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT COUNT(DISTINCT user_id)::bigint AS count
               FROM event_poll_vote_submissions
              WHERE event_id = $1",
            vec![event_id.into()],
        ))
        .one(db)
        .await?;
        Ok(row.map_or(0, |r| r.count))
    }

    /// Count distinct eligible participants (`confirmed_participants` or `checked_in_only` or
    /// `authenticated`) as denominator for organizer participation rate analytics.
    /// Note: uses live event tables to compute accurate event-level denominators.
    ///
    /// # Errors
    /// Propagates database errors.
    pub async fn count_confirmed_and_checked_in_for_event<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
    ) -> Result<(i64, i64), AppError> {
        #[derive(FromQueryResult)]
        struct DenominatorRow {
            confirmed_count: i64,
            checked_in_count: i64,
        }
        let row = DenominatorRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT (
                 SELECT COUNT(DISTINCT ep.user_id)::bigint
                   FROM event_participations ep
                  WHERE ep.event_id = $1
                    AND ((ep.participation_type = 'attendee' AND ep.status = 'registered')
                      OR (ep.participation_type IN ('speaker', 'co_speaker') AND ep.status = 'approved'))
             ) AS confirmed_count,
             (
                 SELECT COUNT(DISTINCT ci.user_id)::bigint
                   FROM event_check_ins ci
                  WHERE ci.event_id = $1
             ) AS checked_in_count",
            vec![event_id.into()],
        ))
        .one(db)
        .await?;
        Ok(row.map_or((0, 0), |r| (r.confirmed_count, r.checked_in_count)))
    }

    /// List paginated non-anonymous voters (`is_anonymous = false`) for an organizer view.
    ///
    /// # Errors
    /// Propagates database errors.
    pub async fn list_identified_voters_page<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        poll_id: i64,
        limit: i64,
        offset: i64,
    ) -> Result<(Vec<PollIdentifiedVoterRow>, i64), AppError> {
        #[derive(FromQueryResult)]
        struct TotalRow {
            total: i64,
        }
        let total = TotalRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT COUNT(*)::bigint AS total
               FROM event_poll_vote_submissions
              WHERE poll_id = $1",
            vec![poll_id.into()],
        ))
        .one(db)
        .await?
        .map_or(0, |r| r.total);

        if total == 0 {
            return Ok((Vec::new(), 0));
        }

        let rows = PollIdentifiedVoterRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT s.id AS submission_id,
                    u.pid AS user_pid,
                    u.name AS user_name,
                    u.status AS user_status,
                    COALESCE(
                        (
                            SELECT CASE
                                     WHEN EXISTS (
                                         SELECT 1 FROM event_participations ep2
                                          WHERE ep2.event_id = $1
                                            AND ep2.user_id = u.id
                                            AND ep2.participation_type IN ('speaker', 'co_speaker')
                                            AND ep2.status = 'approved'
                                     ) THEN 'speaker'
                                     WHEN EXISTS (
                                         SELECT 1 FROM event_participations ep2
                                          WHERE ep2.event_id = $1
                                            AND ep2.user_id = u.id
                                            AND ep2.participation_type = 'attendee'
                                            AND ep2.status = 'registered'
                                     ) THEN 'attendee'
                                     WHEN EXISTS (
                                         SELECT 1 FROM event_staff_assignments esa
                                          WHERE esa.event_id = $1
                                            AND esa.user_id = u.id
                                            AND esa.status = 'active'
                                     ) THEN 'staff'
                                     ELSE 'member'
                                   END
                        ),
                        'member'
                    ) AS participation_role,
                    s.updated_at AS voted_at
               FROM event_poll_vote_submissions s
               JOIN users u ON u.id = s.user_id
              WHERE s.poll_id = $2
              ORDER BY s.updated_at DESC, s.id DESC
              LIMIT $3 OFFSET $4",
            vec![event_id.into(), poll_id.into(), limit.into(), offset.into()],
        ))
        .all(db)
        .await?;

        Ok((rows, total))
    }
}
