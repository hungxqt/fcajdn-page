//! Phase 4 Wave 1 Feature P4-F03: Topic Bank hardening, speaker interest, duplicate merge,
//! withdrawn lifecycle, canonical trigram matching, and status-change notifications.
//!
//! - Extends `community_topic_requests` in place (`moderation_note`, `merged_into_topic_id`,
//!   `merged_at`, `withdrawn_at`, `speaker_interest_count`, `'withdrawn'` status, trigram index).
//! - Creates `community_topic_speaker_interests` for speaker self-nomination on requested topics.
//! - Expands `outbox_events`, `email_notifications`, `notification_preferences`, and
//!   `admin_audit_logs` CHECK constraints cumulatively while carrying forward all prior values.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

const UP_SQL: &str = r"
SET LOCAL lock_timeout = '5s';

-- 1. Extend existing community_topic_requests in place (no parallel topic tables).
ALTER TABLE community_topic_requests
  ADD COLUMN moderation_note        TEXT NULL,
  ADD COLUMN merged_into_topic_id   BIGINT NULL REFERENCES community_topic_requests(id) ON DELETE RESTRICT,
  ADD COLUMN merged_at              TIMESTAMPTZ NULL,
  ADD COLUMN withdrawn_at           TIMESTAMPTZ NULL,
  ADD COLUMN speaker_interest_count INTEGER NOT NULL DEFAULT 0;

ALTER TABLE community_topic_requests
  DROP CONSTRAINT ck_community_topic_requests_status,
  ADD CONSTRAINT ck_community_topic_requests_status CHECK (
    status IN ('open', 'accepted_for_cfp', 'scheduled', 'archived', 'withdrawn')
  ) NOT VALID,
  ADD CONSTRAINT ck_community_topic_requests_moderation_note CHECK (
    moderation_note IS NULL OR (
      moderation_note = btrim(moderation_note)
      AND char_length(moderation_note) BETWEEN 1 AND 500
    )
  ) NOT VALID,
  ADD CONSTRAINT ck_community_topic_requests_not_self_merged CHECK (
    merged_into_topic_id IS NULL OR merged_into_topic_id <> id
  ) NOT VALID,
  ADD CONSTRAINT ck_community_topic_requests_merged_archived CHECK (
    merged_into_topic_id IS NULL OR status = 'archived'
  ) NOT VALID,
  ADD CONSTRAINT ck_community_topic_requests_merged_at CHECK (
    (merged_into_topic_id IS NULL AND merged_at IS NULL)
    OR (merged_into_topic_id IS NOT NULL AND merged_at IS NOT NULL)
  ) NOT VALID,
  ADD CONSTRAINT ck_community_topic_requests_speaker_interests CHECK (
    speaker_interest_count >= 0
  ) NOT VALID;

ALTER TABLE community_topic_requests VALIDATE CONSTRAINT ck_community_topic_requests_status;
ALTER TABLE community_topic_requests VALIDATE CONSTRAINT ck_community_topic_requests_moderation_note;
ALTER TABLE community_topic_requests VALIDATE CONSTRAINT ck_community_topic_requests_not_self_merged;
ALTER TABLE community_topic_requests VALIDATE CONSTRAINT ck_community_topic_requests_merged_archived;
ALTER TABLE community_topic_requests VALIDATE CONSTRAINT ck_community_topic_requests_merged_at;
ALTER TABLE community_topic_requests VALIDATE CONSTRAINT ck_community_topic_requests_speaker_interests;

CREATE INDEX idx_topic_requests_title_vn_trgm
  ON community_topic_requests USING gin (public.f_vn_fold(title) public.gin_trgm_ops)
  WHERE status IN ('open', 'accepted_for_cfp', 'scheduled');

CREATE INDEX idx_topic_requests_merged_into
  ON community_topic_requests (merged_into_topic_id)
  WHERE merged_into_topic_id IS NOT NULL;

