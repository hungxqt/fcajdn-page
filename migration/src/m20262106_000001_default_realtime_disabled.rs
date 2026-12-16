//! Ensure `realtime.enabled` defaults to `FALSE` on both fresh and already-migrated databases
//! so SSE stays off until explicitly enabled by an administrator after production rollout checks.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

const UP_SQL: &str = r"
INSERT INTO system_feature_flags (key, enabled, description)
VALUES (
  'realtime.enabled',
  FALSE,
  'Master switch enabling or disabling SSE real-time updates across the entire platform.'
)
ON CONFLICT (key) DO UPDATE
  SET enabled = FALSE,
      updated_at = now();
";

const DOWN_SQL: &str = r"
UPDATE system_feature_flags
SET enabled = TRUE,
    updated_at = now()
WHERE key = 'realtime.enabled';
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
