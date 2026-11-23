//! Curated registration, Phase 1: schema, constraints and the event-domain data wipe
//! (`docs/improvements/curated-registration/implementation-plan.md`, sections 2.1, 2.2, 2.10,
//! `T-01` .. `T-05`, `T-10`).
//!
//! Forward-only. `down` refuses to run: the wipe cannot be reverted, rollback is
//! restore-from-backup (never a down-migration).
//!
//! # What the migration does, in order
//!
//! 1. **Wipe** (as the migration role, `app_owner` in production): deletes every event-domain
//!    table in dependency order (`attendee_applications` BEFORE `speaker_submissions`, Task 0
//!    finding B1). Kept: `users`, `user_avatars`, `account_verification_audits`,
//!    `email_ownership_policies(+audits)`, `notification_preferences`, `admin_audit_logs`,
//!    `speaker_profiles`, `speaker_applications`, `seaql_migrations`. The Loco job queue
//!    (`loco_queue.pg_loco_queue`, owned by `app_queue`) is NOT touched (Task 0 finding B2).
//! 2. Schema: new `events`, `users`, `event_participations`, `attendee_applications` and
//!    `speaker_submissions` columns; relaxed capacity constraints; per-type active unique
//!    indexes; full restated outbox / e-mail / audit allowlists.
//!
//! # Wipe guard (refinement of plan 2.10 guard 2)
//!
//! The wipe aborts with an error only when it would delete at least one row AND the environment
//! variable `EVENT_DATA_WIPE_CONFIRM` is not exactly `yes`. On an empty event domain (fresh
//! development, test and CI databases) it runs without the variable. In production the compose
//! `migrate` service passes `EVENT_DATA_WIPE_CONFIRM` through from the release environment.
//!
//! # Operator procedure (production / staging)
//!
//! 1. Stop the api and worker (`deploy/release.sh --maintenance` does this).
//! 2. Take a verified `pg_dump` (`deploy/backup.sh`; `release.sh` already writes
//!    `pre-migrate-*.dump`) and record its path in the release notes.
//! 3. Run the migration with `EVENT_DATA_WIPE_CONFIRM=yes`. Before deleting, the migration logs
//!    one line per object-storage key of every `event_banners` and `speaker_submission_files`
//!    row with `tracing` target `event_data_wipe` (`warn` level, field `object_key`, field
//!    `kind`). Capture them, for example:
//!    `docker compose ... run --rm migrate 2>&1 | grep event_data_wipe > orphaned-objects.log`.
//!    The objects are NOT deleted from the bucket; remove them from the log by hand or with a
//!    bucket lifecycle rule (leaving them is acceptable for test data).
//! 4. Purge leftover `OutboxDispatchWorker` / `SendEmailNotificationWorker` rows from the queue as
//!    `app_queue` (the runbook command tolerates a missing queue table on a cold deploy).

use sea_orm_migration::{prelude::*, sea_orm::Statement};

/// Event-domain tables in the order they are emptied (children before parents).
pub const WIPE_ORDER: [&str; 16] = [
    "event_check_ins",
    "event_tickets",
    "speaker_session_feedbacks",
    "event_feedbacks",
    "attendee_approval_priority_audits",
    "event_extra_slot_allocations",
    "event_capacity_audits",
    "attendee_applications",
    "speaker_submission_files",
    "speaker_submission_fallbacks",
    "speaker_submissions",
    "event_participations",
    "event_banners",
    "email_notifications",
    "outbox_events",
    "events",
];

/// Environment variable that confirms the wipe of a non-empty event domain.
pub const WIPE_CONFIRM_ENV: &str = "EVENT_DATA_WIPE_CONFIRM";

#[derive(DeriveMigrationName)]
pub struct Migration;

/// Number of rows the wipe would delete.
async fn rows_to_wipe(db: &impl ConnectionTrait) -> Result<i64, DbErr> {
    let union = WIPE_ORDER
        .iter()
        .map(|t| format!("SELECT count(*) AS n FROM {t}"))
        .collect::<Vec<_>>()
        .join(" UNION ALL ");
    let row = db
        .query_one_raw(Statement::from_string(
            db.get_database_backend(),
            format!("SELECT COALESCE(SUM(n), 0)::bigint AS total FROM ({union}) c"),
        ))
        .await?
        .ok_or_else(|| DbErr::Custom("wipe row count returned no row".to_string()))?;
    row.try_get::<i64>("", "total")
}

