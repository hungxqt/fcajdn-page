//! Speaker revocation (`revoked`), proposal revision requests (`revision_requested`),
//! `speaker_submissions.revision_count`, active uniqueness update, and all 15 notification types
//! (Finding 10, unioning Wave 1 + v1.10 + Wave 2).

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(
                r"
SET LOCAL lock_timeout = '5s';

-- 1. Monotonic revision counter on speaker_submissions
ALTER TABLE speaker_submissions
  ADD COLUMN revision_count INTEGER NOT NULL DEFAULT 0;

ALTER TABLE speaker_submissions
  ADD CONSTRAINT ck_speaker_submissions_revision_count_nonneg
  CHECK (revision_count >= 0) NOT VALID;
ALTER TABLE speaker_submissions VALIDATE CONSTRAINT ck_speaker_submissions_revision_count_nonneg;

-- 2. Speaker participation status gains 'revision_requested' and 'revoked'
ALTER TABLE event_participations DROP CONSTRAINT ck_event_participations_status;
ALTER TABLE event_participations ALTER COLUMN status TYPE VARCHAR(32);
ALTER TABLE event_participations
  ADD CONSTRAINT ck_event_participations_status CHECK (
    (participation_type = 'attendee' AND status IN ('pending', 'waitlisted', 'registered', 'rejected', 'cancelled'))
    OR (participation_type = 'speaker' AND status IN ('pending', 'revision_requested', 'approved', 'rejected', 'withdrawn', 'revoked'))
  ) NOT VALID;
ALTER TABLE event_participations VALIDATE CONSTRAINT ck_event_participations_status;

-- 3. Active partial unique index includes 'revision_requested' and excludes terminal 'revoked'
CREATE UNIQUE INDEX uq_event_participations_active_v19
  ON event_participations (event_id, user_id)
  WHERE status IN ('registered', 'pending', 'waitlisted', 'revision_requested', 'approved');
DROP INDEX uq_event_participations_active;
ALTER INDEX uq_event_participations_active_v19 RENAME TO uq_event_participations_active;

-- 4. Expand outbox_events & email_notifications type allowlists across all 15 types
ALTER TABLE outbox_events DROP CONSTRAINT ck_outbox_events_type;
ALTER TABLE outbox_events
  ADD CONSTRAINT ck_outbox_events_type CHECK (
    event_type IN (
      'event.published',
      'event.cancelled',
      'event.schedule_changed',
      'event.reminder_24h',
      'attendee_application.received',
      'attendee_application.reviewed',
      'waitlist.joined',
      'waitlist.promoted',
      'speaker_fallback.unavailable',
      'speaker_submission.received',
      'speaker_submission.reviewed',
      'extra_slot.allocated',
      'admin.stalled_pending_alert',
      'speaker_submission.revoked',
      'speaker_submission.revision_requested'
    )
  ) NOT VALID;
ALTER TABLE outbox_events VALIDATE CONSTRAINT ck_outbox_events_type;

ALTER TABLE email_notifications DROP CONSTRAINT ck_email_notifications_type;
ALTER TABLE email_notifications
  ADD CONSTRAINT ck_email_notifications_type CHECK (
    notification_type IN (
      'event_published',
      'event_cancelled',
      'event_schedule_changed',
      'event_reminder_24h',
      'attendee_application_received',
      'attendee_application_reviewed',
      'waitlist_joined',
      'waitlist_promoted',
      'speaker_fallback_unavailable',
      'speaker_submission_received',
      'speaker_submission_reviewed',
      'extra_slot_allocated',
      'admin_stalled_pending_alert',
      'speaker_submission_revoked',
      'speaker_submission_revision_requested'
    )
  ) NOT VALID;
ALTER TABLE email_notifications VALIDATE CONSTRAINT ck_email_notifications_type;
",
            )
            .await
            .map(|_| ())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(
                r"
SET LOCAL lock_timeout = '5s';

ALTER TABLE email_notifications DROP CONSTRAINT IF EXISTS ck_email_notifications_type;
ALTER TABLE email_notifications
  ADD CONSTRAINT ck_email_notifications_type CHECK (
    notification_type IN (
      'event_published',
      'event_cancelled',
      'event_schedule_changed',
      'event_reminder_24h',
      'attendee_application_received',
      'attendee_application_reviewed',
      'waitlist_joined',
      'waitlist_promoted',
      'speaker_fallback_unavailable',
      'speaker_submission_received',
      'speaker_submission_reviewed',
      'extra_slot_allocated',
      'admin_stalled_pending_alert'
    )
  ) NOT VALID;
ALTER TABLE email_notifications VALIDATE CONSTRAINT ck_email_notifications_type;

ALTER TABLE outbox_events DROP CONSTRAINT IF EXISTS ck_outbox_events_type;
ALTER TABLE outbox_events
  ADD CONSTRAINT ck_outbox_events_type CHECK (
    event_type IN (
      'event.published',
      'event.cancelled',
      'event.schedule_changed',
      'event.reminder_24h',
      'attendee_application.received',
      'attendee_application.reviewed',
      'waitlist.joined',
      'waitlist.promoted',
      'speaker_fallback.unavailable',
      'speaker_submission.received',
      'speaker_submission.reviewed',
      'extra_slot.allocated',
      'admin.stalled_pending_alert'
    )
  ) NOT VALID;
ALTER TABLE outbox_events VALIDATE CONSTRAINT ck_outbox_events_type;

CREATE UNIQUE INDEX uq_event_participations_active_v17_restore
  ON event_participations (event_id, user_id)
  WHERE status IN ('registered', 'pending', 'waitlisted', 'approved');
DROP INDEX IF EXISTS uq_event_participations_active;
ALTER INDEX uq_event_participations_active_v17_restore RENAME TO uq_event_participations_active;

ALTER TABLE event_participations DROP CONSTRAINT IF EXISTS ck_event_participations_status;
ALTER TABLE event_participations ALTER COLUMN status TYPE VARCHAR(16);
ALTER TABLE event_participations
  ADD CONSTRAINT ck_event_participations_status CHECK (
    (participation_type = 'attendee' AND status IN ('pending', 'waitlisted', 'registered', 'rejected', 'cancelled'))
    OR (participation_type = 'speaker' AND status IN ('pending', 'approved', 'rejected', 'withdrawn'))
  ) NOT VALID;
ALTER TABLE event_participations VALIDATE CONSTRAINT ck_event_participations_status;

ALTER TABLE speaker_submissions DROP CONSTRAINT IF EXISTS ck_speaker_submissions_revision_count_nonneg;
ALTER TABLE speaker_submissions DROP COLUMN IF EXISTS revision_count;
",
            )
            .await
            .map(|_| ())
    }
}
