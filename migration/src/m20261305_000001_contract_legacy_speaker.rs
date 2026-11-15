//! Schema contraction safe verification stub (design 16.3.1, 16.3.3 M5, 19.3.4).
//!
//! Contraction principle: irreversible schema contraction (dropping `events.speaker_id`
//! and legacy speaker tables) is deferred until data preservation, backup exports,
//! and verification gates pass.
//!
//! This migration verifies that all non-draft events with `speaker_id` have either
//! been properly backfilled into `event_participations` (as approved speakers) or
//! have an existing registered attendee record (documented collision case).
//! If any unmapped event is found, migration fails fast.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.get_connection()
            .execute_unprepared(
                r"
DO $$
DECLARE
  unmigrated_count integer;
BEGIN
  -- Verification check from SYSTEM_DESIGN §16.3.3 / §19.3.4:
  -- Ensure that all non-draft events with speaker_id have either an approved speaker participation
  -- or a registered attendee participation (documented collision case).
  SELECT count(*) INTO unmigrated_count
    FROM events e
   WHERE e.status <> 'draft' AND e.speaker_id IS NOT NULL
     AND NOT EXISTS (SELECT 1 FROM event_participations p
                      WHERE p.event_id = e.id AND p.user_id = e.speaker_id AND p.participation_type = 'speaker')
     AND NOT EXISTS (SELECT 1 FROM event_participations p
                      WHERE p.event_id = e.id AND p.user_id = e.speaker_id
                        AND p.participation_type = 'attendee' AND p.status = 'registered');

  IF unmigrated_count > 0 THEN
    RAISE EXCEPTION 'M5 contraction verification gate failed: % non-draft events have unmigrated speaker_id without valid participation record', unmigrated_count;
  END IF;

  -- Contraction verification passed. Schema contraction (dropping events.speaker_id) is deferred
  -- until all data preservation and verification gates pass in Milestone 5.
END $$;
",
            )
            .await?;
        Ok(())
    }

    async fn down(&self, _m: &SchemaManager) -> Result<(), DbErr> {
        // No-op: verification stub does not alter schema.
        Ok(())
    }
}
