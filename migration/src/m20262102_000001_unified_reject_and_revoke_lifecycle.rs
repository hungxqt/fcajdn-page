//! Unified Reject and Revoke lifecycle across Attendee Registrations and Speaker Proposals:
//!
//! 1. Preserves initial approval metadata (`approved_by`, `approved_at`, `approval_note`) and
//!    tracks `reviewed_from_status` on `attendee_applications` and `speaker_submissions` so
//!    post-approval Reject/Revoke never erases prior approval history and e-mail notifications
//!    reliably distinguish pre- vs post-approval transitions.
//! 2. Tracks durable ticket invalidation (`status`, `invalidated_at`, `invalidated_by`,
//!    `invalidation_reason`) on `event_tickets` without deleting issued ticket history.
//! 3. Adds `event_participation_restrictions` (`(event_id, user_id)` self-service blocks for
//!    attendee/speaker/co-speaker on the same event), backfilling active restrictions ONLY from
//!    existing attendee `revoked` rows so legacy pre-policy speaker revocations do not
//!    retroactively lock users out.
//! 4. Expands `event_participations` cancel-log / reason CHECKs (supporting attendee `revoked`
//!    from `pending` or `registered` and up to 1000-char reasons), expands `admin_audit_logs`
//!    target types/actions (`attendee.rejected`, `speaker.rejected`, `speaker.revoked`,
//!    `participation_restriction.lifted`), and extends `public.f_hard_delete_event(bigint)`.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

const UP_SQL: &str = r#"
SET LOCAL lock_timeout = '5s';

-- ---------------------------------------------------------------------------
-- 1. attendee_applications: approval preservation & previous review status
-- ---------------------------------------------------------------------------
ALTER TABLE attendee_applications
  ADD COLUMN approved_by           bigint REFERENCES users(id) ON DELETE RESTRICT,
  ADD COLUMN approved_at           timestamptz,
  ADD COLUMN approval_note         text,
  ADD COLUMN reviewed_from_status  varchar(24);

UPDATE attendee_applications aa
   SET approved_by = CASE
         WHEN ep.status = 'registered' AND aa.reviewed_by <> ep.user_id THEN aa.reviewed_by
         ELSE NULL
       END,
       approved_at = CASE
         WHEN ep.status = 'registered'
           OR (ep.status IN ('cancelled', 'revoked') AND ep.cancelled_from_status = 'registered')
           THEN COALESCE(aa.reviewed_at, ep.registered_at)
         ELSE NULL
       END,
       approval_note = CASE
         WHEN ep.status = 'registered' THEN aa.review_note
         ELSE NULL
       END,
       reviewed_from_status = CASE
         WHEN ep.status = 'registered' THEN 'pending'
         WHEN ep.status = 'revoked' THEN COALESCE(ep.cancelled_from_status, 'registered')
         WHEN ep.status = 'rejected' THEN 'pending'
         ELSE NULL
       END
  FROM event_participations ep
 WHERE aa.participation_id = ep.id
   AND (
     ep.status IN ('registered', 'rejected', 'revoked')
     OR (ep.status = 'cancelled' AND ep.cancelled_from_status = 'registered')
   );

ALTER TABLE attendee_applications
  ADD CONSTRAINT ck_attendee_applications_approved_pair CHECK (
    approved_by IS NULL OR approved_at IS NOT NULL
  ) NOT VALID,
  ADD CONSTRAINT ck_attendee_applications_approval_note CHECK (
    approval_note IS NULL OR char_length(approval_note) BETWEEN 1 AND 1000
  ) NOT VALID,
  ADD CONSTRAINT ck_attendee_applications_reviewed_from_status CHECK (
    reviewed_from_status IS NULL OR reviewed_from_status IN ('pending', 'registered')
  ) NOT VALID;

ALTER TABLE attendee_applications VALIDATE CONSTRAINT ck_attendee_applications_approved_pair;
ALTER TABLE attendee_applications VALIDATE CONSTRAINT ck_attendee_applications_approval_note;
ALTER TABLE attendee_applications VALIDATE CONSTRAINT ck_attendee_applications_reviewed_from_status;

-- ---------------------------------------------------------------------------
-- 2. speaker_submissions: approval preservation & previous review status
-- ---------------------------------------------------------------------------
ALTER TABLE speaker_submissions
  ADD COLUMN approved_by           bigint REFERENCES users(id) ON DELETE RESTRICT,
  ADD COLUMN approved_at           timestamptz,
  ADD COLUMN approval_note         text,
  ADD COLUMN reviewed_from_status  varchar(24);

