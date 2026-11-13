//! Extends the starter `users` table (design 6.3, 19.2): role/status, lockout counters,
//! `token_version`, request generations and the CHECK constraints. Raw SQL on purpose:
//! CHECK constraints and FK actions have no Loco DSL.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.get_connection()
            .execute_unprepared(
                r"
ALTER TABLE users
  ADD COLUMN role                  varchar(16) NOT NULL DEFAULT 'user',
  ADD COLUMN status                varchar(16) NOT NULL DEFAULT 'active',
  ADD COLUMN status_reason         text,
  ADD COLUMN status_changed_at     timestamptz,
  ADD COLUMN status_changed_by     bigint,
  ADD COLUMN token_version         integer NOT NULL DEFAULT 0,
  ADD COLUMN failed_login_attempts integer NOT NULL DEFAULT 0,
  ADD COLUMN locked_until          timestamptz,
  ADD COLUMN last_login_at         timestamptz,
  ADD COLUMN email_verification_generation   integer NOT NULL DEFAULT 0,
  ADD COLUMN email_verification_requested_at timestamptz,
  ADD COLUMN password_reset_generation       integer NOT NULL DEFAULT 0,
  ADD COLUMN reset_requested_at              timestamptz;

ALTER TABLE users
  ADD CONSTRAINT uq_users_pid UNIQUE (pid),
  ADD CONSTRAINT fk_users_status_changed_by FOREIGN KEY (status_changed_by)
      REFERENCES users(id) ON DELETE SET NULL,
  ADD CONSTRAINT ck_users_email_lowercase CHECK (email = lower(email)),
  ADD CONSTRAINT ck_users_role CHECK (role IN ('user','speaker','admin')),
  ADD CONSTRAINT ck_users_status CHECK (status IN ('active','suspended')),
  ADD CONSTRAINT ck_users_status_reason CHECK (status = 'active' OR status_reason IS NOT NULL),
  ADD CONSTRAINT ck_users_counters CHECK (token_version >= 0 AND failed_login_attempts >= 0
      AND email_verification_generation >= 0 AND password_reset_generation >= 0);

CREATE INDEX ix_users_role_status ON users (role, status);
",
            )
            .await?;
        Ok(())
    }

    async fn down(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.get_connection()
            .execute_unprepared(
                r"
DROP INDEX IF EXISTS ix_users_role_status;

ALTER TABLE users
  DROP CONSTRAINT IF EXISTS ck_users_counters,
  DROP CONSTRAINT IF EXISTS ck_users_status_reason,
  DROP CONSTRAINT IF EXISTS ck_users_status,
  DROP CONSTRAINT IF EXISTS ck_users_role,
  DROP CONSTRAINT IF EXISTS ck_users_email_lowercase,
  DROP CONSTRAINT IF EXISTS fk_users_status_changed_by,
  DROP CONSTRAINT IF EXISTS uq_users_pid;

ALTER TABLE users
  DROP COLUMN IF EXISTS reset_requested_at,
  DROP COLUMN IF EXISTS password_reset_generation,
  DROP COLUMN IF EXISTS email_verification_requested_at,
  DROP COLUMN IF EXISTS email_verification_generation,
  DROP COLUMN IF EXISTS last_login_at,
  DROP COLUMN IF EXISTS locked_until,
  DROP COLUMN IF EXISTS failed_login_attempts,
  DROP COLUMN IF EXISTS token_version,
  DROP COLUMN IF EXISTS status_changed_by,
  DROP COLUMN IF EXISTS status_changed_at,
  DROP COLUMN IF EXISTS status_reason,
  DROP COLUMN IF EXISTS status,
  DROP COLUMN IF EXISTS role;
",
            )
            .await?;
        Ok(())
    }
}
