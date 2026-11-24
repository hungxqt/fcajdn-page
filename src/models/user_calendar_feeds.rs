//! Personal calendar `.ics` feed secret token storage (`Finding 36`).

use chrono::Utc;
use loco_rs::prelude::*;
use rand::{rngs::OsRng, TryRngCore};
use sea_orm::{
    ActiveValue::Set, ConnectionTrait, DatabaseTransaction, DbBackend, EntityTrait,
    FromQueryResult, QueryFilter, Statement,
};
use sha2::{Digest, Sha256};
use uuid::Uuid;

pub use super::_entities::user_calendar_feeds::{self, ActiveModel, Column, Entity, Model};

impl ActiveModelBehavior for ActiveModel {}
use crate::errors::AppError;

const FEED_TOKEN_BYTES: usize = 32;

/// Hash a raw calendar feed token with SHA-256 into lowercase hex (matches `ck_user_calendar_feeds_hash`).
#[must_use]
pub fn hash_feed_token(raw_token: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(raw_token.as_bytes());
    hex::encode(hasher.finalize())
}

/// Generate a CSPRNG 256-bit base64url token and return `(raw_token, sha256_hex)`.
pub fn generate_feed_token() -> Result<(String, String), AppError> {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
    let mut bytes = [0u8; FEED_TOKEN_BYTES];
    OsRng
        .try_fill_bytes(&mut bytes)
        .map_err(|e| AppError::ServiceUnavailable(format!("random source unavailable: {e}")))?;
    let raw = URL_SAFE_NO_PAD.encode(bytes);
    let hash = hash_feed_token(&raw);
    Ok((raw, hash))
}

impl Model {
    /// Fetch user's calendar feed metadata row (without secret token).
    pub async fn find_by_user_id<C: ConnectionTrait>(
        db: &C,
        user_id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::UserId.eq(user_id))
            .one(db)
            .await?)
    }

    /// Resolve a token hash to its owning calendar feed row.
    pub async fn find_by_token_hash<C: ConnectionTrait>(
        db: &C,
        token_hash: &str,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::TokenHash.eq(token_hash))
            .one(db)
            .await?)
    }

    /// Insert or rotate the personal calendar feed token hash for `user_id` inside `tx`.
    pub async fn upsert_rotated_in_tx(
        tx: &DatabaseTransaction,
        user_id: i64,
        token_hash: &str,
    ) -> ModelResult<Self> {
        let now = Utc::now().fixed_offset();
        let pid = Uuid::new_v4();
        let stmt = Statement::from_sql_and_values(
            DbBackend::Postgres,
            "INSERT INTO user_calendar_feeds (pid, user_id, token_hash, rotated_at, created_at)
             VALUES ($1::uuid, $2::bigint, $3::text, $4, $4)
             ON CONFLICT (user_id) DO UPDATE SET
               token_hash = EXCLUDED.token_hash,
               rotated_at = EXCLUDED.rotated_at
             RETURNING *",
            vec![pid.into(), user_id.into(), token_hash.into(), now.into()],
        );
        Self::find_by_statement(stmt)
            .one(tx)
            .await?
            .ok_or_else(|| ModelError::msg("upsert calendar feed returned no row"))
    }

    /// Update `last_fetched_at` without touching `rotated_at` (`SET LOCAL` optional; fire-and-forget safe).
    pub async fn mark_fetched<C: ConnectionTrait>(db: &C, id: i64) -> ModelResult<()> {
        let now = Utc::now().fixed_offset();
        Entity::update_many()
            .col_expr(
                Column::LastFetchedAt,
                sea_orm::sea_query::Expr::value(Some(now)),
            )
            .filter(Column::Id.eq(id))
            .exec(db)
            .await?;
        Ok(())
    }

    /// Delete any stored calendar feed row for `user_id` (used on account closure).
    pub async fn delete_for_user<C: ConnectionTrait>(db: &C, user_id: i64) -> ModelResult<u64> {
        let res = Entity::delete_many()
            .filter(Column::UserId.eq(user_id))
            .exec(db)
            .await?;
        Ok(res.rows_affected)
    }

    /// Ensure an existing ActiveModel import doesn't fail unused warning when needed.
    #[allow(dead_code)]
    pub(crate) fn touch_active(mut am: ActiveModel) -> ActiveModel {
        am.rotated_at = Set(Utc::now().fixed_offset());
        am
    }
}
