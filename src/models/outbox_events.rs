//! Transactional outbox (design 6.9, 10.4). Rows are written by the publish transaction and
//! processed by `OutboxDispatchWorker` under a lease (`lease_token`, `lease_expires_at`). The
//! claim/renew/complete SQL lives in `services::outbox`; this module holds the entity wrapper,
//! the status enum and the key helpers.

use std::str::FromStr;

use loco_rs::prelude::*;

pub use super::_entities::outbox_events::{self, ActiveModel, Column, Entity, Model};
use crate::errors::AppError;
use crate::models::email_notifications::{ApplicationDecision, SpeakerReviewDecision};
use sea_orm::{ConnectionTrait, DbBackend, FromQueryResult, Statement, Value};

fn stmt(sql: &str, values: Vec<Value>) -> Statement {
    Statement::from_sql_and_values(DbBackend::Postgres, sql, values)
}

/// Event type for published event announcements (`ck_outbox_events_type`).
pub const EVENT_PUBLISHED: &str = "event.published";
/// Event type for attendee application received notifications (`ck_outbox_events_type`).
pub const ATTENDEE_APPLICATION_RECEIVED: &str = "attendee_application.received";
/// Event type for attendee application reviewed notifications (`ck_outbox_events_type`).
pub const ATTENDEE_APPLICATION_REVIEWED: &str = "attendee_application.reviewed";
pub const ATTENDEE_REGISTRATION_REVOKED: &str = "attendee_registration.revoked";
/// Event type for cancelled event notifications (`ck_outbox_events_type`, Wave 1 Feature 1).
pub const EVENT_CANCELLED: &str = "event.cancelled";
/// Event type for event schedule/venue change notifications (`ck_outbox_events_type`, Wave 1 Feature 1).
pub const EVENT_SCHEDULE_CHANGED: &str = "event.schedule_changed";
/// Event type for 24-hour pre-event reminder notifications (`ck_outbox_events_type`, Wave 1 Feature 3).
pub const EVENT_REMINDER_24H: &str = "event.reminder_24h";
/// Event type for pre-event RSVP reconfirmation dispatch (`ck_outbox_events_type`, P1-F04).
pub const EVENT_RSVP_RECONFIRMATION_OPEN: &str = "event.rsvp_reconfirmation_open";
/// Event type for speaker submission received notifications (`ck_outbox_events_type`, Wave 1 Feature 1).
pub const SPEAKER_SUBMISSION_RECEIVED: &str = "speaker_submission.received";
/// Event type for speaker submission reviewed notifications (`ck_outbox_events_type`, Wave 1 Feature 1).
pub const SPEAKER_SUBMISSION_REVIEWED: &str = "speaker_submission.reviewed";
/// Event type for speaker submission revoked notifications (`ck_outbox_events_type`, Wave 2 F10).
pub const SPEAKER_SUBMISSION_REVOKED: &str = "speaker_submission.revoked";
/// Event type for speaker submission revision-requested notifications (`ck_outbox_events_type`, Wave 2 F10).
pub const SPEAKER_SUBMISSION_REVISION_REQUESTED: &str = "speaker_submission.revision_requested";
/// Event type for co-speaker invitation notifications (`ck_outbox_events_type`, Wave 5 Finding 31).
pub const CO_SPEAKER_INVITED: &str = "co_speaker.invited";
pub const EVENT_ANNOUNCEMENT: &str = "event.announcement";
pub const EVENT_POST_EVENT_FOLLOWUP: &str = "event.post_event_followup";
pub const VOLUNTEER_APPLICATION_RECEIVED: &str = "volunteer.application_received";
pub const VOLUNTEER_ASSIGNMENT_REVIEWED: &str = "volunteer.assignment_reviewed";
pub const VOLUNTEER_ASSIGNMENT_COMPLETED: &str = "volunteer.assignment_completed";
pub const VOLUNTEER_REMINDER: &str = "volunteer.reminder";
/// Event type for community topic request status transitions (`P4-F03`).
pub const TOPIC_REQUEST_STATUS_CHANGED: &str = "topic_request.status_changed";
pub const AGGREGATE_EVENT_ANNOUNCEMENT: &str = "event_announcement";

/// Deduplication key for `event.announcement` outbox rows (`event_announcement:<announcement_id>`).
#[must_use]
pub fn event_announcement_dedupe_key(announcement_id: i64) -> String {
    format!("event_announcement:{announcement_id}")
}

/// Deduplication key for `event.post_event_followup` outbox rows (`event.post_event_followup:<event_id>`).
#[must_use]
pub fn event_post_event_followup_dedupe_key(event_id: i64) -> String {
    format!("{EVENT_POST_EVENT_FOLLOWUP}:{event_id}")
}
pub const ADMIN_FINALIZE_REMINDER: &str = "admin.finalize_reminder";
/// `aggregate_type` of an event row.
pub const AGGREGATE_EVENT: &str = "event";
/// `aggregate_type` of an attendee application row.
pub const AGGREGATE_ATTENDEE_APPLICATION: &str = "attendee_application";
/// `aggregate_type` of a speaker submission row (Wave 1 Feature 1).
pub const AGGREGATE_SPEAKER_SUBMISSION: &str = "speaker_submission";
/// `aggregate_type` of a co-speaker invitation row (Wave 5 Finding 31).
pub const AGGREGATE_CO_SPEAKER: &str = "co_speaker";
/// `aggregate_type` of a volunteer assignment row (`P4-F04`).
pub const AGGREGATE_VOLUNTEER_ASSIGNMENT: &str = "volunteer_assignment";
/// `aggregate_type` of a community topic request row (`P4-F03`).
pub const AGGREGATE_TOPIC_REQUEST: &str = "topic_request";
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutboxStatus {
    Pending,
    Processing,
    Processed,
    Failed,
}