UPDATE speaker_submissions ss
   SET approved_by = CASE
         WHEN ep.status = 'approved' AND ss.reviewed_by <> ep.user_id THEN ss.reviewed_by
         ELSE NULL
       END,
       approved_at = CASE
         WHEN ep.status = 'approved' THEN COALESCE(ss.reviewed_at, ep.registered_at, ss.created_at)
         WHEN ep.status = 'revoked' THEN COALESCE(ep.registered_at, ss.reviewed_at, ss.created_at)
         ELSE NULL
       END,
       approval_note = CASE
         WHEN ep.status = 'approved' THEN ss.review_note
         ELSE NULL
       END,
       reviewed_from_status = CASE
         WHEN ep.status = 'approved' THEN 'pending'
         WHEN ep.status = 'revoked' THEN 'approved'
         WHEN ep.status = 'revision_requested' THEN 'pending'
         WHEN ep.status = 'rejected' AND ss.reviewed_at IS NOT NULL THEN 'pending'
         ELSE NULL
       END
  FROM event_participations ep
 WHERE ss.participation_id = ep.id;

ALTER TABLE speaker_submissions
  ADD CONSTRAINT ck_speaker_submissions_approved_pair CHECK (
    approved_by IS NULL OR approved_at IS NOT NULL
  ) NOT VALID,
  ADD CONSTRAINT ck_speaker_submissions_approval_note CHECK (
    approval_note IS NULL OR char_length(approval_note) BETWEEN 1 AND 1000
  ) NOT VALID,
  ADD CONSTRAINT ck_speaker_submissions_reviewed_from_status CHECK (
    reviewed_from_status IS NULL OR reviewed_from_status IN ('pending', 'revision_requested', 'approved')
  ) NOT VALID;

ALTER TABLE speaker_submissions VALIDATE CONSTRAINT ck_speaker_submissions_approved_pair;
ALTER TABLE speaker_submissions VALIDATE CONSTRAINT ck_speaker_submissions_approval_note;
ALTER TABLE speaker_submissions VALIDATE CONSTRAINT ck_speaker_submissions_reviewed_from_status;

-- ---------------------------------------------------------------------------
-- 3. event_tickets: explicit invalidation state while preserving history
-- ---------------------------------------------------------------------------
ALTER TABLE event_tickets
  ADD COLUMN status               varchar(16) NOT NULL DEFAULT 'active',
  ADD COLUMN invalidated_at       timestamptz,
  ADD COLUMN invalidated_by       bigint REFERENCES users(id) ON DELETE RESTRICT,
  ADD COLUMN invalidation_reason  text;

UPDATE event_tickets et
   SET status = 'invalidated',
       invalidated_at = COALESCE(ep.cancelled_at, ep.updated_at, now()),
       updated_at = now()
  FROM event_participations ep
 WHERE et.participation_id = ep.id
   AND NOT (
     (ep.participation_type = 'attendee' AND ep.status = 'registered')
     OR (ep.participation_type IN ('speaker', 'co_speaker') AND ep.status = 'approved')
   );

ALTER TABLE event_tickets
  ADD CONSTRAINT ck_event_tickets_status CHECK (
    status IN ('active', 'invalidated')
  ) NOT VALID,
  ADD CONSTRAINT ck_event_tickets_invalidation_pair CHECK (
    (status = 'active' AND invalidated_at IS NULL AND invalidated_by IS NULL AND invalidation_reason IS NULL)
    OR (status = 'invalidated' AND invalidated_at IS NOT NULL)
  ) NOT VALID,
  ADD CONSTRAINT ck_event_tickets_invalidation_reason CHECK (
    invalidation_reason IS NULL OR char_length(btrim(invalidation_reason)) BETWEEN 1 AND 1000
  ) NOT VALID;

ALTER TABLE event_tickets VALIDATE CONSTRAINT ck_event_tickets_status;
ALTER TABLE event_tickets VALIDATE CONSTRAINT ck_event_tickets_invalidation_pair;
ALTER TABLE event_tickets VALIDATE CONSTRAINT ck_event_tickets_invalidation_reason;

CREATE OR REPLACE FUNCTION public.f_prevent_event_ticket_reactivation()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
  IF OLD.status = 'invalidated' AND NEW.status <> 'invalidated' THEN
    RAISE EXCEPTION 'event_tickets cannot be reactivated once invalidated'
      USING ERRCODE = '23514', CONSTRAINT = 'ck_event_tickets_no_reactivation';
  END IF;
  RETURN NEW;
