//! Forward-compatible additive migration for resilient login attempt correlation (ADR: resilient auth).
//! Adds nullable `login_attempt_hash` on `user_sessions` so `GET /api/v1/auth/bootstrap` can safely
//! confirm whether an ambiguous `POST /api/v1/auth/login` (or MFA / passkey finish) minted the
//! caller's current HttpOnly session without mistaking a pre-existing session.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

const UP_SQL: &str = r"
SET LOCAL lock_timeout = '5s';

ALTER TABLE user_sessions
  ADD COLUMN IF NOT EXISTS login_attempt_hash VARCHAR(64) NULL;

ALTER TABLE user_sessions
  DROP CONSTRAINT IF EXISTS ck_user_sessions_attempt_hash_hex;

ALTER TABLE user_sessions
  ADD CONSTRAINT ck_user_sessions_attempt_hash_hex CHECK (
    login_attempt_hash IS NULL
    OR (char_length(login_attempt_hash) = 64 AND login_attempt_hash ~ '^[0-9a-f]{64}$')
  );

CREATE INDEX IF NOT EXISTS ix_user_sessions_attempt_hash
  ON user_sessions (user_id, login_attempt_hash)
  WHERE login_attempt_hash IS NOT NULL AND revoked_at IS NULL;
";

const DOWN_SQL: &str = r"
SET LOCAL lock_timeout = '5s';

DROP INDEX IF EXISTS ix_user_sessions_attempt_hash;

ALTER TABLE user_sessions
  DROP CONSTRAINT IF EXISTS ck_user_sessions_attempt_hash_hex;

ALTER TABLE user_sessions
  DROP COLUMN IF EXISTS login_attempt_hash;
";

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.get_connection()
            .execute_unprepared(UP_SQL)
            .await
            .map(|_| ())
    }

    async fn down(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.get_connection()
            .execute_unprepared(DOWN_SQL)
            .await
            .map(|_| ())
    }
}