impl OutboxStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Processing => "processing",
            Self::Processed => "processed",
            Self::Failed => "failed",
        }
    }
}

impl FromStr for OutboxStatus {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "pending" => Ok(Self::Pending),
            "processing" => Ok(Self::Processing),
            "processed" => Ok(Self::Processed),
            "failed" => Ok(Self::Failed),
            other => Err(AppError::Internal(format!(
                "unknown outbox status in database: {other}"
            ))),
        }
    }
}

/// `dedupe_key` of the outbox row of a published event: `event.published:<event id>`.
#[must_use]
pub fn event_published_dedupe_key(event_id: i64) -> String {
    format!("{EVENT_PUBLISHED}:{event_id}")
}

/// `dedupe_key` of the outbox row for a submitted attendee application:
/// `attendee_application_received:<application id>` (design 10.15).
#[must_use]
pub fn attendee_application_received_dedupe_key(application_id: i64) -> String {
    format!("attendee_application_received:{application_id}")
}

/// `dedupe_key` of the outbox row for a reviewed attendee application:
/// `attendee_application_reviewed:<application id>:<approved|rejected>` (design 10.15).
#[must_use]
pub fn attendee_application_reviewed_dedupe_key(application_id: i64, decision: &str) -> String {
    format!("attendee_application_reviewed:{application_id}:{decision}")
}

/// `dedupe_key` of the outbox row for a submitted speaker proposal:
/// `speaker_submission_received:<submission id>`.
#[must_use]
pub fn speaker_submission_received_dedupe_key(submission_id: i64) -> String {
    format!("speaker_submission_received:{submission_id}")
}

/// `dedupe_key` of the outbox row for a reviewed speaker proposal:
/// `speaker_submission_reviewed:<submission id>:<approved|rejected>`.
#[must_use]
pub fn speaker_submission_reviewed_dedupe_key(submission_id: i64, decision: &str) -> String {
    format!("speaker_submission_reviewed:{submission_id}:{decision}")
}

/// `dedupe_key` of the outbox row of a cancelled event: `event.cancelled:<event id>`.
#[must_use]
pub fn event_cancelled_dedupe_key(event_id: i64) -> String {
    format!("{EVENT_CANCELLED}:{event_id}")
}

/// `dedupe_key` of the outbox row of an event schedule/venue change:
/// `event.schedule_changed:<event id>:<schedule_revision>`.
#[must_use]
pub fn event_schedule_changed_dedupe_key(event_id: i64, schedule_revision: i32) -> String {
    format!("{EVENT_SCHEDULE_CHANGED}:{event_id}:{schedule_revision}")
}

/// `dedupe_key` of the outbox row of a 24-hour pre-event reminder:
/// `event.reminder_24h:<event id>`.
#[must_use]
pub fn event_reminder_24h_dedupe_key(event_id: i64) -> String {
    format!("{EVENT_REMINDER_24H}:{event_id}")
}

/// `dedupe_key` of the outbox row for RSVP reconfirmation open fan-out:
/// `event.rsvp_reconfirmation_open:<event_id>:<schedule_revision>`.
#[must_use]
pub fn event_rsvp_reconfirmation_open_dedupe_key(event_id: i64, schedule_revision: i32) -> String {
    format!("{EVENT_RSVP_RECONFIRMATION_OPEN}:{event_id}:{schedule_revision}")
}

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {
    async fn before_save<C>(self, _db: &C, insert: bool) -> Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        let mut this = self;
        if !insert {
            // V3: nothing else maintains `updated_at`.
            this.updated_at = ActiveValue::Set(chrono::Utc::now().into());
        }
        Ok(this)
    }
}

impl Model {
    /// The row's status as an enum.
    ///
    /// # Errors
    ///
    /// `AppError::Internal` when the stored status is unknown.
    pub fn status_enum(&self) -> Result<OutboxStatus, AppError> {
        self.status.parse()
    }

    /// The outbox row with this id, no lock.
    ///
    /// # Errors
    ///
    /// A DB error.
    pub async fn find_by_id<C: ConnectionTrait>(db: &C, id: i64) -> ModelResult<Option<Self>> {
        Ok(Entity::find_by_id(id).one(db).await?)
    }