END;
$$;

CREATE TRIGGER tr_event_tickets_no_reactivation
  BEFORE UPDATE ON event_tickets
  FOR EACH ROW
  EXECUTE FUNCTION public.f_prevent_event_ticket_reactivation();

DO $$
BEGIN
  IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'app_runtime') THEN
    EXECUTE 'GRANT UPDATE (status, invalidated_at, invalidated_by, invalidation_reason, updated_at) ON public.event_tickets TO app_runtime';
  END IF;
END
$$;

-- ---------------------------------------------------------------------------
-- 4. event_participations: allow pre-approval attendee revoke + 1000-char reason
-- ---------------------------------------------------------------------------
ALTER TABLE event_participations
  DROP CONSTRAINT IF EXISTS ck_event_participations_cancel_log_status,
  DROP CONSTRAINT IF EXISTS ck_event_participations_cancel_reason;

ALTER TABLE event_participations
  ADD CONSTRAINT ck_event_participations_cancel_reason CHECK (
    cancel_reason IS NULL OR char_length(btrim(cancel_reason)) BETWEEN 1 AND 1000
  ) NOT VALID,
  ADD CONSTRAINT ck_event_participations_cancel_log_status CHECK (
    (participation_type = 'attendee' AND status = 'cancelled')
    OR (participation_type = 'attendee' AND status = 'revoked'
        AND cancelled_from_status IN ('pending', 'registered')
        AND cancelled_by = 'admin'
        AND cancelled_at IS NOT NULL
        AND cancel_reason IS NOT NULL)
    OR (cancelled_from_status IS NULL AND cancel_reason IS NULL AND cancelled_by IS NULL)
  ) NOT VALID;

ALTER TABLE event_participations VALIDATE CONSTRAINT ck_event_participations_cancel_reason;
ALTER TABLE event_participations VALIDATE CONSTRAINT ck_event_participations_cancel_log_status;

-- ---------------------------------------------------------------------------
-- 5. event_participation_restrictions: per-(event, user) self-service revocation block
--    Backfills ONLY legacy attendee 'revoked' rows (never legacy speaker 'revoked').
-- ---------------------------------------------------------------------------
CREATE TABLE event_participation_restrictions (
  id                         bigint GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
  pid                        uuid NOT NULL,
  event_id                   bigint NOT NULL REFERENCES events(id) ON DELETE RESTRICT,
  user_id                    bigint NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  source_participation_id    bigint NOT NULL REFERENCES event_participations(id) ON DELETE RESTRICT,
  source_participation_type  varchar(16) NOT NULL,
  status                     varchar(16) NOT NULL DEFAULT 'active',
  reason                     text NOT NULL,
  created_by                 bigint REFERENCES users(id) ON DELETE RESTRICT,
  created_at                 timestamptz NOT NULL DEFAULT now(),
  lifted_by                  bigint REFERENCES users(id) ON DELETE RESTRICT,
  lifted_at                  timestamptz,
  lift_reason                text,
  updated_at                 timestamptz NOT NULL DEFAULT now(),
  CONSTRAINT uq_event_participation_restrictions_pid UNIQUE (pid),
  CONSTRAINT ck_epr_source_type CHECK (source_participation_type IN ('attendee', 'speaker')),
  CONSTRAINT ck_epr_status CHECK (status IN ('active', 'lifted')),
  CONSTRAINT ck_epr_reason CHECK (char_length(btrim(reason)) BETWEEN 1 AND 1000),
  CONSTRAINT ck_epr_lift_reason CHECK (
    lift_reason IS NULL OR char_length(btrim(lift_reason)) BETWEEN 1 AND 1000
  ),
  CONSTRAINT ck_epr_lift_pair CHECK (
    (status = 'active' AND lifted_by IS NULL AND lifted_at IS NULL AND lift_reason IS NULL)
    OR (status = 'lifted' AND lifted_by IS NOT NULL AND lifted_at IS NOT NULL AND lift_reason IS NOT NULL)
  )
);

CREATE UNIQUE INDEX uq_event_participation_restrictions_active
  ON event_participation_restrictions (event_id, user_id)
  WHERE status = 'active';

CREATE INDEX ix_event_participation_restrictions_event_status
  ON event_participation_restrictions (event_id, status, id DESC);

CREATE INDEX ix_event_participation_restrictions_user
  ON event_participation_restrictions (user_id, event_id, id DESC);

