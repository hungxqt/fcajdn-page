//! Personal calendar `.ics` feed secret token storage (`Finding 36`).

use chrono::Utc;
use loco_rs::prelude::*;
use rand::{rngs::OsRng, TryRngCore};
use sea_orm::{
    sea_query::Expr, ActiveValue::Set, ConnectionTrait, DatabaseTransaction, DbBackend,
    EntityTrait, FromQueryResult, QueryFilter, Statement, Value,
};
use sha2::{Digest, Sha256};
use uuid::Uuid;

pub use super::_entities::user_calendar_feeds::{self, ActiveModel, Column, Entity, Model};

impl ActiveModelBehavior for ActiveModel {}
use crate::errors::AppError;

const FEED_TOKEN_BYTES: usize = 32;

/// Valid per-feed reminder lead times in minutes (`P4-F07`).
pub const ALLOWED_REMINDER_MINUTES: &[i16] = &[15, 30, 60, 1440];

/// Validate optional `reminder_minutes` lead time (`NULL` or `15 | 30 | 60 | 1440`).
///
/// # Errors
/// Returns a structured validation error on `reminder_minutes` for unsupported values.
pub fn validate_reminder_minutes(value: Option<i16>) -> Result<(), AppError> {
    if let Some(mins) = value {
        if !ALLOWED_REMINDER_MINUTES.contains(&mins) {
            return Err(AppError::validation(
                "reminder_minutes",
                "invalid_reminder_minutes",
                "reminder_minutes must be 15, 30, 60, or 1440",
            ));
        }
    }
    Ok(())
}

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
    /// Whether this calendar feed row currently has a non-revoked active token hash.
    #[must_use]
    pub const fn has_active_token(&self) -> bool {
        self.token_hash.is_some() && self.revoked_at.is_none()
    }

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

    /// Resolve an active (non-revoked) token hash to its owning calendar feed row.
    pub async fn find_by_token_hash<C: ConnectionTrait>(
        db: &C,
        token_hash: &str,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::TokenHash.eq(token_hash))
            .filter(Column::RevokedAt.is_null())
            .one(db)
            .await?)
    }

    /// Insert or rotate the personal calendar feed token hash for `user_id` inside `tx`.
    /// Reactivates previously soft-revoked rows by clearing `revoked_at`.
    pub async fn upsert_rotated_in_tx(
        tx: &DatabaseTransaction,
        user_id: i64,
        token_hash: &str,
    ) -> ModelResult<Self> {
        let now = Utc::now().fixed_offset();
        let pid = Uuid::new_v4();
        let stmt = Statement::from_sql_and_values(
            DbBackend::Postgres,
            "INSERT INTO user_calendar_feeds (pid, user_id, token_hash, rotated_at, revoked_at, created_at)
             VALUES ($1::uuid, $2::bigint, $3::text, $4, NULL, $4)
             ON CONFLICT (user_id) DO UPDATE SET
               token_hash = EXCLUDED.token_hash,
               rotated_at = EXCLUDED.rotated_at,
               revoked_at = NULL
             RETURNING *",
            vec![pid.into(), user_id.into(), token_hash.into(), now.into()],
        );
        Self::find_by_statement(stmt)
            .one(tx)
            .await?
            .ok_or_else(|| ModelError::msg("upsert calendar feed returned no row"))
    }

    /// Soft-revoke the active calendar feed token for `user_id` inside `tx`.
    /// Clears `token_hash` and sets `revoked_at = now()` without issuing `DELETE`
    /// (`harden.sql` revokes `DELETE` on `user_calendar_feeds` from `app_runtime`).
    pub async fn revoke_in_tx(tx: &DatabaseTransaction, user_id: i64) -> ModelResult<Option<Self>> {
        let now = Utc::now().fixed_offset();
        let stmt = Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE user_calendar_feeds
             SET token_hash = NULL,
                 revoked_at = $2
             WHERE user_id = $1::bigint
               AND revoked_at IS NULL
             RETURNING *",
            vec![user_id.into(), now.into()],
        );
        if let Some(revoked) = Self::find_by_statement(stmt).one(tx).await? {
            return Ok(Some(revoked));
        }
        Self::find_by_user_id(tx, user_id).await
    }

    /// Update feed preferences (`include_volunteer_shifts` / `reminder_minutes`) inside `tx`.
    /// Creates a soft-revoked preference row (`token_hash = NULL, revoked_at = now()`) when absent.
    pub async fn update_preferences_in_tx(
        tx: &DatabaseTransaction,
        user_id: i64,
        include_volunteer_shifts: Option<bool>,
        reminder_minutes: Option<Option<i16>>,
    ) -> ModelResult<Self> {
        let now = Utc::now().fixed_offset();
        let pid = Uuid::new_v4();
        let set_include = include_volunteer_shifts.is_some();
        let include_val = include_volunteer_shifts.unwrap_or(true);
        let set_reminder = reminder_minutes.is_some();
        let reminder_val = reminder_minutes.flatten();
        let stmt = Statement::from_sql_and_values(
            DbBackend::Postgres,
            "INSERT INTO user_calendar_feeds (
               pid, user_id, token_hash, rotated_at, revoked_at,
               include_volunteer_shifts, reminder_minutes, created_at
             )
             VALUES ($1::uuid, $2::bigint, NULL, $3, $3, $4::boolean, $5::smallint, $3)
             ON CONFLICT (user_id) DO UPDATE SET
               include_volunteer_shifts = CASE
                 WHEN $6::boolean THEN EXCLUDED.include_volunteer_shifts
                 ELSE user_calendar_feeds.include_volunteer_shifts
               END,
               reminder_minutes = CASE
                 WHEN $7::boolean THEN EXCLUDED.reminder_minutes
                 ELSE user_calendar_feeds.reminder_minutes
               END
             RETURNING *",
            vec![
                pid.into(),
                user_id.into(),
                now.into(),
                include_val.into(),
                Value::SmallInt(reminder_val),
                set_include.into(),
                set_reminder.into(),
            ],
        );
        Self::find_by_statement(stmt)
            .one(tx)
            .await?
            .ok_or_else(|| ModelError::msg("update calendar feed preferences returned no row"))
    }

    /// Update `last_fetched_at`, throttled to at most once per 15 minutes to limit write amplification.
    pub async fn mark_fetched<C: ConnectionTrait>(db: &C, id: i64) -> ModelResult<()> {
        let now = Utc::now().fixed_offset();
        let cutoff = now - chrono::Duration::minutes(15);
        let stmt = Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE user_calendar_feeds
             SET last_fetched_at = $2
             WHERE id = $1::bigint
               AND (last_fetched_at IS NULL OR last_fetched_at < $3)",
            vec![id.into(), now.into(), cutoff.into()],
        );
        db.execute_raw(stmt).await?;
        Ok(())
    }

    /// Soft-revoke any stored calendar feed row for `user_id` (used on account closure)
    /// without issuing a physical `DELETE` against `user_calendar_feeds`.
    pub async fn delete_for_user<C: ConnectionTrait>(db: &C, user_id: i64) -> ModelResult<u64> {
        let now = Utc::now().fixed_offset();
        let res = Entity::update_many()
            .col_expr(Column::TokenHash, Expr::value(Option::<String>::None))
            .col_expr(Column::RevokedAt, Expr::value(Some(now)))
            .filter(Column::UserId.eq(user_id))
            .filter(Column::RevokedAt.is_null())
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