/// Log the object-storage keys the deleted rows referenced so an operator can clean the bucket.
async fn log_orphaned_object_keys(db: &impl ConnectionTrait) -> Result<(), DbErr> {
    for (kind, table) in [
        ("event_banner", "event_banners"),
        ("speaker_submission_file", "speaker_submission_files"),
    ] {
        let rows = db
            .query_all_raw(Statement::from_string(
                db.get_database_backend(),
                format!("SELECT object_key FROM {table} ORDER BY id"),
            ))
            .await?;
        for row in rows {
            let object_key: String = row.try_get("", "object_key")?;
            tracing::warn!(
                target: "event_data_wipe",
                kind,
                object_key = %object_key,
                "object-storage key orphaned by the event-data wipe"
            );
        }
    }
    Ok(())
}

async fn wipe_event_domain(db: &impl ConnectionTrait) -> Result<(), DbErr> {
    let total = rows_to_wipe(db).await?;
    if total > 0 {
        let confirmed = std::env::var(WIPE_CONFIRM_ENV).is_ok_and(|v| v == "yes");
        if !confirmed {
            return Err(DbErr::Custom(format!(
                "refusing to wipe {total} event-domain rows: set {WIPE_CONFIRM_ENV}=yes after \
                 taking a verified pg_dump (see the header of \
                 m20261120_123145_curated_registration_phase1)"
            )));
        }
        tracing::warn!(
            target: "event_data_wipe",
            rows = total,
            "wiping the event domain (curated registration phase 1)"
        );
        log_orphaned_object_keys(db).await?;
    }
    for table in WIPE_ORDER {
        db.execute_unprepared(&format!("DELETE FROM {table}"))
            .await?;
    }
    Ok(())
}

const SCHEMA_SQL: &str = r"
SET LOCAL lock_timeout = '5s';

-- ---------------------------------------------------------------------------------------------
-- events (plan 2.1, T-01)
-- ---------------------------------------------------------------------------------------------
ALTER TABLE events
  ADD COLUMN registration_opens_at       timestamptz,
  ADD COLUMN selection_criteria_note     text,
  ADD COLUMN finalized_at                timestamptz,
  ADD COLUMN finalized_by                bigint REFERENCES users(id) ON DELETE RESTRICT,
  ADD COLUMN finalize_reminder_sent_at   timestamptz;

-- The events table is empty after the wipe, so NOT NULL needs no backfill.
ALTER TABLE events ALTER COLUMN venue_capacity_limit SET NOT NULL;

ALTER TABLE events
  DROP CONSTRAINT ck_events_general_registered_range,
  DROP CONSTRAINT ck_events_approved_speaker_count_range,
  DROP CONSTRAINT ck_events_venue_capacity_limit;

ALTER TABLE events
  -- capacity is advisory: the room limit only has to cover the public target
  ADD CONSTRAINT ck_events_venue_capacity_limit CHECK (venue_capacity_limit >= capacity),
  ADD CONSTRAINT ck_events_venue_capacity_limit_range CHECK (venue_capacity_limit BETWEEN 1 AND 100000),
  -- the non-negativity halves of the dropped range constraints stay
  ADD CONSTRAINT ck_events_general_registered_nonneg CHECK (general_registered_count >= 0),
  ADD CONSTRAINT ck_events_registered_count_nonneg CHECK (registered_count >= 0),
  ADD CONSTRAINT ck_events_approved_speaker_count_nonneg CHECK (approved_speaker_count >= 0),
  -- registration_opens_at < registration_closes_at <= starts_at (<= starts_at is ck_events_deadlines)
  ADD CONSTRAINT ck_events_registration_window CHECK (
    registration_opens_at IS NULL OR registration_closes_at IS NULL
    OR registration_opens_at < registration_closes_at),
  ADD CONSTRAINT ck_events_speaker_deadline_order CHECK (
    NOT speaker_applications_enabled
    OR speaker_application_closes_at IS NULL
    OR registration_closes_at IS NULL
    OR speaker_application_closes_at <= registration_closes_at),
  ADD CONSTRAINT ck_events_selection_criteria_note CHECK (
    selection_criteria_note IS NULL OR char_length(selection_criteria_note) <= 2000),
  ADD CONSTRAINT ck_events_finalized_pair CHECK ((finalized_at IS NULL) = (finalized_by IS NULL));

-- ---------------------------------------------------------------------------------------------
-- users: shared applicant profile (plan 2.9, T-10). Nullable, validated in the application.
-- ---------------------------------------------------------------------------------------------
ALTER TABLE users
  ADD COLUMN occupation_status      varchar(16),
  ADD COLUMN school_name            varchar(200),
  ADD COLUMN cloud_experience_band  varchar(8),
  ADD COLUMN job_title              varchar(200),
  ADD COLUMN company_name           varchar(200),
  ADD COLUMN linkedin_url           varchar(512),
  ADD COLUMN facebook_url           varchar(512);

