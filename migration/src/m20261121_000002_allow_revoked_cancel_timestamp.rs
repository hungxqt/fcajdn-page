//! Permit the terminal timestamp on an Admin-revoked attendee while preserving all other status rules.
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(
                r#"
SET LOCAL lock_timeout = '5s';
ALTER TABLE event_participations DROP CONSTRAINT IF EXISTS ck_event_participations_cancel;
ALTER TABLE event_participations
  ADD CONSTRAINT ck_event_participations_cancel CHECK (
    (status IN ('cancelled', 'withdrawn')
      OR (participation_type = 'attendee' AND status = 'rejected'
          AND cancelled_from_status = 'registered' AND cancelled_by = 'admin'))
    = (cancelled_at IS NOT NULL)
  ) NOT VALID;
ALTER TABLE event_participations VALIDATE CONSTRAINT ck_event_participations_cancel;
"#,
            )
            .await
            .map(|_| ())
    }
}
