//! Outbox processing (design 10.4.4, 10.5): claim, lease renewal, keyset fan-out, completion,
//! failure and sweep. The SQL is the design's reference SQL, statement for statement; every time
//! comparison uses Postgres `now()`. `OutboxDispatchWorker` composes these functions, and tests
//! call them one by one to stop "in the middle" (design 15.4.1) without hooks in production code.
//!
//! Fencing: every write after the claim carries `lease_token = $token`. A write that matches no
//! row means the lease was lost; the caller must stop. Every release (complete, transient,
//! permanent, sweep close) clears both `lease_token` and `lease_expires_at`.

pub mod announcement_fanout;
pub mod claim_lease;
pub mod followup_fanout;
pub mod published_fanout;
pub mod reconfirmation_fanout;
pub mod single_recipient;
pub mod sweep;
pub mod topic_fanout;
pub mod volunteer_fanout;

use sea_orm::{DbBackend, DbErr, Statement, Value};

use crate::{
    errors::db_sqlstate,
    models::{
        email_notifications::{ApplicationDecision, SpeakerReviewDecision},
        outbox_events::{
            self as outbox_model, ADMIN_FINALIZE_REMINDER, ATTENDEE_APPLICATION_RECEIVED,
            ATTENDEE_APPLICATION_REVIEWED, ATTENDEE_REGISTRATION_REVOKED, CO_SPEAKER_INVITED,
            EVENT_ANNOUNCEMENT, EVENT_CANCELLED, EVENT_POST_EVENT_FOLLOWUP, EVENT_PUBLISHED,
            EVENT_REMINDER_24H, EVENT_RSVP_RECONFIRMATION_OPEN, EVENT_SCHEDULE_CHANGED,
            SPEAKER_SUBMISSION_RECEIVED, SPEAKER_SUBMISSION_REVIEWED,
            SPEAKER_SUBMISSION_REVISION_REQUESTED, SPEAKER_SUBMISSION_REVOKED,
            TOPIC_REQUEST_STATUS_CHANGED, VOLUNTEER_APPLICATION_RECEIVED,
            VOLUNTEER_ASSIGNMENT_COMPLETED, VOLUNTEER_ASSIGNMENT_REVIEWED, VOLUNTEER_REMINDER,
        },
    },
};

pub use announcement_fanout::*;
pub use claim_lease::*;
pub use followup_fanout::*;
pub use published_fanout::*;
pub use reconfirmation_fanout::*;
pub use single_recipient::*;
pub use sweep::*;
pub use topic_fanout::*;
pub use volunteer_fanout::*;

/// A claimed outbox row (the `RETURNING` list of (a)).
#[derive(Debug, Clone)]
pub struct Claimed {
    pub id: i64,
    pub event_type: String,
    pub aggregate_id: i64,
    pub attempts: i32,
    pub fanout_cursor: i64,
    pub fanout_upper_bound: Option<i64>,
}

/// What (b) returns: the checkpoint under a valid lease.
#[derive(Debug, Clone, Copy)]
pub struct Renewed {
    pub aggregate_id: i64,
    pub fanout_cursor: i64,
    pub fanout_upper_bound: i64,
}

/// Result of one fan-out batch transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BatchStep {
    /// (b) matched no row: the lease is gone. Nothing was written.
    LeaseLost,
    /// The event is no longer `published`, or the batch was empty: the outbox row can complete.
    Done,
    /// A non-empty batch was committed (rows inserted, checkpoint moved).
    Progress(Progress),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Progress {
    /// Rows the batch SELECTed (the cursor advances from these).
    pub selected_count: i64,
    /// Highest `user_id` of the selected rows: the new `fanout_cursor`.
    pub batch_last_user_id: i64,
    /// `email_notifications.id` of the rows this batch actually inserted.
    pub inserted_ids: Vec<i64>,
}

/// Final result of a whole fan-out run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FanOutResult {
    Done,
    LeaseLost,
    /// A database error inside a batch (lock timeout, connection loss, statement timeout).
    Transient(String),
    Permanent(String),
}

fn stmt(sql: &str, values: Vec<Value>) -> Statement {
    Statement::from_sql_and_values(DbBackend::Postgres, sql, values)
}

