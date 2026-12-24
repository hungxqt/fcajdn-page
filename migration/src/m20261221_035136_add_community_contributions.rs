//! Community contribution ledger and leaderboard (ADR-057, design 4.2).
//!
//! Adds the effective-dated scoring rules (seeded with SPEC Part C section 2), the insert-only
//! ledger and its writer-lock/revision row, admin operations, backfill and reconcile runs, the
//! repair queue, evidence, the leaderboard opt-in and per-admin capability grants. Redefines the
//! `admin_audit_logs` action and action/target pair CHECKs with the `m20261218_061301` lists
//! (multi-account) plus the contribution actions and `policy.feature_switch_updated`, and the target type CHECK
//! with the `m20261206_060300` list plus `contribution_member` and `contribution_rule`. `down` drops
//! the new objects and restores those three CHECKs to the `m20261218_061301` state.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;
const UP_SQL: &str = r"
SET LOCAL lock_timeout = '5s';

-- Admin operations: one row per admin write, insert-only (design 4.2).
CREATE TABLE contribution_operations (
  id BIGSERIAL PRIMARY KEY,
  pid UUID NOT NULL UNIQUE DEFAULT gen_random_uuid(),
  operation_type TEXT NOT NULL,
  actor_user_id BIGINT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  idempotency_key UUID NOT NULL,
  request_hash CHAR(64) NOT NULL,
  member_user_id BIGINT NULL REFERENCES users(id) ON DELETE RESTRICT,
  event_id BIGINT NULL REFERENCES events(id) ON DELETE SET NULL,
  internal_reason TEXT NOT NULL,
  result JSONB NOT NULL,
  created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  CONSTRAINT ck_contribution_operations_type CHECK (
    operation_type IN ('manual_award', 'adjustment', 'reversal', 'replacement', 'credit_source', 'bulk_award', 'rule_version', 'rescore')
  ),
  CONSTRAINT ck_contribution_operations_request_hash CHECK (request_hash ~ '^[0-9a-f]{64}$'),
  CONSTRAINT ck_contribution_operations_internal_reason CHECK (char_length(btrim(internal_reason)) BETWEEN 5 AND 1000),
  CONSTRAINT ck_contribution_operations_result_object CHECK (jsonb_typeof(result) = 'object'),
  CONSTRAINT uq_contribution_operations_actor_key UNIQUE (actor_user_id, idempotency_key)
);

CREATE INDEX ix_contribution_operations_created ON contribution_operations (created_at DESC, id DESC);
CREATE INDEX ix_contribution_operations_member ON contribution_operations (member_user_id, created_at DESC) WHERE member_user_id IS NOT NULL;
CREATE INDEX ix_contribution_operations_event ON contribution_operations (event_id) WHERE event_id IS NOT NULL;

-- Effective-dated scoring rules, insert-only. The rule in force for a kind at time t is the row
-- with the greatest effective_from <= t.
CREATE TABLE contribution_rules (
  id BIGSERIAL PRIMARY KEY,
  pid UUID NOT NULL UNIQUE DEFAULT gen_random_uuid(),
  kind TEXT NOT NULL,
  points INT NULL,
  enabled BOOLEAN NOT NULL,
  effective_from TIMESTAMPTZ NOT NULL,
  created_by BIGINT NULL REFERENCES users(id) ON DELETE RESTRICT,
  operation_id BIGINT NULL REFERENCES contribution_operations(id) ON DELETE RESTRICT,
  reason TEXT NOT NULL,
  created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  CONSTRAINT ck_contribution_rules_kind CHECK (
    kind IN ('event_attendance', 'qa_question', 'topic_proposal', 'co_speaker_talk', 'speaker_talk', 'volunteer_task', 'organizer_duty', 'special_contribution')
  ),
  CONSTRAINT ck_contribution_rules_points_range CHECK (points IS NULL OR points BETWEEN 1 AND 1000),
  CONSTRAINT ck_contribution_rules_points_presence CHECK ((kind = 'special_contribution') = (points IS NULL)),
  CONSTRAINT ck_contribution_rules_reason CHECK (char_length(btrim(reason)) BETWEEN 5 AND 1000),
  CONSTRAINT uq_contribution_rules_kind_effective_from UNIQUE (kind, effective_from)
);

