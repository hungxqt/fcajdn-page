//! Server-side single-use OAuth 2.0 / OIDC authorization transactions (`oauth_transactions`).

use chrono::{DateTime, FixedOffset};
use loco_rs::prelude::*;
use sea_orm::{
    prelude::DateTimeWithTimeZone, ConnectionTrait, DbBackend, DbErr, FromQueryResult, Statement,
};

pub use super::_entities::oauth_transactions::{self, ActiveModel, Column, Entity, Model};
pub type OauthTransactions = Entity;

pub const OP_LOGIN: &str = "login";
pub const OP_REGISTER: &str = "register";
pub const OP_LINK: &str = "link";
pub const OP_STEP_UP: &str = "step_up";
/// Add an account to this browser's account group, or re-authenticate the member whose user is
/// `target_user_id` (ADR-multi-account 3.5.1).
pub const OP_ADD_ACCOUNT: &str = "add_account";

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {}

impl Model {
    /// Atomically consume a pending, un-expired OAuth transaction matching `state_hash`.
    ///
    /// Returns `Some(model)` to at most one caller even under concurrent duplicate callbacks.
    /// Never holds a lock across outbound provider HTTP calls.
    ///
    /// # Errors
    /// Database errors.
    pub async fn consume_by_state_hash<C: ConnectionTrait>(
        db: &C,
        state_hash: &str,
    ) -> Result<Option<Self>, DbErr> {
        let stmt = Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE oauth_transactions \
             SET consumed_at = now() \
             WHERE state_hash = $1 \
               AND consumed_at IS NULL \
               AND expires_at > now() \
             RETURNING id, state_hash, browser_binding_hash, nonce_hash, \
                       pkce_verifier_ciphertext, pkce_verifier_nonce, provider, \
                       expected_issuer, operation, target_user_id, target_session_id, \
                       login_attempt_hash, redirect_after, step_up_action, \
                       step_up_resource_hash, expires_at, consumed_at, created_at",
            [state_hash.into()],
        );
        Self::find_by_statement(stmt).one(db).await
    }

    /// Look up a transaction metadata row by `state_hash` only for unconsumed, un-expired error redirect checks
    /// or cleanup. Prefer [`Self::consume_by_state_hash`] for code exchange.
    ///
    /// # Errors
    /// Database errors.
    pub async fn find_by_state_hash<C: ConnectionTrait>(
        db: &C,
        state_hash: &str,
    ) -> Result<Option<Self>, DbErr> {
        Entity::find()
            .filter(Column::StateHash.eq(state_hash))
            .one(db)
            .await
    }

    /// Delete stale or consumed OAuth transactions older than 1 hour in bounded batches.
    ///
    /// # Errors
    /// Database errors.
    pub async fn purge_stale<C: ConnectionTrait>(db: &C, batch_size: i64) -> Result<u64, DbErr> {
        let limit = batch_size.clamp(1, 100_000);
        let res = db
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "DELETE FROM oauth_transactions \
                 WHERE id IN ( \
                   SELECT id FROM oauth_transactions \
                   WHERE expires_at < now() - interval '1 hour' \
                      OR (consumed_at IS NOT NULL AND consumed_at < now() - interval '1 hour') \
                   ORDER BY id LIMIT $1::bigint FOR UPDATE SKIP LOCKED \
                 )",
                [limit.into()],
            ))
            .await?;
        Ok(res.rows_affected())
    }

    /// Timestamp helper comparing `expires_at` against a DB timestamp.
    #[must_use]
    pub fn is_expired_at(&self, now: DateTime<FixedOffset>) -> bool {
        let _now: DateTimeWithTimeZone = now;
        self.expires_at <= now
    }
}