    /// The outbox row with this `dedupe_key`, no lock.
    ///
    /// # Errors
    ///
    /// A DB error.
    pub async fn find_by_dedupe_key<C: ConnectionTrait>(
        db: &C,
        key: &str,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::DedupeKey.eq(key))
            .one(db)
            .await?)
    }

    /// Upsert or re-arm an outbox fan-out event.
    pub async fn upsert_or_rearm_fanout<C: ConnectionTrait>(
        db: &C,
        dedupe_key: &str,
        event_type: &str,
        aggregate_type: &str,
        bound_sql: &str,
    ) -> ModelResult<Self> {
        let sql = format!(
            "INSERT INTO outbox_events (pid, dedupe_key, event_type, aggregate_type, \
             status, attempts, fanout_cursor, fanout_upper_bound, \
             available_at, queued_at, created_at, updated_at) \
             VALUES (gen_random_uuid(), $1, $2, $3, 'pending', 0, 0, ({bound_sql}), \
                     now(), now(), now(), now()) \
             ON CONFLICT (dedupe_key) DO UPDATE \
                SET status = 'pending', \
                    attempts = 0, \
                    fanout_cursor = 0, \
                    fanout_upper_bound = ({bound_sql}), \
                    available_at = now(), \
                    queued_at = now(), \
                    processed_at = NULL, \
                    failed_at = NULL, \
                    last_error = NULL, \
                    lease_token = NULL, \
                    lease_expires_at = NULL, \
                    updated_at = now() \
              WHERE outbox_events.status IN ('processed', 'failed') \
             RETURNING *"
        );
        let res = db
            .query_one_raw(stmt(
                &sql,
                vec![dedupe_key.into(), event_type.into(), aggregate_type.into()],
            ))
            .await?;
        if let Some(row) = res {
            Ok(Self::from_query_result(&row, "")?)
        } else {
            Err(ModelError::Message(format!(
                "outbox event already in flight: {dedupe_key}"
            )))
        }
    }

    /// Insert an `event.published` outbox row inside the caller's transaction (`ON CONFLICT DO NOTHING`).
    pub async fn insert_event_published<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        event_pid: Uuid,
    ) -> Result<Option<i64>, DbErr> {
        let dedupe_key = event_published_dedupe_key(event_id);
        db.query_one_raw(stmt(
            r"INSERT INTO outbox_events
       (event_type, aggregate_type, aggregate_id, dedupe_key, payload, fanout_upper_bound)
VALUES ($1::text, $2::text, $3::bigint, $4::text,
        jsonb_build_object('event_pid', $5::text),
        (SELECT COALESCE(max(id), 0) FROM users))
ON CONFLICT (dedupe_key) DO NOTHING
RETURNING id",
            vec![
                EVENT_PUBLISHED.into(),
                AGGREGATE_EVENT.into(),
                event_id.into(),
                dedupe_key.into(),
                event_pid.to_string().into(),
            ],
        ))
        .await?
        .map(|row| row.try_get::<i64>("", "id"))
        .transpose()
    }

    /// Insert an `attendee_application.received` outbox row (`ON CONFLICT DO NOTHING`).
    pub async fn insert_attendee_application_received<C: ConnectionTrait>(
        db: &C,
        application_id: i64,
    ) -> Result<Option<i64>, DbErr> {
        insert_attendee_application_received(db, application_id).await
    }

    /// Insert an `attendee_application.reviewed` outbox row (`ON CONFLICT DO NOTHING`).
    pub async fn insert_attendee_application_reviewed<C: ConnectionTrait>(
        db: &C,
        application_id: i64,
        decision: ApplicationDecision,
    ) -> Result<Option<i64>, DbErr> {
        insert_attendee_application_reviewed(db, application_id, decision).await
    }

    pub async fn insert_attendee_registration_revoked<C: ConnectionTrait>(
        db: &C,
        application_id: i64,
    ) -> Result<Option<i64>, DbErr> {
        insert_attendee_registration_revoked(db, application_id).await
    }
}

pub async fn insert_attendee_application_received<C: ConnectionTrait>(
    db: &C,
    application_id: i64,
) -> Result<Option<i64>, DbErr> {
    let dedupe_key = attendee_application_received_dedupe_key(application_id);
    db.query_one_raw(stmt(
        r"INSERT INTO outbox_events
       (event_type, aggregate_type, aggregate_id, dedupe_key, payload)
VALUES ($1::text, $2::text, $3::bigint, $4::text,
        jsonb_build_object('application_id', $3::bigint))
ON CONFLICT (dedupe_key) DO NOTHING
RETURNING id",
        vec![
            ATTENDEE_APPLICATION_RECEIVED.into(),
            AGGREGATE_ATTENDEE_APPLICATION.into(),
            application_id.into(),
            dedupe_key.into(),
        ],
    ))
    .await?
    .map(|row| row.try_get::<i64>("", "id"))
    .transpose()
}

pub async fn insert_attendee_application_reviewed<C: ConnectionTrait>(
    db: &C,
    application_id: i64,
    decision: ApplicationDecision,
) -> Result<Option<i64>, DbErr> {
    let dedupe_key = attendee_application_reviewed_dedupe_key(application_id, decision.as_str());
    db.query_one_raw(stmt(
        r"INSERT INTO outbox_events
       (event_type, aggregate_type, aggregate_id, dedupe_key, payload)
VALUES ($1::text, $2::text, $3::bigint, $4::text,
        jsonb_build_object('application_id', $3::bigint, 'decision', $5::text))
ON CONFLICT (dedupe_key) DO NOTHING
RETURNING id",
        vec![
            ATTENDEE_APPLICATION_REVIEWED.into(),
            AGGREGATE_ATTENDEE_APPLICATION.into(),
            application_id.into(),
            dedupe_key.into(),
            decision.as_str().into(),
        ],
    ))
    .await?
    .map(|row| row.try_get::<i64>("", "id"))
    .transpose()
}

