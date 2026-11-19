//! Leading-`user_id` composite index on `event_check_ins` for Admin attendance history & no-show
//! insights (`API-44`, `API-50..53`, `API-66`, `API-77`; Wave 1 Feature 4).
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

CREATE INDEX ix_event_check_ins_user_time
  ON event_check_ins (user_id, checked_in_at DESC, id DESC);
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

DROP INDEX IF EXISTS ix_event_check_ins_user_time;
",
            )
            .await?;
        Ok(())
    }
}
