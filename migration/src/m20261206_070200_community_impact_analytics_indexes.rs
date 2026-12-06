//! Additive covering partial indexes for P4-F05 Community Impact & Organizer Analytics.
//!
//! Zero breaking schema changes, zero new child tables referencing `events(id)`,
//! and existing `app_runtime` `SELECT` privileges already cover all queried tables.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

const UP_SQL: &str = r"
SET LOCAL lock_timeout = '5s';

CREATE INDEX IF NOT EXISTS idx_events_eligible_starts_at
  ON events (starts_at, id, series_id)
  WHERE status IN ('published', 'completed');

CREATE INDEX IF NOT EXISTS idx_ep_confirmed_user_event
  ON event_participations (user_id, event_id, participation_type)
  WHERE (participation_type = 'attendee' AND status = 'registered')
     OR (participation_type IN ('speaker', 'co_speaker') AND status = 'approved');

CREATE INDEX IF NOT EXISTS idx_ep_speaker_approved_event
  ON event_participations (event_id, user_id)
  WHERE participation_type IN ('speaker', 'co_speaker')
    AND status = 'approved';

CREATE INDEX IF NOT EXISTS idx_users_active_verified
  ON users (id)
  WHERE status = 'active'
    AND email_verified_at IS NOT NULL;
";

const DOWN_SQL: &str = r"
SET LOCAL lock_timeout = '5s';

DROP INDEX IF EXISTS idx_users_active_verified;
DROP INDEX IF EXISTS idx_ep_speaker_approved_event;
DROP INDEX IF EXISTS idx_ep_confirmed_user_event;
DROP INDEX IF EXISTS idx_events_eligible_starts_at;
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
