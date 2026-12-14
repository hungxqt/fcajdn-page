//! Phase 4 Wave 1 Feature P4-F04: Volunteer Management (`m20261206_060100_add_volunteer_management`).
//!
//! 1. Dedicated `event_volunteer_roles` and `event_volunteer_assignments` tables, decoupled from
//!    `event_participations` attendee/speaker exclusivity so attendees and speakers can volunteer
//!    concurrently on the same event.
//! 2. Composite `(role_id, event_id)` FK, partial unique index `uq_event_volunteer_active_per_user`
//!    (`pending`, `approved`, `completed`), and `ck_event_volunteer_assignments_reviewer_not_self`.
//! 3. Widens `badges.ck_badges_criteria` (`'volunteer_events'`) and seeds `'first-volunteer'` &
//!    `'community-helper'`.
//! 4. Cumulatively widens `notification_preferences`, `outbox_events`, `email_notifications`, and
//!    `admin_audit_logs` CHECK constraints carrying forward all Phase 1 + 2 + 3 variants.
//! 5. Cumulatively updates `public.f_hard_delete_event(bigint)` carrying forward all Phase 1 + 2 + 3
//!    cleanup from `m20261205_070400_add_chatops_webhooks` plus volunteer tables and outbox rows.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

const UP_SQL: &str = r"
SET LOCAL lock_timeout = '5s';

-- 1. Volunteer role definitions per event.
CREATE TABLE event_volunteer_roles (
  id              BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  pid             UUID NOT NULL DEFAULT gen_random_uuid(),
  event_id        BIGINT NOT NULL REFERENCES events(id),
  title           TEXT NOT NULL,
  description     TEXT NOT NULL DEFAULT '',
  capacity        INTEGER NOT NULL,
  approved_count  INTEGER NOT NULL DEFAULT 0,
  status          TEXT NOT NULL DEFAULT 'open',
  display_order   INTEGER NOT NULL DEFAULT 0,
  created_by      BIGINT NOT NULL REFERENCES users(id),
  created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
  CONSTRAINT uq_event_volunteer_roles_pid UNIQUE (pid),
  CONSTRAINT uq_event_volunteer_roles_id_event UNIQUE (id, event_id),
  CONSTRAINT ck_event_volunteer_roles_title CHECK (
    char_length(btrim(title)) BETWEEN 1 AND 120
    AND position(chr(10) in title) = 0
    AND position(chr(13) in title) = 0
  ),
  CONSTRAINT ck_event_volunteer_roles_description CHECK (
    char_length(description) <= 2000
  ),
  CONSTRAINT ck_event_volunteer_roles_capacity CHECK (
    capacity BETWEEN 1 AND 500
  ),
  CONSTRAINT ck_event_volunteer_roles_approved_bounds CHECK (
    approved_count >= 0 AND approved_count <= capacity
  ),
  CONSTRAINT ck_event_volunteer_roles_status CHECK (
    status IN ('open', 'closed', 'archived')
  ),
  CONSTRAINT ck_event_volunteer_roles_display_order CHECK (
    display_order >= 0
  )
);

CREATE INDEX idx_event_volunteer_roles_event_order
  ON event_volunteer_roles (event_id, display_order, id);

-- 2. Volunteer applications & assignments, orthogonal to `event_participations`.
CREATE TABLE event_volunteer_assignments (
  id                BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  pid               UUID NOT NULL DEFAULT gen_random_uuid(),
  event_id          BIGINT NOT NULL REFERENCES events(id),
  role_id           BIGINT NOT NULL,
  user_id           BIGINT NOT NULL REFERENCES users(id),
  status            TEXT NOT NULL DEFAULT 'pending',
  motivation        TEXT NOT NULL DEFAULT '',
  briefing_note     TEXT,
  reviewed_by       BIGINT REFERENCES users(id),
  reviewed_at       TIMESTAMPTZ,
  confirmed_by      BIGINT REFERENCES users(id),
  confirmed_at      TIMESTAMPTZ,
  withdrawn_at      TIMESTAMPTZ,
  created_at        TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_at        TIMESTAMPTZ NOT NULL DEFAULT now(),
  CONSTRAINT uq_event_volunteer_assignments_pid UNIQUE (pid),
  CONSTRAINT fk_event_volunteer_assignments_role_event
    FOREIGN KEY (role_id, event_id) REFERENCES event_volunteer_roles(id, event_id),
  CONSTRAINT ck_event_volunteer_assignments_status CHECK (
    status IN ('pending', 'approved', 'declined', 'withdrawn', 'completed', 'no_show')
  ),
  CONSTRAINT ck_event_volunteer_assignments_motivation CHECK (
    char_length(motivation) <= 2000
  ),
  CONSTRAINT ck_event_volunteer_assignments_briefing_note CHECK (
    briefing_note IS NULL OR char_length(briefing_note) <= 2000
  ),
  CONSTRAINT ck_event_volunteer_assignments_reviewer_not_self CHECK (
    reviewed_by IS NULL OR reviewed_by <> user_id
  )
);

