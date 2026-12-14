//! Live Polls & Mini-Quizzes schema (`P2-F01`), audit constraints, and hard-delete cleanup.
//!
//! 1. Creates `event_polls`, `event_poll_options`, `event_poll_vote_submissions`, and
//!    `event_poll_vote_selections` with duplicate-vote DB uniqueness
//!    (`uq_event_poll_vote_submissions_poll_user`), composite cross-poll integrity FKs,
//!    and state-invariant CHECK constraints.
//! 2. Widens `admin_audit_logs` CHECK constraints to accept `target_type = 'event_poll'` and
//!    the 6 `poll.*` actions while preserving all Phase 1 actions and targets.
//! 3. Updates `public.f_hard_delete_event(bigint)` to lock and remove poll selections,
//!    vote submissions, options, and polls before `speaker_submissions` and `events`.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

const UP_SQL: &str = r"
SET LOCAL lock_timeout = '5s';

CREATE TABLE event_polls (
  id BIGSERIAL PRIMARY KEY,
  pid UUID NOT NULL DEFAULT gen_random_uuid(),
  event_id BIGINT NOT NULL REFERENCES events(id) ON DELETE RESTRICT,
  submission_id BIGINT REFERENCES speaker_submissions(id) ON DELETE SET NULL,
  created_by BIGINT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  question VARCHAR(300) NOT NULL,
  description VARCHAR(600),
  poll_kind VARCHAR(24) NOT NULL,
  allow_multiple BOOLEAN NOT NULL DEFAULT FALSE,
  max_selections SMALLINT NOT NULL DEFAULT 1,
  eligibility_mode VARCHAR(32) NOT NULL DEFAULT 'confirmed_participants',
  is_anonymous BOOLEAN NOT NULL DEFAULT TRUE,
  results_visibility VARCHAR(24) NOT NULL DEFAULT 'live',
  allow_vote_change BOOLEAN NOT NULL DEFAULT FALSE,
  explanation VARCHAR(500),
  status VARCHAR(16) NOT NULL DEFAULT 'draft',
  display_order SMALLINT NOT NULL DEFAULT 0,
  state_version BIGINT NOT NULL DEFAULT 1,
  opened_at TIMESTAMPTZ,
  closed_at TIMESTAMPTZ,
  answer_revealed_at TIMESTAMPTZ,
  created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  CONSTRAINT uq_event_polls_pid UNIQUE (pid),
  CONSTRAINT uq_event_polls_id_event UNIQUE (id, event_id),
  CONSTRAINT ck_event_polls_question CHECK (char_length(btrim(question)) BETWEEN 3 AND 300),
  CONSTRAINT ck_event_polls_description CHECK (
    description IS NULL OR char_length(btrim(description)) BETWEEN 1 AND 600
  ),
  CONSTRAINT ck_event_polls_kind CHECK (
    poll_kind IN ('single_choice', 'multi_choice', 'quiz')
  ),
  CONSTRAINT ck_event_polls_max_selections CHECK (max_selections BETWEEN 1 AND 10),
  CONSTRAINT ck_event_polls_selection_bounds CHECK (
    (allow_multiple = FALSE AND max_selections = 1)
    OR (allow_multiple = TRUE AND max_selections BETWEEN 2 AND 10)
  ),
  CONSTRAINT ck_event_polls_single_choice_flag CHECK (
    poll_kind <> 'single_choice' OR allow_multiple = FALSE
  ),
  CONSTRAINT ck_event_polls_multi_choice_flag CHECK (
    poll_kind <> 'multi_choice' OR allow_multiple = TRUE
  ),
  CONSTRAINT ck_event_polls_eligibility CHECK (
    eligibility_mode IN ('confirmed_participants', 'checked_in_only', 'authenticated')
  ),
  CONSTRAINT ck_event_polls_results_visibility CHECK (
    results_visibility IN ('live', 'after_vote', 'after_close')
  ),
  CONSTRAINT ck_event_polls_explanation CHECK (
    explanation IS NULL OR char_length(btrim(explanation)) BETWEEN 1 AND 500
  ),
  CONSTRAINT ck_event_polls_quiz_explanation CHECK (
    explanation IS NULL OR poll_kind = 'quiz'
  ),
  CONSTRAINT ck_event_polls_status CHECK (
    status IN ('draft', 'open', 'closed', 'archived')
  ),
  CONSTRAINT ck_event_polls_display_order CHECK (display_order >= 0),
  CONSTRAINT ck_event_polls_state_version CHECK (state_version >= 1),
  CONSTRAINT ck_event_polls_quiz_reveal CHECK (
    answer_revealed_at IS NULL OR (poll_kind = 'quiz' AND status IN ('closed', 'archived'))
  )
);

