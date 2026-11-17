//! Expand `outbox_events.event_type` and `email_notifications.notification_type` for the v1.7
//! waiting-list and attendee-fallback notifications (design 10.18, 19.2.6).
//!
//! Forward-only in shared environments (`down` is dev-only and fails if rows of the new types
//! exist). `notification_preferences` is untouched: these mails are transactional.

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
  ADD CONSTRAINT ck_outbox_events_type CHECK (
    event_type IN (
      'event.published',
      'attendee_application.received',
      'attendee_application.reviewed',
      'waitlist.joined',
      'waitlist.promoted',
      'speaker_fallback.unavailable'
    )
  ) NOT VALID;
ALTER TABLE outbox_events VALIDATE CONSTRAINT ck_outbox_events_type;

ALTER TABLE email_notifications DROP CONSTRAINT ck_email_notifications_type;
ALTER TABLE email_notifications
  ADD CONSTRAINT ck_email_notifications_type CHECK (
    notification_type IN (
      'event_published',
      'attendee_application_received',
      'attendee_application_reviewed',
      'waitlist_joined',
      'waitlist_promoted',
      'speaker_fallback_unavailable'
    )
  ) NOT VALID;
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
  CHECK (notification_type IN ('event_published', 'attendee_application_received', 'attendee_application_reviewed'));

ALTER TABLE outbox_events DROP CONSTRAINT IF EXISTS ck_outbox_events_type;
ALTER TABLE outbox_events
  ADD CONSTRAINT ck_outbox_events_type
  CHECK (event_type IN ('event.published', 'attendee_application.received', 'attendee_application.reviewed'));
",
            )
            .await?;
        Ok(())
    }
}