INSERT INTO contribution_rules (kind, points, enabled, effective_from, reason)
VALUES
  ('event_attendance', 10, TRUE, '2000-01-01 00:00:00+07', 'Initial scoring table (SPEC Part C section 2)'),
  ('qa_question', 2, TRUE, '2000-01-01 00:00:00+07', 'Initial scoring table (SPEC Part C section 2)'),
  ('topic_proposal', 5, TRUE, '2000-01-01 00:00:00+07', 'Initial scoring table (SPEC Part C section 2)'),
  ('co_speaker_talk', 30, TRUE, '2000-01-01 00:00:00+07', 'Initial scoring table (SPEC Part C section 2)'),
  ('speaker_talk', 50, TRUE, '2000-01-01 00:00:00+07', 'Initial scoring table (SPEC Part C section 2)'),
  ('volunteer_task', 25, TRUE, '2000-01-01 00:00:00+07', 'Initial scoring table (SPEC Part C section 2)'),
  ('organizer_duty', 40, TRUE, '2000-01-01 00:00:00+07', 'Initial scoring table (SPEC Part C section 2)'),
  ('special_contribution', NULL, TRUE, '2000-01-01 00:00:00+07', 'Initial scoring table (SPEC Part C section 2)');

-- Writer lock and revision counters (design 3.6, 4.3). One row, never deleted.
CREATE TABLE contribution_ledger_state (
  id SMALLINT PRIMARY KEY,
  revision BIGINT NOT NULL DEFAULT 0,
  public_revision BIGINT NOT NULL DEFAULT 0,
  updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  CONSTRAINT ck_contribution_ledger_state_singleton CHECK (id = 1),
  CONSTRAINT ck_contribution_ledger_state_counters CHECK (revision >= 0 AND public_revision >= 0 AND public_revision <= revision)
);

INSERT INTO contribution_ledger_state (id, revision, public_revision) VALUES (1, 0, 0);

-- Backfill and reconcile runs (design 4.9).
CREATE TABLE contribution_backfill_runs (
  id BIGSERIAL PRIMARY KEY,
  pid UUID NOT NULL UNIQUE DEFAULT gen_random_uuid(),
  mode TEXT NOT NULL,
  scope TEXT NOT NULL,
  status TEXT NOT NULL,
  triggered_by TEXT NOT NULL,
  resumed_from_run_id BIGINT NULL REFERENCES contribution_backfill_runs(id) ON DELETE RESTRICT,
  cursor JSONB NOT NULL DEFAULT '{}'::jsonb,
  stats JSONB NOT NULL DEFAULT '{}'::jsonb,
  error TEXT NULL,
  started_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  heartbeat_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  finished_at TIMESTAMPTZ NULL,
  CONSTRAINT ck_contribution_backfill_runs_mode CHECK (mode IN ('dry_run', 'apply', 'report', 'repair')),
  CONSTRAINT ck_contribution_backfill_runs_scope CHECK (scope IN ('all', 'recent')),
  CONSTRAINT ck_contribution_backfill_runs_status CHECK (status IN ('running', 'completed', 'failed', 'interrupted')),
  CONSTRAINT ck_contribution_backfill_runs_triggered_by CHECK (triggered_by IN ('cli', 'scheduler')),
  CONSTRAINT ck_contribution_backfill_runs_error_length CHECK (error IS NULL OR char_length(error) <= 2000),
  CONSTRAINT ck_contribution_backfill_runs_json_objects CHECK (jsonb_typeof(cursor) = 'object' AND jsonb_typeof(stats) = 'object')
);

CREATE UNIQUE INDEX uq_contribution_backfill_runs_one_running_writer
  ON contribution_backfill_runs (mode)
  WHERE status = 'running' AND mode IN ('apply', 'repair');
CREATE INDEX ix_contribution_backfill_runs_mode_started
  ON contribution_backfill_runs (mode, started_at DESC, id DESC);

-- Durable repair markers written by failed hooks (design 3.9, 4.6). A work queue, not history.
CREATE TABLE contribution_reconcile_queue (
  id BIGSERIAL PRIMARY KEY,
  scope_type TEXT NOT NULL,
  scope_id BIGINT NOT NULL,
  hook TEXT NOT NULL,
  error_code TEXT NULL,
  enqueued_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  CONSTRAINT ck_contribution_reconcile_queue_scope_type CHECK (scope_type IN ('event', 'topic')),
  CONSTRAINT ck_contribution_reconcile_queue_hook CHECK (
    hook IN ('event_completed', 'check_in_synced', 'volunteer_completed', 'qa_moderated', 'topic_moderated')
  ),
  CONSTRAINT ck_contribution_reconcile_queue_error_code CHECK (error_code IS NULL OR char_length(error_code) <= 64)
);