pub async fn insert_attendee_registration_revoked<C: ConnectionTrait>(
    db: &C,
    application_id: i64,
) -> Result<Option<i64>, DbErr> {
    db.query_one_raw(stmt(
        r"INSERT INTO outbox_events (event_type, aggregate_type, aggregate_id, dedupe_key, payload)
VALUES ($1::text, $2::text, $3::bigint, $4::text, jsonb_build_object('application_id', $3::bigint))
ON CONFLICT (dedupe_key) DO NOTHING RETURNING id",
        vec![
            ATTENDEE_REGISTRATION_REVOKED.into(),
            AGGREGATE_ATTENDEE_APPLICATION.into(),
            application_id.into(),
            format!("attendee_registration_revoked:{application_id}").into(),
        ],
    ))
    .await?
    .map(|row| row.try_get::<i64>("", "id"))
    .transpose()
}

pub async fn insert_speaker_submission_received<C: ConnectionTrait>(
    db: &C,
    submission_id: i64,
) -> Result<Option<i64>, DbErr> {
    db.query_one_raw(stmt(
        r"INSERT INTO outbox_events
       (event_type, aggregate_type, aggregate_id, dedupe_key, payload)
VALUES ($1::text, $2::text, $3::bigint, $4::text,
        jsonb_build_object('submission_id', $3::bigint))
ON CONFLICT (dedupe_key) DO NOTHING
RETURNING id",
        vec![
            SPEAKER_SUBMISSION_RECEIVED.into(),
            AGGREGATE_SPEAKER_SUBMISSION.into(),
            submission_id.into(),
            speaker_submission_received_dedupe_key(submission_id).into(),
        ],
    ))
    .await?
    .map(|row| row.try_get::<i64>("", "id"))
    .transpose()
}

/// `dedupe_key` of the outbox row for a revoked speaker proposal:
/// `speaker_submission_revoked:<submission id>`.
#[must_use]
pub fn speaker_submission_revoked_dedupe_key(submission_id: i64) -> String {
    format!("speaker_submission_revoked:{submission_id}")
}

/// `dedupe_key` of the outbox row for a revision-requested speaker proposal:
/// `speaker_submission_revision_requested:<submission id>:<revision count>`.
#[must_use]
pub fn speaker_submission_revision_requested_dedupe_key(
    submission_id: i64,
    revision_count: i32,
) -> String {
    format!("speaker_submission_revision_requested:{submission_id}:{revision_count}")
}

pub async fn insert_speaker_submission_reviewed<C: ConnectionTrait>(
    db: &C,
    submission_id: i64,
    decision: SpeakerReviewDecision,
) -> Result<Option<i64>, DbErr> {
    insert_speaker_submission_reviewed_with_transfer(db, submission_id, decision, false).await
}

pub async fn insert_speaker_submission_reviewed_with_transfer<C: ConnectionTrait>(
    db: &C,
    submission_id: i64,
    decision: SpeakerReviewDecision,
    attendee_application_cancelled: bool,
) -> Result<Option<i64>, DbErr> {
    let dedupe_key = speaker_submission_reviewed_dedupe_key(submission_id, decision.as_str());
    db.query_one_raw(stmt(
        r"INSERT INTO outbox_events
       (event_type, aggregate_type, aggregate_id, dedupe_key, payload)
VALUES ($1::text, $2::text, $3::bigint, $4::text,
        jsonb_build_object('submission_id', $3::bigint, 'decision', $5::text,
                           'attendee_application_cancelled', $6::boolean))
ON CONFLICT (dedupe_key) DO NOTHING
RETURNING id",
        vec![
            SPEAKER_SUBMISSION_REVIEWED.into(),
            AGGREGATE_SPEAKER_SUBMISSION.into(),
            submission_id.into(),
            dedupe_key.into(),
            decision.as_str().into(),
            attendee_application_cancelled.into(),
        ],
    ))
    .await?
    .map(|row| row.try_get::<i64>("", "id"))
    .transpose()
}

pub async fn insert_speaker_submission_revoked<C: ConnectionTrait>(
    db: &C,
    submission_id: i64,
) -> Result<Option<i64>, DbErr> {
    let dedupe_key = speaker_submission_revoked_dedupe_key(submission_id);
    db.query_one_raw(stmt(
        r"INSERT INTO outbox_events
       (event_type, aggregate_type, aggregate_id, dedupe_key, payload)
VALUES ($1::text, $2::text, $3::bigint, $4::text,
        jsonb_build_object('submission_id', $3::bigint))
ON CONFLICT (dedupe_key) DO NOTHING
RETURNING id",
        vec![
            SPEAKER_SUBMISSION_REVOKED.into(),
            AGGREGATE_SPEAKER_SUBMISSION.into(),
            submission_id.into(),
            dedupe_key.into(),
        ],
    ))
    .await?
    .map(|row| row.try_get::<i64>("", "id"))
    .transpose()
}