-- 2. Speaker interest signaling table (`PK (topic_request_id, user_id)`).
CREATE TABLE community_topic_speaker_interests (
  topic_request_id BIGINT NOT NULL REFERENCES community_topic_requests(id) ON DELETE CASCADE,
  user_id          BIGINT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  note             TEXT NULL,
  created_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
  PRIMARY KEY (topic_request_id, user_id),
  CONSTRAINT ck_community_topic_speaker_interests_note CHECK (
    note IS NULL OR (
      note = btrim(note)
      AND char_length(note) BETWEEN 1 AND 300
    )
  )
);

CREATE INDEX idx_topic_speaker_interests_user
  ON community_topic_speaker_interests (user_id);

-- 3. Cumulative outbox_events CHECK updates (+ 'topic_request.status_changed').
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
      'co_speaker.invited',
      'volunteer.application_received',
      'volunteer.assignment_reviewed',
      'volunteer.assignment_completed',
      'volunteer.reminder',
      'topic_request.status_changed'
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
      'admin.finalize_reminder',
      'volunteer.reminder',
      'topic_request.status_changed'
    )
    OR (fanout_upper_bound IS NOT NULL AND fanout_upper_bound >= 0)
  ) NOT VALID;

ALTER TABLE outbox_events VALIDATE CONSTRAINT ck_outbox_events_fanout_bound;

-- 4. Cumulative email_notifications CHECK update (+ 'topic_request_status_changed').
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
      'co_speaker_invited',
      'volunteer_application_received',
      'volunteer_assignment_reviewed',
      'volunteer_assignment_completed',
      'volunteer_reminder',
      'topic_request_status_changed'
    )
  ) NOT VALID;

ALTER TABLE email_notifications VALIDATE CONSTRAINT ck_email_notifications_type;

-- 5. Cumulative notification_preferences CHECK update (+ 'topic_request_status_changed').
ALTER TABLE notification_preferences
  DROP CONSTRAINT ck_notification_preferences_type,
  ADD CONSTRAINT ck_notification_preferences_type CHECK (
    notification_type IN (
      'event_published',
      'post_event_followup',
      'volunteer_updates',
      'topic_request_status_changed'
    )
  ) NOT VALID;

ALTER TABLE notification_preferences VALIDATE CONSTRAINT ck_notification_preferences_type;