CREATE INDEX ix_contribution_reconcile_queue_scope ON contribution_reconcile_queue (scope_type, scope_id);

-- The ledger: insert-only (design 4.2, 4.3).
CREATE TABLE contribution_entries (
  id BIGSERIAL PRIMARY KEY,
  pid UUID NOT NULL UNIQUE DEFAULT gen_random_uuid(),
  member_user_id BIGINT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  entry_type TEXT NOT NULL,
  kind TEXT NOT NULL,
  points INT NOT NULL,
  source_type TEXT NULL,
  source_id BIGINT NULL,
  source_generation INT NULL,
  event_id BIGINT NULL REFERENCES events(id) ON DELETE SET NULL,
  event_pid UUID NULL,
  event_title_snapshot TEXT NULL,
  contributed_at TIMESTAMPTZ NOT NULL,
  recorded_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  public_description TEXT NULL,
  internal_reason TEXT NULL,
  system_reason TEXT NULL,
  origin TEXT NOT NULL,
  created_by_user_id BIGINT NULL REFERENCES users(id) ON DELETE RESTRICT,
  operation_id BIGINT NULL REFERENCES contribution_operations(id) ON DELETE RESTRICT,
  rule_id BIGINT NULL REFERENCES contribution_rules(id) ON DELETE RESTRICT,
  reverses_entry_id BIGINT NULL UNIQUE REFERENCES contribution_entries(id) ON DELETE RESTRICT,
  replaces_entry_id BIGINT NULL REFERENCES contribution_entries(id) ON DELETE RESTRICT,
  backfill_run_id BIGINT NULL REFERENCES contribution_backfill_runs(id) ON DELETE RESTRICT,
  revision BIGINT NOT NULL,
  CONSTRAINT ck_contribution_entries_entry_type CHECK (entry_type IN ('award', 'adjustment', 'reversal')),
  CONSTRAINT ck_contribution_entries_kind CHECK (
    kind IN ('event_attendance', 'qa_question', 'topic_proposal', 'co_speaker_talk', 'speaker_talk', 'volunteer_task', 'organizer_duty', 'special_contribution', 'adjustment')
  ),
  CONSTRAINT ck_contribution_entries_points CHECK (points <> 0 AND points BETWEEN -100000 AND 100000),
  CONSTRAINT ck_contribution_entries_shape CHECK (
    (entry_type = 'award' AND points > 0 AND kind <> 'adjustment')
    OR (entry_type = 'adjustment' AND kind = 'adjustment')
    OR entry_type = 'reversal'
  ),
  CONSTRAINT ck_contribution_entries_source_type CHECK (
    source_type IS NULL OR source_type IN ('event_check_in', 'event_participation', 'volunteer_assignment', 'event_question', 'topic_request')
  ),
  CONSTRAINT ck_contribution_entries_source_pair CHECK ((source_type IS NULL) = (source_id IS NULL)),
  CONSTRAINT ck_contribution_entries_source_generation CHECK (
    ((entry_type = 'award' AND source_type IS NOT NULL) = (source_generation IS NOT NULL))
    AND (source_generation IS NULL OR source_generation >= 1)
  ),
  CONSTRAINT ck_contribution_entries_event_pid CHECK (event_id IS NULL OR event_pid IS NOT NULL),
  CONSTRAINT ck_contribution_entries_title_length CHECK (event_title_snapshot IS NULL OR char_length(event_title_snapshot) <= 300),
  CONSTRAINT ck_contribution_entries_public_description_length CHECK (public_description IS NULL OR char_length(public_description) <= 280),
  CONSTRAINT ck_contribution_entries_internal_reason_length CHECK (internal_reason IS NULL OR char_length(internal_reason) <= 1000),
  CONSTRAINT ck_contribution_entries_system_reason CHECK (
    system_reason IS NULL OR system_reason IN (
      'event_completed', 'check_in_synced', 'volunteer_completed', 'qa_moderated', 'topic_moderated',
      'event_deleted', 'tier_superseded', 'source_invalidated', 'admin_tier_change', 'reconcile_repair',
      'backfill', 'rescore'
    )
  ),
  CONSTRAINT ck_contribution_entries_origin CHECK (origin IN ('system', 'backfill', 'admin')),
  CONSTRAINT ck_contribution_entries_admin_creator CHECK ((origin = 'admin') = (created_by_user_id IS NOT NULL)),
  CONSTRAINT ck_contribution_entries_admin_operation CHECK (origin <> 'admin' OR operation_id IS NOT NULL),
  CONSTRAINT ck_contribution_entries_reversal_link CHECK ((entry_type = 'reversal') = (reverses_entry_id IS NOT NULL)),
  CONSTRAINT ck_contribution_entries_backfill_run CHECK ((origin = 'backfill') = (backfill_run_id IS NOT NULL)),
  CONSTRAINT ck_contribution_entries_revision CHECK (revision >= 1)
);

