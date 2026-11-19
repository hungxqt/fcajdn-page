//! Unified two-ledger capacity accounting (`events`, `event_participations`), approval-priority
//! fairness & promotion provenance (`attendee_applications`), immutable audit trails
//! (`event_capacity_audits`, `attendee_approval_priority_audits`), and non-deleted targeted
//! extra-slot allocations (`event_extra_slot_allocations`) — design `6.20`, `19.2.9` (`v1.10`).
//!
//! Forward-only in shared environments (`down` is for disposable/dev databases only).

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.get_connection()
            .execute_unprepared(
                r"
SET LOCAL lock_timeout = '5s';

-- 1. Expand events for two-ledger capacity accounting & venue hard limit
ALTER TABLE events
  ADD COLUMN venue_capacity_limit INTEGER NULL,
  ADD COLUMN general_registered_count INTEGER NOT NULL DEFAULT 0,
  ADD COLUMN extra_registered_count INTEGER NOT NULL DEFAULT 0,
  ADD COLUMN allocated_extra_count INTEGER NOT NULL DEFAULT 0;

UPDATE events
   SET general_registered_count = registered_count,
       extra_registered_count = 0,
       allocated_extra_count = 0;

ALTER TABLE events
  ADD CONSTRAINT ck_events_general_registered_range
    CHECK (general_registered_count >= 0 AND general_registered_count <= capacity) NOT VALID,
  ADD CONSTRAINT ck_events_extra_registered_nonneg
    CHECK (extra_registered_count >= 0) NOT VALID,
  ADD CONSTRAINT ck_events_allocated_extra_nonneg
    CHECK (allocated_extra_count >= 0) NOT VALID,
  ADD CONSTRAINT ck_events_registered_count_total
    CHECK (registered_count = general_registered_count + extra_registered_count) NOT VALID,
  ADD CONSTRAINT ck_events_venue_capacity_limit
    CHECK (
      venue_capacity_limit IS NULL
      OR (
        venue_capacity_limit BETWEEN 1 AND 100000
        AND capacity + allocated_extra_count + extra_registered_count <= venue_capacity_limit
      )
    ) NOT VALID;

ALTER TABLE events VALIDATE CONSTRAINT ck_events_general_registered_range;
ALTER TABLE events VALIDATE CONSTRAINT ck_events_extra_registered_nonneg;
ALTER TABLE events VALIDATE CONSTRAINT ck_events_allocated_extra_nonneg;
ALTER TABLE events VALIDATE CONSTRAINT ck_events_registered_count_total;
ALTER TABLE events VALIDATE CONSTRAINT ck_events_venue_capacity_limit;
ALTER TABLE events DROP CONSTRAINT ck_events_registered_count_range;

-- 2. Expand event_participations with capacity_source (backfill compatible with historical/past events)
ALTER TABLE event_participations
  ADD COLUMN capacity_source VARCHAR(32) NULL;

UPDATE event_participations ep
   SET capacity_source = 'general'
 WHERE ep.participation_type = 'attendee'
   AND (
     ep.status = 'registered'
     OR (
       ep.status = 'cancelled'
       AND EXISTS (
         SELECT 1 FROM attendee_applications aa
          WHERE aa.participation_id = ep.id AND aa.reviewed_at IS NOT NULL
       )
     )
   );

ALTER TABLE event_participations
  ADD CONSTRAINT ck_event_participations_capacity_source CHECK (
    (participation_type = 'speaker' AND capacity_source IS NULL)
    OR (
      participation_type = 'attendee'
      AND (
        (status = 'registered' AND capacity_source IN ('general', 'targeted_extra'))
        OR (status = 'cancelled' AND (capacity_source IS NULL OR capacity_source IN ('general', 'targeted_extra')))
        OR (status IN ('waitlisted', 'pending', 'rejected') AND capacity_source IS NULL)
      )
    )
  ) NOT VALID;
ALTER TABLE event_participations VALIDATE CONSTRAINT ck_event_participations_capacity_source;

CREATE INDEX ix_ep_event_pending_priority
  ON event_participations (event_id, registered_at ASC, id ASC)
  WHERE participation_type = 'attendee' AND status = 'pending';

-- 3. Expand attendee_applications with promotion provenance & approval priority override metadata
ALTER TABLE attendee_applications
  ADD COLUMN promotion_mode VARCHAR(32) NULL,
  ADD COLUMN original_waitlist_position BIGINT NULL,
  ADD COLUMN approval_priority_overridden BOOLEAN NOT NULL DEFAULT false,
  ADD COLUMN approval_override_reason TEXT NULL,
  ADD COLUMN approval_skipped_head_participation_id BIGINT NULL REFERENCES event_participations(id) ON DELETE SET NULL,
  ADD COLUMN approval_priority_rank_at_decision BIGINT NULL;

UPDATE attendee_applications
   SET promotion_mode = CASE
         WHEN promoted_by IS NULL THEN 'auto_fifo'
         WHEN promotion_override_reason IS NOT NULL THEN 'admin_override'
         ELSE 'admin_fifo'
       END
 WHERE promoted_at IS NOT NULL AND promotion_mode IS NULL;

ALTER TABLE attendee_applications
  ADD CONSTRAINT ck_aa_promotion_mode CHECK (
    (promoted_at IS NULL AND promotion_mode IS NULL AND original_waitlist_position IS NULL)
    OR (
      promoted_at IS NOT NULL
      AND promotion_mode IN ('auto_fifo', 'admin_fifo', 'admin_override', 'admin_batch', 'targeted_extra')
      AND (original_waitlist_position IS NULL OR original_waitlist_position >= 1)
    )
  ) NOT VALID,
  ADD CONSTRAINT ck_aa_approval_override_consistency CHECK (
    (approval_priority_overridden = false AND approval_override_reason IS NULL AND approval_skipped_head_participation_id IS NULL)
    OR (approval_priority_overridden = true AND approval_override_reason IS NOT NULL AND char_length(btrim(approval_override_reason)) BETWEEN 1 AND 500)
  ) NOT VALID,
  ADD CONSTRAINT ck_aa_approval_rank_positive CHECK (
    approval_priority_rank_at_decision IS NULL OR approval_priority_rank_at_decision >= 1
  ) NOT VALID;

ALTER TABLE attendee_applications VALIDATE CONSTRAINT ck_aa_promotion_mode;
ALTER TABLE attendee_applications VALIDATE CONSTRAINT ck_aa_approval_override_consistency;
ALTER TABLE attendee_applications VALIDATE CONSTRAINT ck_aa_approval_rank_positive;

-- 4. Append-only normal capacity adjustment audit table
CREATE TABLE event_capacity_audits (
  id                                BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
  pid                               UUID NOT NULL,
  event_id                          BIGINT NULL REFERENCES events(id) ON DELETE SET NULL,
  event_pid                         UUID NOT NULL,
  actor_id                          BIGINT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  source_endpoint                   VARCHAR(32) NOT NULL,
  previous_capacity                 INTEGER NOT NULL,
  new_capacity                      INTEGER NOT NULL,
  previous_venue_limit              INTEGER NULL,
  new_venue_limit                   INTEGER NULL,
  general_registered_count_snapshot INTEGER NOT NULL,
  extra_registered_count_snapshot   INTEGER NOT NULL,
  allocated_extra_count_snapshot    INTEGER NOT NULL,
  auto_promoted_count               INTEGER NOT NULL DEFAULT 0,
  reason                            TEXT NOT NULL,
  created_at                        TIMESTAMPTZ NOT NULL DEFAULT now(),
  CONSTRAINT uq_event_capacity_audits_pid UNIQUE (pid),
  CONSTRAINT ck_event_capacity_audits_source CHECK (source_endpoint IN ('capacity_patch', 'event_update')),
  CONSTRAINT ck_event_capacity_audits_values CHECK (
    previous_capacity >= 1 AND new_capacity >= 1
    AND (previous_venue_limit IS NULL OR previous_venue_limit >= 1)
    AND (new_venue_limit IS NULL OR new_venue_limit >= 1)
    AND general_registered_count_snapshot >= 0
    AND extra_registered_count_snapshot >= 0
    AND allocated_extra_count_snapshot >= 0
    AND auto_promoted_count >= 0
  ),
  CONSTRAINT ck_event_capacity_audits_changed CHECK (
    previous_capacity IS DISTINCT FROM new_capacity
    OR previous_venue_limit IS DISTINCT FROM new_venue_limit
  ),
  CONSTRAINT ck_event_capacity_audits_reason CHECK (char_length(btrim(reason)) BETWEEN 1 AND 500)
);
CREATE INDEX ix_event_capacity_audits_event_created
  ON event_capacity_audits (event_id, created_at DESC, id DESC);

-- 5. Append-only approval priority override audit table
CREATE TABLE attendee_approval_priority_audits (
  id                              BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
  pid                             UUID NOT NULL,
  event_id                        BIGINT NOT NULL REFERENCES events(id) ON DELETE RESTRICT,
  selected_participation_id       BIGINT NOT NULL REFERENCES event_participations(id) ON DELETE RESTRICT,
  selected_application_id         BIGINT NOT NULL REFERENCES attendee_applications(id) ON DELETE RESTRICT,
  selected_user_id                BIGINT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  selected_registered_at          TIMESTAMPTZ NOT NULL,
  selected_queue_category         VARCHAR(32) NOT NULL,
  priority_rank                   BIGINT NOT NULL,
  ahead_count                     BIGINT NOT NULL,
  skipped_head_participation_id   BIGINT NOT NULL REFERENCES event_participations(id) ON DELETE RESTRICT,
  skipped_head_user_id            BIGINT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  skipped_head_registered_at      TIMESTAMPTZ NOT NULL,
  general_seats_remaining_before  INTEGER NOT NULL,
  actor_id                        BIGINT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  override_reason                 TEXT NOT NULL,
  created_at                      TIMESTAMPTZ NOT NULL DEFAULT now(),
  CONSTRAINT uq_approval_priority_audits_pid UNIQUE (pid),
  CONSTRAINT uq_approval_priority_audits_participation UNIQUE (selected_participation_id),
  CONSTRAINT ck_approval_priority_audits_category CHECK (selected_queue_category IN ('direct_pending', 'promoted_waitlist')),
  CONSTRAINT ck_approval_priority_audits_rank CHECK (
    priority_rank >= 2 AND ahead_count = priority_rank - 1 AND general_seats_remaining_before >= 1
    AND actor_id <> selected_user_id AND selected_participation_id <> skipped_head_participation_id
  ),
  CONSTRAINT ck_approval_priority_audits_reason CHECK (char_length(btrim(override_reason)) BETWEEN 1 AND 500)
);
CREATE INDEX ix_approval_priority_audits_event_created
  ON attendee_approval_priority_audits (event_id, created_at DESC, id DESC);

-- 6. Non-deleted targeted extra-slot allocations table
CREATE TABLE event_extra_slot_allocations (
  id                      BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
  pid                     UUID NOT NULL,
  event_id                BIGINT NOT NULL REFERENCES events(id) ON DELETE RESTRICT,
  participation_id        BIGINT NOT NULL REFERENCES event_participations(id) ON DELETE RESTRICT,
  application_id          BIGINT NOT NULL REFERENCES attendee_applications(id) ON DELETE RESTRICT,
  beneficiary_user_id     BIGINT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  status                  VARCHAR(32) NOT NULL,
  granted_by              BIGINT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  grant_reason            TEXT NOT NULL,
  fifo_override           BOOLEAN NOT NULL DEFAULT false,
  fifo_override_reason    TEXT NULL,
  original_fifo_position  BIGINT NULL,
  revoked_by              BIGINT NULL REFERENCES users(id) ON DELETE RESTRICT,
  revoked_reason          TEXT NULL,
  created_at              TIMESTAMPTZ NOT NULL DEFAULT now(),
  consumed_at             TIMESTAMPTZ NULL,
  released_at             TIMESTAMPTZ NULL,
  updated_at              TIMESTAMPTZ NOT NULL DEFAULT now(),
  CONSTRAINT uq_extra_slot_pid UNIQUE (pid),
  CONSTRAINT ck_extra_slot_status CHECK (
    status IN ('allocated', 'consumed', 'revoked', 'released_withdrawn', 'released_rejected', 'released_cancelled', 'voided_event_cancelled', 'expired')
  ),
  CONSTRAINT ck_extra_slot_grant_reason CHECK (char_length(btrim(grant_reason)) BETWEEN 1 AND 500),
  CONSTRAINT ck_extra_slot_self_grant_forbidden CHECK (granted_by <> beneficiary_user_id),
  CONSTRAINT ck_extra_slot_fifo_override CHECK (
    (fifo_override = false AND fifo_override_reason IS NULL)
    OR (fifo_override = true AND fifo_override_reason IS NOT NULL AND char_length(btrim(fifo_override_reason)) BETWEEN 1 AND 500)
  ),
  CONSTRAINT ck_extra_slot_original_fifo_pos CHECK (original_fifo_position IS NULL OR original_fifo_position >= 1),
  CONSTRAINT ck_extra_slot_revoke_metadata CHECK (
    (status = 'revoked' AND revoked_by IS NOT NULL AND revoked_by <> beneficiary_user_id AND revoked_reason IS NOT NULL AND char_length(btrim(revoked_reason)) BETWEEN 1 AND 500 AND released_at IS NOT NULL)
    OR (status <> 'revoked' AND revoked_by IS NULL AND revoked_reason IS NULL)
  ),
  CONSTRAINT ck_extra_slot_lifecycle_timestamps CHECK (
    (status = 'allocated' AND consumed_at IS NULL AND released_at IS NULL)
    OR (status = 'consumed' AND consumed_at IS NOT NULL AND released_at IS NULL)
    OR (status = 'released_cancelled' AND consumed_at IS NOT NULL AND released_at IS NOT NULL)
    OR (status IN ('revoked', 'released_withdrawn', 'released_rejected', 'voided_event_cancelled', 'expired') AND consumed_at IS NULL AND released_at IS NOT NULL)
  )
);

CREATE UNIQUE INDEX uq_extra_slot_active_participation
  ON event_extra_slot_allocations (participation_id)
  WHERE status IN ('allocated', 'consumed');

CREATE UNIQUE INDEX uq_extra_slot_active_event_beneficiary
  ON event_extra_slot_allocations (event_id, beneficiary_user_id)
  WHERE status IN ('allocated', 'consumed');

CREATE INDEX ix_extra_slot_event_status_created
  ON event_extra_slot_allocations (event_id, status, created_at DESC, id DESC);

CREATE INDEX ix_extra_slot_beneficiary
  ON event_extra_slot_allocations (beneficiary_user_id, created_at DESC, id DESC);
",
            )
            .await?;
        Ok(())
    }

    async fn down(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.get_connection()
            .execute_unprepared(
                r"
SET LOCAL lock_timeout = '5s';

DROP TABLE IF EXISTS event_extra_slot_allocations;
DROP TABLE IF EXISTS attendee_approval_priority_audits;
DROP TABLE IF EXISTS event_capacity_audits;

ALTER TABLE attendee_applications
  DROP CONSTRAINT IF EXISTS ck_aa_approval_rank_positive,
  DROP CONSTRAINT IF EXISTS ck_aa_approval_override_consistency,
  DROP CONSTRAINT IF EXISTS ck_aa_promotion_mode,
  DROP COLUMN IF EXISTS approval_priority_rank_at_decision,
  DROP COLUMN IF EXISTS approval_skipped_head_participation_id,
  DROP COLUMN IF EXISTS approval_override_reason,
  DROP COLUMN IF EXISTS approval_priority_overridden,
  DROP COLUMN IF EXISTS original_waitlist_position,
  DROP COLUMN IF EXISTS promotion_mode;

DROP INDEX IF EXISTS ix_ep_event_pending_priority;
ALTER TABLE event_participations
  DROP CONSTRAINT IF EXISTS ck_event_participations_capacity_source,
  DROP COLUMN IF EXISTS capacity_source;

ALTER TABLE events
  DROP CONSTRAINT IF EXISTS ck_events_venue_capacity_limit,
  DROP CONSTRAINT IF EXISTS ck_events_registered_count_total,
  DROP CONSTRAINT IF EXISTS ck_events_allocated_extra_nonneg,
  DROP CONSTRAINT IF EXISTS ck_events_extra_registered_nonneg,
  DROP CONSTRAINT IF EXISTS ck_events_general_registered_range;

ALTER TABLE events
  ADD CONSTRAINT ck_events_registered_count_range
    CHECK (registered_count >= 0 AND registered_count <= capacity) NOT VALID;
ALTER TABLE events VALIDATE CONSTRAINT ck_events_registered_count_range;

ALTER TABLE events
  DROP COLUMN IF EXISTS allocated_extra_count,
  DROP COLUMN IF EXISTS extra_registered_count,
  DROP COLUMN IF EXISTS general_registered_count,
  DROP COLUMN IF EXISTS venue_capacity_limit;
",
            )
            .await?;
        Ok(())
    }
}
