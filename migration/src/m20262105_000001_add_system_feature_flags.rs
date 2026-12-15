//! Add centralized `system_feature_flags` table and extend `admin_audit_logs` CHECK constraints
//! for realtime feature flag configuration updates.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

const UP_SQL: &str = r"
SET LOCAL lock_timeout = '5s';

CREATE TABLE system_feature_flags (
  id BIGSERIAL PRIMARY KEY,
  key TEXT NOT NULL UNIQUE,
  enabled BOOLEAN NOT NULL DEFAULT TRUE,
  description TEXT NOT NULL DEFAULT '',
  updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_by BIGINT NULL REFERENCES users(id) ON DELETE RESTRICT,
  CONSTRAINT ck_system_feature_flags_key_nonempty CHECK (length(trim(key)) > 0)
);

CREATE INDEX idx_system_feature_flags_updated_by
  ON system_feature_flags (updated_by)
  WHERE updated_by IS NOT NULL;

INSERT INTO system_feature_flags (key, enabled, description)
VALUES
  ('realtime.enabled', TRUE, 'Master switch enabling or disabling SSE real-time updates across the entire platform.'),
  ('realtime.public_events', TRUE, 'Real-time updates for public event listings, calendar, series, sponsors, and recommendations.'),
  ('realtime.event_details', TRUE, 'Real-time updates for event details, agenda, venue map, photo gallery, lab checklist, and directory.'),
  ('realtime.attendee_registration', TRUE, 'Real-time updates for attendee registrations, seat approvals/revocations, RSVP reconfirmation, and tickets.'),
  ('realtime.checkin', TRUE, 'Real-time updates for door check-ins, kiosk state, and check-in progress counters.'),
  ('realtime.speaker_proposals', TRUE, 'Real-time updates for speaker proposals, review decisions, co-speakers, slide sharing, and schedules.'),
  ('realtime.review_queue', TRUE, 'Real-time updates for registration and speaker review queues and participation tracking.'),
  ('realtime.live_qa', TRUE, 'Real-time updates for live Q&A, live polls, mini-quizzes, reactions, presence, and lucky draw.'),
  ('realtime.volunteers', TRUE, 'Real-time updates for volunteer roles, applications, assignments, and completions.'),
  ('realtime.announcements', TRUE, 'Real-time updates for event announcements and the in-app notification bell/inbox.'),
  ('realtime.community', TRUE, 'Real-time updates for Topic Bank, Community Impact, feedback, badges, certificates, and recaps.'),
  ('realtime.event_resources', TRUE, 'Real-time updates for the Community Resource Library, approved slides, recordings, and resource reports.'),
  ('realtime.admin_dashboard', TRUE, 'Real-time updates for Admin operations, users, staff assignments, prep checklists, notifications, ChatOps, and health.'),
  ('realtime.analytics', TRUE, 'Real-time updates for analytics overview, live event telemetry, referral codes, and attribution.'),
  ('realtime.audit_logs', TRUE, 'Real-time updates for Admin audit logs and centralized system settings.')
ON CONFLICT (key) DO NOTHING;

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
      'slide.public_access_updated',
      'participation_restriction.lifted',
      'policy.email_ownership_updated',
      'policy.realtime_feature_flags_updated',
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
      'volunteer_assignment.completed',
      'community_resource.created',
      'community_resource.updated',
      'community_resource.archived',
      'community_resource.report_resolved'
    )
  ) NOT VALID,
  ADD CONSTRAINT ck_admin_audit_logs_action_target_pair CHECK (
    (action IN ('user.role_changed', 'user.suspended', 'user.reactivated', 'user.verified_by_admin') AND target_type = 'user')
    OR (action IN ('event.published', 'event.cancelled', 'event.draft_deleted', 'event.deleted', 'event.finalized', 'event.staff_assigned', 'event.staff_revoked', 'event.rsvp_reconfirmation_policy_updated', 'event.prep_template_applied', 'event.prep_task_created', 'event.prep_task_updated', 'event.prep_task_deleted', 'event.prep_tasks_reordered', 'event.sponsors_updated', 'lab_checklist.updated', 'participation_restriction.lifted', 'qa.moderated', 'venue_map.updated', 'check_in.recorded', 'kiosk.config_updated', 'kiosk.session_locked', 'kiosk.session_unlocked', 'badge.roster_exported') AND target_type = 'event')
    OR (action IN ('waitlist.promoted', 'attendee.manually_added', 'attendee.rejected', 'attendee.revoked', 'attendee.rsvp_auto_released') AND target_type = 'registration')
    OR (action IN ('speaker.rejected', 'speaker.revoked', 'slide.public_access_updated') AND target_type = 'speaker_submission')
    OR (action IN ('policy.email_ownership_updated', 'policy.realtime_feature_flags_updated') AND target_type = 'policy')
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
    OR (action IN ('community_resource.created', 'community_resource.updated', 'community_resource.archived', 'community_resource.report_resolved') AND target_type = 'community_resource')
  ) NOT VALID;

ALTER TABLE admin_audit_logs VALIDATE CONSTRAINT ck_admin_audit_logs_action;
ALTER TABLE admin_audit_logs VALIDATE CONSTRAINT ck_admin_audit_logs_action_target_pair;
";

const DOWN_SQL: &str = r"
SET LOCAL lock_timeout = '5s';

DROP TABLE IF EXISTS system_feature_flags;

DELETE FROM admin_audit_logs WHERE action = 'policy.realtime_feature_flags_updated';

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
      'slide.public_access_updated',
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
      'volunteer_assignment.completed',
      'community_resource.created',
      'community_resource.updated',
      'community_resource.archived',
      'community_resource.report_resolved'
    )
  ) NOT VALID,
  ADD CONSTRAINT ck_admin_audit_logs_action_target_pair CHECK (
    (action IN ('user.role_changed', 'user.suspended', 'user.reactivated', 'user.verified_by_admin') AND target_type = 'user')
    OR (action IN ('event.published', 'event.cancelled', 'event.draft_deleted', 'event.deleted', 'event.finalized', 'event.staff_assigned', 'event.staff_revoked', 'event.rsvp_reconfirmation_policy_updated', 'event.prep_template_applied', 'event.prep_task_created', 'event.prep_task_updated', 'event.prep_task_deleted', 'event.prep_tasks_reordered', 'event.sponsors_updated', 'lab_checklist.updated', 'participation_restriction.lifted', 'qa.moderated', 'venue_map.updated', 'check_in.recorded', 'kiosk.config_updated', 'kiosk.session_locked', 'kiosk.session_unlocked', 'badge.roster_exported') AND target_type = 'event')
    OR (action IN ('waitlist.promoted', 'attendee.manually_added', 'attendee.rejected', 'attendee.revoked', 'attendee.rsvp_auto_released') AND target_type = 'registration')
    OR (action IN ('speaker.rejected', 'speaker.revoked', 'slide.public_access_updated') AND target_type = 'speaker_submission')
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
    OR (action IN ('community_resource.created', 'community_resource.updated', 'community_resource.archived', 'community_resource.report_resolved') AND target_type = 'community_resource')
  ) NOT VALID;

ALTER TABLE admin_audit_logs VALIDATE CONSTRAINT ck_admin_audit_logs_action;
ALTER TABLE admin_audit_logs VALIDATE CONSTRAINT ck_admin_audit_logs_action_target_pair;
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
