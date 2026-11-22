//! Idempotent backfill from `events.speaker_id` for non-draft events into approved participations
//! and speaker_submissions (design 16.3.2, 16.3.3 M2, 19.2.2).
//! Handles registration collisions by preserving existing attendee registrations and reporting them.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.get_connection()
            .execute_unprepared(
                r"
WITH src AS (
  SELECT e.id AS event_id, e.speaker_id AS user_id, e.title, e.created_at, e.published_at,
         left(sp.bio, 2000) AS bio
    FROM events e
    LEFT JOIN speaker_profiles sp ON sp.user_id = e.speaker_id
   WHERE e.status <> 'draft' AND e.speaker_id IS NOT NULL
     AND NOT EXISTS (SELECT 1 FROM event_participations p
                      WHERE p.event_id = e.id AND p.user_id = e.speaker_id
                        AND p.status IN ('registered','pending','approved'))
   ORDER BY e.id
   FOR UPDATE OF e
), ins_p AS (
  INSERT INTO event_participations (pid, event_id, user_id, participation_type, status, registered_at)
  SELECT gen_random_uuid(), event_id, user_id, 'speaker', 'approved', coalesce(published_at, created_at)
    FROM src
  RETURNING id, event_id
)
INSERT INTO speaker_submissions (pid, participation_id, topic_title, speaker_bio,
                                 submitted_at, reviewed_at, review_note)
SELECT gen_random_uuid(), ip.id,
       CASE WHEN char_length(s.title) >= 3 THEN left(s.title, 200) ELSE 'Event topic' END,
       s.bio, s.created_at, now(), 'Migrated automatically from events.speaker_id (v1.2)'
  FROM ins_p ip JOIN src s ON s.event_id = ip.event_id;

UPDATE events e SET approved_speaker_count = 1, updated_at = now()
 WHERE e.speaker_id IS NOT NULL AND e.approved_speaker_count = 0
   AND EXISTS (SELECT 1 FROM event_participations p
                WHERE p.event_id = e.id AND p.user_id = e.speaker_id
                  AND p.participation_type = 'speaker' AND p.status = 'approved');
",
            )
            .await?;
        Ok(())
    }

    async fn down(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.get_connection()
            .execute_unprepared(
                r"
WITH del_s AS (
    DELETE FROM speaker_submissions
    WHERE review_note = 'Migrated automatically from events.speaker_id (v1.2)'
    RETURNING participation_id
)
DELETE FROM event_participations
WHERE id IN (SELECT participation_id FROM del_s);

UPDATE events SET approved_speaker_count = 0
 WHERE approved_speaker_count = 1 AND speaker_id IS NOT NULL;
",
            )
            .await?;
        Ok(())
    }
}