CREATE UNIQUE INDEX uq_contribution_entries_source_generation
  ON contribution_entries (source_type, source_id, kind, source_generation)
  WHERE entry_type = 'award' AND source_type IS NOT NULL;
CREATE INDEX ix_contribution_entries_member_contributed
  ON contribution_entries (member_user_id, contributed_at, id)
  INCLUDE (points, entry_type, kind, event_pid, revision);
CREATE INDEX ix_contribution_entries_contributed_member
  ON contribution_entries (contributed_at, member_user_id)
  INCLUDE (id, points, event_pid, revision);
CREATE INDEX ix_contribution_entries_source
  ON contribution_entries (source_type, source_id, kind, id);
CREATE INDEX ix_contribution_entries_event_pid
  ON contribution_entries (event_pid)
  WHERE event_pid IS NOT NULL;
CREATE INDEX ix_contribution_entries_event_id
  ON contribution_entries (event_id)
  WHERE event_id IS NOT NULL;
CREATE INDEX ix_contribution_entries_operation
  ON contribution_entries (operation_id)
  WHERE operation_id IS NOT NULL;
CREATE INDEX ix_contribution_entries_revision
  ON contribution_entries (revision);

-- Evidence for admin operations: private files or https references that are never fetched.
CREATE TABLE contribution_evidence (
  id BIGSERIAL PRIMARY KEY,
  pid UUID NOT NULL UNIQUE DEFAULT gen_random_uuid(),
  uploaded_by BIGINT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  operation_id BIGINT NULL REFERENCES contribution_operations(id) ON DELETE RESTRICT,
  evidence_type TEXT NOT NULL,
  url TEXT NULL,
  object_key TEXT NULL UNIQUE,
  original_filename TEXT NULL,
  content_type TEXT NULL,
  size_bytes BIGINT NULL,
  sha256 CHAR(64) NULL,
  status TEXT NOT NULL,
  expires_at TIMESTAMPTZ NULL,
  created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  attached_at TIMESTAMPTZ NULL,
  CONSTRAINT ck_contribution_evidence_type CHECK (evidence_type IN ('file', 'url')),
  CONSTRAINT ck_contribution_evidence_url CHECK (
    ((evidence_type = 'url') = (url IS NOT NULL))
    AND (url IS NULL OR (char_length(url) <= 2048 AND url LIKE 'https://%'))
  ),
  CONSTRAINT ck_contribution_evidence_object_key CHECK ((evidence_type = 'file') = (object_key IS NOT NULL)),
  CONSTRAINT ck_contribution_evidence_file_fields CHECK (
    evidence_type <> 'file' OR (content_type IS NOT NULL AND size_bytes IS NOT NULL AND sha256 IS NOT NULL)
  ),
  CONSTRAINT ck_contribution_evidence_filename_length CHECK (original_filename IS NULL OR char_length(original_filename) <= 255),
  CONSTRAINT ck_contribution_evidence_content_type CHECK (content_type IS NULL OR content_type IN ('application/pdf', 'image/webp')),
  CONSTRAINT ck_contribution_evidence_size CHECK (size_bytes IS NULL OR size_bytes BETWEEN 1 AND 10485760),
  CONSTRAINT ck_contribution_evidence_sha256 CHECK (sha256 IS NULL OR sha256 ~ '^[0-9a-f]{64}$'),
  CONSTRAINT ck_contribution_evidence_status CHECK (status IN ('pending', 'attached', 'expired')),
  CONSTRAINT ck_contribution_evidence_attached CHECK ((status = 'attached') = (operation_id IS NOT NULL)),
  CONSTRAINT ck_contribution_evidence_pending_expiry CHECK (status <> 'pending' OR expires_at IS NOT NULL)
);

CREATE INDEX ix_contribution_evidence_pending
  ON contribution_evidence (expires_at, id)
  WHERE status = 'pending';
CREATE INDEX ix_contribution_evidence_operation
  ON contribution_evidence (operation_id)
  WHERE operation_id IS NOT NULL;

