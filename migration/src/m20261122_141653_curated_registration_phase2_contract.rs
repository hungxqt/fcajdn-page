//! Curated registration, Phase 2: contract the legacy waitlist / extra-slot / speaker-fallback
//! schema (`docs/improvements/curated-registration/implementation-plan.md`, gate 10.D).
//!
//! Forward-only and irreversible. `down` refuses to run: the dropped tables and columns cannot be
//! rebuilt, rollback is restore-from-backup (never a down-migration). Release automation lists
//! this migration (and Phase 1) in `deploy/release.sh` `pending_non_compat` so it only runs in a
//! maintenance window with a verified backup.
//!
//! # What the migration does, in order
//!
//! 1. **Guard**: aborts with a clear error when any live legacy state still exists
//!    (`waitlisted` participations, `allocated`/`consumed` extra-slot allocations, `requested`
//!    speaker fallbacks). It never deletes such rows silently; resolve or wipe them (Phase 1
//!    procedure) first.
//! 2. Drops `speaker_submission_fallbacks`, `event_extra_slot_allocations`,
//!    `attendee_approval_priority_audits` and `event_capacity_audits`.
//! 3. `attendee_applications`: drops the source, waitlist, promotion and approval-priority
//!    columns with their checks, foreign keys and indexes. `rejection_notified_at` stays.
//! 4. `event_participations`: drops `capacity_source`, the waitlist FIFO index, and restates
//!    `ck_event_participations_status` without `waitlisted`.
//! 5. `events`: drops `general_registered_count`, `extra_registered_count`,
//!    `allocated_extra_count`, `cancellation_deadline`, the `registered = general + extra` check
//!    and the other checks on them; `ck_events_deadlines` is restated without
//!    `cancellation_deadline`.
//! 6. Redefines `public.f_hard_delete_event(bigint)` (admin event removal) without the dropped
//!    tables and columns; the original body from `m20261120_000001_enable_full_event_removal`
//!    would fail at execution time once they are gone.
//!
//! Deliberately NOT touched: the `outbox_events`, `email_notifications` and `admin_audit_logs`
//! allowlist checks. They keep the historical waitlist / fallback / extra-slot values so old rows
//! stay valid; the application no longer produces them.

use sea_orm_migration::{prelude::*, sea_orm::Statement};

#[derive(DeriveMigrationName)]
pub struct Migration;

/// Live legacy rows the migration refuses to discard: `(description, count query)`.
const GUARDS: [(&str, &str); 3] = [
    (
        "waitlisted event_participations",
        "SELECT count(*)::bigint AS n FROM event_participations WHERE status = 'waitlisted'",
    ),
    (
        "live (allocated/consumed) event_extra_slot_allocations",
        "SELECT count(*)::bigint AS n FROM event_extra_slot_allocations \
         WHERE status IN ('allocated', 'consumed')",
    ),
    (
        "requested speaker_submission_fallbacks",
        "SELECT count(*)::bigint AS n FROM speaker_submission_fallbacks \
         WHERE intent_status = 'requested'",
    ),
];

async fn refuse_if_live_legacy_rows(db: &impl ConnectionTrait) -> Result<(), DbErr> {
    let mut found = Vec::new();
    for (description, sql) in GUARDS {
        let row = db
            .query_one_raw(Statement::from_string(
                db.get_database_backend(),
                sql.to_string(),
            ))
            .await?
            .ok_or_else(|| DbErr::Custom(format!("guard query returned no row: {sql}")))?;
        let n: i64 = row.try_get("", "n")?;
        if n > 0 {
            found.push(format!("{n} {description}"));
        }
    }
    if found.is_empty() {
        return Ok(());
    }
    Err(DbErr::Custom(format!(
        "m20261122_141653_curated_registration_phase2_contract refuses to run: live legacy rows \
         remain ({}). Phase 2 is irreversible and never deletes data silently; resolve or wipe \
         them first (restore a verified backup if unsure).",
        found.join(", ")
    )))
}

const SCHEMA_SQL: &str = r"
SET LOCAL lock_timeout = '5s';

-- ---------------------------------------------------------------------------------------------
-- Legacy tables (children of attendee_applications / event_participations / events first).
-- ---------------------------------------------------------------------------------------------
DROP TABLE speaker_submission_fallbacks;
DROP TABLE event_extra_slot_allocations;
DROP TABLE attendee_approval_priority_audits;
DROP TABLE event_capacity_audits;

