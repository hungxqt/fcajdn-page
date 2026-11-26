//! Short-lived, single-use, session- and operation-bound step-up proofs (`user_step_up_proofs`).

use loco_rs::prelude::*;
use sea_orm::{ConnectionTrait, DatabaseTransaction, DbBackend, DbErr, FromQueryResult, Statement};

pub use super::_entities::user_step_up_proofs::{self, ActiveModel, Column, Entity, Model};
pub type UserStepUpProofs = Entity;

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {}

impl Model {
    /// Atomically consume a matching single-use step-up proof inside `tx`.
    ///
    /// Enforces exact `(proof_token_hash, user_id, session_id, token_version, action)` binding
    /// plus optional `resource_hash` match (when the proof was scoped to a resource parameter).
    ///
    /// # Errors
    /// Database errors.
    pub async fn consume_matching_in_tx(
        tx: &DatabaseTransaction,
        proof_token_hash: &str,
        user_id: i64,
        session_id: i64,
        token_version: i32,
        action: &str,
        resource_hash: Option<&str>,
    ) -> Result<Option<Self>, DbErr> {
        let stmt = Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE user_step_up_proofs \
             SET consumed_at = now() \
             WHERE proof_token_hash = $1 \
               AND user_id = $2 \
               AND session_id = $3 \
               AND token_version = $4 \
               AND action = $5 \
               AND (($6::char(64) IS NULL AND resource_hash IS NULL) OR resource_hash = $6::char(64)) \
               AND consumed_at IS NULL \
               AND expires_at > now() \
             RETURNING id, proof_id, proof_token_hash, user_id, session_id, token_version, \
                       method, action, resource_hash, expires_at, consumed_at, created_at",
            [
                proof_token_hash.into(),
                user_id.into(),
                session_id.into(),
                token_version.into(),
                action.into(),
                resource_hash.map(str::to_string).into(),
            ],
        );
        Self::find_by_statement(stmt).one(tx).await
    }

    /// Inspect an unconsumed, non-expired proof without consuming it (`GET /me/step-up/status`).
    ///
    /// # Errors
    /// Database errors.
    pub async fn find_active_unconsumed<C: ConnectionTrait>(
        db: &C,
        proof_token_hash: &str,
        user_id: i64,
        session_id: i64,
        token_version: i32,
    ) -> Result<Option<Self>, DbErr> {
        let stmt = Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT id, proof_id, proof_token_hash, user_id, session_id, token_version, \
                    method, action, resource_hash, expires_at, consumed_at, created_at \
             FROM user_step_up_proofs \
             WHERE proof_token_hash = $1 \
               AND user_id = $2 \
               AND session_id = $3 \
               AND token_version = $4 \
               AND consumed_at IS NULL \
               AND expires_at > now()",
            [
                proof_token_hash.into(),
                user_id.into(),
                session_id.into(),
                token_version.into(),
            ],
        );
        Self::find_by_statement(stmt).one(db).await
    }

    /// Delete stale or consumed step-up proofs older than 1 hour in bounded batches.
    ///
    /// # Errors
    /// Database errors.
    pub async fn purge_stale<C: ConnectionTrait>(db: &C, batch_size: i64) -> Result<u64, DbErr> {
        let limit = batch_size.clamp(1, 100_000);
        let res = db
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "DELETE FROM user_step_up_proofs \
                 WHERE id IN ( \
                   SELECT id FROM user_step_up_proofs \
                   WHERE expires_at < now() - interval '1 hour' \
                      OR (consumed_at IS NOT NULL AND consumed_at < now() - interval '1 hour') \
                   ORDER BY id LIMIT $1::bigint FOR UPDATE SKIP LOCKED \
                 )",
                [limit.into()],
            ))
            .await?;
        Ok(res.rows_affected())
    }
}
