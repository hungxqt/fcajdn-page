//! P1-F04: RSVP Reconfirmation schema, partial scan indexes, and outbox/notification/audit checks.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

const UP_SQL: &str = r"
SET LOCAL lock_timeout = '5s';

-- 1. events: additive RSVP reconfirmation configuration.
-- Add rsvp_reconfirmation_enabled with DEFAULT FALSE so pre-existing events never unexpectedly
-- blast reconfirmation prompts mid-week, then flip default to TRUE for newly created events.
ALTER TABLE events
  ADD COLUMN rsvp_reconfirmation_enabled BOOLEAN NOT NULL DEFAULT FALSE,
  ADD COLUMN rsvp_reconfirmation_lead_hours INTEGER NOT NULL DEFAULT 48,
  ADD COLUMN rsvp_reconfirmation_auto_release_enabled BOOLEAN NOT NULL DEFAULT FALSE,
  ADD COLUMN rsvp_reconfirmation_deadline_hours INTEGER NULL;

ALTER TABLE events
  ALTER COLUMN rsvp_reconfirmation_enabled SET DEFAULT TRUE;

ALTER TABLE events
  ADD CONSTRAINT ck_events_rsvp_reconfirmation_lead_hours CHECK (
    rsvp_reconfirmation_lead_hours BETWEEN 12 AND 168
  ) NOT VALID,
  ADD CONSTRAINT ck_events_rsvp_reconfirmation_deadline_hours CHECK (
    rsvp_reconfirmation_deadline_hours IS NULL
    OR (
      rsvp_reconfirmation_deadline_hours BETWEEN 2 AND 48
      AND rsvp_reconfirmation_deadline_hours <= rsvp_reconfirmation_lead_hours - 12
    )
  ) NOT VALID,
  ADD CONSTRAINT ck_events_rsvp_reconfirmation_auto_release_pair CHECK (
    NOT rsvp_reconfirmation_auto_release_enabled
    OR rsvp_reconfirmation_deadline_hours IS NOT NULL
  ) NOT VALID;

ALTER TABLE events VALIDATE CONSTRAINT ck_events_rsvp_reconfirmation_lead_hours;
ALTER TABLE events VALIDATE CONSTRAINT ck_events_rsvp_reconfirmation_deadline_hours;
ALTER TABLE events VALIDATE CONSTRAINT ck_events_rsvp_reconfirmation_auto_release_pair;

-- 2. event_participations: additive RSVP reconfirmation lifecycle status & timestamps.
ALTER TABLE event_participations
  ADD COLUMN reconfirmation_status VARCHAR(24) NOT NULL DEFAULT 'not_requested',
  ADD COLUMN reconfirmation_requested_at TIMESTAMPTZ NULL,
  ADD COLUMN reconfirmation_responded_at TIMESTAMPTZ NULL;

ALTER TABLE event_participations
  ADD CONSTRAINT ck_event_participations_reconfirmation_status CHECK (
    reconfirmation_status IN (
      'not_requested',
      'pending',
      'confirmed',
      'released',
      'auto_released'
    )
  ) NOT VALID;

ALTER TABLE event_participations VALIDATE CONSTRAINT ck_event_participations_reconfirmation_status;

-- 3. Partial indexes for scheduler scans and organizer attendee filtering/counts.
CREATE INDEX ix_events_rsvp_reconfirmation_scan
  ON events (starts_at ASC)
  WHERE status = 'published' AND rsvp_reconfirmation_enabled = TRUE;

CREATE INDEX ix_events_rsvp_auto_release_scan
  ON events (starts_at ASC)
  WHERE status = 'published'
    AND rsvp_reconfirmation_enabled = TRUE
    AND rsvp_reconfirmation_auto_release_enabled = TRUE;

CREATE INDEX ix_event_participations_reconfirmation
  ON event_participations (event_id, reconfirmation_status)
  WHERE participation_type = 'attendee';

-- 4. outbox_events: expand ck_outbox_events_type & ck_outbox_events_fanout_bound.
ALTER TABLE outbox_events
  DROP CONSTRAINT ck_outbox_events_type,
  ADD CONSTRAINT ck_outbox_events_type CHECK (
    event_type IN (
      'event.published',
      'event.cancelled',
      'event.schedule_changed',
      'event.reminder_24h',
      'event.rsvp_reconfirmation_open',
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
      'event.rsvp_reconfirmation_open',
      'event.announcement',
      'event.post_event_followup',
      'admin.stalled_pending_alert',
      'admin.finalize_reminder'
    )
    OR (fanout_upper_bound IS NOT NULL AND fanout_upper_bound >= 0)
  ) NOT VALID;

ALTER TABLE outbox_events VALIDATE CONSTRAINT ck_outbox_events_fanout_bound;