ALTER TABLE users
  ADD CONSTRAINT ck_users_occupation_status CHECK (
    occupation_status IS NULL OR occupation_status IN ('student', 'working')) NOT VALID,
  ADD CONSTRAINT ck_users_cloud_experience_band CHECK (
    cloud_experience_band IS NULL OR cloud_experience_band IN ('lt_1', '1_3', '3_5', 'gt_5')) NOT VALID,
  ADD CONSTRAINT ck_users_linkedin_url CHECK (
    linkedin_url IS NULL OR linkedin_url ~* '^https://[^[:space:]/?#][^[:space:]]*$') NOT VALID,
  ADD CONSTRAINT ck_users_facebook_url CHECK (
    facebook_url IS NULL OR facebook_url ~* '^https://[^[:space:]/?#][^[:space:]]*$') NOT VALID;
ALTER TABLE users VALIDATE CONSTRAINT ck_users_occupation_status;
ALTER TABLE users VALIDATE CONSTRAINT ck_users_cloud_experience_band;
ALTER TABLE users VALIDATE CONSTRAINT ck_users_linkedin_url;
ALTER TABLE users VALIDATE CONSTRAINT ck_users_facebook_url;

-- ---------------------------------------------------------------------------------------------
-- event_participations: cancel log, capacity_source, per-type active uniqueness (plan 2.2, 2.7)
-- ---------------------------------------------------------------------------------------------
ALTER TABLE event_participations
  ADD COLUMN cancelled_from_status  varchar(16),
  ADD COLUMN cancel_reason          text,
  ADD COLUMN cancelled_by           varchar(8);

ALTER TABLE event_participations
  ADD CONSTRAINT ck_event_participations_cancelled_from_status CHECK (
    cancelled_from_status IS NULL OR cancelled_from_status IN ('pending', 'registered')),
  ADD CONSTRAINT ck_event_participations_cancelled_by CHECK (
    cancelled_by IS NULL OR cancelled_by IN ('user', 'admin', 'system')),
  ADD CONSTRAINT ck_event_participations_cancel_reason CHECK (
    cancel_reason IS NULL OR char_length(btrim(cancel_reason)) BETWEEN 1 AND 500),
  ADD CONSTRAINT ck_event_participations_cancel_log_status CHECK (
    (participation_type = 'attendee' AND status = 'cancelled')
    OR (cancelled_from_status IS NULL AND cancel_reason IS NULL AND cancelled_by IS NULL));

-- T-01: registered/cancelled attendee rows carry NULL or 'general'; the extra-slot value is gone.
-- 'waitlisted' stays allowed in the status CHECK until Phase 2 (its capacity_source is NULL).
ALTER TABLE event_participations DROP CONSTRAINT ck_event_participations_capacity_source;
ALTER TABLE event_participations
  ADD CONSTRAINT ck_event_participations_capacity_source CHECK (
    (participation_type = 'speaker' AND capacity_source IS NULL)
    OR (
      participation_type = 'attendee'
      AND (
        (status IN ('registered', 'cancelled') AND (capacity_source IS NULL OR capacity_source = 'general'))
        OR (status IN ('waitlisted', 'pending', 'rejected') AND capacity_source IS NULL)
      )
    )
  );

DROP INDEX uq_event_participations_active;
CREATE UNIQUE INDEX uq_ep_active_attendee_per_event_user
  ON event_participations (event_id, user_id)
  WHERE participation_type = 'attendee' AND status IN ('registered', 'pending');
CREATE UNIQUE INDEX uq_ep_active_speaker_per_event_user
  ON event_participations (event_id, user_id)
  WHERE participation_type = 'speaker' AND status IN ('pending', 'revision_requested', 'approved');

-- ---------------------------------------------------------------------------------------------
-- attendee_applications (T-02) and speaker_submissions (T-05)
-- ---------------------------------------------------------------------------------------------
ALTER TABLE attendee_applications ADD COLUMN rejection_notified_at timestamptz;

ALTER TABLE attendee_applications
  DROP CONSTRAINT ck_attendee_applications_source_type,
  DROP CONSTRAINT ck_attendee_applications_source_pair;
