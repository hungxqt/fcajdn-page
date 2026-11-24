//! Personalized post-event recap snapshot model (`Finding 46`).

use chrono::Utc;
use loco_rs::prelude::*;
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbBackend, EntityTrait, FromQueryResult, QueryFilter, Statement,
};
use uuid::Uuid;

pub use super::_entities::user_event_recaps::{self, ActiveModel, Column, Entity, Model, Relation};

impl ActiveModelBehavior for ActiveModel {}

impl Model {
    pub async fn find_for_event_user<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        user_id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::UserId.eq(user_id))
            .one(db)
            .await?)
    }

    pub async fn upsert_snapshot<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        user_id: i64,
        summary_json: serde_json::Value,
    ) -> ModelResult<Self> {
        let now = Utc::now().fixed_offset();
        let pid = Uuid::new_v4();
        let stmt = Statement::from_sql_and_values(
            DbBackend::Postgres,
            "INSERT INTO user_event_recaps (pid, event_id, user_id, summary_json, generated_at)
             VALUES ($1::uuid, $2::bigint, $3::bigint, $4::jsonb, $5)
             ON CONFLICT (event_id, user_id) DO UPDATE SET
               summary_json = EXCLUDED.summary_json,
               generated_at = EXCLUDED.generated_at
             RETURNING *",
            vec![
                pid.into(),
                event_id.into(),
                user_id.into(),
                summary_json.into(),
                now.into(),
            ],
        );
        Self::find_by_statement(stmt)
            .one(db)
            .await?
            .ok_or_else(|| ModelError::msg("upsert event recap returned no row"))
    }
}
