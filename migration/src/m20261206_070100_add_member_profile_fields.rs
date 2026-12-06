//! Community Membership Profile (`P4-F01-T01`):
//!
//! 1. Adds opt-in public member profile columns and per-section visibility
//!    toggles on `users` (`public_profile_enabled BOOLEAN NOT NULL DEFAULT FALSE`,
//!    8 `profile_show_*` booleans defaulting to `TRUE`), leaving existing
//!    `users.technical_interests` (`P2-F02`) untouched and keeping existing
//!    accounts strictly opted out with empty `interest_tags`/`expertise_tags`.
//! 2. Adds `NOT VALID` + `VALIDATE CONSTRAINT` bounds (`member_bio <= 1000`,
//!    `cardinality(interest_tags) <= 10`, `cardinality(expertise_tags) <= 8`).
//! 3. Adds partial active-profile index, GIN index on `interest_tags`, and
//!    `idx_event_certificates_user_issued` (`IF NOT EXISTS`) for fast profile
//!    aggregation.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

const UP_SQL: &str = r"
SET LOCAL lock_timeout = '5s';

ALTER TABLE users
  ADD COLUMN member_bio TEXT NULL,
  ADD COLUMN interest_tags TEXT[] NOT NULL DEFAULT '{}',
  ADD COLUMN expertise_tags TEXT[] NOT NULL DEFAULT '{}',
  ADD COLUMN public_profile_enabled BOOLEAN NOT NULL DEFAULT FALSE,
  ADD COLUMN profile_show_bio_and_tags BOOLEAN NOT NULL DEFAULT TRUE,
  ADD COLUMN profile_show_professional_info BOOLEAN NOT NULL DEFAULT TRUE,
  ADD COLUMN profile_show_links BOOLEAN NOT NULL DEFAULT TRUE,
  ADD COLUMN profile_show_attendance_history BOOLEAN NOT NULL DEFAULT TRUE,
  ADD COLUMN profile_show_speaking_history BOOLEAN NOT NULL DEFAULT TRUE,
  ADD COLUMN profile_show_certificates BOOLEAN NOT NULL DEFAULT TRUE,
  ADD COLUMN profile_show_badges BOOLEAN NOT NULL DEFAULT TRUE,
  ADD COLUMN profile_show_volunteering BOOLEAN NOT NULL DEFAULT TRUE;

ALTER TABLE users
  ADD CONSTRAINT ck_users_member_bio_len CHECK (
    member_bio IS NULL OR char_length(member_bio) <= 1000
  ) NOT VALID,
  ADD CONSTRAINT ck_users_interest_tags_len CHECK (
    cardinality(interest_tags) <= 10
  ) NOT VALID,
  ADD CONSTRAINT ck_users_expertise_tags_len CHECK (
    cardinality(expertise_tags) <= 8
  ) NOT VALID;

ALTER TABLE users VALIDATE CONSTRAINT ck_users_member_bio_len;
ALTER TABLE users VALIDATE CONSTRAINT ck_users_interest_tags_len;
ALTER TABLE users VALIDATE CONSTRAINT ck_users_expertise_tags_len;

CREATE INDEX idx_users_public_profile_active
  ON users (id)
  WHERE public_profile_enabled = true AND status = 'active';

CREATE INDEX idx_users_interest_tags_gin
  ON users USING GIN (interest_tags);

CREATE INDEX IF NOT EXISTS idx_event_certificates_user_issued
  ON event_certificates (user_id, issued_at DESC);
";

const DOWN_SQL: &str = r"
SET LOCAL lock_timeout = '5s';

DROP INDEX IF EXISTS idx_event_certificates_user_issued;
DROP INDEX IF EXISTS idx_users_interest_tags_gin;
DROP INDEX IF EXISTS idx_users_public_profile_active;

ALTER TABLE users
  DROP CONSTRAINT IF EXISTS ck_users_expertise_tags_len,
  DROP CONSTRAINT IF EXISTS ck_users_interest_tags_len,
  DROP CONSTRAINT IF EXISTS ck_users_member_bio_len;

ALTER TABLE users
  DROP COLUMN IF EXISTS profile_show_volunteering,
  DROP COLUMN IF EXISTS profile_show_badges,
  DROP COLUMN IF EXISTS profile_show_certificates,
  DROP COLUMN IF EXISTS profile_show_speaking_history,
  DROP COLUMN IF EXISTS profile_show_attendance_history,
  DROP COLUMN IF EXISTS profile_show_links,
  DROP COLUMN IF EXISTS profile_show_professional_info,
  DROP COLUMN IF EXISTS profile_show_bio_and_tags,
  DROP COLUMN IF EXISTS public_profile_enabled,
  DROP COLUMN IF EXISTS expertise_tags,
  DROP COLUMN IF EXISTS interest_tags,
  DROP COLUMN IF EXISTS member_bio;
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