pub async fn insert_speaker_submission_revision_requested<C: ConnectionTrait>(
    db: &C,
    submission_id: i64,
    revision_count: i32,
) -> Result<Option<i64>, DbErr> {
    let dedupe_key =
        speaker_submission_revision_requested_dedupe_key(submission_id, revision_count);
    db.query_one_raw(stmt(
        r"INSERT INTO outbox_events
       (event_type, aggregate_type, aggregate_id, dedupe_key, payload)
VALUES ($1::text, $2::text, $3::bigint, $4::text,
        jsonb_build_object('submission_id', $3::bigint, 'revision_count', $5::integer))
ON CONFLICT (dedupe_key) DO NOTHING
RETURNING id",
        vec![
            SPEAKER_SUBMISSION_REVISION_REQUESTED.into(),
            AGGREGATE_SPEAKER_SUBMISSION.into(),
            submission_id.into(),
            dedupe_key.into(),
            revision_count.into(),
        ],
    ))
    .await?
    .map(|row| row.try_get::<i64>("", "id"))
    .transpose()
}

pub async fn insert_event_cancelled<C: ConnectionTrait>(
    db: &C,
    event_id: i64,
    event_pid: Uuid,
) -> Result<Option<i64>, DbErr> {
    let dedupe_key = event_cancelled_dedupe_key(event_id);
    db.query_one_raw(stmt(
        r"INSERT INTO outbox_events
       (event_type, aggregate_type, aggregate_id, dedupe_key, fanout_upper_bound, payload)
VALUES ($1::text, $2::text, $3::bigint, $4::text,
        (SELECT COALESCE(max(id), 0) FROM event_participations WHERE event_id = $3::bigint),
        jsonb_build_object('event_pid', $5::text))
ON CONFLICT (dedupe_key) DO NOTHING
RETURNING id",
        vec![
            EVENT_CANCELLED.into(),
            AGGREGATE_EVENT.into(),
            event_id.into(),
            dedupe_key.into(),
            event_pid.to_string().into(),
        ],
    ))
    .await?
    .map(|row| row.try_get::<i64>("", "id"))
    .transpose()
}

pub async fn insert_event_schedule_changed<C: ConnectionTrait>(
    db: &C,
    event_id: i64,
    event_pid: Uuid,
    schedule_revision: i32,
) -> Result<Option<i64>, DbErr> {
    let dedupe_key = event_schedule_changed_dedupe_key(event_id, schedule_revision);
    db.query_one_raw(stmt(
        r"INSERT INTO outbox_events
       (event_type, aggregate_type, aggregate_id, dedupe_key, fanout_upper_bound, payload)
VALUES ($1::text, $2::text, $3::bigint, $4::text,
        (SELECT COALESCE(max(id), 0) FROM event_participations WHERE event_id = $3::bigint),
        jsonb_build_object('event_pid', $5::text, 'schedule_revision', $6::integer))
ON CONFLICT (dedupe_key) DO NOTHING
RETURNING id",
        vec![
            EVENT_SCHEDULE_CHANGED.into(),
            AGGREGATE_EVENT.into(),
            event_id.into(),
            dedupe_key.into(),
            event_pid.to_string().into(),
            schedule_revision.into(),
        ],
    ))
    .await?
    .map(|row| row.try_get::<i64>("", "id"))
    .transpose()
}

pub async fn insert_event_reminder_24h<C: ConnectionTrait>(
    db: &C,
    event_id: i64,
    event_pid: Uuid,
) -> Result<Option<i64>, DbErr> {
    let dedupe_key = event_reminder_24h_dedupe_key(event_id);
    db.query_one_raw(stmt(
        r"INSERT INTO outbox_events
       (event_type, aggregate_type, aggregate_id, dedupe_key, fanout_upper_bound, payload)
VALUES ($1::text, $2::text, $3::bigint, $4::text,
        (SELECT COALESCE(max(id), 0) FROM event_participations WHERE event_id = $3::bigint),
        jsonb_build_object('event_pid', $5::text))
ON CONFLICT (dedupe_key) DO NOTHING
RETURNING id",
        vec![
            EVENT_REMINDER_24H.into(),
            AGGREGATE_EVENT.into(),
            event_id.into(),
            dedupe_key.into(),
            event_pid.to_string().into(),
        ],
    ))
    .await?
    .map(|row| row.try_get::<i64>("", "id"))
    .transpose()
}

/// Insert an `event.rsvp_reconfirmation_open` outbox row inside the scheduler transaction.
/// Uses `ON CONFLICT (dedupe_key) DO NOTHING` keyed by `(event_id, schedule_revision)`.
pub async fn insert_event_rsvp_reconfirmation_open<C: ConnectionTrait>(
    db: &C,
    event_id: i64,
    event_pid: Uuid,
    schedule_revision: i32,
) -> Result<Option<i64>, DbErr> {
    let dedupe_key = event_rsvp_reconfirmation_open_dedupe_key(event_id, schedule_revision);
    db.query_one_raw(stmt(
        r"INSERT INTO outbox_events
       (event_type, aggregate_type, aggregate_id, dedupe_key, fanout_upper_bound, payload)
VALUES ($1::text, $2::text, $3::bigint, $4::text,
        (SELECT COALESCE(max(id), 0) FROM event_participations WHERE event_id = $3::bigint),
        jsonb_build_object('event_pid', $5::text, 'schedule_revision', $6::integer))
ON CONFLICT (dedupe_key) DO NOTHING
RETURNING id",
        vec![
            EVENT_RSVP_RECONFIRMATION_OPEN.into(),
            AGGREGATE_EVENT.into(),
            event_id.into(),
            dedupe_key.into(),
            event_pid.to_string().into(),
            schedule_revision.into(),
        ],
    ))
    .await?
    .map(|row| row.try_get::<i64>("", "id"))
    .transpose()
}