-- 5. email_notifications: expand ck_email_notifications_type.
-- Note: user_notifications uses regex constraint ck_user_notifications_type_format (`^[a-z0-9_]{3,64}$`),
-- which already permits 'rsvp_reconfirmation_request' and 'rsvp_reconfirmation_auto_released'.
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
      'rsvp_reconfirmation_request',
      'rsvp_reconfirmation_auto_released',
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

-- 6. admin_audit_logs: expand ck_admin_audit_logs_action & ck_admin_audit_logs_action_target_pair.
ALTER TABLE admin_audit_logs
  DROP CONSTRAINT ck_admin_audit_logs_action,
  DROP CONSTRAINT ck_admin_audit_logs_action_target_pair;

ALTER TABLE admin_audit_logs
  ADD CONSTRAINT ck_admin_audit_logs_action CHECK (
    action IN (
      'user.role_changed',
      'user.suspended',
      'user.reactivated',
      'user.verified_by_admin',
      'event.published',
      'event.cancelled',
      'event.draft_deleted',
      'event.deleted',
      'event.finalized',
      'event.staff_assigned',
      'event.staff_revoked',
      'event.rsvp_reconfirmation_policy_updated',
      'waitlist.promoted',
      'attendee.manually_added',
      'attendee.rejected',
      'attendee.revoked',
      'attendee.rsvp_auto_released',
      'speaker.rejected',
      'speaker.revoked',
      'participation_restriction.lifted',
      'policy.email_ownership_updated',
      'event_series.created',
      'event_series.updated',
      'topic_request.moderated',
      'qa.moderated',
      'venue_map.updated',
      'check_in.recorded',
      'event_photo.uploaded',
      'event_photo.updated',
      'event_photo.reordered',
      'event_photo.retired',
      'event_photo.album_updated',
      'event_photo.takedown_resolved',
      'lucky_draw.prize_created',
      'lucky_draw.prize_updated',
      'lucky_draw.prize_archived',
      'lucky_draw.executed',
      'lucky_draw.winner_claimed',
      'lucky_draw.winner_forfeited'
    )
  ) NOT VALID,
  ADD CONSTRAINT ck_admin_audit_logs_action_target_pair CHECK (
    (action IN ('user.role_changed', 'user.suspended', 'user.reactivated', 'user.verified_by_admin') AND target_type = 'user')
    OR (action IN ('event.published', 'event.cancelled', 'event.draft_deleted', 'event.deleted', 'event.finalized', 'event.staff_assigned', 'event.staff_revoked', 'event.rsvp_reconfirmation_policy_updated', 'participation_restriction.lifted', 'qa.moderated', 'venue_map.updated', 'check_in.recorded') AND target_type = 'event')
    OR (action IN ('waitlist.promoted', 'attendee.manually_added', 'attendee.rejected', 'attendee.revoked', 'attendee.rsvp_auto_released') AND target_type = 'registration')
    OR (action IN ('speaker.rejected', 'speaker.revoked') AND target_type = 'speaker_submission')
    OR (action = 'policy.email_ownership_updated' AND target_type = 'policy')
    OR (action IN ('event_series.created', 'event_series.updated') AND target_type = 'event_series')
    OR (action = 'topic_request.moderated' AND target_type = 'topic_request')
    OR (action IN ('event_photo.uploaded', 'event_photo.updated', 'event_photo.reordered', 'event_photo.retired', 'event_photo.album_updated', 'event_photo.takedown_resolved') AND target_type = 'event_photo')
    OR (action IN ('lucky_draw.prize_created', 'lucky_draw.prize_updated', 'lucky_draw.prize_archived', 'lucky_draw.executed', 'lucky_draw.winner_claimed', 'lucky_draw.winner_forfeited') AND target_type = 'lucky_draw')
  ) NOT VALID;

ALTER TABLE admin_audit_logs VALIDATE CONSTRAINT ck_admin_audit_logs_action;
ALTER TABLE admin_audit_logs VALIDATE CONSTRAINT ck_admin_audit_logs_action_target_pair;
";

const DOWN_SQL: &str = r"
SET LOCAL lock_timeout = '5s';

DELETE FROM admin_audit_logs
 WHERE action IN ('event.rsvp_reconfirmation_policy_updated', 'attendee.rsvp_auto_released');
DELETE FROM user_notifications
 WHERE notification_type IN ('rsvp_reconfirmation_request', 'rsvp_reconfirmation_auto_released');
DELETE FROM email_notifications
 WHERE notification_type IN ('rsvp_reconfirmation_request', 'rsvp_reconfirmation_auto_released');
DELETE FROM outbox_events
 WHERE event_type = 'event.rsvp_reconfirmation_open';

ALTER TABLE admin_audit_logs
  DROP CONSTRAINT IF EXISTS ck_admin_audit_logs_action_target_pair,
  DROP CONSTRAINT IF EXISTS ck_admin_audit_logs_action;