-- 6. Cumulative admin_audit_logs CHECK updates (+ 'topic_request.merged' on 'topic_request').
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
      'event.prep_template_applied',
      'event.prep_task_created',
      'event.prep_task_updated',
      'event.prep_task_deleted',
      'event.prep_tasks_reordered',
      'event.sponsors_updated',
      'lab_checklist.updated',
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
      'topic_request.merged',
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
      'lucky_draw.winner_forfeited',
      'poll.created',
      'poll.updated',
      'poll.opened',
      'poll.closed',
      'poll.answer_revealed',
      'poll.archived',
      'lab_checklist_template.created',
      'lab_checklist_template.updated',
      'lab_checklist_template.archived',
      'referral_code.created',
      'referral_code.updated',
      'referral_code.deactivated',
      'prep_template.created',
      'prep_template.updated',
      'prep_template.archived',
      'prep_template.restored',
      'sponsor.created',
      'sponsor.updated',
      'sponsor.archived',
      'sponsor.logo_updated',
      'sponsor.logo_deleted',
      'kiosk.config_updated',
      'kiosk.session_locked',
      'kiosk.session_unlocked',
      'badge.roster_exported',
      'chatops.endpoint_created',
      'chatops.endpoint_updated',
      'chatops.endpoint_deleted',
      'chatops.test_sent',
      'volunteer_role.created',
      'volunteer_role.updated',
      'volunteer_role.archived',
      'volunteer_assignment.reviewed',
      'volunteer_assignment.completed'
    )
  ) NOT VALID,
  ADD CONSTRAINT ck_admin_audit_logs_action_target_pair CHECK (
    (action IN ('user.role_changed', 'user.suspended', 'user.reactivated', 'user.verified_by_admin') AND target_type = 'user')
    OR (action IN ('event.published', 'event.cancelled', 'event.draft_deleted', 'event.deleted', 'event.finalized', 'event.staff_assigned', 'event.staff_revoked', 'event.rsvp_reconfirmation_policy_updated', 'event.prep_template_applied', 'event.prep_task_created', 'event.prep_task_updated', 'event.prep_task_deleted', 'event.prep_tasks_reordered', 'event.sponsors_updated', 'lab_checklist.updated', 'participation_restriction.lifted', 'qa.moderated', 'venue_map.updated', 'check_in.recorded', 'kiosk.config_updated', 'kiosk.session_locked', 'kiosk.session_unlocked', 'badge.roster_exported') AND target_type = 'event')
    OR (action IN ('waitlist.promoted', 'attendee.manually_added', 'attendee.rejected', 'attendee.revoked', 'attendee.rsvp_auto_released') AND target_type = 'registration')
    OR (action IN ('speaker.rejected', 'speaker.revoked') AND target_type = 'speaker_submission')
    OR (action = 'policy.email_ownership_updated' AND target_type = 'policy')
    OR (action IN ('event_series.created', 'event_series.updated') AND target_type = 'event_series')
    OR (action IN ('topic_request.moderated', 'topic_request.merged') AND target_type = 'topic_request')
    OR (action IN ('event_photo.uploaded', 'event_photo.updated', 'event_photo.reordered', 'event_photo.retired', 'event_photo.album_updated', 'event_photo.takedown_resolved') AND target_type = 'event_photo')
    OR (action IN ('lucky_draw.prize_created', 'lucky_draw.prize_updated', 'lucky_draw.prize_archived', 'lucky_draw.executed', 'lucky_draw.winner_claimed', 'lucky_draw.winner_forfeited') AND target_type = 'lucky_draw')
    OR (action IN ('poll.created', 'poll.updated', 'poll.opened', 'poll.closed', 'poll.answer_revealed', 'poll.archived') AND target_type = 'event_poll')
    OR (action IN ('lab_checklist_template.created', 'lab_checklist_template.updated', 'lab_checklist_template.archived') AND target_type = 'lab_checklist_template')
    OR (action IN ('referral_code.created', 'referral_code.updated', 'referral_code.deactivated') AND target_type = 'referral_code')
    OR (action IN ('prep_template.created', 'prep_template.updated', 'prep_template.archived', 'prep_template.restored') AND target_type = 'prep_template')
    OR (action IN ('sponsor.created', 'sponsor.updated', 'sponsor.archived', 'sponsor.logo_updated', 'sponsor.logo_deleted') AND target_type = 'sponsor')
    OR (action IN ('chatops.endpoint_created', 'chatops.endpoint_updated', 'chatops.endpoint_deleted', 'chatops.test_sent') AND target_type = 'chatops_endpoint')
    OR (action IN ('volunteer_role.created', 'volunteer_role.updated', 'volunteer_role.archived') AND target_type = 'volunteer_role')
    OR (action IN ('volunteer_assignment.reviewed', 'volunteer_assignment.completed') AND target_type = 'volunteer_assignment')
  ) NOT VALID;

ALTER TABLE admin_audit_logs VALIDATE CONSTRAINT ck_admin_audit_logs_action;
ALTER TABLE admin_audit_logs VALIDATE CONSTRAINT ck_admin_audit_logs_action_target_pair;
";

const DOWN_SQL: &str = r"
SET LOCAL lock_timeout = '5s';

