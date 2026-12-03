//! Post-event Follow-up Email schema constraints & opt-out preference support.
//!
//! 1. Expands `ck_notification_preferences_type` to allow `'post_event_followup'` and guarantees
//!    scoped (`series_id`/`topic_tag`) rows remain restricted to `'event_published'`.
//! 2. Expands `ck_outbox_events_type` and `ck_outbox_events_fanout_bound` to include
//!    `'event.post_event_followup'`.
//! 3. Expands `ck_email_notifications_type` to include `'post_event_followup'`.
//!
//! Never backfills historical `completed` events so deploying this migration never sends bulk
//! catch-up emails for past events.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

const UP_SQL: &str = r"
SET LOCAL lock_timeout = '5s';

ALTER TABLE notification_preferences
  DROP CONSTRAINT ck_notification_preferences_type,
  ADD CONSTRAINT ck_notification_preferences_type CHECK (
    notification_type IN ('event_published', 'post_event_followup')
  ) NOT VALID,
  ADD CONSTRAINT ck_notification_preferences_type_scope CHECK (
    (series_id IS NULL AND topic_tag IS NULL) OR notification_type = 'event_published'
  ) NOT VALID;

ALTER TABLE notification_preferences VALIDATE CONSTRAINT ck_notification_preferences_type;
ALTER TABLE notification_preferences VALIDATE CONSTRAINT ck_notification_preferences_type_scope;

ALTER TABLE outbox_events
  DROP CONSTRAINT ck_outbox_events_type,
  ADD CONSTRAINT ck_outbox_events_type CHECK (
    event_type IN (
      'event.published',
      'event.cancelled',
      'event.schedule_changed',
      'event.reminder_24h',
      'event.announcement',
      'event.post_event_followup',
      'attendee_application.received',
      'attendee_application.reviewed',
      'waitlist.joined',
      'waitlist.promoted',
      'speaker_fallback.unavailable',
      'speaker_submission.received',
      'speaker_submission.reviewed',
      'speaker_submission.revoked',
      'speaker_submission.revision_requested',
      'extra_slot.allocated',
      'admin.stalled_pending_alert',
      'admin.finalize_reminder',
      'attendee_registration.revoked',
      'co_speaker.invited'
    )
  ) NOT VALID;

ALTER TABLE outbox_events VALIDATE CONSTRAINT ck_outbox_events_type;

ALTER TABLE outbox_events
  DROP CONSTRAINT ck_outbox_events_fanout_bound,
  ADD CONSTRAINT ck_outbox_events_fanout_bound CHECK (
    event_type NOT IN (
      'event.published',
      'event.cancelled',
      'event.schedule_changed',
      'event.reminder_24h',
      'event.announcement',
      'event.post_event_followup',
      'admin.stalled_pending_alert',
      'admin.finalize_reminder'
    )
    OR (fanout_upper_bound IS NOT NULL AND fanout_upper_bound >= 0)
  ) NOT VALID;

ALTER TABLE outbox_events VALIDATE CONSTRAINT ck_outbox_events_fanout_bound;

ALTER TABLE email_notifications
  DROP CONSTRAINT ck_email_notifications_type,
  ADD CONSTRAINT ck_email_notifications_type CHECK (
    notification_type IN (
      'event_published',
      'event_cancelled',
      'event_schedule_changed',
      'event_reminder_24h',
      'event_announcement',
      'post_event_followup',
      'attendee_application_received',
      'attendee_application_reviewed',
      'waitlist_joined',
      'waitlist_promoted',
      'speaker_fallback_unavailable',
      'speaker_submission_received',
      'speaker_submission_reviewed',
      'speaker_submission_revoked',
      'speaker_submission_revision_requested',
      'extra_slot_allocated',
      'admin_stalled_pending_alert',
      'admin_finalize_reminder',
      'attendee_registration_revoked',
      'co_speaker_invited'
    )
  ) NOT VALID;

ALTER TABLE email_notifications VALIDATE CONSTRAINT ck_email_notifications_type;
";

const DOWN_SQL: &str = r"
SET LOCAL lock_timeout = '5s';

DELETE FROM email_notifications WHERE notification_type = 'post_event_followup';
DELETE FROM outbox_events WHERE event_type = 'event.post_event_followup';
DELETE FROM notification_preferences WHERE notification_type = 'post_event_followup';

ALTER TABLE email_notifications
  DROP CONSTRAINT ck_email_notifications_type,
  ADD CONSTRAINT ck_email_notifications_type CHECK (
    notification_type IN (
      'event_published',
      'event_cancelled',
      'event_schedule_changed',
      'event_reminder_24h',
      'event_announcement',
      'attendee_application_received',
      'attendee_application_reviewed',
      'waitlist_joined',
      'waitlist_promoted',
      'speaker_fallback_unavailable',
      'speaker_submission_received',
      'speaker_submission_reviewed',
      'speaker_submission_revoked',
      'speaker_submission_revision_requested',
      'extra_slot_allocated',
      'admin_stalled_pending_alert',
      'admin_finalize_reminder',
      'attendee_registration_revoked',
      'co_speaker_invited'
    )
  ) NOT VALID;

ALTER TABLE email_notifications VALIDATE CONSTRAINT ck_email_notifications_type;

ALTER TABLE outbox_events
  DROP CONSTRAINT ck_outbox_events_fanout_bound,
  ADD CONSTRAINT ck_outbox_events_fanout_bound CHECK (
    event_type NOT IN (
      'event.published',
      'event.cancelled',
      'event.schedule_changed',
      'event.reminder_24h',
      'event.announcement',
      'admin.stalled_pending_alert',
      'admin.finalize_reminder'
    )
    OR (fanout_upper_bound IS NOT NULL AND fanout_upper_bound >= 0)
  ) NOT VALID;

ALTER TABLE outbox_events VALIDATE CONSTRAINT ck_outbox_events_fanout_bound;

ALTER TABLE outbox_events
  DROP CONSTRAINT ck_outbox_events_type,
  ADD CONSTRAINT ck_outbox_events_type CHECK (
    event_type IN (
      'event.published',
      'event.cancelled',
      'event.schedule_changed',
      'event.reminder_24h',
      'event.announcement',
      'attendee_application.received',
      'attendee_application.reviewed',
      'waitlist.joined',
      'waitlist.promoted',
      'speaker_fallback.unavailable',
      'speaker_submission.received',
      'speaker_submission.reviewed',
      'speaker_submission.revoked',
      'speaker_submission.revision_requested',
      'extra_slot.allocated',
      'admin.stalled_pending_alert',
      'admin.finalize_reminder',
      'attendee_registration.revoked',
      'co_speaker.invited'
    )
  ) NOT VALID;

ALTER TABLE outbox_events VALIDATE CONSTRAINT ck_outbox_events_type;

ALTER TABLE notification_preferences
  DROP CONSTRAINT IF EXISTS ck_notification_preferences_type_scope,
  DROP CONSTRAINT ck_notification_preferences_type,
  ADD CONSTRAINT ck_notification_preferences_type CHECK (
    notification_type IN ('event_published')
  ) NOT VALID;

ALTER TABLE notification_preferences VALIDATE CONSTRAINT ck_notification_preferences_type;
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