CREATE UNIQUE INDEX uq_event_volunteer_active_per_user
  ON event_volunteer_assignments (event_id, user_id)
  WHERE status IN ('pending', 'approved', 'completed');

CREATE INDEX idx_event_volunteer_assignments_event_status_created
  ON event_volunteer_assignments (event_id, status, created_at DESC, id DESC);

CREATE INDEX idx_event_volunteer_assignments_user_created
  ON event_volunteer_assignments (user_id, created_at DESC, id DESC);

CREATE INDEX idx_event_volunteer_assignments_role
  ON event_volunteer_assignments (role_id, status, id);

-- 3. Volunteer achievement badges (`first-volunteer`, `community-helper`).
ALTER TABLE badges
  DROP CONSTRAINT ck_badges_criteria,
  ADD CONSTRAINT ck_badges_criteria CHECK (
    criteria_kind IN (
      'first_check_in',
      'regular_attendee',
      'first_talk',
      'co_speaker_collab',
      'qa_contributor',
      'topic_creator',
      'volunteer_events'
    )
  ) NOT VALID;

ALTER TABLE badges VALIDATE CONSTRAINT ck_badges_criteria;

INSERT INTO badges (pid, slug, name, description, icon_key, criteria_kind, threshold)
VALUES
  (
    gen_random_uuid(),
    'first-volunteer',
    'First Volunteer',
    'Completed your first volunteer shift at an FCAJ community event.',
    'hand-helping',
    'volunteer_events',
    1
  ),
  (
    gen_random_uuid(),
    'community-helper',
    'Community Helper',
    'Completed volunteer shifts across 3 or more FCAJ community events.',
    'heart-handshake',
    'volunteer_events',
    3
  )
ON CONFLICT (slug) DO NOTHING;

-- 4. Cumulative notification_preferences CHECK (carry forward all Phase 1-3 types + volunteer_updates).
ALTER TABLE notification_preferences
  DROP CONSTRAINT ck_notification_preferences_type,
  ADD CONSTRAINT ck_notification_preferences_type CHECK (
    notification_type IN ('event_published', 'post_event_followup', 'volunteer_updates')
  ) NOT VALID;

ALTER TABLE notification_preferences VALIDATE CONSTRAINT ck_notification_preferences_type;

-- 5. Cumulative outbox_events CHECKs (carry forward 21 types / 9 fanout bounds from 150400).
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

-- 6. Cumulative email_notifications CHECK (carry forward 22 types from 150400 + volunteer types).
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

-- 7. Cumulative admin_audit_logs CHECKs (carry forward 15 targets / 75 actions from 070400).
ALTER TABLE admin_audit_logs
  DROP CONSTRAINT ck_admin_audit_logs_action,
  DROP CONSTRAINT ck_admin_audit_logs_target_type,
  DROP CONSTRAINT ck_admin_audit_logs_action_target_pair;

ALTER TABLE admin_audit_logs
  ADD CONSTRAINT ck_admin_audit_logs_target_type CHECK (
    target_type IN (
      'user',
      'event',
      'registration',
      'speaker_submission',
      'policy',
      'event_series',
      'topic_request',
      'event_photo',
      'lucky_draw',
      'event_poll',
      'lab_checklist_template',
      'referral_code',
      'prep_template',
      'sponsor',
      'chatops_endpoint',
      'volunteer_role',
      'volunteer_assignment'
    )
  ) NOT VALID,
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

ALTER TABLE admin_audit_logs VALIDATE CONSTRAINT ck_admin_audit_logs_target_type;
ALTER TABLE admin_audit_logs VALIDATE CONSTRAINT ck_admin_audit_logs_action;
ALTER TABLE admin_audit_logs VALIDATE CONSTRAINT ck_admin_audit_logs_action_target_pair;