INSERT INTO event_participation_restrictions (
  pid, event_id, user_id, source_participation_id, source_participation_type,
  status, reason, created_by, created_at, updated_at
)
SELECT DISTINCT ON (ep.event_id, ep.user_id)
  gen_random_uuid(),
  ep.event_id,
  ep.user_id,
  ep.id,
  'attendee',
  'active',
  COALESCE(
    NULLIF(btrim(aa.review_note), ''),
    NULLIF(btrim(ep.cancel_reason), ''),
    'Legacy attendee revocation'
  ),
  COALESCE(aa.reviewed_by, e.created_by),
  COALESCE(ep.cancelled_at, aa.reviewed_at, ep.updated_at, now()),
  now()
FROM event_participations ep
JOIN events e ON e.id = ep.event_id
LEFT JOIN attendee_applications aa ON aa.participation_id = ep.id
WHERE ep.participation_type = 'attendee'
  AND ep.status = 'revoked'
ORDER BY ep.event_id, ep.user_id, COALESCE(ep.cancelled_at, ep.updated_at, ep.created_at) DESC, ep.id DESC;

-- ---------------------------------------------------------------------------
-- 6. admin_audit_logs: expand target_type & action allowlists
-- ---------------------------------------------------------------------------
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
      'topic_request'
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
      'venue_map.updated'
    )
  ) NOT VALID,
  ADD CONSTRAINT ck_admin_audit_logs_action_target_pair CHECK (
    (action IN ('user.role_changed', 'user.suspended', 'user.reactivated', 'user.verified_by_admin') AND target_type = 'user')
    OR (action IN ('event.published', 'event.cancelled', 'event.draft_deleted', 'event.deleted', 'event.finalized', 'event.staff_assigned', 'event.staff_revoked', 'participation_restriction.lifted', 'qa.moderated', 'venue_map.updated') AND target_type = 'event')
    OR (action IN ('waitlist.promoted', 'attendee.manually_added', 'attendee.rejected', 'attendee.revoked') AND target_type = 'registration')
    OR (action IN ('speaker.rejected', 'speaker.revoked') AND target_type = 'speaker_submission')
    OR (action = 'policy.email_ownership_updated' AND target_type = 'policy')
    OR (action IN ('event_series.created', 'event_series.updated') AND target_type = 'event_series')
    OR (action = 'topic_request.moderated' AND target_type = 'topic_request')
  ) NOT VALID;

ALTER TABLE admin_audit_logs VALIDATE CONSTRAINT ck_admin_audit_logs_target_type;
ALTER TABLE admin_audit_logs VALIDATE CONSTRAINT ck_admin_audit_logs_action;
ALTER TABLE admin_audit_logs VALIDATE CONSTRAINT ck_admin_audit_logs_action_target_pair;

-- ---------------------------------------------------------------------------
-- 7. Update public.f_hard_delete_event(bigint) to remove event_participation_restrictions
-- ---------------------------------------------------------------------------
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

  RETURN QUERY
  SELECT f.pid, f.object_key::text
    FROM public.speaker_submission_files f
   WHERE f.submission_id = ANY(v_submission_ids)
     AND f.object_deleted_at IS NULL
   ORDER BY f.id;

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
"#;

const DOWN_SQL: &str = r#"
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

  RETURN QUERY
  SELECT f.pid, f.object_key::text
    FROM public.speaker_submission_files f
   WHERE f.submission_id = ANY(v_submission_ids)
     AND f.object_deleted_at IS NULL
   ORDER BY f.id;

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

ALTER TABLE admin_audit_logs
  DROP CONSTRAINT IF EXISTS ck_admin_audit_logs_action_target_pair,
  DROP CONSTRAINT IF EXISTS ck_admin_audit_logs_action,
  DROP CONSTRAINT IF EXISTS ck_admin_audit_logs_target_type;

DELETE FROM admin_audit_logs
 WHERE action IN ('attendee.rejected', 'speaker.rejected', 'speaker.revoked', 'participation_restriction.lifted');

ALTER TABLE admin_audit_logs
  ADD CONSTRAINT ck_admin_audit_logs_target_type CHECK (
    target_type IN ('user', 'event', 'registration', 'policy', 'event_series', 'topic_request')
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
      'attendee.revoked',
      'policy.email_ownership_updated',
      'event_series.created',
      'event_series.updated',
      'topic_request.moderated',
      'qa.moderated',
      'venue_map.updated'
    )
  ) NOT VALID,
  ADD CONSTRAINT ck_admin_audit_logs_action_target_pair CHECK (
    (action IN ('user.role_changed', 'user.suspended', 'user.reactivated', 'user.verified_by_admin') AND target_type = 'user')
    OR (action IN ('event.published', 'event.cancelled', 'event.draft_deleted', 'event.deleted', 'event.finalized', 'event.staff_assigned', 'event.staff_revoked', 'qa.moderated', 'venue_map.updated') AND target_type = 'event')
    OR (action IN ('waitlist.promoted', 'attendee.manually_added', 'attendee.revoked') AND target_type = 'registration')
    OR (action = 'policy.email_ownership_updated' AND target_type = 'policy')
    OR (action IN ('event_series.created', 'event_series.updated') AND target_type = 'event_series')
    OR (action = 'topic_request.moderated' AND target_type = 'topic_request')
  ) NOT VALID;

