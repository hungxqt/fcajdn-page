//! Allows dual-role members (`attendee` + `speaker`) to hold one certificate per
//! `(event_id, user_id, role_kind)` and adds descending owner-listing indexes
//! on `event_certificates` and `user_event_recaps`.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

const UP_SQL: &str = r"
SET LOCAL lock_timeout = '5s';

ALTER TABLE event_certificates
  ADD CONSTRAINT uq_event_certificates_event_user_role UNIQUE (event_id, user_id, role_kind);

ALTER TABLE event_certificates
  DROP CONSTRAINT IF EXISTS uq_event_certificates_event_user;

CREATE INDEX IF NOT EXISTS ix_event_certificates_user_issued_desc
  ON event_certificates (user_id, issued_at DESC, id DESC);

CREATE INDEX IF NOT EXISTS ix_user_event_recaps_user_generated_desc
  ON user_event_recaps (user_id, generated_at DESC, id DESC);
";

const DOWN_SQL: &str = r"
SET LOCAL lock_timeout = '5s';

DROP INDEX IF EXISTS ix_user_event_recaps_user_generated_desc;
DROP INDEX IF EXISTS ix_event_certificates_user_issued_desc;

ALTER TABLE event_certificates
  DROP CONSTRAINT IF EXISTS uq_event_certificates_event_user_role;

ALTER TABLE event_certificates
  ADD CONSTRAINT uq_event_certificates_event_user UNIQUE (event_id, user_id);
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