-- 8. Cumulative public.f_hard_delete_event(bigint) carrying forward all Phase 1-3 cleanup
--    plus deleting event_volunteer_assignments, event_volunteer_roles, and volunteer_assignment outbox rows.
CREATE OR REPLACE FUNCTION public.f_hard_delete_event(p_event_id bigint)
RETURNS TABLE(file_pid uuid, object_key text)
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, pg_temp
AS $$
DECLARE
  v_participation_ids         bigint[];
  v_application_ids           bigint[];
  v_submission_ids            bigint[];
  v_announcement_ids          bigint[];
  v_question_ids              bigint[];
  v_qa_question_ids           bigint[];
  v_co_speaker_ids            bigint[];
  v_poll_ids                  bigint[];
  v_volunteer_assignment_ids  bigint[];
BEGIN
  PERFORM 1 FROM public.events WHERE id = p_event_id FOR UPDATE;
  IF NOT FOUND THEN
    RETURN;
  END IF;

  v_participation_ids := ARRAY(
    SELECT ep.id
      FROM public.event_participations ep
     WHERE ep.event_id = p_event_id
     ORDER BY ep.id
     FOR UPDATE
  );

  PERFORM 1
    FROM public.event_participation_restrictions epr
   WHERE epr.event_id = p_event_id
   ORDER BY epr.id
   FOR UPDATE;

  v_application_ids := ARRAY(
    SELECT aa.id
      FROM public.attendee_applications aa
     WHERE aa.participation_id = ANY(v_participation_ids)
     ORDER BY aa.id
     FOR UPDATE
  );

  v_submission_ids := ARRAY(
    SELECT ss.id
      FROM public.speaker_submissions ss
     WHERE ss.participation_id = ANY(v_participation_ids)
     ORDER BY ss.id
     FOR UPDATE
  );

  v_co_speaker_ids := ARRAY(
    SELECT cs.id
      FROM public.speaker_submission_co_speakers cs
     WHERE cs.event_id = p_event_id
        OR cs.submission_id = ANY(v_submission_ids)
     ORDER BY cs.id
     FOR UPDATE
  );

  v_announcement_ids := ARRAY(
    SELECT a.id
      FROM public.event_announcements a
     WHERE a.event_id = p_event_id
     ORDER BY a.id
     FOR UPDATE
  );

  v_question_ids := ARRAY(
    SELECT q.id
      FROM public.event_intake_questions q
     WHERE q.event_id = p_event_id
     ORDER BY q.id
     FOR UPDATE
  );

  v_qa_question_ids := ARRAY(
    SELECT eq.id
      FROM public.event_questions eq
     WHERE eq.event_id = p_event_id
        OR eq.submission_id = ANY(v_submission_ids)
     ORDER BY eq.id
     FOR UPDATE
  );

  PERFORM 1
    FROM public.event_staff_assignments esa
   WHERE esa.event_id = p_event_id
   ORDER BY esa.id
   FOR UPDATE;

  PERFORM 1
    FROM public.event_photo_albums epa
   WHERE epa.event_id = p_event_id
   FOR UPDATE;

  PERFORM 1
    FROM public.event_photos eph
   WHERE eph.event_id = p_event_id
   ORDER BY eph.id
   FOR UPDATE;

  PERFORM 1
    FROM public.event_photo_takedown_requests eptr
   WHERE eptr.event_id = p_event_id
   ORDER BY eptr.id
   FOR UPDATE;

  PERFORM 1
    FROM public.event_directory_opt_ins edo
   WHERE edo.event_id = p_event_id
   ORDER BY edo.id
   FOR UPDATE;

  v_poll_ids := ARRAY(
    SELECT epoll.id
      FROM public.event_polls epoll
     WHERE epoll.event_id = p_event_id
        OR epoll.submission_id = ANY(v_submission_ids)
     ORDER BY epoll.id
     FOR UPDATE
  );

  PERFORM 1
    FROM public.event_lab_checklist_items elci
   WHERE elci.event_id = p_event_id
   ORDER BY elci.id
   FOR UPDATE;

  PERFORM 1
    FROM public.event_lab_checklist_progress elcp
   WHERE elcp.event_id = p_event_id
   ORDER BY elcp.item_id, elcp.user_id
   FOR UPDATE;

  PERFORM 1
    FROM public.event_attributions ea
   WHERE ea.event_id = p_event_id
      OR ea.participation_id = ANY(v_participation_ids)
   ORDER BY ea.id
   FOR UPDATE;

  PERFORM 1
    FROM public.referral_codes rc
   WHERE rc.event_id = p_event_id
   ORDER BY rc.id
   FOR UPDATE;

  PERFORM 1
    FROM public.event_prep_tasks ept
   WHERE ept.event_id = p_event_id
   ORDER BY ept.id
   FOR UPDATE;

  PERFORM 1
    FROM public.event_sponsors es
   WHERE es.event_id = p_event_id
   ORDER BY es.id
   FOR UPDATE;

  PERFORM 1
    FROM public.event_kiosk_configs ekc
   WHERE ekc.event_id = p_event_id
   ORDER BY ekc.id
   FOR UPDATE;

  PERFORM 1
    FROM public.user_sessions us
   WHERE us.kiosk_locked_event_id = p_event_id
   ORDER BY us.id
   FOR UPDATE;

  PERFORM 1
    FROM public.chatops_endpoints ce
   WHERE ce.event_id = p_event_id
   ORDER BY ce.id
   FOR UPDATE;

  PERFORM 1
    FROM public.chatops_deliveries cd
   WHERE cd.event_id = p_event_id
   ORDER BY cd.id
   FOR UPDATE;

  PERFORM 1
    FROM public.event_volunteer_roles evr
   WHERE evr.event_id = p_event_id
   ORDER BY evr.id
   FOR UPDATE;

  v_volunteer_assignment_ids := ARRAY(
    SELECT eva.id
      FROM public.event_volunteer_assignments eva
     WHERE eva.event_id = p_event_id
     ORDER BY eva.id
     FOR UPDATE
  );

  RETURN QUERY
  SELECT f.pid, f.object_key::text
    FROM public.speaker_submission_files f
   WHERE f.submission_id = ANY(v_submission_ids)
     AND f.object_deleted_at IS NULL
   ORDER BY f.id;

  DELETE FROM public.event_photo_takedown_requests
   WHERE event_id = p_event_id
      OR photo_id IN (
        SELECT eph.id
          FROM public.event_photos eph
         WHERE eph.event_id = p_event_id
      );

  UPDATE public.event_photo_albums
     SET cover_photo_id = NULL,
         updated_at = now()
   WHERE event_id = p_event_id;

  DELETE FROM public.event_photos
   WHERE event_id = p_event_id;

  DELETE FROM public.event_photo_albums
   WHERE event_id = p_event_id;

  DELETE FROM public.event_question_upvotes
   WHERE question_id = ANY(v_qa_question_ids);

  DELETE FROM public.event_questions
   WHERE id = ANY(v_qa_question_ids);

  DELETE FROM public.event_poll_vote_selections
   WHERE poll_id = ANY(v_poll_ids);

  DELETE FROM public.event_poll_vote_submissions
   WHERE event_id = p_event_id
      OR poll_id = ANY(v_poll_ids);

  DELETE FROM public.event_poll_options
   WHERE poll_id = ANY(v_poll_ids);

  DELETE FROM public.event_polls
   WHERE id = ANY(v_poll_ids);

  DELETE FROM public.event_reactions
   WHERE event_id = p_event_id;

  DELETE FROM public.event_presence
   WHERE event_id = p_event_id;

  DELETE FROM public.event_venue_maps
   WHERE event_id = p_event_id;

  DELETE FROM public.user_event_recaps
   WHERE event_id = p_event_id;

  UPDATE public.user_badges
     SET event_id = NULL
   WHERE event_id = p_event_id;

  UPDATE public.community_topic_requests
     SET target_event_id = NULL,
         updated_at = now()
   WHERE target_event_id = p_event_id;

  DELETE FROM public.speaker_submission_co_speakers
   WHERE id = ANY(v_co_speaker_ids);

  DELETE FROM public.event_certificates
   WHERE event_id = p_event_id
      OR participation_id = ANY(v_participation_ids);

  DELETE FROM public.speaker_session_feedbacks
   WHERE event_id = p_event_id
      OR submission_id = ANY(v_submission_ids)
      OR attendee_participation_id = ANY(v_participation_ids);

  DELETE FROM public.event_feedbacks
   WHERE event_id = p_event_id
      OR participation_id = ANY(v_participation_ids);

  DELETE FROM public.event_lucky_draw_winners
   WHERE event_id = p_event_id;

  DELETE FROM public.event_lucky_draw_prizes
   WHERE event_id = p_event_id;

  DELETE FROM public.event_attributions
   WHERE event_id = p_event_id
      OR participation_id = ANY(v_participation_ids);

  DELETE FROM public.referral_codes
   WHERE event_id = p_event_id;

  UPDATE public.chatops_deliveries
     SET event_id = NULL,
         updated_at = now()
   WHERE event_id = p_event_id;

  DELETE FROM public.chatops_endpoints
   WHERE event_id = p_event_id;

  DELETE FROM public.event_check_ins
   WHERE event_id = p_event_id
      OR ticket_id IN (
        SELECT t.id
          FROM public.event_tickets t
         WHERE t.participation_id = ANY(v_participation_ids)
      );

  DELETE FROM public.event_tickets
   WHERE participation_id = ANY(v_participation_ids);

  DELETE FROM public.speaker_submission_files
   WHERE submission_id = ANY(v_submission_ids);

  DELETE FROM public.attendee_application_answers
   WHERE application_id = ANY(v_application_ids)
      OR question_id = ANY(v_question_ids);

  DELETE FROM public.attendee_applications
   WHERE id = ANY(v_application_ids);

  DELETE FROM public.speaker_submissions
   WHERE id = ANY(v_submission_ids);

  DELETE FROM public.email_notifications
   WHERE event_id = p_event_id;

  DELETE FROM public.event_announcements
   WHERE id = ANY(v_announcement_ids);

  DELETE FROM public.outbox_events
   WHERE (aggregate_type = 'event' AND aggregate_id = p_event_id)
      OR (aggregate_type = 'event_announcement' AND aggregate_id = ANY(v_announcement_ids))
      OR (aggregate_type = 'attendee_application' AND aggregate_id = ANY(v_application_ids))
      OR (aggregate_type = 'speaker_submission' AND aggregate_id = ANY(v_submission_ids))
      OR (aggregate_type = 'co_speaker' AND aggregate_id = ANY(v_co_speaker_ids))
      OR (aggregate_type = 'volunteer_assignment' AND aggregate_id = ANY(v_volunteer_assignment_ids));

  DELETE FROM public.event_volunteer_assignments
   WHERE id = ANY(v_volunteer_assignment_ids);

  DELETE FROM public.event_volunteer_roles
   WHERE event_id = p_event_id;

  DELETE FROM public.event_participation_restrictions
   WHERE event_id = p_event_id;

  DELETE FROM public.event_directory_opt_ins
   WHERE event_id = p_event_id;

  DELETE FROM public.event_participations
   WHERE id = ANY(v_participation_ids);

  UPDATE public.event_staff_assignments
     SET status = 'revoked',
         revoked_at = COALESCE(revoked_at, now()),
         revoked_by = COALESCE(revoked_by, granted_by),
         event_id = NULL,
         updated_at = now()
   WHERE event_id = p_event_id;

  UPDATE public.event_intake_questions
     SET status = 'archived',
         event_id = NULL,
         updated_at = now()
   WHERE id = ANY(v_question_ids);

  DELETE FROM public.event_lab_checklist_progress
   WHERE event_id = p_event_id
      OR item_id IN (
        SELECT elci.id
          FROM public.event_lab_checklist_items elci
         WHERE elci.event_id = p_event_id
      );

  DELETE FROM public.event_lab_checklist_items
   WHERE event_id = p_event_id;

  DELETE FROM public.event_prep_tasks
   WHERE event_id = p_event_id;

  DELETE FROM public.event_sponsors
   WHERE event_id = p_event_id;

  UPDATE public.user_sessions
     SET kiosk_locked_event_id = NULL,
         kiosk_locked_at = NULL,
         kiosk_unlock_failed_attempts = 0,
         kiosk_unlock_locked_until = NULL
   WHERE kiosk_locked_event_id = p_event_id;

  DELETE FROM public.event_kiosk_configs
   WHERE event_id = p_event_id;

  DELETE FROM public.events
   WHERE id = p_event_id;
