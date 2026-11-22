//! Enable full Admin event removal across all lifecycle states:
//! 1. Extend `admin_audit_logs` CHECK constraints to allow `'event.deleted'` on `'event'` targets.
//! 2. Add `SECURITY DEFINER` function `public.f_hard_delete_event(bigint)` so `app_runtime` can
//!    atomically hard-delete an event and all dependent rows in FK order while direct `DELETE`
//!    privileges on child/audit tables remain revoked under `deploy/postgres/harden.sql`.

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
      'waitlist.promoted',
      'policy.email_ownership_updated'
    )
  ),
  ADD CONSTRAINT ck_admin_audit_logs_action_target_pair CHECK (
    (action IN ('user.role_changed', 'user.suspended', 'user.reactivated', 'user.verified_by_admin') AND target_type = 'user')
    OR (action IN ('event.published', 'event.cancelled', 'event.draft_deleted', 'event.deleted') AND target_type = 'event')
    OR (action = 'waitlist.promoted' AND target_type = 'registration')
    OR (action = 'policy.email_ownership_updated' AND target_type = 'policy')
  );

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
  v_fallback_ids      bigint[];
  v_extra_slot_ids    bigint[];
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
        OR aa.approval_skipped_head_participation_id = ANY(v_participation_ids)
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

  -- Also include any attendee applications linked via speaker fallback source submission.
  v_application_ids := ARRAY(
    SELECT DISTINCT x.id
      FROM (
        SELECT unnest(v_application_ids) AS id
        UNION
        SELECT aa.id
          FROM public.attendee_applications aa
         WHERE aa.source_speaker_submission_id = ANY(v_submission_ids)
      ) x
     ORDER BY x.id
  );

  v_fallback_ids := ARRAY(
    SELECT fb.id
      FROM public.speaker_submission_fallbacks fb
     WHERE fb.submission_id = ANY(v_submission_ids)
        OR fb.activated_participation_id = ANY(v_participation_ids)
     ORDER BY fb.id
     FOR UPDATE
  );

  v_extra_slot_ids := ARRAY(
    SELECT es.id
      FROM public.event_extra_slot_allocations es
     WHERE es.event_id = p_event_id
        OR es.participation_id = ANY(v_participation_ids)
        OR es.application_id = ANY(v_application_ids)
     ORDER BY es.id
     FOR UPDATE
  );

  RETURN QUERY
  SELECT f.pid, f.object_key::text
    FROM public.speaker_submission_files f
   WHERE f.submission_id = ANY(v_submission_ids)
     AND f.object_deleted_at IS NULL
   ORDER BY f.id;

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

  DELETE FROM public.attendee_approval_priority_audits
   WHERE event_id = p_event_id
      OR selected_participation_id = ANY(v_participation_ids)
      OR skipped_head_participation_id = ANY(v_participation_ids)
      OR selected_application_id = ANY(v_application_ids);

  DELETE FROM public.event_extra_slot_allocations
   WHERE id = ANY(v_extra_slot_ids);

  DELETE FROM public.speaker_submission_fallbacks
   WHERE id = ANY(v_fallback_ids);

  DELETE FROM public.speaker_submission_files
   WHERE submission_id = ANY(v_submission_ids);

  DELETE FROM public.attendee_applications
   WHERE id = ANY(v_application_ids);

  DELETE FROM public.speaker_submissions
   WHERE id = ANY(v_submission_ids);

  DELETE FROM public.email_notifications
   WHERE event_id = p_event_id;

  DELETE FROM public.outbox_events
   WHERE (aggregate_type = 'event' AND aggregate_id = p_event_id)
      OR (aggregate_type = 'attendee_application' AND aggregate_id = ANY(v_application_ids))
      OR (aggregate_type = 'speaker_submission' AND aggregate_id = ANY(v_submission_ids))
      OR (aggregate_type = 'speaker_submission_fallback' AND aggregate_id = ANY(v_fallback_ids))
      OR (aggregate_type = 'extra_slot_allocation' AND aggregate_id = ANY(v_extra_slot_ids));

  DELETE FROM public.event_participations
   WHERE id = ANY(v_participation_ids);

  DELETE FROM public.events
   WHERE id = p_event_id;
END;
$$;

REVOKE ALL ON FUNCTION public.f_hard_delete_event(bigint) FROM PUBLIC;

DO $$
BEGIN
  IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'app_runtime') THEN
    EXECUTE 'GRANT EXECUTE ON FUNCTION public.f_hard_delete_event(bigint) TO app_runtime';
  END IF;
END
$$;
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

DROP FUNCTION IF EXISTS public.f_hard_delete_event(bigint);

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
      'waitlist.promoted',
      'policy.email_ownership_updated'
    )
  ),
  ADD CONSTRAINT ck_admin_audit_logs_action_target_pair CHECK (
    (action IN ('user.role_changed', 'user.suspended', 'user.reactivated', 'user.verified_by_admin') AND target_type = 'user')
    OR (action IN ('event.published', 'event.cancelled', 'event.draft_deleted') AND target_type = 'event')
    OR (action = 'waitlist.promoted' AND target_type = 'registration')
    OR (action = 'policy.email_ownership_updated' AND target_type = 'policy')
  );
",
            )
            .await
            .map(|_| ())
    }
}
