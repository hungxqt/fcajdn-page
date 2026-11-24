//! Structured interactive SVG venue maps model (`Finding 43`).

use chrono::Utc;
use loco_rs::prelude::*;
use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseTransaction, DbBackend, EntityTrait, FromQueryResult,
    QueryFilter, Statement,
};
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;

pub use super::_entities::event_venue_maps::{self, ActiveModel, Column, Entity, Model, Relation};

pub const MIN_DIMENSION: i32 = 200;
pub const MAX_DIMENSION: i32 = 2_400;
pub const TITLE_MIN_LEN: usize = 2;
pub const TITLE_MAX_LEN: usize = 160;
pub const VALID_ZONE_KINDS: [&str; 7] = [
    "stage", "seating", "check_in", "booth", "restroom", "exit", "other",
];
pub const VALID_COLOR_TOKENS: [&str; 5] = ["brand", "accent", "neutral", "success", "warning"];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, TS)]
pub struct VenueMapZone {
    pub id: String,
    pub label: String,
    #[ts(type = "'stage' | 'seating' | 'check_in' | 'booth' | 'restroom' | 'exit' | 'other'")]
    pub kind: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub capacity: Option<i32>,
    pub description: Option<String>,
    #[ts(type = "'brand' | 'accent' | 'neutral' | 'success' | 'warning'")]
    pub color_token: String,
}

impl ActiveModelBehavior for ActiveModel {}

impl Model {
    pub async fn find_by_event_id<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::EventId.eq(event_id))
            .one(db)
            .await?)
    }

    pub async fn upsert_in_tx(
        tx: &DatabaseTransaction,
        event_id: i64,
        title: &str,
        width: i32,
        height: i32,
        zones_json: serde_json::Value,
        updated_by: i64,
    ) -> ModelResult<Self> {
        let now = Utc::now().fixed_offset();
        let pid = Uuid::new_v4();
        let stmt = Statement::from_sql_and_values(
            DbBackend::Postgres,
            "INSERT INTO event_venue_maps (pid, event_id, title, width, height, zones_json, updated_by, created_at, updated_at)
             VALUES ($1::uuid, $2::bigint, $3::text, $4::integer, $5::integer, $6::jsonb, $7::bigint, $8, $8)
             ON CONFLICT (event_id) DO UPDATE SET
               title = EXCLUDED.title,
               width = EXCLUDED.width,
               height = EXCLUDED.height,
               zones_json = EXCLUDED.zones_json,
               updated_by = EXCLUDED.updated_by,
               updated_at = EXCLUDED.updated_at
             RETURNING *",
            vec![
                pid.into(),
                event_id.into(),
                title.into(),
                width.into(),
                height.into(),
                zones_json.into(),
                updated_by.into(),
                now.into(),
            ],
        );
        Self::find_by_statement(stmt)
            .one(tx)
            .await?
            .ok_or_else(|| ModelError::msg("upsert venue map returned no row"))
    }

    pub async fn delete_by_event_id_in_tx(
        tx: &DatabaseTransaction,
        event_id: i64,
    ) -> ModelResult<u64> {
        let res = Entity::delete_many()
            .filter(Column::EventId.eq(event_id))
            .exec(tx)
            .await?;
        Ok(res.rows_affected)
    }
}