-- Leaderboard opt-in, kept out of users. A missing row means not opted in.
CREATE TABLE member_leaderboard_settings (
  user_id BIGINT PRIMARY KEY REFERENCES users(id) ON DELETE RESTRICT,
  opted_in BOOLEAN NOT NULL DEFAULT FALSE,
  opted_in_at TIMESTAMPTZ NULL,
  updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  CONSTRAINT ck_member_leaderboard_settings_opted_in_at CHECK (NOT opted_in OR opted_in_at IS NOT NULL)
);

CREATE INDEX ix_member_leaderboard_settings_opted_in
  ON member_leaderboard_settings (user_id)
  WHERE opted_in;

-- Per-admin contribution capabilities, granted and revoked by operators only (design 3.5).
CREATE TABLE admin_capability_grants (
  id BIGSERIAL PRIMARY KEY,
  pid UUID NOT NULL UNIQUE DEFAULT gen_random_uuid(),
  user_id BIGINT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  capability TEXT NOT NULL,
  granted_via TEXT NOT NULL,
  grant_reason TEXT NOT NULL,
  granted_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  revoked_at TIMESTAMPTZ NULL,
  revoked_via TEXT NULL,
  revoke_reason TEXT NULL,
  CONSTRAINT ck_admin_capability_grants_capability CHECK (
    capability IN ('contributions.view', 'contributions.manage', 'contributions.configure')
  ),
  CONSTRAINT ck_admin_capability_grants_granted_via CHECK (granted_via = 'cli'),
  CONSTRAINT ck_admin_capability_grants_grant_reason CHECK (char_length(btrim(grant_reason)) BETWEEN 5 AND 1000),
  CONSTRAINT ck_admin_capability_grants_revoked_via CHECK (revoked_via IS NULL OR revoked_via IN ('cli', 'role_changed')),
  CONSTRAINT ck_admin_capability_grants_revocation CHECK (
    ((revoked_at IS NULL) = (revoked_via IS NULL))
    AND ((revoked_at IS NULL) = (revoke_reason IS NULL))
    AND (revoke_reason IS NULL OR char_length(revoke_reason) <= 1000)
  )
);

CREATE UNIQUE INDEX uq_admin_capability_grants_active
  ON admin_capability_grants (user_id, capability)
  WHERE revoked_at IS NULL;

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
      'policy.multi_account_updated',
      'event_series.created',
      'event_series.updated',
      'topic_request.moderated',
      'topic_request.merged',
      'qa.moderated',
      'venue_map.updated',
      'check_in.recorded',
      'check_in.offline_discarded',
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
      'community_resource.report_resolved',
      'contribution.recorded',
      'contribution.adjusted',
      'contribution.reversed',
      'contribution.replaced',
      'contribution.source_credited',
      'contribution.bulk_awarded',
      'contribution_rule.versioned',
      'contribution.rescored',
      'policy.feature_switch_updated'
    )
  ) NOT VALID,
  ADD CONSTRAINT ck_admin_audit_logs_action_target_pair CHECK (
    (action IN ('user.role_changed', 'user.suspended', 'user.reactivated', 'user.verified_by_admin') AND target_type = 'user')
    OR (action IN ('event.published', 'event.cancelled', 'event.draft_deleted', 'event.deleted', 'event.finalized', 'event.staff_assigned', 'event.staff_revoked', 'event.rsvp_reconfirmation_policy_updated', 'event.prep_template_applied', 'event.prep_task_created', 'event.prep_task_updated', 'event.prep_task_deleted', 'event.prep_tasks_reordered', 'event.sponsors_updated', 'lab_checklist.updated', 'participation_restriction.lifted', 'qa.moderated', 'venue_map.updated', 'check_in.recorded', 'check_in.offline_discarded', 'kiosk.config_updated', 'kiosk.session_locked', 'kiosk.session_unlocked', 'badge.roster_exported') AND target_type = 'event')
    OR (action IN ('waitlist.promoted', 'attendee.manually_added', 'attendee.rejected', 'attendee.revoked', 'attendee.rsvp_auto_released') AND target_type = 'registration')
    OR (action IN ('speaker.rejected', 'speaker.revoked', 'slide.public_access_updated') AND target_type = 'speaker_submission')
    OR (action IN ('policy.email_ownership_updated', 'policy.realtime_feature_flags_updated', 'policy.multi_account_updated', 'policy.feature_switch_updated') AND target_type = 'policy')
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
    OR (action IN ('contribution.recorded', 'contribution.adjusted', 'contribution.reversed', 'contribution.replaced', 'contribution.source_credited') AND target_type = 'contribution_member')
    OR (action = 'contribution.bulk_awarded' AND target_type = 'event')
    OR (action IN ('contribution_rule.versioned', 'contribution.rescored') AND target_type = 'contribution_rule')
  ) NOT VALID;

