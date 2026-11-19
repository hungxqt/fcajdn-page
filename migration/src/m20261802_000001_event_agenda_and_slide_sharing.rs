//! Event agenda session scheduling and two-party opt-in slide sharing on `speaker_submissions`
//! (Wave 1 Feature 2).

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

ALTER TABLE speaker_submissions
  ADD COLUMN session_starts_at timestamptz,
  ADD COLUMN session_ends_at timestamptz,
  ADD COLUMN session_room varchar(120),
  ADD COLUMN display_order integer NOT NULL DEFAULT 0,
  ADD COLUMN speaker_share_slides boolean NOT NULL DEFAULT false,
  ADD COLUMN admin_share_slides_approved boolean NOT NULL DEFAULT false;

ALTER TABLE speaker_submissions
  ADD CONSTRAINT ck_speaker_submissions_session_bounds CHECK (
    (session_starts_at IS NULL) = (session_ends_at IS NULL)
    AND (session_starts_at IS NULL OR session_starts_at < session_ends_at)
  ) NOT VALID,
  ADD CONSTRAINT ck_speaker_submissions_session_room_len CHECK (
    session_room IS NULL OR char_length(btrim(session_room)) BETWEEN 1 AND 120
  ) NOT VALID,
  ADD CONSTRAINT ck_speaker_submissions_display_order_range CHECK (
    display_order BETWEEN 0 AND 10000
  ) NOT VALID;

ALTER TABLE speaker_submissions VALIDATE CONSTRAINT ck_speaker_submissions_session_bounds;
ALTER TABLE speaker_submissions VALIDATE CONSTRAINT ck_speaker_submissions_session_room_len;
ALTER TABLE speaker_submissions VALIDATE CONSTRAINT ck_speaker_submissions_display_order_range;

CREATE INDEX ix_speaker_submissions_agenda_order
  ON speaker_submissions (
    session_starts_at ASC NULLS LAST,
    display_order ASC,
    reviewed_at ASC NULLS LAST,
    id ASC
  );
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

DROP INDEX IF EXISTS ix_speaker_submissions_agenda_order;
ALTER TABLE speaker_submissions
  DROP CONSTRAINT IF EXISTS ck_speaker_submissions_session_bounds,
  DROP CONSTRAINT IF EXISTS ck_speaker_submissions_session_room_len,
  DROP CONSTRAINT IF EXISTS ck_speaker_submissions_display_order_range;
ALTER TABLE speaker_submissions
  DROP COLUMN IF EXISTS session_starts_at,
  DROP COLUMN IF EXISTS session_ends_at,
  DROP COLUMN IF EXISTS session_room,
  DROP COLUMN IF EXISTS display_order,
  DROP COLUMN IF EXISTS speaker_share_slides,
  DROP COLUMN IF EXISTS admin_share_slides_approved;
",
            )
            .await?;
        Ok(())
    }
}