ALTER TABLE admin_audit_logs VALIDATE CONSTRAINT ck_admin_audit_logs_target_type;
ALTER TABLE admin_audit_logs VALIDATE CONSTRAINT ck_admin_audit_logs_action;
ALTER TABLE admin_audit_logs VALIDATE CONSTRAINT ck_admin_audit_logs_action_target_pair;

DROP TABLE IF EXISTS event_participation_restrictions;

ALTER TABLE event_participations
  DROP CONSTRAINT IF EXISTS ck_event_participations_cancel_log_status,
  DROP CONSTRAINT IF EXISTS ck_event_participations_cancel_reason;

ALTER TABLE event_participations
  ADD CONSTRAINT ck_event_participations_cancel_reason CHECK (
    cancel_reason IS NULL OR char_length(btrim(cancel_reason)) BETWEEN 1 AND 500
  ) NOT VALID,
  ADD CONSTRAINT ck_event_participations_cancel_log_status CHECK (
    (participation_type = 'attendee' AND status = 'cancelled')
    OR (participation_type = 'attendee' AND status = 'revoked'
        AND cancelled_from_status = 'registered'
        AND cancelled_by = 'admin'
        AND cancelled_at IS NOT NULL
        AND cancel_reason IS NOT NULL)
    OR (cancelled_from_status IS NULL AND cancel_reason IS NULL AND cancelled_by IS NULL)
  ) NOT VALID;

ALTER TABLE event_participations VALIDATE CONSTRAINT ck_event_participations_cancel_reason;
ALTER TABLE event_participations VALIDATE CONSTRAINT ck_event_participations_cancel_log_status;

DROP TRIGGER IF EXISTS tr_event_tickets_no_reactivation ON event_tickets;
DROP FUNCTION IF EXISTS public.f_prevent_event_ticket_reactivation();

DO $$
BEGIN
  IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'app_runtime') THEN
    EXECUTE 'REVOKE UPDATE ON public.event_tickets FROM app_runtime';
  END IF;
END
$$;

ALTER TABLE event_tickets
  DROP CONSTRAINT IF EXISTS ck_event_tickets_invalidation_reason,
  DROP CONSTRAINT IF EXISTS ck_event_tickets_invalidation_pair,
  DROP CONSTRAINT IF EXISTS ck_event_tickets_status,
  DROP COLUMN IF EXISTS invalidation_reason,
  DROP COLUMN IF EXISTS invalidated_by,
  DROP COLUMN IF EXISTS invalidated_at,
  DROP COLUMN IF EXISTS status;

ALTER TABLE speaker_submissions
  DROP CONSTRAINT IF EXISTS ck_speaker_submissions_reviewed_from_status,
  DROP CONSTRAINT IF EXISTS ck_speaker_submissions_approval_note,
  DROP CONSTRAINT IF EXISTS ck_speaker_submissions_approved_pair,
  DROP COLUMN IF EXISTS reviewed_from_status,
  DROP COLUMN IF EXISTS approval_note,
  DROP COLUMN IF EXISTS approved_at,
  DROP COLUMN IF EXISTS approved_by;

ALTER TABLE attendee_applications
  DROP CONSTRAINT IF EXISTS ck_attendee_applications_reviewed_from_status,
  DROP CONSTRAINT IF EXISTS ck_attendee_applications_approval_note,
  DROP CONSTRAINT IF EXISTS ck_attendee_applications_approved_pair,
  DROP COLUMN IF EXISTS reviewed_from_status,
  DROP COLUMN IF EXISTS approval_note,
  DROP COLUMN IF EXISTS approved_at,
  DROP COLUMN IF EXISTS approved_by;
"#;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.get_connection()
            .execute_unprepared(UP_SQL)
            .await
            .map(|_| ())
    }

    async fn down(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.get_connection()
            .execute_unprepared(DOWN_SQL)
            .await
            .map(|_| ())
    }
}
