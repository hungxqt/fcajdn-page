//! Reusable speaker profile fields (`headline`, `default_speaker_bio`, `github_url`,
//! `linkedin_url`, `website_url`) on `users` (Wave 3 Finding 18).

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.get_connection()
            .execute_unprepared(
                r"
SET LOCAL lock_timeout = '5s';

ALTER TABLE users
  ADD COLUMN headline VARCHAR(160),
  ADD COLUMN default_speaker_bio VARCHAR(2000),
  ADD COLUMN github_url VARCHAR(512),
  ADD COLUMN linkedin_url VARCHAR(512),
  ADD COLUMN website_url VARCHAR(512);

ALTER TABLE users
  ADD CONSTRAINT ck_users_headline_len CHECK (
    headline IS NULL OR char_length(btrim(headline)) BETWEEN 1 AND 160
  ) NOT VALID,
  ADD CONSTRAINT ck_users_default_speaker_bio_len CHECK (
    default_speaker_bio IS NULL OR char_length(btrim(default_speaker_bio)) BETWEEN 1 AND 2000
  ) NOT VALID,
  ADD CONSTRAINT ck_users_github_url CHECK (
    github_url IS NULL OR (
      char_length(btrim(github_url)) BETWEEN 9 AND 512
      AND github_url ~* '^https://[^[:space:]]+$'
    )
  ) NOT VALID,
  ADD CONSTRAINT ck_users_linkedin_url CHECK (
    linkedin_url IS NULL OR (
      char_length(btrim(linkedin_url)) BETWEEN 9 AND 512
      AND linkedin_url ~* '^https://[^[:space:]]+$'
    )
  ) NOT VALID,
  ADD CONSTRAINT ck_users_website_url CHECK (
    website_url IS NULL OR (
      char_length(btrim(website_url)) BETWEEN 9 AND 512
      AND website_url ~* '^https://[^[:space:]]+$'
    )
  ) NOT VALID;

ALTER TABLE users VALIDATE CONSTRAINT ck_users_headline_len;
ALTER TABLE users VALIDATE CONSTRAINT ck_users_default_speaker_bio_len;
ALTER TABLE users VALIDATE CONSTRAINT ck_users_github_url;
ALTER TABLE users VALIDATE CONSTRAINT ck_users_linkedin_url;
ALTER TABLE users VALIDATE CONSTRAINT ck_users_website_url;
",
            )
            .await?;
        Ok(())
    }

    async fn down(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.get_connection()
            .execute_unprepared(
                r"
SET LOCAL lock_timeout = '5s';

ALTER TABLE users
  DROP CONSTRAINT IF EXISTS ck_users_headline_len,
  DROP CONSTRAINT IF EXISTS ck_users_default_speaker_bio_len,
  DROP CONSTRAINT IF EXISTS ck_users_github_url,
  DROP CONSTRAINT IF EXISTS ck_users_linkedin_url,
  DROP CONSTRAINT IF EXISTS ck_users_website_url;

ALTER TABLE users
  DROP COLUMN IF EXISTS headline,
  DROP COLUMN IF EXISTS default_speaker_bio,
  DROP COLUMN IF EXISTS github_url,
  DROP COLUMN IF EXISTS linkedin_url,
  DROP COLUMN IF EXISTS website_url;
",
            )
            .await?;
        Ok(())
    }
}
