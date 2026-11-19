//! Add etag to speaker_submission_files (Finding 12).

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.get_connection()
            .execute_unprepared(
                r#"
SET LOCAL lock_timeout = '5s';

ALTER TABLE speaker_submission_files
  ADD COLUMN etag VARCHAR(128);

ALTER TABLE speaker_submission_files
  ADD CONSTRAINT ck_speaker_submission_files_etag_nonempty CHECK (
    etag IS NULL
    OR (
      char_length(btrim(etag)) BETWEEN 1 AND 128
      AND etag = btrim(etag)
    )
  ) NOT VALID;

ALTER TABLE speaker_submission_files
  VALIDATE CONSTRAINT ck_speaker_submission_files_etag_nonempty;
"#,
            )
            .await
            .map(|_| ())?;
        Ok(())
    }

    async fn down(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.get_connection()
            .execute_unprepared(
                r#"
SET LOCAL lock_timeout = '5s';

ALTER TABLE speaker_submission_files
  DROP CONSTRAINT IF EXISTS ck_speaker_submission_files_etag_nonempty;

ALTER TABLE speaker_submission_files
  DROP COLUMN IF EXISTS etag;
"#,
            )
            .await
            .map(|_| ())?;
        Ok(())
    }
}