ALTER TABLE admin_audit_logs
  ADD CONSTRAINT ck_admin_audit_logs_action CHECK (
    action IN (
      'user.role_changed',
      'user.suspended',
      'user.reactivated',
      'user.verified_by_admin',
      'event.published',
      'event.cancelled',
      'event.draft_deleted',
      'event.deleted',
      'event.finalized',
      'event.staff_assigned',
      'event.staff_revoked',
      'waitlist.promoted',
      'attendee.manually_added',
      'attendee.rejected',
      'attendee.revoked',
      'speaker.rejected',
      'speaker.revoked',
      'participation_restriction.lifted',
      'policy.email_ownership_updated',
      'event_series.created',
      'event_series.updated',
      'topic_request.moderated',
      'qa.moderated',
      'venue_map.updated',
      'check_in.recorded',
      'event_photo.uploaded',
      'event_photo.updated',
      'event_photo.reordered',
      'event_photo.retired',
      'event_photo.album_updated',
      'event_photo.takedown_resolved',
      'lucky_draw.prize_created',
      'lucky_draw.prize_updated',
      'lucky_draw.prize_archived',
      'lucky_draw.executed',
      'lucky_draw.winner_claimed',
      'lucky_draw.winner_forfeited'
    )
  ) NOT VALID,
  ADD CONSTRAINT ck_admin_audit_logs_action_target_pair CHECK (
    (action IN ('user.role_changed', 'user.suspended', 'user.reactivated', 'user.verified_by_admin') AND target_type = 'user')
    OR (action IN ('event.published', 'event.cancelled', 'event.draft_deleted', 'event.deleted', 'event.finalized', 'event.staff_assigned', 'event.staff_revoked', 'participation_restriction.lifted', 'qa.moderated', 'venue_map.updated', 'check_in.recorded') AND target_type = 'event')
    OR (action IN ('waitlist.promoted', 'attendee.manually_added', 'attendee.rejected', 'attendee.revoked') AND target_type = 'registration')
    OR (action IN ('speaker.rejected', 'speaker.revoked') AND target_type = 'speaker_submission')
    OR (action = 'policy.email_ownership_updated' AND target_type = 'policy')
    OR (action IN ('event_series.created', 'event_series.updated') AND target_type = 'event_series')
    OR (action = 'topic_request.moderated' AND target_type = 'topic_request')
    OR (action IN ('event_photo.uploaded', 'event_photo.updated', 'event_photo.reordered', 'event_photo.retired', 'event_photo.album_updated', 'event_photo.takedown_resolved') AND target_type = 'event_photo')
    OR (action IN ('lucky_draw.prize_created', 'lucky_draw.prize_updated', 'lucky_draw.prize_archived', 'lucky_draw.executed', 'lucky_draw.winner_claimed', 'lucky_draw.winner_forfeited') AND target_type = 'lucky_draw')
  ) NOT VALID;

ALTER TABLE admin_audit_logs VALIDATE CONSTRAINT ck_admin_audit_logs_action;
ALTER TABLE admin_audit_logs VALIDATE CONSTRAINT ck_admin_audit_logs_action_target_pair;

ALTER TABLE email_notifications
  DROP CONSTRAINT IF EXISTS ck_email_notifications_type,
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

ALTER TABLE outbox_events
  DROP CONSTRAINT IF EXISTS ck_outbox_events_fanout_bound,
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

ALTER TABLE outbox_events
  DROP CONSTRAINT IF EXISTS ck_outbox_events_type,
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

DROP INDEX IF EXISTS ix_event_participations_reconfirmation;
DROP INDEX IF EXISTS ix_events_rsvp_auto_release_scan;
DROP INDEX IF EXISTS ix_events_rsvp_reconfirmation_scan;

ALTER TABLE event_participations
  DROP CONSTRAINT IF EXISTS ck_event_participations_reconfirmation_status,
  DROP COLUMN IF EXISTS reconfirmation_responded_at,
  DROP COLUMN IF EXISTS reconfirmation_requested_at,
  DROP COLUMN IF EXISTS reconfirmation_status;

ALTER TABLE events
  DROP CONSTRAINT IF EXISTS ck_events_rsvp_reconfirmation_auto_release_pair,
  DROP CONSTRAINT IF EXISTS ck_events_rsvp_reconfirmation_deadline_hours,
  DROP CONSTRAINT IF EXISTS ck_events_rsvp_reconfirmation_lead_hours,
  DROP COLUMN IF EXISTS rsvp_reconfirmation_deadline_hours,
  DROP COLUMN IF EXISTS rsvp_reconfirmation_auto_release_enabled,
  DROP COLUMN IF EXISTS rsvp_reconfirmation_lead_hours,
  DROP COLUMN IF EXISTS rsvp_reconfirmation_enabled;
";

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(UP_SQL)
            .await
            .map(|_| ())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(DOWN_SQL)
            .await
            .map(|_| ())
    }
}