-- 6. Restore admin_audit_logs CHECKs to add_volunteer_management (060100) baseline.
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
      'event.prep_template_applied',
      'event.prep_task_created',
      'event.prep_task_updated',
      'event.prep_task_deleted',
      'event.prep_tasks_reordered',
      'event.sponsors_updated',
      'lab_checklist.updated',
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
      'lucky_draw.winner_forfeited',
      'poll.created',
      'poll.updated',
      'poll.opened',
      'poll.closed',
      'poll.answer_revealed',
      'poll.archived',
      'lab_checklist_template.created',
      'lab_checklist_template.updated',
      'lab_checklist_template.archived',
      'referral_code.created',
      'referral_code.updated',
      'referral_code.deactivated',
      'prep_template.created',
      'prep_template.updated',
      'prep_template.archived',
      'prep_template.restored',
      'sponsor.created',
      'sponsor.updated',
      'sponsor.archived',
      'sponsor.logo_updated',
      'sponsor.logo_deleted',
      'kiosk.config_updated',
      'kiosk.session_locked',
      'kiosk.session_unlocked',
      'badge.roster_exported',
      'chatops.endpoint_created',
      'chatops.endpoint_updated',
      'chatops.endpoint_deleted',
      'chatops.test_sent',
      'volunteer_role.created',
      'volunteer_role.updated',
      'volunteer_role.archived',
      'volunteer_assignment.reviewed',
      'volunteer_assignment.completed'
    )
  ) NOT VALID,
  ADD CONSTRAINT ck_admin_audit_logs_action_target_pair CHECK (
    (action IN ('user.role_changed', 'user.suspended', 'user.reactivated', 'user.verified_by_admin') AND target_type = 'user')
    OR (action IN ('event.published', 'event.cancelled', 'event.draft_deleted', 'event.deleted', 'event.finalized', 'event.staff_assigned', 'event.staff_revoked', 'event.rsvp_reconfirmation_policy_updated', 'event.prep_template_applied', 'event.prep_task_created', 'event.prep_task_updated', 'event.prep_task_deleted', 'event.prep_tasks_reordered', 'event.sponsors_updated', 'lab_checklist.updated', 'participation_restriction.lifted', 'qa.moderated', 'venue_map.updated', 'check_in.recorded', 'kiosk.config_updated', 'kiosk.session_locked', 'kiosk.session_unlocked', 'badge.roster_exported') AND target_type = 'event')
    OR (action IN ('waitlist.promoted', 'attendee.manually_added', 'attendee.rejected', 'attendee.revoked', 'attendee.rsvp_auto_released') AND target_type = 'registration')
    OR (action IN ('speaker.rejected', 'speaker.revoked') AND target_type = 'speaker_submission')
    OR (action = 'policy.email_ownership_updated' AND target_type = 'policy')
    OR (action IN ('event_series.created', 'event_series.updated') AND target_type = 'event_series')
    OR (action = 'topic_request.moderated' AND target_type = 'topic_request')
    OR (action IN ('event_photo.uploaded', 'event_photo.updated', 'event_photo.reordered', 'event_photo.retired', 'event_photo.album_updated', 'event_photo.takedown_resolved') AND target_type = 'event_photo')
    OR (action IN ('lucky_draw.prize_created', 'lucky_draw.prize_updated', 'lucky_draw.prize_archived', 'lucky_draw.executed', 'lucky_draw.winner_claimed', 'lucky_draw.winner_forfeited') AND target_type = 'lucky_draw')
    OR (action IN ('poll.created', 'poll.updated', 'poll.opened', 'poll.closed', 'poll.answer_revealed', 'poll.archived') AND target_type = 'event_poll')
    OR (action IN ('lab_checklist_template.created', 'lab_checklist_template.updated', 'lab_checklist_template.archived') AND target_type = 'lab_checklist_template')
    OR (action IN ('referral_code.created', 'referral_code.updated', 'referral_code.deactivated') AND target_type = 'referral_code')
    OR (action IN ('prep_template.created', 'prep_template.updated', 'prep_template.archived', 'prep_template.restored') AND target_type = 'prep_template')
    OR (action IN ('sponsor.created', 'sponsor.updated', 'sponsor.archived', 'sponsor.logo_updated', 'sponsor.logo_deleted') AND target_type = 'sponsor')
    OR (action IN ('chatops.endpoint_created', 'chatops.endpoint_updated', 'chatops.endpoint_deleted', 'chatops.test_sent') AND target_type = 'chatops_endpoint')
    OR (action IN ('volunteer_role.created', 'volunteer_role.updated', 'volunteer_role.archived') AND target_type = 'volunteer_role')
    OR (action IN ('volunteer_assignment.reviewed', 'volunteer_assignment.completed') AND target_type = 'volunteer_assignment')
  ) NOT VALID;

