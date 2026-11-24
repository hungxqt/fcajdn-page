//! Context-aware UI hint dismissal model.

use loco_rs::prelude::*;
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbBackend, EntityTrait, QueryFilter, QueryOrder, Statement,
};

pub use super::_entities::user_ui_hint_dismissals::{
    self, ActiveModel, Column, Entity, Model, Relation,
};
use crate::errors::AppError;

pub const HINT_KEY_MAX_LEN: usize = 64;

impl ActiveModelBehavior for ActiveModel {}

pub fn validate_hint_key(raw: &str) -> Result<String, AppError> {
    let clean = raw.trim().to_string();
    if clean.is_empty()
        || clean.len() > HINT_KEY_MAX_LEN
        || !clean
            .bytes()
            .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'.' | b'-'))
    {
        return Err(AppError::validation(
            "hint_key",
            "invalid",
            "Invalid UI hint key format.",
        ));
    }
    Ok(clean)
}

impl Model {
    pub async fn list_keys_for_user<C: ConnectionTrait>(
        db: &C,
        user_id: i64,
    ) -> ModelResult<Vec<String>> {
        let rows = Entity::find()
            .filter(Column::UserId.eq(user_id))
            .order_by_asc(Column::HintKey)
            .all(db)
            .await?;
        Ok(rows.into_iter().map(|r| r.hint_key).collect())
    }

    pub async fn dismiss_idempotent<C: ConnectionTrait>(
        db: &C,
        user_id: i64,
        hint_key: &str,
    ) -> ModelResult<()> {
        db.execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "INSERT INTO user_ui_hint_dismissals (user_id, hint_key, dismissed_at)
             VALUES ($1::bigint, $2::text, now())
             ON CONFLICT (user_id, hint_key) DO NOTHING",
            vec![user_id.into(), hint_key.into()],
        ))
        .await?;
        Ok(())
    }
}
