//! Validate the widened checks after the preceding migration commits its catalog changes.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

const VALIDATE_CONSTRAINTS: &str = r"
SET LOCAL lock_timeout = '5s';

ALTER TABLE event_check_ins VALIDATE CONSTRAINT event_check_ins_method_check;

ALTER TABLE admin_audit_logs
  VALIDATE CONSTRAINT ck_admin_audit_logs_action,
  VALIDATE CONSTRAINT ck_admin_audit_logs_action_target_pair;
";

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.get_connection()
            .execute_unprepared(VALIDATE_CONSTRAINTS)
            .await?;
        Ok(())
    }

    async fn down(&self, _m: &SchemaManager) -> Result<(), DbErr> {
        // The preceding migration restores the old check definitions on rollback.
        Ok(())
    }
}