/// A short, value-free description of a database error for `last_error` and logs: a database
/// error text can carry row values.
#[must_use]
pub fn error_code(err: &DbErr) -> String {
    match db_sqlstate(err) {
        Some(state) => format!("db_error:{state}"),
        None => match err {
            DbErr::Custom(text) if text.starts_with("outbox:") => text.clone(),
            _ => "db_error".to_string(),
        },
    }
}

/// Queue key of an outbox job.
#[must_use]
pub fn unique_key(outbox_id: i64) -> String {
    format!("outbox:{outbox_id}")
}

/// A database error inside a batch is transient (lock timeout, connection loss, statement
/// timeout: retrying can help). An `outbox:` error is a row that can never succeed (no bound, no
/// cursor, a selection that returned nothing): permanent, since retrying the same row six times
/// only delays the `failed` state. (The DDL `ck_outbox_events_fanout_bound` makes a NULL bound
/// unreachable; this is the defence in depth.)
#[must_use]
pub fn classify_fan_out_error(err: &DbErr) -> FanOutResult {
    let code = error_code(err);
    if code.starts_with("outbox:") {
        FanOutResult::Permanent(code)
    } else {
        FanOutResult::Transient(code)
    }
}

/// Insert an `attendee_application.received` outbox row inside the caller's transaction.
pub async fn insert_attendee_application_received<C: sea_orm::ConnectionTrait>(
    db: &C,
    application_id: i64,
) -> Result<Option<i64>, DbErr> {
    outbox_model::insert_attendee_application_received(db, application_id).await
}

/// Insert an `attendee_application.reviewed` outbox row inside the caller's transaction.
pub async fn insert_attendee_application_reviewed<C: sea_orm::ConnectionTrait>(
    db: &C,
    application_id: i64,
    decision: ApplicationDecision,
) -> Result<Option<i64>, DbErr> {
    outbox_model::insert_attendee_application_reviewed(db, application_id, decision).await
}

pub async fn insert_attendee_registration_revoked<C: sea_orm::ConnectionTrait>(
    db: &C,
    application_id: i64,
) -> Result<Option<i64>, sea_orm::DbErr> {
    outbox_model::insert_attendee_registration_revoked(db, application_id).await
}

/// Insert a `speaker_submission.received` outbox row inside the caller's transaction.
pub async fn insert_speaker_submission_received<C: sea_orm::ConnectionTrait>(
    db: &C,
    submission_id: i64,
) -> Result<Option<i64>, DbErr> {
    outbox_model::insert_speaker_submission_received(db, submission_id).await
}

/// Insert a `speaker_submission.reviewed` outbox row inside the caller's transaction.
pub async fn insert_speaker_submission_reviewed<C: sea_orm::ConnectionTrait>(
    db: &C,
    submission_id: i64,
    decision: SpeakerReviewDecision,
) -> Result<Option<i64>, DbErr> {
    outbox_model::insert_speaker_submission_reviewed(db, submission_id, decision).await
}

/// Insert a `speaker_submission.revoked` outbox row inside the caller's transaction.
pub async fn insert_speaker_submission_revoked<C: sea_orm::ConnectionTrait>(
    db: &C,
    submission_id: i64,
) -> Result<Option<i64>, DbErr> {
    outbox_model::insert_speaker_submission_revoked(db, submission_id).await
}

/// Insert a `speaker_submission.revision_requested` outbox row inside the caller's transaction.
pub async fn insert_speaker_submission_revision_requested<C: sea_orm::ConnectionTrait>(
    db: &C,
    submission_id: i64,
    revision_count: i32,
) -> Result<Option<i64>, DbErr> {
    outbox_model::insert_speaker_submission_revision_requested(db, submission_id, revision_count)
        .await
}

/// Insert an `event.cancelled` outbox row inside the caller's transaction.
pub async fn insert_event_cancelled<C: sea_orm::ConnectionTrait>(
    db: &C,
    event_id: i64,
    event_pid: uuid::Uuid,
) -> Result<Option<i64>, DbErr> {
    outbox_model::insert_event_cancelled(db, event_id, event_pid).await
}

/// Insert an `event.schedule_changed` outbox row inside the caller's transaction.
pub async fn insert_event_schedule_changed<C: sea_orm::ConnectionTrait>(
    db: &C,
    event_id: i64,
    event_pid: uuid::Uuid,
    schedule_revision: i32,
) -> Result<Option<i64>, DbErr> {
    outbox_model::insert_event_schedule_changed(db, event_id, event_pid, schedule_revision).await
}