END;
$$;
";

const DOWN_SQL: &str = r"
SET LOCAL lock_timeout = '5s';

CREATE OR REPLACE FUNCTION public.f_hard_delete_event(p_event_id bigint)
RETURNS TABLE(file_pid uuid, object_key text)
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, pg_temp
AS $$
DECLARE
  v_participation_ids bigint[];
  v_application_ids   bigint[];
  v_submission_ids    bigint[];
  v_announcement_ids  bigint[];
  v_question_ids      bigint[];
  v_qa_question_ids   bigint[];
  v_co_speaker_ids    bigint[];
  v_poll_ids          bigint[];
BEGIN
  PERFORM 1 FROM public.events WHERE id = p_event_id FOR UPDATE;
  IF NOT FOUND THEN
    RETURN;
  END IF;

  v_participation_ids := ARRAY(
    SELECT ep.id
      FROM public.event_participations ep
     WHERE ep.event_id = p_event_id
     ORDER BY ep.id
     FOR UPDATE
  );

  PERFORM 1
    FROM public.event_participation_restrictions epr
   WHERE epr.event_id = p_event_id
   ORDER BY epr.id
   FOR UPDATE;

  v_application_ids := ARRAY(
    SELECT aa.id
      FROM public.attendee_applications aa
     WHERE aa.participation_id = ANY(v_participation_ids)
     ORDER BY aa.id
     FOR UPDATE
  );

  v_submission_ids := ARRAY(
    SELECT ss.id
      FROM public.speaker_submissions ss
     WHERE ss.participation_id = ANY(v_participation_ids)
     ORDER BY ss.id
     FOR UPDATE
  );

  v_co_speaker_ids := ARRAY(
    SELECT cs.id
      FROM public.speaker_submission_co_speakers cs
     WHERE cs.event_id = p_event_id
        OR cs.submission_id = ANY(v_submission_ids)
     ORDER BY cs.id
     FOR UPDATE
  );

  v_announcement_ids := ARRAY(
    SELECT a.id
      FROM public.event_announcements a
     WHERE a.event_id = p_event_id
     ORDER BY a.id
     FOR UPDATE
  );

  v_question_ids := ARRAY(
    SELECT q.id
      FROM public.event_intake_questions q
     WHERE q.event_id = p_event_id
     ORDER BY q.id
     FOR UPDATE
  );

  v_qa_question_ids := ARRAY(
    SELECT eq.id
      FROM public.event_questions eq
     WHERE eq.event_id = p_event_id
        OR eq.submission_id = ANY(v_submission_ids)
     ORDER BY eq.id
     FOR UPDATE
  );

  PERFORM 1
    FROM public.event_staff_assignments esa
   WHERE esa.event_id = p_event_id
   ORDER BY esa.id
   FOR UPDATE;

  PERFORM 1
    FROM public.event_photo_albums epa
   WHERE epa.event_id = p_event_id
   FOR UPDATE;

  PERFORM 1
    FROM public.event_photos eph
   WHERE eph.event_id = p_event_id
   ORDER BY eph.id
   FOR UPDATE;

  PERFORM 1
    FROM public.event_photo_takedown_requests eptr
   WHERE eptr.event_id = p_event_id
   ORDER BY eptr.id
   FOR UPDATE;

  PERFORM 1
    FROM public.event_directory_opt_ins edo
   WHERE edo.event_id = p_event_id
   ORDER BY edo.id
   FOR UPDATE;

  v_poll_ids := ARRAY(
    SELECT epoll.id
      FROM public.event_polls epoll
     WHERE epoll.event_id = p_event_id
        OR epoll.submission_id = ANY(v_submission_ids)
     ORDER BY epoll.id
     FOR UPDATE
  );

  PERFORM 1
    FROM public.event_lab_checklist_items elci
   WHERE elci.event_id = p_event_id
   ORDER BY elci.id
   FOR UPDATE;

  PERFORM 1
    FROM public.event_lab_checklist_progress elcp
   WHERE elcp.event_id = p_event_id
   ORDER BY elcp.item_id, elcp.user_id
   FOR UPDATE;

  PERFORM 1
    FROM public.event_attributions ea
   WHERE ea.event_id = p_event_id
      OR ea.participation_id = ANY(v_participation_ids)
   ORDER BY ea.id
   FOR UPDATE;

  PERFORM 1
    FROM public.referral_codes rc
   WHERE rc.event_id = p_event_id
   ORDER BY rc.id
   FOR UPDATE;

  PERFORM 1
    FROM public.event_prep_tasks ept
   WHERE ept.event_id = p_event_id
   ORDER BY ept.id
   FOR UPDATE;

  PERFORM 1
    FROM public.event_sponsors es
   WHERE es.event_id = p_event_id
   ORDER BY es.id
   FOR UPDATE;

  PERFORM 1
    FROM public.event_kiosk_configs ekc
   WHERE ekc.event_id = p_event_id
   ORDER BY ekc.id
   FOR UPDATE;

  PERFORM 1
    FROM public.user_sessions us
   WHERE us.kiosk_locked_event_id = p_event_id
   ORDER BY us.id
   FOR UPDATE;

  PERFORM 1
    FROM public.chatops_endpoints ce
   WHERE ce.event_id = p_event_id
   ORDER BY ce.id
   FOR UPDATE;

  PERFORM 1
    FROM public.chatops_deliveries cd
   WHERE cd.event_id = p_event_id
   ORDER BY cd.id
   FOR UPDATE;

  RETURN QUERY
  SELECT f.pid, f.object_key::text
    FROM public.speaker_submission_files f
   WHERE f.submission_id = ANY(v_submission_ids)
     AND f.object_deleted_at IS NULL
   ORDER BY f.id;

  DELETE FROM public.event_photo_takedown_requests
   WHERE event_id = p_event_id
      OR photo_id IN (
        SELECT eph.id
          FROM public.event_photos eph
         WHERE eph.event_id = p_event_id
      );

  UPDATE public.event_photo_albums
     SET cover_photo_id = NULL,
         updated_at = now()
   WHERE event_id = p_event_id;

  DELETE FROM public.event_photos
   WHERE event_id = p_event_id;

  DELETE FROM public.event_photo_albums
   WHERE event_id = p_event_id;

  DELETE FROM public.event_question_upvotes
   WHERE question_id = ANY(v_qa_question_ids);

  DELETE FROM public.event_questions
   WHERE id = ANY(v_qa_question_ids);

  DELETE FROM public.event_poll_vote_selections
   WHERE poll_id = ANY(v_poll_ids);

  DELETE FROM public.event_poll_vote_submissions
   WHERE event_id = p_event_id
      OR poll_id = ANY(v_poll_ids);

  DELETE FROM public.event_poll_options
   WHERE poll_id = ANY(v_poll_ids);

  DELETE FROM public.event_polls
   WHERE id = ANY(v_poll_ids);

  DELETE FROM public.event_reactions
   WHERE event_id = p_event_id;

  DELETE FROM public.event_presence
   WHERE event_id = p_event_id;

  DELETE FROM public.event_venue_maps
   WHERE event_id = p_event_id;

  DELETE FROM public.user_event_recaps
   WHERE event_id = p_event_id;

  UPDATE public.user_badges
     SET event_id = NULL
   WHERE event_id = p_event_id;

  UPDATE public.community_topic_requests
     SET target_event_id = NULL,
         updated_at = now()
   WHERE target_event_id = p_event_id;

  DELETE FROM public.speaker_submission_co_speakers
   WHERE id = ANY(v_co_speaker_ids);

  DELETE FROM public.event_certificates
   WHERE event_id = p_event_id
      OR participation_id = ANY(v_participation_ids);

  DELETE FROM public.speaker_session_feedbacks
   WHERE event_id = p_event_id
      OR submission_id = ANY(v_submission_ids)
      OR attendee_participation_id = ANY(v_participation_ids);

  DELETE FROM public.event_feedbacks
   WHERE event_id = p_event_id
      OR participation_id = ANY(v_participation_ids);

  DELETE FROM public.event_lucky_draw_winners
   WHERE event_id = p_event_id;

  DELETE FROM public.event_lucky_draw_prizes
   WHERE event_id = p_event_id;

  DELETE FROM public.event_attributions
   WHERE event_id = p_event_id
      OR participation_id = ANY(v_participation_ids);

  DELETE FROM public.referral_codes
   WHERE event_id = p_event_id;

  UPDATE public.chatops_deliveries
     SET event_id = NULL,
         updated_at = now()
   WHERE event_id = p_event_id;

  DELETE FROM public.chatops_endpoints
   WHERE event_id = p_event_id;

  DELETE FROM public.event_check_ins
   WHERE event_id = p_event_id
      OR ticket_id IN (
        SELECT t.id
          FROM public.event_tickets t
         WHERE t.participation_id = ANY(v_participation_ids)
      );

  DELETE FROM public.event_tickets
   WHERE participation_id = ANY(v_participation_ids);

  DELETE FROM public.speaker_submission_files
   WHERE submission_id = ANY(v_submission_ids);

  DELETE FROM public.attendee_application_answers
   WHERE application_id = ANY(v_application_ids)
      OR question_id = ANY(v_question_ids);

  DELETE FROM public.attendee_applications
   WHERE id = ANY(v_application_ids);

  DELETE FROM public.speaker_submissions
   WHERE id = ANY(v_submission_ids);

  DELETE FROM public.email_notifications
   WHERE event_id = p_event_id;

  DELETE FROM public.event_announcements
   WHERE id = ANY(v_announcement_ids);

  DELETE FROM public.outbox_events
   WHERE (aggregate_type = 'event' AND aggregate_id = p_event_id)
      OR (aggregate_type = 'event_announcement' AND aggregate_id = ANY(v_announcement_ids))
      OR (aggregate_type = 'attendee_application' AND aggregate_id = ANY(v_application_ids))
      OR (aggregate_type = 'speaker_submission' AND aggregate_id = ANY(v_submission_ids))
      OR (aggregate_type = 'co_speaker' AND aggregate_id = ANY(v_co_speaker_ids));

  DELETE FROM public.event_participation_restrictions
   WHERE event_id = p_event_id;

  DELETE FROM public.event_directory_opt_ins
   WHERE event_id = p_event_id;

  DELETE FROM public.event_participations
   WHERE id = ANY(v_participation_ids);

  UPDATE public.event_staff_assignments
     SET status = 'revoked',
         revoked_at = COALESCE(revoked_at, now()),
         revoked_by = COALESCE(revoked_by, granted_by),
         event_id = NULL,
         updated_at = now()
   WHERE event_id = p_event_id;

  UPDATE public.event_intake_questions
     SET status = 'archived',
         event_id = NULL,
         updated_at = now()
   WHERE id = ANY(v_question_ids);

  DELETE FROM public.event_lab_checklist_progress
   WHERE event_id = p_event_id
      OR item_id IN (
        SELECT elci.id
          FROM public.event_lab_checklist_items elci
         WHERE elci.event_id = p_event_id
      );

  DELETE FROM public.event_lab_checklist_items
   WHERE event_id = p_event_id;

  DELETE FROM public.event_prep_tasks
   WHERE event_id = p_event_id;

  DELETE FROM public.event_sponsors
   WHERE event_id = p_event_id;

  UPDATE public.user_sessions
     SET kiosk_locked_event_id = NULL,
         kiosk_locked_at = NULL,
         kiosk_unlock_failed_attempts = 0,
         kiosk_unlock_locked_until = NULL
   WHERE kiosk_locked_event_id = p_event_id;

  DELETE FROM public.event_kiosk_configs
   WHERE event_id = p_event_id;

  DELETE FROM public.events
   WHERE id = p_event_id;
