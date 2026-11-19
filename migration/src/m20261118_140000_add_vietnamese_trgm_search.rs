//! Enable `pg_trgm`, define `IMMUTABLE` `public.f_vn_fold(text)` for NFC/NFD Vietnamese and
//! Latin diacritic folding, and create 5 GIN trigram indexes (Finding 6).
//!
//! Runs cleanly as `NOSUPERUSER` `app_owner` (`pg_trgm` is a trusted extension in PostgreSQL 17).

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(
                r"
SET LOCAL lock_timeout = '5s';

CREATE EXTENSION IF NOT EXISTS pg_trgm WITH SCHEMA public;

CREATE OR REPLACE FUNCTION public.f_vn_fold(input text)
RETURNS text
LANGUAGE sql
IMMUTABLE PARALLEL SAFE STRICT
AS $$
  SELECT regexp_replace(
    translate(
      normalize(lower(input), NFD),
      'đłø',
      'dlo'
    ),
    '[\u0300-\u036f]+',
    '',
    'g'
  );
$$;

DO $$
BEGIN
  IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'app_runtime') THEN
    EXECUTE 'GRANT EXECUTE ON FUNCTION public.f_vn_fold(text) TO app_runtime';
  END IF;
END
$$;

CREATE INDEX ix_events_title_vn_trgm
  ON events USING gin (public.f_vn_fold(title) public.gin_trgm_ops);

CREATE INDEX ix_events_venue_name_vn_trgm
  ON events USING gin (public.f_vn_fold(COALESCE(venue_name, '')) public.gin_trgm_ops);

CREATE INDEX ix_users_name_vn_trgm
  ON users USING gin (public.f_vn_fold(name) public.gin_trgm_ops);

CREATE INDEX ix_users_email_lower_trgm
  ON users USING gin (lower(email) public.gin_trgm_ops);

CREATE INDEX ix_speaker_submissions_topic_vn_trgm
  ON speaker_submissions USING gin (public.f_vn_fold(topic_title) public.gin_trgm_ops);
",
            )
            .await
            .map(|_| ())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(
                r"
SET LOCAL lock_timeout = '5s';

DROP INDEX IF EXISTS ix_speaker_submissions_topic_vn_trgm;
DROP INDEX IF EXISTS ix_users_email_lower_trgm;
DROP INDEX IF EXISTS ix_users_name_vn_trgm;
DROP INDEX IF EXISTS ix_events_venue_name_vn_trgm;
DROP INDEX IF EXISTS ix_events_title_vn_trgm;
DROP FUNCTION IF EXISTS public.f_vn_fold(text);
",
            )
            .await
            .map(|_| ())
    }
}