/// Return the timestamp when RSVP reconfirmation was dispatched for `(event_id, schedule_revision)`, if any.
pub async fn find_rsvp_reconfirmation_sent_at<C: ConnectionTrait>(
    db: &C,
    event_id: i64,
    schedule_revision: i32,
) -> ModelResult<Option<DateTimeWithTimeZone>> {
    let dedupe_key = event_rsvp_reconfirmation_open_dedupe_key(event_id, schedule_revision);
    Ok(Model::find_by_dedupe_key(db, &dedupe_key)
        .await?
        .map(|row| row.created_at))
}

/// Batch lookup of `rsvp_reconfirmation_sent_at` keyed by `event_id` for admin listings.
pub async fn find_rsvp_reconfirmation_sent_at_by_events<C: ConnectionTrait>(
    db: &C,
    pairs: &[(i64, i32)],
) -> ModelResult<std::collections::HashMap<i64, DateTimeWithTimeZone>> {
    if pairs.is_empty() {
        return Ok(std::collections::HashMap::new());
    }
    let keys: Vec<String> = pairs
        .iter()
        .map(|(event_id, rev)| event_rsvp_reconfirmation_open_dedupe_key(*event_id, *rev))
        .collect();
    let rows = Entity::find()
        .filter(Column::DedupeKey.is_in(keys))
        .all(db)
        .await?;
    Ok(rows
        .into_iter()
        .map(|row| (row.aggregate_id, row.created_at))
        .collect())
}

/// Insert an `event.post_event_followup` outbox row inside the event completion transaction.
/// Uses `ON CONFLICT (dedupe_key) DO NOTHING` so at most one post-event follow-up outbox batch
/// is ever recorded automatically per event.
pub async fn insert_event_post_event_followup<C: ConnectionTrait>(
    db: &C,
    event_id: i64,
    event_pid: Uuid,
) -> Result<Option<i64>, DbErr> {
    let dedupe_key = event_post_event_followup_dedupe_key(event_id);
    db.query_one_raw(stmt(
        r"INSERT INTO outbox_events
       (event_type, aggregate_type, aggregate_id, dedupe_key, fanout_upper_bound, payload)
VALUES ($1::text, $2::text, $3::bigint, $4::text,
        (SELECT COALESCE(max(id), 0) FROM event_participations WHERE event_id = $3::bigint),
        jsonb_build_object('event_pid', $5::text))
ON CONFLICT (dedupe_key) DO NOTHING
RETURNING id",
        vec![
            EVENT_POST_EVENT_FOLLOWUP.into(),
            AGGREGATE_EVENT.into(),
            event_id.into(),
            dedupe_key.into(),
            event_pid.to_string().into(),
        ],
    ))
    .await?
    .map(|row| row.try_get::<i64>("", "id"))
    .transpose()
}

pub async fn insert_admin_finalize_reminder<C: ConnectionTrait>(
    db: &C,
    event_id: i64,
    event_pid: Uuid,
) -> Result<Option<i64>, DbErr> {
    db.query_one_raw(stmt(
        r"INSERT INTO outbox_events
       (event_type, aggregate_type, aggregate_id, dedupe_key, fanout_upper_bound, payload)
VALUES ('admin.finalize_reminder', 'event', $1::bigint,
        'admin.finalize_reminder:' || $1::bigint::text,
        (SELECT COALESCE(max(id), 0) FROM users),
        jsonb_build_object('event_pid', $2::text))
ON CONFLICT (dedupe_key) DO NOTHING RETURNING id",
        vec![event_id.into(), event_pid.to_string().into()],
    ))
    .await?
    .map(|row| row.try_get::<i64>("", "id"))
    .transpose()
}

/// Deduplication key for `co_speaker.invited` outbox rows (`co_speaker.invited:<co_speaker_id>`).
#[must_use]
pub fn co_speaker_invited_dedupe_key(co_speaker_id: i64) -> String {
    format!("co_speaker.invited:{co_speaker_id}")
}

/// Insert a `co_speaker.invited` outbox row inside the caller's transaction (`Finding 31`).
pub async fn insert_co_speaker_invited<C: ConnectionTrait>(
    db: &C,
    co_speaker_id: i64,
) -> Result<Option<i64>, DbErr> {
    let dedupe_key = co_speaker_invited_dedupe_key(co_speaker_id);
    db.query_one_raw(stmt(
        r"INSERT INTO outbox_events
       (event_type, aggregate_type, aggregate_id, dedupe_key, payload)
VALUES ($1::text, $2::text, $3::bigint, $4::text,
        jsonb_build_object('co_speaker_id', $3::bigint))
ON CONFLICT (dedupe_key) DO NOTHING
RETURNING id",
        vec![
            CO_SPEAKER_INVITED.into(),
            AGGREGATE_CO_SPEAKER.into(),
            co_speaker_id.into(),
            dedupe_key.into(),
        ],
    ))
    .await?
    .map(|row| row.try_get::<i64>("", "id"))
    .transpose()
}

/// `dedupe_key` of a volunteer application receipt outbox row.
#[must_use]
pub fn volunteer_application_received_dedupe_key(assignment_id: i64) -> String {
    format!("{VOLUNTEER_APPLICATION_RECEIVED}:{assignment_id}")
}

