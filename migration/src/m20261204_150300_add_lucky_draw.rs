//! Lucky Draw / Swag Picker schema (`P1-F03`), audit constraints, and hard-delete cleanup.
//!
//! 1. Creates `event_lucky_draw_prizes` and `event_lucky_draw_winners` with duplicate-prevention
//!    unique constraints (`uq_lucky_draw_winners_prize_user`,
//!    `uq_lucky_draw_winners_request_slot`) and state-invariant CHECK constraints.
//! 2. Widens `admin_audit_logs` CHECK constraints to accept `target_type = 'lucky_draw'` and
//!    the 6 `lucky_draw.*` actions.
//! 3. Updates `public.f_hard_delete_event(bigint)` to delete `event_lucky_draw_winners` BEFORE
//!    `event_check_ins` and delete `event_lucky_draw_prizes` BEFORE `events`.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

const UP_SQL: &str = r"
SET LOCAL lock_timeout = '5s';

CREATE TABLE event_lucky_draw_prizes (
  id BIGSERIAL PRIMARY KEY,
  pid UUID NOT NULL DEFAULT gen_random_uuid(),
  event_id BIGINT NOT NULL REFERENCES events(id) ON DELETE RESTRICT,
  title VARCHAR(120) NOT NULL,
  description VARCHAR(300),
  quantity INTEGER NOT NULL DEFAULT 1,
  display_order INTEGER NOT NULL DEFAULT 0,
  exclude_staff BOOLEAN NOT NULL DEFAULT TRUE,
  exclude_speakers BOOLEAN NOT NULL DEFAULT FALSE,
  exclude_prior_event_winners BOOLEAN NOT NULL DEFAULT TRUE,
  archived_at TIMESTAMPTZ,
  created_by BIGINT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  CONSTRAINT uq_lucky_draw_prizes_pid UNIQUE (pid),
  CONSTRAINT ck_lucky_draw_prizes_title CHECK (char_length(trim(title)) BETWEEN 1 AND 120),
  CONSTRAINT ck_lucky_draw_prizes_description CHECK (
    description IS NULL OR char_length(description) <= 300
  ),
  CONSTRAINT ck_lucky_draw_prizes_quantity CHECK (quantity BETWEEN 1 AND 100),
  CONSTRAINT ck_lucky_draw_prizes_display_order CHECK (display_order BETWEEN 0 AND 10000)
);

CREATE INDEX ix_lucky_draw_prizes_event_order
  ON event_lucky_draw_prizes (event_id, display_order ASC, id ASC)
  WHERE archived_at IS NULL;

CREATE TABLE event_lucky_draw_winners (
  id BIGSERIAL PRIMARY KEY,
  pid UUID NOT NULL DEFAULT gen_random_uuid(),
  event_id BIGINT NOT NULL REFERENCES events(id) ON DELETE RESTRICT,
  prize_id BIGINT NOT NULL REFERENCES event_lucky_draw_prizes(id) ON DELETE RESTRICT,
  user_id BIGINT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  check_in_id BIGINT NOT NULL REFERENCES event_check_ins(id) ON DELETE RESTRICT,
  round_number INTEGER NOT NULL,
  slot_index INTEGER NOT NULL DEFAULT 0,
  draw_request_id UUID NOT NULL,
  eligible_pool_size INTEGER NOT NULL,
  status VARCHAR(24) NOT NULL DEFAULT 'won',
  drawn_by BIGINT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  drawn_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  claimed_at TIMESTAMPTZ,
  claimed_by BIGINT REFERENCES users(id) ON DELETE RESTRICT,
  forfeited_at TIMESTAMPTZ,
  forfeited_by BIGINT REFERENCES users(id) ON DELETE RESTRICT,
  forfeit_reason VARCHAR(200),
  created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  CONSTRAINT uq_lucky_draw_winners_pid UNIQUE (pid),
  CONSTRAINT uq_lucky_draw_winners_prize_user UNIQUE (prize_id, user_id),
  CONSTRAINT uq_lucky_draw_winners_request_slot UNIQUE (event_id, draw_request_id, slot_index),
  CONSTRAINT ck_lucky_draw_winners_round_number CHECK (round_number >= 1),
  CONSTRAINT ck_lucky_draw_winners_slot_index CHECK (slot_index >= 0),
  CONSTRAINT ck_lucky_draw_winners_pool_size CHECK (eligible_pool_size >= 1),
  CONSTRAINT ck_lucky_draw_winners_status CHECK (status IN ('won', 'claimed', 'forfeited_absent')),
  CONSTRAINT ck_lucky_draw_winners_claimed_pair CHECK (
    (status = 'claimed' AND claimed_at IS NOT NULL AND claimed_by IS NOT NULL)
    OR (status <> 'claimed' AND claimed_at IS NULL AND claimed_by IS NULL)
  ),
  CONSTRAINT ck_lucky_draw_winners_forfeited_pair CHECK (
    (status = 'forfeited_absent' AND forfeited_at IS NOT NULL AND forfeited_by IS NOT NULL)
    OR (
      status <> 'forfeited_absent'
      AND forfeited_at IS NULL
      AND forfeited_by IS NULL
      AND forfeit_reason IS NULL
    )
  ),
  CONSTRAINT ck_lucky_draw_winners_forfeit_reason CHECK (
    forfeit_reason IS NULL OR char_length(trim(forfeit_reason)) BETWEEN 1 AND 200
  )
);

CREATE INDEX ix_lucky_draw_winners_event_status
  ON event_lucky_draw_winners (event_id, status, drawn_at DESC);

CREATE INDEX ix_lucky_draw_winners_prize_round
  ON event_lucky_draw_winners (prize_id, round_number ASC, slot_index ASC);

CREATE INDEX ix_lucky_draw_winners_user
  ON event_lucky_draw_winners (user_id, drawn_at DESC);

CREATE INDEX ix_lucky_draw_winners_check_in
  ON event_lucky_draw_winners (check_in_id);

-- Widen admin_audit_logs CHECK constraints for Lucky Draw target_type and actions.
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
      'lucky_draw'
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

ALTER TABLE admin_audit_logs VALIDATE CONSTRAINT ck_admin_audit_logs_target_type;
ALTER TABLE admin_audit_logs VALIDATE CONSTRAINT ck_admin_audit_logs_action;
ALTER TABLE admin_audit_logs VALIDATE CONSTRAINT ck_admin_audit_logs_action_target_pair;

-- Update public.f_hard_delete_event(bigint) to delete lucky draw winners before check-ins
-- and lucky draw prizes before events.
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

  DELETE FROM public.events
   WHERE id = p_event_id;
END;
$$;

DROP TABLE IF EXISTS event_lucky_draw_winners;
DROP TABLE IF EXISTS event_lucky_draw_prizes;

-- Preserve any historical audit rows while restoring previous CHECK definitions.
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
      'event_photo'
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
      'event_photo.takedown_resolved'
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
  ) NOT VALID;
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
