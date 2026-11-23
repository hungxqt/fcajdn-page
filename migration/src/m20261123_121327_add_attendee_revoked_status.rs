//! Split attendee `revoked` into a first-class status distinct from `rejected`.
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

const UP_SQL: &str = r#"
SET LOCAL lock_timeout = '5s';

ALTER TABLE event_participations
  DROP CONSTRAINT IF EXISTS ck_event_participations_status,
  DROP CONSTRAINT IF EXISTS ck_event_participations_cancel_log_status,
  DROP CONSTRAINT IF EXISTS ck_event_participations_cancel;

UPDATE event_participations
   SET status = 'revoked'
 WHERE participation_type = 'attendee'
   AND status = 'rejected'
   AND cancelled_from_status = 'registered'
   AND cancelled_by = 'admin';

ALTER TABLE event_participations
  ADD CONSTRAINT ck_event_participations_status CHECK (
    (participation_type = 'attendee'
       AND status IN ('pending', 'registered', 'rejected', 'cancelled', 'revoked'))
    OR (participation_type = 'speaker'
       AND status IN ('pending', 'revision_requested', 'approved', 'rejected', 'withdrawn', 'revoked'))
  ) NOT VALID;
ALTER TABLE event_participations VALIDATE CONSTRAINT ck_event_participations_status;

ALTER TABLE event_participations
  ADD CONSTRAINT ck_event_participations_cancel_log_status CHECK (
    (participation_type = 'attendee' AND status = 'cancelled')
    OR (participation_type = 'attendee' AND status = 'revoked'
        AND cancelled_from_status = 'registered' AND cancelled_by = 'admin'
        AND cancelled_at IS NOT NULL AND cancel_reason IS NOT NULL)
    OR (cancelled_from_status IS NULL AND cancel_reason IS NULL AND cancelled_by IS NULL)
  ) NOT VALID;
ALTER TABLE event_participations VALIDATE CONSTRAINT ck_event_participations_cancel_log_status;

ALTER TABLE event_participations
  ADD CONSTRAINT ck_event_participations_cancel CHECK (
    (status IN ('cancelled', 'withdrawn')
      OR (participation_type = 'attendee' AND status = 'revoked'))
    = (cancelled_at IS NOT NULL)
  ) NOT VALID;
ALTER TABLE event_participations VALIDATE CONSTRAINT ck_event_participations_cancel;
"#;

const DOWN_SQL: &str = r#"
SET LOCAL lock_timeout = '5s';

ALTER TABLE event_participations
  DROP CONSTRAINT IF EXISTS ck_event_participations_status,
  DROP CONSTRAINT IF EXISTS ck_event_participations_cancel_log_status,
  DROP CONSTRAINT IF EXISTS ck_event_participations_cancel;

UPDATE event_participations
   SET status = 'rejected'
 WHERE participation_type = 'attendee'
   AND status = 'revoked';

ALTER TABLE event_participations
  ADD CONSTRAINT ck_event_participations_status CHECK (
    (participation_type = 'attendee'
       AND status IN ('pending', 'registered', 'rejected', 'cancelled'))
    OR (participation_type = 'speaker'
       AND status IN ('pending', 'revision_requested', 'approved', 'rejected', 'withdrawn', 'revoked'))
  ) NOT VALID;
ALTER TABLE event_participations VALIDATE CONSTRAINT ck_event_participations_status;

ALTER TABLE event_participations
  ADD CONSTRAINT ck_event_participations_cancel_log_status CHECK (
    (participation_type = 'attendee' AND status = 'cancelled')
    OR (participation_type = 'attendee' AND status = 'rejected'
        AND cancelled_from_status = 'registered' AND cancelled_by = 'admin'
        AND cancelled_at IS NOT NULL AND cancel_reason IS NOT NULL)
    OR (cancelled_from_status IS NULL AND cancel_reason IS NULL AND cancelled_by IS NULL)
  ) NOT VALID;
ALTER TABLE event_participations VALIDATE CONSTRAINT ck_event_participations_cancel_log_status;

ALTER TABLE event_participations
  ADD CONSTRAINT ck_event_participations_cancel CHECK (
    (status IN ('cancelled', 'withdrawn')
      OR (participation_type = 'attendee' AND status = 'rejected'
          AND cancelled_from_status = 'registered' AND cancelled_by = 'admin'))
    = (cancelled_at IS NOT NULL)
  ) NOT VALID;
ALTER TABLE event_participations VALIDATE CONSTRAINT ck_event_participations_cancel;
"#;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.get_connection()
            .execute_unprepared(UP_SQL)
            .await
            .map(|_| ())
    }

    async fn down(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.get_connection()
            .execute_unprepared(DOWN_SQL)
            .await
            .map(|_| ())
    }
}