ALTER TABLE admin_audit_logs VALIDATE CONSTRAINT ck_admin_audit_logs_action;
ALTER TABLE admin_audit_logs VALIDATE CONSTRAINT ck_admin_audit_logs_action_target_pair;

-- 5. Restore notification_preferences CHECK.
ALTER TABLE notification_preferences
  DROP CONSTRAINT ck_notification_preferences_type,
  ADD CONSTRAINT ck_notification_preferences_type CHECK (
    notification_type IN ('event_published', 'post_event_followup', 'volunteer_updates')
  ) NOT VALID;

ALTER TABLE notification_preferences VALIDATE CONSTRAINT ck_notification_preferences_type;

-- 4. Restore email_notifications CHECK.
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
      'co_speaker_invited',
      'volunteer_application_received',
      'volunteer_assignment_reviewed',
      'volunteer_assignment_completed',
      'volunteer_reminder'
    )
  ) NOT VALID;

ALTER TABLE email_notifications VALIDATE CONSTRAINT ck_email_notifications_type;

-- 3. Restore outbox_events CHECKs.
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
      'admin.finalize_reminder',
      'volunteer.reminder'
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
      'co_speaker.invited',
      'volunteer.application_received',
      'volunteer.assignment_reviewed',
      'volunteer.assignment_completed',
      'volunteer.reminder'
    )
  ) NOT VALID;

ALTER TABLE outbox_events VALIDATE CONSTRAINT ck_outbox_events_type;

-- 2. Drop speaker interests table.
DROP INDEX IF EXISTS idx_topic_speaker_interests_user;
DROP TABLE IF EXISTS community_topic_speaker_interests;

-- 1. Revert community_topic_requests additions.
DROP INDEX IF EXISTS idx_topic_requests_merged_into;
DROP INDEX IF EXISTS idx_topic_requests_title_vn_trgm;

ALTER TABLE community_topic_requests
  DROP CONSTRAINT IF EXISTS ck_community_topic_requests_speaker_interests,
  DROP CONSTRAINT IF EXISTS ck_community_topic_requests_merged_at,
  DROP CONSTRAINT IF EXISTS ck_community_topic_requests_merged_archived,
  DROP CONSTRAINT IF EXISTS ck_community_topic_requests_not_self_merged,
  DROP CONSTRAINT IF EXISTS ck_community_topic_requests_moderation_note,
  DROP CONSTRAINT ck_community_topic_requests_status;

ALTER TABLE community_topic_requests
  DROP COLUMN IF EXISTS speaker_interest_count,
  DROP COLUMN IF EXISTS withdrawn_at,
  DROP COLUMN IF EXISTS merged_at,
  DROP COLUMN IF EXISTS merged_into_topic_id,
  DROP COLUMN IF EXISTS moderation_note;

ALTER TABLE community_topic_requests
  ADD CONSTRAINT ck_community_topic_requests_status CHECK (
    status IN ('open', 'accepted_for_cfp', 'scheduled', 'archived')
  ) NOT VALID;

ALTER TABLE community_topic_requests VALIDATE CONSTRAINT ck_community_topic_requests_status;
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