END;
$$;

ALTER TABLE admin_audit_logs
  DROP CONSTRAINT IF EXISTS ck_admin_audit_logs_action_target_pair,
  DROP CONSTRAINT IF EXISTS ck_admin_audit_logs_target_type,
  DROP CONSTRAINT IF EXISTS ck_admin_audit_logs_action;

ALTER TABLE admin_audit_logs
  ADD CONSTRAINT ck_admin_audit_logs_target_type CHECK (
    target_type IN (
      'user',
      'event',
      'registration',
      'speaker_submission',
      'policy',
      'event_series',
      'topic_request',
      'event_photo',
      'lucky_draw',
      'event_poll',
      'lab_checklist_template',
      'referral_code',
      'prep_template',
      'sponsor',
      'chatops_endpoint'
    )
  ) NOT VALID,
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
      'chatops.test_sent'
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
  ) NOT VALID;

ALTER TABLE admin_audit_logs VALIDATE CONSTRAINT ck_admin_audit_logs_target_type;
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

ALTER TABLE outbox_events
  DROP CONSTRAINT IF EXISTS ck_outbox_events_fanout_bound,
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

ALTER TABLE outbox_events
  DROP CONSTRAINT IF EXISTS ck_outbox_events_type,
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

ALTER TABLE notification_preferences
  DROP CONSTRAINT IF EXISTS ck_notification_preferences_type,
  ADD CONSTRAINT ck_notification_preferences_type CHECK (
    notification_type IN ('event_published', 'post_event_followup')
  ) NOT VALID;

