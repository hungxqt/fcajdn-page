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
/// Event type for an attendee joining the waiting list (`ck_outbox_events_type`, v1.7).
pub const WAITLIST_JOINED: &str = "waitlist.joined";
/// Event type for a waiting-list row promoted to `pending` (`ck_outbox_events_type`, v1.7).
pub const WAITLIST_PROMOTED: &str = "waitlist.promoted";
/// Event type for a speaker fallback that could not be activated (`ck_outbox_events_type`, v1.7).
pub const SPEAKER_FALLBACK_UNAVAILABLE: &str = "speaker_fallback.unavailable";
/// Event type for cancelled event notifications (`ck_outbox_events_type`, Wave 1 Feature 1).
pub const EVENT_CANCELLED: &str = "event.cancelled";
/// Event type for event schedule/venue change notifications (`ck_outbox_events_type`, Wave 1 Feature 1).
pub const EVENT_SCHEDULE_CHANGED: &str = "event.schedule_changed";
/// Event type for 24-hour pre-event reminder notifications (`ck_outbox_events_type`, Wave 1 Feature 3).
pub const EVENT_REMINDER_24H: &str = "event.reminder_24h";
/// Event type for speaker submission received notifications (`ck_outbox_events_type`, Wave 1 Feature 1).
pub const SPEAKER_SUBMISSION_RECEIVED: &str = "speaker_submission.received";
/// Event type for speaker submission reviewed notifications (`ck_outbox_events_type`, Wave 1 Feature 1).
pub const SPEAKER_SUBMISSION_REVIEWED: &str = "speaker_submission.reviewed";
/// Event type for speaker submission revoked notifications (`ck_outbox_events_type`, Wave 2 F10).
pub const SPEAKER_SUBMISSION_REVOKED: &str = "speaker_submission.revoked";
/// Event type for speaker submission revision-requested notifications (`ck_outbox_events_type`, Wave 2 F10).
pub const SPEAKER_SUBMISSION_REVISION_REQUESTED: &str = "speaker_submission.revision_requested";
/// Event type for targeted extra-slot allocation notifications (`ck_outbox_events_type`, v1.10).
pub const EXTRA_SLOT_ALLOCATED: &str = "extra_slot.allocated";
/// Event type for operational stalled-pending admin alerts (`ck_outbox_events_type`, v1.10).
pub const ADMIN_STALLED_PENDING_ALERT: &str = "admin.stalled_pending_alert";
pub const ADMIN_FINALIZE_REMINDER: &str = "admin.finalize_reminder";
/// `aggregate_type` of an event row.
pub const AGGREGATE_EVENT: &str = "event";
/// `aggregate_type` of an attendee application row.
pub const AGGREGATE_ATTENDEE_APPLICATION: &str = "attendee_application";
/// `aggregate_type` of a speaker submission fallback row (v1.7).
pub const AGGREGATE_SPEAKER_SUBMISSION_FALLBACK: &str = "speaker_submission_fallback";
/// `aggregate_type` of a speaker submission row (Wave 1 Feature 1).
pub const AGGREGATE_SPEAKER_SUBMISSION: &str = "speaker_submission";
/// `aggregate_type` of a targeted extra-slot allocation row (v1.10).
pub const AGGREGATE_EXTRA_SLOT_ALLOCATION: &str = "extra_slot_allocation";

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

/// `dedupe_key` of the outbox row for a waiting-list join: `waitlist_joined:<application id>`
/// (design 10.18).
#[must_use]
pub fn waitlist_joined_dedupe_key(application_id: i64) -> String {
    format!("waitlist_joined:{application_id}")
}

/// `dedupe_key` of the outbox row for a waiting-list promotion:
/// `waitlist_promoted:<application id>` (design 10.18).
#[must_use]
pub fn waitlist_promoted_dedupe_key(application_id: i64) -> String {
    format!("waitlist_promoted:{application_id}")
}

