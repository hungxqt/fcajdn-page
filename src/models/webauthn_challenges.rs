use sea_orm::{entity::prelude::*, ConnectionTrait, DbBackend, Statement};

pub use super::_entities::webauthn_challenges::{ActiveModel, Column, Entity, Model};
pub type WebauthnChallenges = Entity;

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {
    async fn before_save<C>(self, _db: &C, _insert: bool) -> std::result::Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        Ok(self)
    }
}

impl Model {
    /// Batch-delete expired or already-consumed WebAuthn challenges older than 1 hour.
    ///
    /// # Errors
    /// Propagates database errors.
    pub async fn purge_stale<C: ConnectionTrait>(db: &C, batch_size: i64) -> Result<u64, DbErr> {
        let limit = batch_size.clamp(1, 100_000);
        let res = db
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "DELETE FROM webauthn_challenges \
                 WHERE id IN ( \
                   SELECT id FROM webauthn_challenges \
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

impl ActiveModel {}
impl Entity {}
