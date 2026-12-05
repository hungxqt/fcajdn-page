//! Attendee Networking Directory schema (`P2-F02`), profile `technical_interests`,
//! per-event opt-in toggles (`default = false`), search/filter indexes, and
//! `public.f_hard_delete_event(bigint)` cleanup.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

const UP_SQL: &str = r"
SET LOCAL lock_timeout = '5s';

-- 1. Member-level technical interest tags (reused across events & directory prefill).
ALTER TABLE users
  ADD COLUMN technical_interests TEXT[] NOT NULL DEFAULT '{}';

ALTER TABLE users
  ADD CONSTRAINT ck_users_technical_interests_len CHECK (
    cardinality(technical_interests) <= 8
  ) NOT VALID;

ALTER TABLE users VALIDATE CONSTRAINT ck_users_technical_interests_len;

CREATE INDEX ix_users_technical_interests_gin
  ON users USING GIN (technical_interests);

-- 2. Per-event directory kill-switch (enabled by default; organizer can disable cleanly).
ALTER TABLE events
  ADD COLUMN networking_directory_enabled BOOLEAN NOT NULL DEFAULT TRUE;

-- 3. Explicit per-event opt-in consent & card configuration (`default = false`).
CREATE TABLE event_directory_opt_ins (
  id BIGSERIAL PRIMARY KEY,
  pid UUID NOT NULL DEFAULT gen_random_uuid(),
  event_id BIGINT NOT NULL REFERENCES events(id) ON DELETE RESTRICT,
  user_id BIGINT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  opted_in BOOLEAN NOT NULL DEFAULT FALSE,
  show_linkedin BOOLEAN NOT NULL DEFAULT TRUE,
  show_github BOOLEAN NOT NULL DEFAULT TRUE,
  focus_tags TEXT[] NOT NULL DEFAULT '{}',
  networking_note VARCHAR(140) NULL,
  opted_in_at TIMESTAMPTZ NULL,
  withdrawn_at TIMESTAMPTZ NULL,
  created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  CONSTRAINT uq_event_directory_opt_ins_pid UNIQUE (pid),
  CONSTRAINT uq_event_directory_opt_ins_event_user UNIQUE (event_id, user_id),
  CONSTRAINT ck_event_directory_opt_ins_tags_len CHECK (cardinality(focus_tags) <= 8),
  CONSTRAINT ck_event_directory_opt_ins_note CHECK (
    networking_note IS NULL
    OR (networking_note = btrim(networking_note) AND char_length(networking_note) BETWEEN 1 AND 140)
  )
);

CREATE INDEX ix_event_directory_opt_ins_event_active
  ON event_directory_opt_ins (event_id, opted_in_at DESC, id DESC)
  WHERE opted_in = TRUE;

CREATE INDEX ix_event_directory_opt_ins_tags_gin
  ON event_directory_opt_ins USING GIN (focus_tags)
  WHERE opted_in = TRUE;

CREATE INDEX ix_event_directory_opt_ins_user
  ON event_directory_opt_ins (user_id, event_id);

-- 4. Carry forward all Phase 1 hard-delete cleanup and remove event_directory_opt_ins
-- before event_participations and events.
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

DROP INDEX IF EXISTS ix_event_directory_opt_ins_user;
DROP INDEX IF EXISTS ix_event_directory_opt_ins_tags_gin;
DROP INDEX IF EXISTS ix_event_directory_opt_ins_event_active;
DROP TABLE IF EXISTS event_directory_opt_ins;

ALTER TABLE events
  DROP COLUMN IF EXISTS networking_directory_enabled;

DROP INDEX IF EXISTS ix_users_technical_interests_gin;
ALTER TABLE users
  DROP CONSTRAINT IF EXISTS ck_users_technical_interests_len,
  DROP COLUMN IF EXISTS technical_interests;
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
