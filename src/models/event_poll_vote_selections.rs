//! Poll vote option selection domain model (`event_poll_vote_selections`, `P2-F01`).

use std::collections::HashMap;

use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ColumnTrait, ConnectionTrait, DatabaseTransaction,
    DbBackend, EntityTrait, FromQueryResult, QueryFilter, QueryOrder, Statement, Value,
};

pub use super::_entities::event_poll_vote_selections::{self, ActiveModel, Column, Entity, Model};
use crate::errors::AppError;

pub type EventPollVoteSelections = Entity;

impl sea_orm::ActiveModelBehavior for ActiveModel {}

#[derive(Debug, Clone, FromQueryResult)]
pub struct PollOptionCountRow {
    pub poll_id: i64,
    pub option_id: i64,
    pub vote_count: i64,
}

impl Model {
    /// Load sorted option IDs chosen in one submission.
    ///
    /// # Errors
    /// Propagates database errors.
    pub async fn list_option_ids_for_submission<C: ConnectionTrait>(
        db: &C,
        submission_id: i64,
    ) -> Result<Vec<i64>, AppError> {
        let rows = Entity::find()
            .filter(Column::SubmissionId.eq(submission_id))
            .order_by_asc(Column::OptionId)
            .all(db)
            .await?;
        Ok(rows.into_iter().map(|r| r.option_id).collect())
    }

    /// Load selected option IDs grouped by `submission_id` (`submission_id -> Vec<option_id>`).
    ///
    /// # Errors
    /// Propagates database errors.
    pub async fn map_option_ids_for_submissions<C: ConnectionTrait>(
        db: &C,
        submission_ids: &[i64],
    ) -> Result<HashMap<i64, Vec<i64>>, AppError> {
        if submission_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let rows = Entity::find()
            .filter(Column::SubmissionId.is_in(submission_ids.iter().copied()))
            .order_by_asc(Column::OptionId)
            .all(db)
            .await?;
        let mut map: HashMap<i64, Vec<i64>> = HashMap::new();
        for row in rows {
            map.entry(row.submission_id)
                .or_default()
                .push(row.option_id);
        }
        Ok(map)
    }

    /// Aggregate option vote counts across a set of polls using `ix_event_poll_vote_selections_poll_option`.
    ///
    /// # Errors
    /// Propagates database errors.
    pub async fn count_by_option_for_polls<C: ConnectionTrait>(
        db: &C,
        poll_ids: &[i64],
    ) -> Result<HashMap<(i64, i64), i64>, AppError> {
        if poll_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let rows = PollOptionCountRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT poll_id, option_id, COUNT(*)::bigint AS vote_count
               FROM event_poll_vote_selections
              WHERE poll_id = ANY($1::bigint[])
              GROUP BY poll_id, option_id",
            vec![Value::from(poll_ids.to_vec())],
        ))
        .all(db)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| ((r.poll_id, r.option_id), r.vote_count))
            .collect())
    }

    /// Replace all selections for one submission inside a vote transaction.
    ///
    /// # Errors
    /// Propagates database errors including composite FK checks if an option belongs to another poll.
    pub async fn replace_selections_in_tx(
        tx: &DatabaseTransaction,
        submission_id: i64,
        poll_id: i64,
        option_ids: &[i64],
    ) -> Result<(), AppError> {
        Entity::delete_many()
            .filter(Column::SubmissionId.eq(submission_id))
            .exec(tx)
            .await?;

        for &option_id in option_ids {
            ActiveModel {
                submission_id: Set(submission_id),
                poll_id: Set(poll_id),
                option_id: Set(option_id),
            }
            .insert(tx)
            .await?;
        }
        Ok(())
    }
}
