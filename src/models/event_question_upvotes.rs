//! Live event Q&A question upvote join model (`Finding 32`).

use std::collections::HashSet;

use chrono::Utc;
use loco_rs::prelude::*;
use sea_orm::{
    ActiveValue::Set, ConnectionTrait, DatabaseTransaction, DbBackend, EntityTrait, QueryFilter,
    Statement, Value,
};

pub use super::_entities::event_question_upvotes::{
    self, ActiveModel, Column, Entity, Model, Relation,
};

impl ActiveModelBehavior for ActiveModel {}

impl Model {
    pub async fn upvoted_ids_for_user<C: ConnectionTrait>(
        db: &C,
        user_id: i64,
        question_ids: &[i64],
    ) -> ModelResult<HashSet<i64>> {
        if question_ids.is_empty() {
            return Ok(HashSet::new());
        }
        let rows = db
            .query_all_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT question_id
                   FROM event_question_upvotes
                  WHERE user_id = $1::bigint
                    AND question_id = ANY($2::bigint[])",
                vec![user_id.into(), Value::from(question_ids.to_vec())],
            ))
            .await?;
        let mut set = HashSet::with_capacity(rows.len());
        for row in rows {
            set.insert(row.try_get::<i64>("", "question_id")?);
        }
        Ok(set)
    }

    pub async fn exists_for_user<C: ConnectionTrait>(
        db: &C,
        question_id: i64,
        user_id: i64,
    ) -> ModelResult<bool> {
        Ok(Entity::find()
            .filter(Column::QuestionId.eq(question_id))
            .filter(Column::UserId.eq(user_id))
            .one(db)
            .await?
            .is_some())
    }

    pub async fn insert_in_tx(
        tx: &DatabaseTransaction,
        question_id: i64,
        user_id: i64,
    ) -> ModelResult<()> {
        let am = ActiveModel {
            question_id: Set(question_id),
            user_id: Set(user_id),
            created_at: Set(Utc::now().fixed_offset()),
        };
        sea_orm::ActiveModelTrait::insert(am, tx).await?;
        Ok(())
    }

    pub async fn delete_in_tx(
        tx: &DatabaseTransaction,
        question_id: i64,
        user_id: i64,
    ) -> ModelResult<u64> {
        let res = Entity::delete_many()
            .filter(Column::QuestionId.eq(question_id))
            .filter(Column::UserId.eq(user_id))
            .exec(tx)
            .await?;
        Ok(res.rows_affected)
    }
}