/// `dedupe_key` of the outbox row for an unavailable speaker fallback:
/// `speaker_fallback_unavailable:<fallback id>` (design 10.18).
#[must_use]
pub fn speaker_fallback_unavailable_dedupe_key(fallback_id: i64) -> String {
    format!("speaker_fallback_unavailable:{fallback_id}")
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

/// `dedupe_key` of the outbox row for a targeted extra-slot allocation:
/// `extra_slot_allocated:<allocation id>` (design `10.20.1`).
#[must_use]
pub fn extra_slot_allocated_dedupe_key(allocation_id: i64) -> String {
    format!("extra_slot_allocated:{allocation_id}")
}

/// Compute the deterministic cooldown bucket `floor(now_epoch_secs / (cooldown_hours * 3600))`
/// for `admin.stalled_pending_alert` (`design 5.13.4`).
#[must_use]
pub fn stalled_alert_cooldown_bucket(now_epoch_secs: i64, cooldown_hours: i64) -> i64 {
    let window_secs = cooldown_hours.max(1).saturating_mul(3600);
    now_epoch_secs.div_euclid(window_secs)
}

/// `dedupe_key` of the outbox row for a stalled-pending admin alert:
/// `admin.stalled_pending_alert:<event id>:<cooldown bucket>` (design `10.20.1`, `5.13.4`).
#[must_use]
pub fn admin_stalled_pending_alert_dedupe_key(event_id: i64, cooldown_bucket: i64) -> String {
    format!("{ADMIN_STALLED_PENDING_ALERT}:{event_id}:{cooldown_bucket}")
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

    /// Insert a `waitlist.joined` outbox row (`ON CONFLICT DO NOTHING`).
    pub async fn insert_waitlist_joined<C: ConnectionTrait>(
        db: &C,
        application_id: i64,
        source_type: &str,
    ) -> Result<Option<i64>, DbErr> {
        insert_waitlist_joined(db, application_id, source_type).await
    }

    /// Insert a `waitlist.promoted` outbox row (`ON CONFLICT DO NOTHING`).
    pub async fn insert_waitlist_promoted<C: ConnectionTrait>(
        db: &C,
        application_id: i64,
        promoted_mode: &str,
    ) -> Result<Option<i64>, DbErr> {
        insert_waitlist_promoted(db, application_id, promoted_mode).await
    }

    /// Insert a `speaker_fallback.unavailable` outbox row (`ON CONFLICT DO NOTHING`).
    pub async fn insert_speaker_fallback_unavailable<C: ConnectionTrait>(
        db: &C,
        fallback_id: i64,
        outcome_reason: &str,
    ) -> Result<Option<i64>, DbErr> {
        insert_speaker_fallback_unavailable(db, fallback_id, outcome_reason).await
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

pub async fn insert_waitlist_joined<C: ConnectionTrait>(
    db: &C,
    application_id: i64,
    source_type: &str,
) -> Result<Option<i64>, DbErr> {
    db.query_one_raw(stmt(
        r"INSERT INTO outbox_events
       (event_type, aggregate_type, aggregate_id, dedupe_key, payload)
VALUES ($1::text, $2::text, $3::bigint, $4::text,
        jsonb_build_object('application_id', $3::bigint, 'source_type', $5::text))
ON CONFLICT (dedupe_key) DO NOTHING
RETURNING id",
        vec![
            WAITLIST_JOINED.into(),
            AGGREGATE_ATTENDEE_APPLICATION.into(),
            application_id.into(),
            waitlist_joined_dedupe_key(application_id).into(),
            source_type.into(),
        ],
    ))
    .await?
    .map(|row| row.try_get::<i64>("", "id"))
    .transpose()
}

pub async fn insert_waitlist_promoted<C: ConnectionTrait>(
    db: &C,
    application_id: i64,
    promoted_mode: &str,
) -> Result<Option<i64>, DbErr> {
    db.query_one_raw(stmt(
        r"INSERT INTO outbox_events
       (event_type, aggregate_type, aggregate_id, dedupe_key, payload)
VALUES ($1::text, $2::text, $3::bigint, $4::text,
        jsonb_build_object('application_id', $3::bigint, 'promoted_mode', $5::text))
ON CONFLICT (dedupe_key) DO NOTHING
RETURNING id",
        vec![
            WAITLIST_PROMOTED.into(),
            AGGREGATE_ATTENDEE_APPLICATION.into(),
            application_id.into(),
            waitlist_promoted_dedupe_key(application_id).into(),
            promoted_mode.into(),
        ],
    ))
    .await?
    .map(|row| row.try_get::<i64>("", "id"))
    .transpose()
}

pub async fn insert_speaker_fallback_unavailable<C: ConnectionTrait>(
    db: &C,
    fallback_id: i64,
    outcome_reason: &str,
) -> Result<Option<i64>, DbErr> {
    db.query_one_raw(stmt(
        r"INSERT INTO outbox_events
       (event_type, aggregate_type, aggregate_id, dedupe_key, payload)
VALUES ($1::text, $2::text, $3::bigint, $4::text,
        jsonb_build_object('fallback_id', $3::bigint, 'outcome_reason', $5::text))
ON CONFLICT (dedupe_key) DO NOTHING
RETURNING id",
        vec![
            SPEAKER_FALLBACK_UNAVAILABLE.into(),
            AGGREGATE_SPEAKER_SUBMISSION_FALLBACK.into(),
            fallback_id.into(),
            speaker_fallback_unavailable_dedupe_key(fallback_id).into(),
            outcome_reason.into(),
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

pub async fn insert_extra_slot_allocated<C: ConnectionTrait>(
    db: &C,
    allocation_id: i64,
) -> Result<Option<i64>, DbErr> {
    let dedupe_key = extra_slot_allocated_dedupe_key(allocation_id);
    db.query_one_raw(stmt(
        r"INSERT INTO outbox_events
       (event_type, aggregate_type, aggregate_id, dedupe_key, payload)
VALUES ($1::text, $2::text, $3::bigint, $4::text,
        jsonb_build_object('allocation_id', $3::bigint))
ON CONFLICT (dedupe_key) DO NOTHING
RETURNING id",
        vec![
            EXTRA_SLOT_ALLOCATED.into(),
            AGGREGATE_EXTRA_SLOT_ALLOCATION.into(),
            allocation_id.into(),
            dedupe_key.into(),
        ],
    ))
    .await?
    .map(|row| row.try_get::<i64>("", "id"))
    .transpose()
}

pub async fn insert_admin_stalled_pending_alert<C: ConnectionTrait>(
    db: &C,
    event_id: i64,
    event_pid: Uuid,
    cooldown_bucket: i64,
) -> Result<Option<i64>, DbErr> {
    let dedupe_key = admin_stalled_pending_alert_dedupe_key(event_id, cooldown_bucket);
    db.query_one_raw(stmt(
        r"INSERT INTO outbox_events
       (event_type, aggregate_type, aggregate_id, dedupe_key, fanout_upper_bound, payload)
VALUES ($1::text, $2::text, $3::bigint, $4::text,
        (SELECT COALESCE(max(id), 0) FROM users),
        jsonb_build_object('event_pid', $5::text, 'cooldown_bucket', $6::bigint))
ON CONFLICT (dedupe_key) DO NOTHING
RETURNING id",
        vec![
            ADMIN_STALLED_PENDING_ALERT.into(),
            AGGREGATE_EVENT.into(),
            event_id.into(),
            dedupe_key.into(),
            event_pid.to_string().into(),
            cooldown_bucket.into(),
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
        assert_eq!(waitlist_joined_dedupe_key(42), "waitlist_joined:42");
        assert_eq!(waitlist_promoted_dedupe_key(42), "waitlist_promoted:42");
        assert_eq!(
            speaker_fallback_unavailable_dedupe_key(7),
            "speaker_fallback_unavailable:7"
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
            extra_slot_allocated_dedupe_key(19),
            "extra_slot_allocated:19"
        );
        assert_eq!(stalled_alert_cooldown_bucket(86_400, 24), 1);
        assert_eq!(stalled_alert_cooldown_bucket(86_399, 24), 0);
        assert_eq!(
            admin_stalled_pending_alert_dedupe_key(7, 19850),
            "admin.stalled_pending_alert:7:19850"
        );
    }
}
