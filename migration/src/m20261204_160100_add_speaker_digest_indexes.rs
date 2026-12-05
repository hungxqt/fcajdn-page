//! Additive read indexes for P2-F04 speaker feedback digest lookups.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

const UP_SQL: &str = r"
SET LOCAL lock_timeout = '5s';

CREATE INDEX IF NOT EXISTS ix_co_speakers_submission_user_accepted
  ON speaker_submission_co_speakers (submission_id, user_id)
  WHERE status = 'accepted' AND revoked_at IS NULL;

CREATE INDEX IF NOT EXISTS ix_event_questions_submission_visible
  ON event_questions (event_id, submission_id, status)
  WHERE status IN ('open', 'answered');
";

const DOWN_SQL: &str = r"
SET LOCAL lock_timeout = '5s';

DROP INDEX IF EXISTS ix_event_questions_submission_visible;
DROP INDEX IF EXISTS ix_co_speakers_submission_user_accepted;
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
