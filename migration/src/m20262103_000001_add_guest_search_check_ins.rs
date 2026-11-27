//! Allow online guest-search provenance and the corresponding append-only audit action.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

const UPDATE_AUDIT_CONSTRAINTS: &str = r"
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
      'venue_map.updated'{new_action}
    )
  ) NOT VALID,
  ADD CONSTRAINT ck_admin_audit_logs_action_target_pair CHECK (
    (action IN ('user.role_changed', 'user.suspended', 'user.reactivated', 'user.verified_by_admin') AND target_type = 'user')
    OR (action IN ('event.published', 'event.cancelled', 'event.draft_deleted', 'event.deleted', 'event.finalized', 'event.staff_assigned', 'event.staff_revoked', 'participation_restriction.lifted', 'qa.moderated', 'venue_map.updated'{new_action}) AND target_type = 'event')
    OR (action IN ('waitlist.promoted', 'attendee.manually_added', 'attendee.rejected', 'attendee.revoked') AND target_type = 'registration')
    OR (action IN ('speaker.rejected', 'speaker.revoked') AND target_type = 'speaker_submission')
    OR (action = 'policy.email_ownership_updated' AND target_type = 'policy')
    OR (action IN ('event_series.created', 'event_series.updated') AND target_type = 'event_series')
    OR (action = 'topic_request.moderated' AND target_type = 'topic_request')
  ) NOT VALID;
";

const UP_METHOD: &str = r"
SET LOCAL lock_timeout = '5s';

ALTER TABLE event_check_ins
  DROP CONSTRAINT event_check_ins_method_check,
  ADD CONSTRAINT event_check_ins_method_check CHECK (method IN ('qr', 'manual', 'manual_search')) NOT VALID;
";

const DOWN_METHOD: &str = r"
SET LOCAL lock_timeout = '5s';

UPDATE event_check_ins SET method = 'manual' WHERE method = 'manual_search';

ALTER TABLE event_check_ins
  DROP CONSTRAINT event_check_ins_method_check,
  ADD CONSTRAINT event_check_ins_method_check CHECK (method IN ('qr', 'manual'));
";

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        let sql = UPDATE_AUDIT_CONSTRAINTS.replace("{new_action}", ", 'check_in.recorded'");
        m.get_connection()
            .execute_unprepared(&format!("{UP_METHOD}{sql}"))
            .await?;
        Ok(())
    }

    async fn down(&self, m: &SchemaManager) -> Result<(), DbErr> {
        // Preserve historical audit rows. The restored constraints apply to new writes.
        let sql = UPDATE_AUDIT_CONSTRAINTS.replace("{new_action}", "");
        m.get_connection()
            .execute_unprepared(&format!("{DOWN_METHOD}{sql}"))
            .await?;
        Ok(())
    }
}
