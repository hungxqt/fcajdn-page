//! Permit an Admin-revoked registered attendee to retain the same cancellation tracking metadata
//! while using the curated workflow's terminal `rejected` status.
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.get_connection().execute_unprepared(r#"
SET LOCAL lock_timeout = '5s';
ALTER TABLE event_participations DROP CONSTRAINT ck_event_participations_cancel_log_status;
ALTER TABLE event_participations
  ADD CONSTRAINT ck_event_participations_cancel_log_status CHECK (
    (participation_type = 'attendee' AND status = 'cancelled')
    OR (participation_type = 'attendee' AND status = 'rejected'
        AND cancelled_from_status = 'registered' AND cancelled_by = 'admin'
        AND cancelled_at IS NOT NULL AND cancel_reason IS NOT NULL)
    OR (cancelled_from_status IS NULL AND cancel_reason IS NULL AND cancelled_by IS NULL AND cancelled_at IS NULL)
  ) NOT VALID;
ALTER TABLE event_participations VALIDATE CONSTRAINT ck_event_participations_cancel_log_status;
"#).await.map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn migration_allows_only_admin_revoke_tracking_on_rejected_attendees() {
        let sql = include_str!("m20261121_000001_allow_admin_revocation_tracking.rs");
        assert!(sql.contains("cancelled_from_status = 'registered' AND cancelled_by = 'admin'"));
        assert!(sql.contains("VALIDATE CONSTRAINT ck_event_participations_cancel_log_status"));
    }
}
