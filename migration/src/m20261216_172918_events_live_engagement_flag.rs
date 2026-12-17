//! Per-event switch for live reactions and presence (`events.live_engagement_enabled`).
//!
//! Live reactions and presence had no organizer control: every published event accepted them.
//! The column defaults to `TRUE`, so existing events keep that behavior until an organizer turns
//! it off; the service layer also limits both to the live window (check-in opening to the end).

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

const UP_SQL: &str = r"
SET LOCAL lock_timeout = '5s';

ALTER TABLE events
  ADD COLUMN live_engagement_enabled BOOLEAN NOT NULL DEFAULT TRUE;
";

const DOWN_SQL: &str = r"
SET LOCAL lock_timeout = '5s';

ALTER TABLE events
  DROP COLUMN IF EXISTS live_engagement_enabled;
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