ALTER TABLE attendee_applications
  ADD CONSTRAINT ck_attendee_applications_source_type CHECK (
    source_type IN ('direct', 'speaker_fallback', 'admin_added')),
  ADD CONSTRAINT ck_attendee_applications_source_pair CHECK (
    (source_type IN ('direct', 'admin_added') AND source_speaker_submission_id IS NULL)
    OR (source_type = 'speaker_fallback' AND source_speaker_submission_id IS NOT NULL));

ALTER TABLE speaker_submissions ADD COLUMN private_notes text;
ALTER TABLE speaker_submissions
  ADD CONSTRAINT ck_speaker_submissions_private_notes CHECK (
    private_notes IS NULL OR char_length(private_notes) <= 4000);

-- ---------------------------------------------------------------------------------------------
-- Full restated outbox / e-mail allowlists (T-01). Base: m20261119_000001 (registered last), NOT
-- m20261902 (it lacks the speaker revoke and revision types).
-- ---------------------------------------------------------------------------------------------
ALTER TABLE outbox_events DROP CONSTRAINT ck_outbox_events_type;
ALTER TABLE outbox_events
  ADD CONSTRAINT ck_outbox_events_type CHECK (
    event_type IN (
      'event.published',
      'event.cancelled',
      'event.schedule_changed',
      'event.reminder_24h',
      'attendee_application.received',
      'attendee_application.reviewed',
      'waitlist.joined',
      'waitlist.promoted',
      'speaker_fallback.unavailable',
      'speaker_submission.received',
      'speaker_submission.reviewed',
      'extra_slot.allocated',
      'admin.stalled_pending_alert',
      'speaker_submission.revoked',
      'speaker_submission.revision_requested',
      'admin.finalize_reminder',
      'attendee_registration.revoked'
    )
  );

ALTER TABLE outbox_events DROP CONSTRAINT ck_outbox_events_fanout_bound;
ALTER TABLE outbox_events
  ADD CONSTRAINT ck_outbox_events_fanout_bound CHECK (
    event_type NOT IN (
      'event.published',
      'event.cancelled',
      'event.schedule_changed',
      'event.reminder_24h',
      'admin.stalled_pending_alert',
      'admin.finalize_reminder'
    )
    OR (fanout_upper_bound IS NOT NULL AND fanout_upper_bound >= 0)
  );

ALTER TABLE email_notifications DROP CONSTRAINT ck_email_notifications_type;
ALTER TABLE email_notifications
  ADD CONSTRAINT ck_email_notifications_type CHECK (
    notification_type IN (
      'event_published',
      'event_cancelled',
      'event_schedule_changed',
      'event_reminder_24h',
      'attendee_application_received',
      'attendee_application_reviewed',
      'waitlist_joined',
      'waitlist_promoted',
      'speaker_fallback_unavailable',
      'speaker_submission_received',
      'speaker_submission_reviewed',
      'extra_slot_allocated',
      'admin_stalled_pending_alert',
      'speaker_submission_revoked',
      'speaker_submission_revision_requested',
      'admin_finalize_reminder',
      'attendee_registration_revoked'
    )
  );

-- ---------------------------------------------------------------------------------------------
-- admin_audit_logs (T-03): new actions; legacy actions stay allowed (append-only table).
-- ---------------------------------------------------------------------------------------------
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
      'policy.email_ownership_updated',
      'event.finalized',
      'attendee.manually_added',
      'attendee.revoked'
    )
  ) NOT VALID,
  ADD CONSTRAINT ck_admin_audit_logs_action_target_pair CHECK (
    (action IN ('user.role_changed', 'user.suspended', 'user.reactivated', 'user.verified_by_admin') AND target_type = 'user')
    OR (action IN ('event.published', 'event.cancelled', 'event.draft_deleted', 'event.deleted', 'event.finalized') AND target_type = 'event')
    OR (action IN ('waitlist.promoted', 'attendee.manually_added', 'attendee.revoked') AND target_type = 'registration')
    OR (action = 'policy.email_ownership_updated' AND target_type = 'policy')
  ) NOT VALID;
ALTER TABLE admin_audit_logs VALIDATE CONSTRAINT ck_admin_audit_logs_action;
ALTER TABLE admin_audit_logs VALIDATE CONSTRAINT ck_admin_audit_logs_action_target_pair;
";

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        let db = m.get_connection();
        wipe_event_domain(db).await?;
        db.execute_unprepared(SCHEMA_SQL).await?;
        Ok(())
    }

    async fn down(&self, _m: &SchemaManager) -> Result<(), DbErr> {
        Err(DbErr::Custom(
            "m20261120_123145_curated_registration_phase1 is forward-only: the event-data wipe \
             cannot be reverted, restore the pre-migration backup instead"
                .to_string(),
        ))
    }
}