/// Insert an `event.reminder_24h` outbox row inside the caller's transaction.
pub async fn insert_event_reminder_24h<C: sea_orm::ConnectionTrait>(
    db: &C,
    event_id: i64,
    event_pid: uuid::Uuid,
) -> Result<Option<i64>, DbErr> {
    outbox_model::insert_event_reminder_24h(db, event_id, event_pid).await
}

/// Insert an `event.rsvp_reconfirmation_open` outbox row inside the scheduler transaction.
pub async fn insert_event_rsvp_reconfirmation_open<C: sea_orm::ConnectionTrait>(
    db: &C,
    event_id: i64,
    event_pid: uuid::Uuid,
    schedule_revision: i32,
) -> Result<Option<i64>, DbErr> {
    outbox_model::insert_event_rsvp_reconfirmation_open(db, event_id, event_pid, schedule_revision)
        .await
}

pub async fn insert_admin_finalize_reminder<C: sea_orm::ConnectionTrait>(
    db: &C,
    event_id: i64,
    event_pid: uuid::Uuid,
) -> Result<Option<i64>, DbErr> {
    outbox_model::insert_admin_finalize_reminder(db, event_id, event_pid).await
}

/// Insert a `volunteer.application_received` outbox row inside the caller's transaction (`P4-F04`).
pub async fn insert_volunteer_application_received<C: sea_orm::ConnectionTrait>(
    db: &C,
    assignment_id: i64,
    assignment_pid: uuid::Uuid,
) -> Result<Option<i64>, DbErr> {
    outbox_model::insert_volunteer_application_received(db, assignment_id, assignment_pid).await
}

/// Insert a `volunteer.assignment_reviewed` outbox row inside the caller's transaction (`P4-F04`).
pub async fn insert_volunteer_assignment_reviewed<C: sea_orm::ConnectionTrait>(
    db: &C,
    assignment_id: i64,
    assignment_pid: uuid::Uuid,
    decision: crate::models::event_volunteer_assignments::VolunteerReviewDecision,
) -> Result<Option<i64>, DbErr> {
    outbox_model::insert_volunteer_assignment_reviewed(db, assignment_id, assignment_pid, decision)
        .await
}

/// Insert a `volunteer.assignment_completed` outbox row inside the caller's transaction (`P4-F04`).
pub async fn insert_volunteer_assignment_completed<C: sea_orm::ConnectionTrait>(
    db: &C,
    assignment_id: i64,
    assignment_pid: uuid::Uuid,
) -> Result<Option<i64>, DbErr> {
    outbox_model::insert_volunteer_assignment_completed(db, assignment_id, assignment_pid).await
}

/// Insert a `volunteer.reminder` outbox row inside the caller's transaction (`P4-F04`).
pub async fn insert_volunteer_reminder<C: sea_orm::ConnectionTrait>(
    db: &C,
    event_id: i64,
    event_pid: uuid::Uuid,
) -> Result<Option<i64>, DbErr> {
    outbox_model::insert_volunteer_reminder(db, event_id, event_pid).await
}

/// Event types the worker knows how to dispatch.
#[must_use]
pub fn is_known_event_type(event_type: &str) -> bool {
    matches!(
        event_type,
        EVENT_PUBLISHED
            | EVENT_CANCELLED
            | EVENT_SCHEDULE_CHANGED
            | EVENT_REMINDER_24H
            | EVENT_RSVP_RECONFIRMATION_OPEN
            | EVENT_POST_EVENT_FOLLOWUP
            | ADMIN_FINALIZE_REMINDER
            | ATTENDEE_APPLICATION_RECEIVED
            | ATTENDEE_APPLICATION_REVIEWED
            | ATTENDEE_REGISTRATION_REVOKED
            | SPEAKER_SUBMISSION_RECEIVED
            | SPEAKER_SUBMISSION_REVIEWED
            | SPEAKER_SUBMISSION_REVOKED
            | SPEAKER_SUBMISSION_REVISION_REQUESTED
            | CO_SPEAKER_INVITED
            | EVENT_ANNOUNCEMENT
            | VOLUNTEER_APPLICATION_RECEIVED
            | VOLUNTEER_ASSIGNMENT_REVIEWED
            | VOLUNTEER_ASSIGNMENT_COMPLETED
            | VOLUNTEER_REMINDER
            | TOPIC_REQUEST_STATUS_CHANGED
    )
}
