//! Community topic demand votes model (`Finding 37`).

use std::collections::HashSet;

use chrono::Utc;
use loco_rs::prelude::*;
use sea_orm::{
    ActiveValue::Set, ConnectionTrait, DatabaseTransaction, DbBackend, EntityTrait, QueryFilter,
    Statement, Value,
};

pub use super::_entities::community_topic_votes::{
    self, ActiveModel, Column, Entity, Model, Relation,
};

impl ActiveModelBehavior for ActiveModel {}

impl Model {
    /// Return set of `topic_request_id`s from `topic_ids` voted for by `user_id`.
    pub async fn voted_ids_for_user<C: ConnectionTrait>(
        db: &C,
        user_id: i64,
        topic_ids: &[i64],
    ) -> ModelResult<HashSet<i64>> {
        if topic_ids.is_empty() {
            return Ok(HashSet::new());
        }
        let rows = db
            .query_all_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT topic_request_id
                   FROM community_topic_votes
                  WHERE user_id = $1::bigint
                    AND topic_request_id = ANY($2::bigint[])",
                vec![user_id.into(), Value::from(topic_ids.to_vec())],
            ))
            .await?;
        let mut set = HashSet::with_capacity(rows.len());
        for row in rows {
            set.insert(row.try_get::<i64>("", "topic_request_id")?);
        }
        Ok(set)
    }

    /// True if `(topic_request_id, user_id)` has an existing vote row.
    pub async fn exists_for_user<C: ConnectionTrait>(
        db: &C,
        topic_request_id: i64,
        user_id: i64,
    ) -> ModelResult<bool> {
        Ok(Entity::find()
            .filter(Column::TopicRequestId.eq(topic_request_id))
            .filter(Column::UserId.eq(user_id))
            .one(db)
            .await?
            .is_some())
    }

    /// Insert a vote inside a transaction holding `community_topic_requests FOR UPDATE`.
    pub async fn insert_in_tx(
        tx: &DatabaseTransaction,
        topic_request_id: i64,
        user_id: i64,
    ) -> ModelResult<()> {
        let am = ActiveModel {
            topic_request_id: Set(topic_request_id),
            user_id: Set(user_id),
            created_at: Set(Utc::now().fixed_offset()),
        };
        sea_orm::ActiveModelTrait::insert(am, tx).await?;
        Ok(())
    }

    /// Delete a vote inside a transaction holding `community_topic_requests FOR UPDATE`.
    pub async fn delete_in_tx(
        tx: &DatabaseTransaction,
        topic_request_id: i64,
        user_id: i64,
    ) -> ModelResult<u64> {
        let res = Entity::delete_many()
            .filter(Column::TopicRequestId.eq(topic_request_id))
            .filter(Column::UserId.eq(user_id))
            .exec(tx)
            .await?;
        Ok(res.rows_affected)
    }
}