-- ---------------------------------------------------------------------------------------------
-- attendee_applications: source / waitlist / promotion / approval-priority columns.
-- ---------------------------------------------------------------------------------------------
ALTER TABLE attendee_applications
  DROP CONSTRAINT ck_aa_approval_override_consistency,
  DROP CONSTRAINT ck_aa_approval_rank_positive,
  DROP CONSTRAINT ck_aa_promotion_mode,
  DROP CONSTRAINT ck_attendee_applications_override_reason,
  DROP CONSTRAINT ck_attendee_applications_promoted_by,
  DROP CONSTRAINT ck_attendee_applications_promotion_pair,
  DROP CONSTRAINT ck_attendee_applications_source_pair,
  DROP CONSTRAINT ck_attendee_applications_source_type;

DROP INDEX uq_attendee_applications_source_submission;

ALTER TABLE attendee_applications
  DROP COLUMN source_type,
  DROP COLUMN source_speaker_submission_id,
  DROP COLUMN waitlisted_at,
  DROP COLUMN promoted_at,
  DROP COLUMN promoted_by,
  DROP COLUMN promotion_override_reason,
  DROP COLUMN promotion_mode,
  DROP COLUMN original_waitlist_position,
  DROP COLUMN approval_priority_overridden,
  DROP COLUMN approval_override_reason,
  DROP COLUMN approval_skipped_head_participation_id,
  DROP COLUMN approval_priority_rank_at_decision;

-- ---------------------------------------------------------------------------------------------
-- event_participations: capacity_source, waitlist index, status CHECK without 'waitlisted'.
-- ---------------------------------------------------------------------------------------------
DROP INDEX ix_event_participations_waitlist_fifo;

ALTER TABLE event_participations
  DROP CONSTRAINT ck_event_participations_capacity_source,
  DROP CONSTRAINT ck_event_participations_status;

ALTER TABLE event_participations DROP COLUMN capacity_source;

ALTER TABLE event_participations
  ADD CONSTRAINT ck_event_participations_status CHECK (
    (participation_type = 'attendee'
       AND status IN ('pending', 'registered', 'rejected', 'cancelled'))
    OR (participation_type = 'speaker'
       AND status IN ('pending', 'revision_requested', 'approved', 'rejected', 'withdrawn', 'revoked'))
  );

-- ---------------------------------------------------------------------------------------------
-- events: two-ledger counters, extra allocations and the cancellation deadline.
-- ---------------------------------------------------------------------------------------------
ALTER TABLE events
  DROP CONSTRAINT ck_events_registered_count_total,
  DROP CONSTRAINT ck_events_general_registered_nonneg,
  DROP CONSTRAINT ck_events_extra_registered_nonneg,
  DROP CONSTRAINT ck_events_allocated_extra_nonneg,
  DROP CONSTRAINT ck_events_deadlines;

ALTER TABLE events
  DROP COLUMN general_registered_count,
  DROP COLUMN extra_registered_count,
  DROP COLUMN allocated_extra_count,
  DROP COLUMN cancellation_deadline;

ALTER TABLE events
  ADD CONSTRAINT ck_events_deadlines CHECK (
    (registration_closes_at IS NULL OR registration_closes_at <= starts_at)
    AND (speaker_application_closes_at IS NULL OR speaker_application_closes_at <= starts_at)
    AND (speaker_materials_closes_at IS NULL OR speaker_materials_closes_at <= starts_at)
  );

-- ---------------------------------------------------------------------------------------------
-- Admin event removal (m20261120_000001_enable_full_event_removal): its SECURITY DEFINER function
-- still names the tables / columns dropped above. plpgsql resolves relations at execution time,
-- so CREATE OR REPLACE the body with the contracted schema (same signature, owner and grants).
-- ---------------------------------------------------------------------------------------------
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
      OR (aggregate_type = 'speaker_submission' AND aggregate_id = ANY(v_submission_ids));

  DELETE FROM public.event_participations
   WHERE id = ANY(v_participation_ids);

  DELETE FROM public.events
   WHERE id = p_event_id;
END;
$$;
";

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        let db = m.get_connection();
        refuse_if_live_legacy_rows(db).await?;
        db.execute_unprepared(SCHEMA_SQL).await?;
        Ok(())
    }

    async fn down(&self, _m: &SchemaManager) -> Result<(), DbErr> {
        Err(DbErr::Custom(
            "m20261122_141653_curated_registration_phase2_contract is forward-only: the dropped \
             tables and columns cannot be rebuilt, restore the pre-migration backup instead"
                .to_string(),
        ))
    }
}