CREATE INDEX ix_event_polls_event_status_order
  ON event_polls (event_id, status, display_order ASC, id ASC);

CREATE INDEX ix_event_polls_submission
  ON event_polls (submission_id)
  WHERE submission_id IS NOT NULL;

CREATE TABLE event_poll_options (
  id BIGSERIAL PRIMARY KEY,
  pid UUID NOT NULL DEFAULT gen_random_uuid(),
  poll_id BIGINT NOT NULL REFERENCES event_polls(id) ON DELETE CASCADE,
  label VARCHAR(160) NOT NULL,
  display_order SMALLINT NOT NULL,
  is_correct BOOLEAN NOT NULL DEFAULT FALSE,
  created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  CONSTRAINT uq_event_poll_options_pid UNIQUE (pid),
  CONSTRAINT uq_event_poll_options_poll_order UNIQUE (poll_id, display_order),
  CONSTRAINT uq_event_poll_options_id_poll UNIQUE (id, poll_id),
  CONSTRAINT ck_event_poll_options_label CHECK (char_length(btrim(label)) BETWEEN 1 AND 160),
  CONSTRAINT ck_event_poll_options_display_order CHECK (display_order BETWEEN 0 AND 9)
);

CREATE TABLE event_poll_vote_submissions (
  id BIGSERIAL PRIMARY KEY,
  poll_id BIGINT NOT NULL,
  event_id BIGINT NOT NULL REFERENCES events(id) ON DELETE RESTRICT,
  user_id BIGINT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  vote_version INTEGER NOT NULL DEFAULT 1,
  is_correct BOOLEAN,
  created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  CONSTRAINT fk_poll_vote_submissions_poll_event
    FOREIGN KEY (poll_id, event_id) REFERENCES event_polls(id, event_id) ON DELETE CASCADE,
  CONSTRAINT ck_poll_vote_submissions_version CHECK (vote_version >= 1),
  CONSTRAINT uq_event_poll_vote_submissions_poll_user UNIQUE (poll_id, user_id),
  CONSTRAINT uq_event_poll_vote_submissions_id_poll UNIQUE (id, poll_id)
);

CREATE INDEX ix_event_poll_vote_submissions_event_user
  ON event_poll_vote_submissions (event_id, user_id);

CREATE INDEX ix_event_poll_vote_submissions_user
  ON event_poll_vote_submissions (user_id, created_at DESC);

CREATE TABLE event_poll_vote_selections (
  submission_id BIGINT NOT NULL,
  poll_id BIGINT NOT NULL,
  option_id BIGINT NOT NULL,
  CONSTRAINT pk_event_poll_vote_selections PRIMARY KEY (submission_id, option_id),
  CONSTRAINT fk_poll_vote_selections_submission
    FOREIGN KEY (submission_id, poll_id) REFERENCES event_poll_vote_submissions(id, poll_id) ON DELETE CASCADE,
  CONSTRAINT fk_poll_vote_selections_option
    FOREIGN KEY (option_id, poll_id) REFERENCES event_poll_options(id, poll_id) ON DELETE RESTRICT
);

CREATE INDEX ix_event_poll_vote_selections_poll_option
  ON event_poll_vote_selections (poll_id, option_id);

-- Widen admin_audit_logs CHECK constraints for event_poll target_type and poll.* actions,
-- carrying forward all Phase 1 actions and target types.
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
      'event_poll'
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
      'poll.archived'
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
    OR (action IN ('poll.created', 'poll.updated', 'poll.opened', 'poll.closed', 'poll.answer_revealed', 'poll.archived') AND target_type = 'event_poll')
  ) NOT VALID;

ALTER TABLE admin_audit_logs VALIDATE CONSTRAINT ck_admin_audit_logs_target_type;
ALTER TABLE admin_audit_logs VALIDATE CONSTRAINT ck_admin_audit_logs_action;
ALTER TABLE admin_audit_logs VALIDATE CONSTRAINT ck_admin_audit_logs_action_target_pair;

-- Update public.f_hard_delete_event(bigint) carrying forward all Phase 1 cleanup
-- and adding live poll data deletion before speaker_submissions and events.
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

  PERFORM 1
    FROM public.event_directory_opt_ins edo
   WHERE edo.event_id = p_event_id
   ORDER BY edo.id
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

  DELETE FROM public.events
   WHERE id = p_event_id;
END;
$$;

DROP TABLE IF EXISTS event_poll_vote_selections;
DROP TABLE IF EXISTS event_poll_vote_submissions;
DROP TABLE IF EXISTS event_poll_options;
DROP TABLE IF EXISTS event_polls;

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