ALTER TABLE admin_audit_logs VALIDATE CONSTRAINT ck_admin_audit_logs_action;
ALTER TABLE admin_audit_logs VALIDATE CONSTRAINT ck_admin_audit_logs_action_target_pair;

ALTER TABLE admin_audit_logs DROP CONSTRAINT ck_admin_audit_logs_target_type;
ALTER TABLE admin_audit_logs
  ADD CONSTRAINT ck_admin_audit_logs_target_type CHECK (
    target_type IN ('user', 'event', 'registration', 'speaker_submission', 'policy', 'event_series', 'topic_request', 'event_photo', 'lucky_draw', 'event_poll', 'lab_checklist_template', 'referral_code', 'prep_template', 'sponsor', 'chatops_endpoint', 'volunteer_role', 'volunteer_assignment', 'community_resource', 'contribution_member', 'contribution_rule')
  ) NOT VALID;
ALTER TABLE admin_audit_logs VALIDATE CONSTRAINT ck_admin_audit_logs_target_type;
";

const DOWN_SQL: &str = r"
SET LOCAL lock_timeout = '5s';

DROP TABLE IF EXISTS admin_capability_grants;
DROP TABLE IF EXISTS member_leaderboard_settings;
DROP TABLE IF EXISTS contribution_evidence;
DROP TABLE IF EXISTS contribution_entries;
DROP TABLE IF EXISTS contribution_reconcile_queue;
DROP TABLE IF EXISTS contribution_backfill_runs;
DROP TABLE IF EXISTS contribution_ledger_state;
DROP TABLE IF EXISTS contribution_rules;
DROP TABLE IF EXISTS contribution_operations;

DELETE FROM admin_audit_logs
 WHERE action IN (
   'contribution.recorded',
   'contribution.adjusted',
   'contribution.reversed',
   'contribution.replaced',
   'contribution.source_credited',
   'contribution.bulk_awarded',
   'contribution_rule.versioned',
   'contribution.rescored',
   'policy.feature_switch_updated'
 );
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
      'policy.multi_account_updated',
      'event_series.created',
      'event_series.updated',
      'topic_request.moderated',
      'topic_request.merged',
      'qa.moderated',
      'venue_map.updated',
      'check_in.recorded',
      'check_in.offline_discarded',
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
    OR (action IN ('event.published', 'event.cancelled', 'event.draft_deleted', 'event.deleted', 'event.finalized', 'event.staff_assigned', 'event.staff_revoked', 'event.rsvp_reconfirmation_policy_updated', 'event.prep_template_applied', 'event.prep_task_created', 'event.prep_task_updated', 'event.prep_task_deleted', 'event.prep_tasks_reordered', 'event.sponsors_updated', 'lab_checklist.updated', 'participation_restriction.lifted', 'qa.moderated', 'venue_map.updated', 'check_in.recorded', 'check_in.offline_discarded', 'kiosk.config_updated', 'kiosk.session_locked', 'kiosk.session_unlocked', 'badge.roster_exported') AND target_type = 'event')
    OR (action IN ('waitlist.promoted', 'attendee.manually_added', 'attendee.rejected', 'attendee.revoked', 'attendee.rsvp_auto_released') AND target_type = 'registration')
    OR (action IN ('speaker.rejected', 'speaker.revoked', 'slide.public_access_updated') AND target_type = 'speaker_submission')
    OR (action IN ('policy.email_ownership_updated', 'policy.realtime_feature_flags_updated', 'policy.multi_account_updated') AND target_type = 'policy')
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

ALTER TABLE admin_audit_logs DROP CONSTRAINT ck_admin_audit_logs_target_type;
ALTER TABLE admin_audit_logs
  ADD CONSTRAINT ck_admin_audit_logs_target_type CHECK (
    target_type IN ('user', 'event', 'registration', 'speaker_submission', 'policy', 'event_series', 'topic_request', 'event_photo', 'lucky_draw', 'event_poll', 'lab_checklist_template', 'referral_code', 'prep_template', 'sponsor', 'chatops_endpoint', 'volunteer_role', 'volunteer_assignment', 'community_resource')
  ) NOT VALID;
ALTER TABLE admin_audit_logs VALIDATE CONSTRAINT ck_admin_audit_logs_target_type;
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
