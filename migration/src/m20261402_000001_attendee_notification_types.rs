//! Expand `outbox_events.event_type` and `email_notifications.notification_type` for v1.4
//! transactional attendee application notifications (design 6.14, 10.15, 19.2.4; V58).
//!
//! Forward-only in shared environments (`down` is dev-only when no attendee notification rows
//! exist). `notification_preferences` stays opt-in (`event_published`) only.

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
ALTER TABLE outbox_events DROP CONSTRAINT ck_outbox_events_type;
ALTER TABLE outbox_events
  ADD CONSTRAINT ck_outbox_events_type
  CHECK (event_type IN ('event.published', 'attendee_application.received', 'attendee_application.reviewed'))
  NOT VALID;
ALTER TABLE outbox_events VALIDATE CONSTRAINT ck_outbox_events_type;

ALTER TABLE email_notifications DROP CONSTRAINT ck_email_notifications_type;
ALTER TABLE email_notifications
  ADD CONSTRAINT ck_email_notifications_type
  CHECK (notification_type IN ('event_published', 'attendee_application_received', 'attendee_application_reviewed'))
  NOT VALID;
ALTER TABLE email_notifications VALIDATE CONSTRAINT ck_email_notifications_type;
",
            )
            .await?;
        Ok(())
    }

    async fn down(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.get_connection()
            .execute_unprepared(
                r"
ALTER TABLE email_notifications DROP CONSTRAINT IF EXISTS ck_email_notifications_type;
ALTER TABLE email_notifications
  ADD CONSTRAINT ck_email_notifications_type
  CHECK (notification_type IN ('event_published'));

ALTER TABLE outbox_events DROP CONSTRAINT IF EXISTS ck_outbox_events_type;
ALTER TABLE outbox_events
  ADD CONSTRAINT ck_outbox_events_type
  CHECK (event_type IN ('event.published'));
",
            )
            .await?;
        Ok(())
    }
}