/// `dedupe_key` of a volunteer assignment review outbox row.
#[must_use]
pub fn volunteer_assignment_reviewed_dedupe_key(
    assignment_id: i64,
    decision: crate::models::event_volunteer_assignments::VolunteerReviewDecision,
) -> String {
    format!(
        "{VOLUNTEER_ASSIGNMENT_REVIEWED}:{assignment_id}:{}",
        decision.as_str()
    )
}

/// `dedupe_key` of a volunteer completion thank-you outbox row.
#[must_use]
pub fn volunteer_assignment_completed_dedupe_key(assignment_id: i64) -> String {
    format!("{VOLUNTEER_ASSIGNMENT_COMPLETED}:{assignment_id}")
}

/// `dedupe_key` of a volunteer 24h reminder outbox row (`volunteer.reminder:<event_id>`).
#[must_use]
pub fn volunteer_reminder_dedupe_key(event_id: i64) -> String {
    format!("{VOLUNTEER_REMINDER}:{event_id}")
}

/// Insert a `volunteer.application_received` outbox row inside the caller's transaction.
pub async fn insert_volunteer_application_received<C: ConnectionTrait>(
    db: &C,
    assignment_id: i64,
    assignment_pid: Uuid,
) -> Result<Option<i64>, DbErr> {
    let dedupe_key = volunteer_application_received_dedupe_key(assignment_id);
    db.query_one_raw(stmt(
        r"INSERT INTO outbox_events
       (event_type, aggregate_type, aggregate_id, dedupe_key, payload)
VALUES ($1::text, $2::text, $3::bigint, $4::text,
        jsonb_build_object('assignment_id', $5::uuid))
ON CONFLICT (dedupe_key) DO NOTHING
RETURNING id",
        vec![
            VOLUNTEER_APPLICATION_RECEIVED.into(),
            AGGREGATE_VOLUNTEER_ASSIGNMENT.into(),
            assignment_id.into(),
            dedupe_key.into(),
            assignment_pid.into(),
        ],
    ))
    .await?
    .map(|row| row.try_get::<i64>("", "id"))
    .transpose()
}

/// Insert a `volunteer.assignment_reviewed` outbox row inside the caller's transaction.
pub async fn insert_volunteer_assignment_reviewed<C: ConnectionTrait>(
    db: &C,
    assignment_id: i64,
    assignment_pid: Uuid,
    decision: crate::models::event_volunteer_assignments::VolunteerReviewDecision,
) -> Result<Option<i64>, DbErr> {
    let dedupe_key = volunteer_assignment_reviewed_dedupe_key(assignment_id, decision);
    db.query_one_raw(stmt(
        r"INSERT INTO outbox_events
       (event_type, aggregate_type, aggregate_id, dedupe_key, payload)
VALUES ($1::text, $2::text, $3::bigint, $4::text,
        jsonb_build_object('assignment_id', $5::uuid, 'decision', $6::text))
ON CONFLICT (dedupe_key) DO NOTHING
RETURNING id",
        vec![
            VOLUNTEER_ASSIGNMENT_REVIEWED.into(),
            AGGREGATE_VOLUNTEER_ASSIGNMENT.into(),
            assignment_id.into(),
            dedupe_key.into(),
            assignment_pid.into(),
            decision.as_str().into(),
        ],
    ))
    .await?
    .map(|row| row.try_get::<i64>("", "id"))
    .transpose()
}

/// Insert a `volunteer.assignment_completed` outbox row inside the caller's transaction.
pub async fn insert_volunteer_assignment_completed<C: ConnectionTrait>(
    db: &C,
    assignment_id: i64,
    assignment_pid: Uuid,
) -> Result<Option<i64>, DbErr> {
    let dedupe_key = volunteer_assignment_completed_dedupe_key(assignment_id);
    db.query_one_raw(stmt(
        r"INSERT INTO outbox_events
       (event_type, aggregate_type, aggregate_id, dedupe_key, payload)
VALUES ($1::text, $2::text, $3::bigint, $4::text,
        jsonb_build_object('assignment_id', $5::uuid))
ON CONFLICT (dedupe_key) DO NOTHING
RETURNING id",
        vec![
            VOLUNTEER_ASSIGNMENT_COMPLETED.into(),
            AGGREGATE_VOLUNTEER_ASSIGNMENT.into(),
            assignment_id.into(),
            dedupe_key.into(),
            assignment_pid.into(),
        ],
    ))
    .await?
    .map(|row| row.try_get::<i64>("", "id"))
    .transpose()
}

/// Insert a `volunteer.reminder` outbox row inside the caller's transaction, bounding fanout
/// over approved `event_volunteer_assignments.id`.
pub async fn insert_volunteer_reminder<C: ConnectionTrait>(
    db: &C,
    event_id: i64,
    event_pid: Uuid,
) -> Result<Option<i64>, DbErr> {
    let dedupe_key = volunteer_reminder_dedupe_key(event_id);
    db.query_one_raw(stmt(
        r"INSERT INTO outbox_events
       (event_type, aggregate_type, aggregate_id, dedupe_key, fanout_upper_bound, payload)
VALUES ($1::text, $2::text, $3::bigint, $4::text,
        COALESCE((SELECT MAX(id) FROM event_volunteer_assignments WHERE event_id = $3::bigint AND status = 'approved'), 0),
        jsonb_build_object('event_id', $5::uuid))
ON CONFLICT (dedupe_key) DO NOTHING
RETURNING id",
        vec![
            VOLUNTEER_REMINDER.into(),
            AGGREGATE_EVENT.into(),
            event_id.into(),
            dedupe_key.into(),
            event_pid.into(),
        ],
    ))
    .await?
    .map(|row| row.try_get::<i64>("", "id"))
    .transpose()
}

