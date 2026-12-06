//! Calendar subscription extensions (`P4-F07-T01`):
//!
//! 1. Makes `user_calendar_feeds.token_hash` nullable and drops the non-partial
//!    unique index/constraint so revoked rows can retain preferences without
//!    holding an active token or issuing a physical `DELETE` (preserving
//!    `harden.sql` `REVOKE DELETE ON user_calendar_feeds FROM app_runtime`).
//! 2. Adds `revoked_at`, `include_volunteer_shifts` (`DEFAULT true`), and
//!    `reminder_minutes` (`NULL` or `15 | 30 | 60 | 1440`) plus mutually
//!    exclusive active/revoked token invariants and a partial unique index
//!    on active `token_hash`.
//! 3. Adds partial index `idx_events_public_calendar_feed` covering
//!    `published`, `completed`, and `cancelled` events.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

const UP_SQL: &str = r"
SET LOCAL lock_timeout = '5s';

DO $$
DECLARE
  con_name TEXT;
  idx_name TEXT;
BEGIN
  FOR con_name IN
    SELECT c.conname
    FROM pg_constraint c
    JOIN pg_class t ON t.oid = c.conrelid
    JOIN pg_namespace n ON n.oid = t.relnamespace
    WHERE n.nspname = 'public'
      AND t.relname = 'user_calendar_feeds'
      AND c.contype IN ('u', 'c')
      AND pg_get_constraintdef(c.oid) ILIKE '%token_hash%'
  LOOP
    EXECUTE format('ALTER TABLE public.user_calendar_feeds DROP CONSTRAINT %I', con_name);
  END LOOP;

  FOR idx_name IN
    SELECT i.relname
    FROM pg_index ix
    JOIN pg_class i ON i.oid = ix.indexrelid
    JOIN pg_class t ON t.oid = ix.indrelid
    JOIN pg_namespace n ON n.oid = t.relnamespace
    LEFT JOIN pg_constraint c ON c.conindid = ix.indexrelid
    WHERE n.nspname = 'public'
      AND t.relname = 'user_calendar_feeds'
      AND c.oid IS NULL
      AND ix.indisprimary = false
      AND pg_get_indexdef(ix.indexrelid) ILIKE '%token_hash%'
  LOOP
    EXECUTE format('DROP INDEX IF EXISTS public.%I', idx_name);
  END LOOP;
END $$;

ALTER TABLE user_calendar_feeds
  ALTER COLUMN token_hash DROP NOT NULL;

ALTER TABLE user_calendar_feeds
  ADD COLUMN revoked_at TIMESTAMPTZ NULL,
  ADD COLUMN include_volunteer_shifts BOOLEAN NOT NULL DEFAULT true,
  ADD COLUMN reminder_minutes SMALLINT NULL;

ALTER TABLE user_calendar_feeds
  ADD CONSTRAINT ck_user_calendar_feeds_hash CHECK (
    (token_hash IS NULL AND revoked_at IS NOT NULL)
    OR (
      token_hash IS NOT NULL
      AND revoked_at IS NULL
      AND token_hash ~ '^[0-9a-f]{64}$'
    )
  ),
  ADD CONSTRAINT ck_user_calendar_feeds_reminder CHECK (
    reminder_minutes IS NULL OR reminder_minutes IN (15, 30, 60, 1440)
  );

CREATE UNIQUE INDEX uq_user_calendar_feeds_active_hash
  ON user_calendar_feeds (token_hash)
  WHERE token_hash IS NOT NULL;

CREATE INDEX IF NOT EXISTS idx_events_public_calendar_feed
  ON events (status, starts_at DESC)
  WHERE status IN ('published', 'completed', 'cancelled');
";

const DOWN_SQL: &str = r"
SET LOCAL lock_timeout = '5s';

DROP INDEX IF EXISTS idx_events_public_calendar_feed;
DROP INDEX IF EXISTS uq_user_calendar_feeds_active_hash;

ALTER TABLE user_calendar_feeds
  DROP CONSTRAINT IF EXISTS ck_user_calendar_feeds_reminder,
  DROP CONSTRAINT IF EXISTS ck_user_calendar_feeds_hash;

DELETE FROM user_calendar_feeds
WHERE token_hash IS NULL;

ALTER TABLE user_calendar_feeds
  DROP COLUMN IF EXISTS reminder_minutes,
  DROP COLUMN IF EXISTS include_volunteer_shifts,
  DROP COLUMN IF EXISTS revoked_at;

ALTER TABLE user_calendar_feeds
  ALTER COLUMN token_hash SET NOT NULL;

ALTER TABLE user_calendar_feeds
  ADD CONSTRAINT user_calendar_feeds_token_hash_key UNIQUE (token_hash),
  ADD CONSTRAINT ck_user_calendar_feeds_token_hash CHECK (token_hash ~ '^[0-9a-f]{64}$');
";

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.get_connection().execute_unprepared(UP_SQL).await?;
        Ok(())
    }

    async fn down(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.get_connection().execute_unprepared(DOWN_SQL).await?;
        Ok(())
    }
}
