use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let db = manager.get_connection();

        db.execute_unprepared(
            r"SET LOCAL lock_timeout = '5s';

CREATE TABLE event_announcements (
    id                 BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    pid                UUID NOT NULL,
    event_id           BIGINT NOT NULL REFERENCES events(id) ON DELETE RESTRICT,
    author_user_id     BIGINT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    audience           TEXT NOT NULL,
    subject            TEXT NOT NULL,
    body_markdown      TEXT NOT NULL,
    email_dispatched   BOOLEAN NOT NULL DEFAULT TRUE,
    outbox_event_id    BIGINT REFERENCES outbox_events(id) ON DELETE SET NULL,
    created_at         TIMESTAMPTZ NOT NULL DEFAULT now(),

    CONSTRAINT uq_event_announcements_pid UNIQUE (pid),
    CONSTRAINT ck_event_announcements_audience CHECK (
        audience IN ('all_confirmed', 'confirmed_attendees', 'approved_speakers')
    ),
    CONSTRAINT ck_event_announcements_subject CHECK (
        char_length(subject) BETWEEN 3 AND 160
        AND subject = btrim(subject)
        AND position(chr(10) in subject) = 0
        AND position(chr(13) in subject) = 0
    ),
    CONSTRAINT ck_event_announcements_body CHECK (
        char_length(body_markdown) BETWEEN 10 AND 10000 AND body_markdown = btrim(body_markdown)
    )
);

CREATE INDEX ix_event_announcements_event_created
    ON event_announcements (event_id, created_at DESC, id DESC);

CREATE INDEX ix_event_announcements_event_audience_created
    ON event_announcements (event_id, audience, created_at DESC, id DESC);

CREATE INDEX ix_event_announcements_outbox
    ON event_announcements (outbox_event_id)
    WHERE outbox_event_id IS NOT NULL;

ALTER TABLE outbox_events DROP CONSTRAINT ck_outbox_events_type;
ALTER TABLE outbox_events ADD CONSTRAINT ck_outbox_events_type CHECK (
    event_type IN (
        'event.published',
        'event.cancelled',
        'event.schedule_changed',
        'event.reminder_24h',
        'event.announcement',
        'attendee_application.received',
        'attendee_application.reviewed',
        'waitlist.joined',
        'waitlist.promoted',
        'speaker_fallback.unavailable',
        'speaker_submission.received',
        'speaker_submission.reviewed',
        'speaker_submission.revoked',
        'speaker_submission.revision_requested',
        'extra_slot.allocated',
        'admin.stalled_pending_alert',
        'admin.finalize_reminder',
        'attendee_registration.revoked'
    )
) NOT VALID;
ALTER TABLE outbox_events VALIDATE CONSTRAINT ck_outbox_events_type;

ALTER TABLE outbox_events DROP CONSTRAINT ck_outbox_events_fanout_bound;
ALTER TABLE outbox_events ADD CONSTRAINT ck_outbox_events_fanout_bound CHECK (
    event_type NOT IN (
        'event.published',
        'event.cancelled',
        'event.schedule_changed',
        'event.reminder_24h',
        'event.announcement',
        'admin.stalled_pending_alert',
        'admin.finalize_reminder'
    )
    OR (fanout_upper_bound IS NOT NULL AND fanout_upper_bound >= 0)
) NOT VALID;
ALTER TABLE outbox_events VALIDATE CONSTRAINT ck_outbox_events_fanout_bound;

ALTER TABLE email_notifications DROP CONSTRAINT ck_email_notifications_type;
ALTER TABLE email_notifications ADD CONSTRAINT ck_email_notifications_type CHECK (
    notification_type IN (
        'event_published',
        'event_cancelled',
        'event_schedule_changed',
        'event_reminder_24h',
        'event_announcement',
        'attendee_application_received',
        'attendee_application_reviewed',
        'waitlist_joined',
        'waitlist_promoted',
        'speaker_fallback_unavailable',
        'speaker_submission_received',
        'speaker_submission_reviewed',
        'speaker_submission_revoked',
        'speaker_submission_revision_requested',
        'extra_slot_allocated',
        'admin_stalled_pending_alert',
        'admin_finalize_reminder',
        'attendee_registration_revoked'
    )
) NOT VALID;
ALTER TABLE email_notifications VALIDATE CONSTRAINT ck_email_notifications_type;",
        )
        .await?;

        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let db = manager.get_connection();

        db.execute_unprepared(
            r"SET LOCAL lock_timeout = '5s';

DROP TABLE IF EXISTS event_announcements;

DELETE FROM email_notifications WHERE notification_type = 'event_announcement';
DELETE FROM outbox_events WHERE event_type = 'event.announcement';

ALTER TABLE email_notifications DROP CONSTRAINT ck_email_notifications_type;
ALTER TABLE email_notifications ADD CONSTRAINT ck_email_notifications_type CHECK (
    notification_type IN (
        'event_published',
        'event_cancelled',
        'event_schedule_changed',
        'event_reminder_24h',
        'attendee_application_received',
        'attendee_application_reviewed',
        'waitlist_joined',
        'waitlist_promoted',
        'speaker_fallback_unavailable',
        'speaker_submission_received',
        'speaker_submission_reviewed',
        'speaker_submission_revoked',
        'speaker_submission_revision_requested',
        'extra_slot_allocated',
        'admin_stalled_pending_alert',
        'admin_finalize_reminder',
        'attendee_registration_revoked'
    )
) NOT VALID;
ALTER TABLE email_notifications VALIDATE CONSTRAINT ck_email_notifications_type;

ALTER TABLE outbox_events DROP CONSTRAINT ck_outbox_events_fanout_bound;
ALTER TABLE outbox_events ADD CONSTRAINT ck_outbox_events_fanout_bound CHECK (
    event_type NOT IN (
        'event.published',
        'event.cancelled',
        'event.schedule_changed',
        'event.reminder_24h',
        'admin.stalled_pending_alert',
        'admin.finalize_reminder'
    )
    OR (fanout_upper_bound IS NOT NULL AND fanout_upper_bound >= 0)
) NOT VALID;
ALTER TABLE outbox_events VALIDATE CONSTRAINT ck_outbox_events_fanout_bound;

ALTER TABLE outbox_events DROP CONSTRAINT ck_outbox_events_type;
ALTER TABLE outbox_events ADD CONSTRAINT ck_outbox_events_type CHECK (
    event_type IN (
        'event.published',
        'event.cancelled',
        'event.schedule_changed',
        'event.reminder_24h',
        'attendee_application.received',
        'attendee_application.reviewed',
        'waitlist.joined',
        'waitlist.promoted',
        'speaker_fallback.unavailable',
        'speaker_submission.received',
        'speaker_submission.reviewed',
        'speaker_submission.revoked',
        'speaker_submission.revision_requested',
        'extra_slot.allocated',
        'admin.stalled_pending_alert',
        'admin.finalize_reminder',
        'attendee_registration.revoked'
    )
) NOT VALID;
ALTER TABLE outbox_events VALIDATE CONSTRAINT ck_outbox_events_type;",
        )
        .await?;

        Ok(())
    }
}