/// Deduplication key for `topic_request.status_changed` outbox rows.
#[must_use]
pub fn topic_request_status_changed_dedupe_key(
    topic_id: i64,
    to_status: &str,
    transition_nonce: Uuid,
) -> String {
    format!("{TOPIC_REQUEST_STATUS_CHANGED}:{topic_id}:{to_status}:{transition_nonce}")
}

/// Insert a `topic_request.status_changed` outbox row inside the caller's transaction (`P4-F03`).
pub async fn insert_topic_request_status_changed<C: ConnectionTrait>(
    db: &C,
    topic_id: i64,
    topic_pid: Uuid,
    from_status: &str,
    to_status: &str,
    target_event_id: Option<i64>,
    moderation_note: Option<&str>,
) -> Result<Option<i64>, DbErr> {
    let dedupe_key = topic_request_status_changed_dedupe_key(topic_id, to_status, Uuid::new_v4());
    db.query_one_raw(stmt(
        r"INSERT INTO outbox_events
       (event_type, aggregate_type, aggregate_id, dedupe_key, fanout_upper_bound, payload)
VALUES ($1::text, $2::text, $3::bigint, $4::text,
        (SELECT COALESCE(max(id), 0) FROM users),
        jsonb_build_object(
          'topic_pid', $5::text,
          'from_status', $6::text,
          'to_status', $7::text,
          'target_event_id', $8::bigint,
          'moderation_note', $9::text
        ))
ON CONFLICT (dedupe_key) DO NOTHING
RETURNING id",
        vec![
            TOPIC_REQUEST_STATUS_CHANGED.into(),
            AGGREGATE_TOPIC_REQUEST.into(),
            topic_id.into(),
            dedupe_key.into(),
            topic_pid.to_string().into(),
            from_status.into(),
            to_status.into(),
            target_event_id.into(),
            moderation_note.into(),
        ],
    ))
    .await?
    .map(|row| row.try_get::<i64>("", "id"))
    .transpose()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_round_trips_and_rejects_unknown() {
        for s in [
            OutboxStatus::Pending,
            OutboxStatus::Processing,
            OutboxStatus::Processed,
            OutboxStatus::Failed,
        ] {
            assert_eq!(s.as_str().parse::<OutboxStatus>().unwrap(), s);
        }
        assert!(matches!(
            "done".parse::<OutboxStatus>(),
            Err(AppError::Internal(_))
        ));
    }

    #[test]
    fn dedupe_key_format() {
        assert_eq!(event_published_dedupe_key(42), "event.published:42");
        assert_eq!(
            attendee_application_received_dedupe_key(42),
            "attendee_application_received:42"
        );
        assert_eq!(
            attendee_application_reviewed_dedupe_key(42, "approved"),
            "attendee_application_reviewed:42:approved"
        );
        assert_eq!(
            attendee_application_reviewed_dedupe_key(42, "rejected"),
            "attendee_application_reviewed:42:rejected"
        );
        assert_eq!(
            speaker_submission_received_dedupe_key(42),
            "speaker_submission_received:42"
        );
        assert_eq!(
            speaker_submission_reviewed_dedupe_key(42, "approved"),
            "speaker_submission_reviewed:42:approved"
        );
        assert_eq!(
            speaker_submission_reviewed_dedupe_key(42, "rejected"),
            "speaker_submission_reviewed:42:rejected"
        );
        assert_eq!(
            speaker_submission_revoked_dedupe_key(42),
            "speaker_submission_revoked:42"
        );
        assert_eq!(
            speaker_submission_revision_requested_dedupe_key(42, 2),
            "speaker_submission_revision_requested:42:2"
        );
        assert_eq!(event_cancelled_dedupe_key(7), "event.cancelled:7");
        assert_eq!(
            event_schedule_changed_dedupe_key(7, 3),
            "event.schedule_changed:7:3"
        );
        assert_eq!(event_reminder_24h_dedupe_key(7), "event.reminder_24h:7");
        assert_eq!(
            event_rsvp_reconfirmation_open_dedupe_key(7, 3),
            "event.rsvp_reconfirmation_open:7:3"
        );
        assert_eq!(
            event_post_event_followup_dedupe_key(7),
            "event.post_event_followup:7"
        );
        assert_eq!(
            volunteer_application_received_dedupe_key(12),
            "volunteer.application_received:12"
        );
        assert_eq!(
            volunteer_assignment_reviewed_dedupe_key(
                12,
                crate::models::event_volunteer_assignments::VolunteerReviewDecision::Approve
            ),
            "volunteer.assignment_reviewed:12:approve"
        );
        assert_eq!(
            volunteer_assignment_completed_dedupe_key(12),
            "volunteer.assignment_completed:12"
        );
        assert_eq!(volunteer_reminder_dedupe_key(7), "volunteer.reminder:7");
        let nonce = Uuid::nil();
        assert_eq!(
            topic_request_status_changed_dedupe_key(15, "scheduled", nonce),
            format!("topic_request.status_changed:15:scheduled:{nonce}")
        );
    }
}