ALTER TABLE notification_preferences VALIDATE CONSTRAINT ck_notification_preferences_type;

DELETE FROM user_badges
 WHERE badge_id IN (
   SELECT id FROM badges WHERE slug IN ('first-volunteer', 'community-helper')
 );

DELETE FROM badges
 WHERE slug IN ('first-volunteer', 'community-helper');

ALTER TABLE badges
  DROP CONSTRAINT IF EXISTS ck_badges_criteria,
  ADD CONSTRAINT ck_badges_criteria CHECK (
    criteria_kind IN (
      'first_check_in',
      'regular_attendee',
      'first_talk',
      'co_speaker_collab',
      'qa_contributor',
      'topic_creator'
    )
  ) NOT VALID;

ALTER TABLE badges VALIDATE CONSTRAINT ck_badges_criteria;

DROP INDEX IF EXISTS idx_event_volunteer_assignments_role;
DROP INDEX IF EXISTS idx_event_volunteer_assignments_user_created;
DROP INDEX IF EXISTS idx_event_volunteer_assignments_event_status_created;
DROP INDEX IF EXISTS uq_event_volunteer_active_per_user;
DROP TABLE IF EXISTS event_volunteer_assignments;

DROP INDEX IF EXISTS idx_event_volunteer_roles_event_order;
DROP TABLE IF EXISTS event_volunteer_roles;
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
