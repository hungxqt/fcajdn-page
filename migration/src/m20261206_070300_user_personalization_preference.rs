//! Personalized Event Recommendations (`P4-F06`): user opt-out column and discovery indexes.
//!
//! 1. Adds `users.personalization_enabled BOOLEAN NOT NULL DEFAULT true`.
//! 2. Adds partial covering indexes `idx_events_upcoming_published` and
//!    `idx_notif_prefs_user_active_follows` for candidate loading and series/topic follows.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

const UP_SQL: &str = r"
SET LOCAL lock_timeout = '5s';

ALTER TABLE users
  ADD COLUMN personalization_enabled BOOLEAN NOT NULL DEFAULT true;

CREATE INDEX IF NOT EXISTS idx_events_upcoming_published
  ON events (starts_at, id)
  WHERE status = 'published';

CREATE INDEX IF NOT EXISTS idx_notif_prefs_user_active_follows
  ON notification_preferences (user_id, series_id, topic_tag)
  WHERE email_enabled = true AND (series_id IS NOT NULL OR topic_tag IS NOT NULL);
";

const DOWN_SQL: &str = r"
SET LOCAL lock_timeout = '5s';

DROP INDEX IF EXISTS idx_notif_prefs_user_active_follows;
DROP INDEX IF EXISTS idx_events_upcoming_published;

ALTER TABLE users
  DROP COLUMN IF EXISTS personalization_enabled;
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
