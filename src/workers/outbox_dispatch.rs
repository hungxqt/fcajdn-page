//! `OutboxDispatchWorker` (design 10.4.4, 10.5): claim one outbox row under a lease, fan out in
//! keyset batches, record the result with fencing. The DB owns the retry schedule, so Loco's own
//! retry stays off (`max_retries() == 0`).

use std::{future::Future, time::Duration};

use async_trait::async_trait;
use loco_rs::{app::AppContext, bgworker::BackgroundWorker, Error, Result};
use sea_orm::{ConnectionTrait, DbBackend, DbErr, Statement};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    models::outbox_events::{
        ADMIN_FINALIZE_REMINDER, ATTENDEE_APPLICATION_RECEIVED, ATTENDEE_APPLICATION_REVIEWED,
        ATTENDEE_REGISTRATION_REVOKED, CO_SPEAKER_INVITED, EVENT_ANNOUNCEMENT, EVENT_CANCELLED,
        EVENT_POST_EVENT_FOLLOWUP, EVENT_PUBLISHED, EVENT_REMINDER_24H,
        EVENT_RSVP_RECONFIRMATION_OPEN, EVENT_SCHEDULE_CHANGED, SPEAKER_SUBMISSION_RECEIVED,
        SPEAKER_SUBMISSION_REVIEWED, SPEAKER_SUBMISSION_REVISION_REQUESTED,
        SPEAKER_SUBMISSION_REVOKED, TOPIC_REQUEST_STATUS_CHANGED, VOLUNTEER_APPLICATION_RECEIVED,
        VOLUNTEER_ASSIGNMENT_COMPLETED, VOLUNTEER_ASSIGNMENT_REVIEWED, VOLUNTEER_REMINDER,
    },
    services::outbox::{self, Claimed, FanOutResult},
    settings::AppSettings,
};

/// Job payload: the internal id only (design 10.1).
///
/// Serde ignores unknown fields by default (no `deny_unknown_fields`), so legacy
/// `pg_loco_queue` entries containing extra speaker metadata remain deserializable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutboxDispatchArgs {
    pub outbox_event_id: i64,
}

/// Backward-compatible shape of `outbox_events.payload` for `event.published` rows.
///
/// v1.3 writes only `{"event_pid": "<uuid>"}`, while historical rows may carry
/// `speaker_id` / `speaker_name` or omit optional fields. All fields default safely
/// so pending outbox rows are never dropped or failed on deserialization.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventPublishedOutboxPayload {
    #[serde(default)]
    pub event_pid: Option<uuid::Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker_id: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker_name: Option<String>,
}

pub struct OutboxDispatchWorker {
    pub ctx: AppContext,
}

/// Pauses between the 3 tries of `write` (design 10.4.4).
const WRITE_PAUSES: [Duration; 2] = [Duration::from_millis(200), Duration::from_secs(1)];

/// The `write()` wrapper of the pseudocode: up to 3 tries with 200 ms and 1 s pauses.
async fn write<F, Fut>(statement: F) -> std::result::Result<u64, DbErr>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = std::result::Result<u64, DbErr>>,
{
    write_with(&WRITE_PAUSES, statement).await
}

/// `write` with explicit pauses (one try more than there are pauses).
async fn write_with<F, Fut>(
    pauses: &[Duration],
    mut statement: F,
) -> std::result::Result<u64, DbErr>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = std::result::Result<u64, DbErr>>,
{
    let mut tries = 0;
    loop {
        match statement().await {
            Ok(rows) => return Ok(rows),
            Err(err) => {
                if tries >= pauses.len() {
                    return Err(err);
                }
                tokio::time::sleep(pauses[tries]).await;
                tries += 1;
            }
        }
    }
}

enum Outcome {
    Complete,
    Transient(String),
    Permanent(String),
    LeaseLost,
}

fn log_run(
    id: i64,
    claimed: Option<&Claimed>,
    outcome: &str,
    error_code: Option<&str>,
    started: std::time::Instant,
) {
    let (event_type, aggregate_id, event_id, attempt) = match claimed {
        Some(c) => (
            c.event_type.as_str(),
            c.aggregate_id,
            if matches!(
                c.event_type.as_str(),
                EVENT_PUBLISHED
                    | EVENT_CANCELLED
                    | EVENT_SCHEDULE_CHANGED
                    | EVENT_REMINDER_24H
                    | EVENT_POST_EVENT_FOLLOWUP
                    | ADMIN_FINALIZE_REMINDER
            ) {
                c.aggregate_id
            } else {
                0
            },
            c.attempts,
        ),
        None => ("", 0, 0, 0),
    };
    tracing::info!(
        worker = "OutboxDispatchWorker",
        outbox_event_id = id,
        event_type,
        aggregate_id,
        event_id,
        attempt,
        outcome,
        duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        error_code = error_code.unwrap_or(""),
        "outbox dispatch finished"
    );
}

#[async_trait]
impl BackgroundWorker<OutboxDispatchArgs> for OutboxDispatchWorker {
    fn build(ctx: &AppContext) -> Self {
        Self { ctx: ctx.clone() }
    }

    // `max_retries()` is deliberately not overridden (default 0): retry lives in `outbox_events`.

    /// Claim, fan out, record. Returns `Err` only when the result cannot be written after 3
    /// tries (the row then keeps its lease and the sweep re-enqueues it once it expires) or the
    /// claim itself fails.
    async fn perform(&self, args: OutboxDispatchArgs) -> Result<()> {
        let started = std::time::Instant::now();
        let id = args.outbox_event_id;
        let app_settings = AppSettings::get(&self.ctx)?;
        let s = &app_settings.notifications;
        let token = Uuid::new_v4();

        let claimed = match outbox::claim(&self.ctx.db, s, id, token).await {
            Ok(Some(row)) => row,
            Ok(None) => {
                log_run(id, None, "noop", None, started);
                return Ok(());
            }
            Err(err) => {
                let code = outbox::error_code(&err);
                tracing::warn!(
                    worker = "OutboxDispatchWorker",
                    outbox_event_id = id,
                    error_code = code.as_str(),
                    "outbox claim failed"
                );
                log_run(id, None, "error", Some(&code), started);
                return Err(Error::Message(format!("outbox_claim_failed:{code}")));
            }
        };
        let attempt = claimed.attempts;

        let result = match claimed.event_type.as_str() {
            EVENT_PUBLISHED => Some(outbox::fan_out_event_published(&self.ctx, s, id, token).await),
            EVENT_CANCELLED | EVENT_SCHEDULE_CHANGED | EVENT_REMINDER_24H => {
                Some(outbox::fan_out_event_participants(&self.ctx, s, id, token).await)
            }
            EVENT_POST_EVENT_FOLLOWUP => {
                Some(outbox::fan_out_post_event_followup(&self.ctx, s, id, token).await)
            }
            EVENT_RSVP_RECONFIRMATION_OPEN => {
                Some(outbox::fan_out_rsvp_reconfirmation(&self.ctx, s, id, token).await)
            }
            EVENT_ANNOUNCEMENT => {
                Some(outbox::fan_out_event_announcement(&self.ctx, s, id, token).await)
            }
            ADMIN_FINALIZE_REMINDER => {
                Some(outbox::fan_out_admin_finalize_reminder(&self.ctx, s, id, token).await)
            }
            VOLUNTEER_REMINDER => {
                Some(outbox::fan_out_volunteer_reminder(&self.ctx, s, id, token).await)
            }
            TOPIC_REQUEST_STATUS_CHANGED => {
                Some(outbox::fan_out_topic_request_status_changed(&self.ctx, s, id, token).await)
            }
            ATTENDEE_APPLICATION_RECEIVED
            | ATTENDEE_APPLICATION_REVIEWED
            | ATTENDEE_REGISTRATION_REVOKED
            | SPEAKER_SUBMISSION_RECEIVED
            | SPEAKER_SUBMISSION_REVIEWED
            | SPEAKER_SUBMISSION_REVOKED
            | SPEAKER_SUBMISSION_REVISION_REQUESTED
            | CO_SPEAKER_INVITED
            | VOLUNTEER_APPLICATION_RECEIVED
            | VOLUNTEER_ASSIGNMENT_REVIEWED
            | VOLUNTEER_ASSIGNMENT_COMPLETED => {
                Some(outbox::dispatch_attendee_application(&self.ctx, s, id, token).await)
            }
            _ => None,
        };
        let outcome = match result {
            Some(FanOutResult::Done) => Outcome::Complete,
            Some(FanOutResult::LeaseLost) => Outcome::LeaseLost,
            Some(FanOutResult::Transient(e)) => Outcome::Transient(e),
            Some(FanOutResult::Permanent(e)) => Outcome::Permanent(e),
            None => Outcome::Permanent("unknown_event_type".to_string()),
        };

        let db = &self.ctx.db;
        let (label, error, written) = match &outcome {
            Outcome::LeaseLost => {
                tracing::warn!(
                    worker = "OutboxDispatchWorker",
                    outbox_event_id = id,
                    attempt,
                    "outbox_lease_lost"
                );
                log_run(id, Some(&claimed), "lease_lost", None, started);
                return Ok(());
            }
            Outcome::Complete => (
                "processed",
                None,
                write(|| outbox::complete(db, id, token)).await,
            ),
            Outcome::Transient(e) => (
                "retry",
                Some(e.as_str()),
                write(|| outbox::fail_transient(db, s, id, token, e)).await,
            ),
            Outcome::Permanent(e) => (
                "failed",
                Some(e.as_str()),
                write(|| outbox::fail_permanent(db, id, token, e)).await,
            ),
        };
        match written {
            Ok(0) => {
                tracing::warn!(
                    worker = "OutboxDispatchWorker",
                    outbox_event_id = id,
                    attempt,
                    "outbox_lease_lost"
                );
                log_run(id, Some(&claimed), "lease_lost", error, started);
                Ok(())
            }
            Ok(_) => {
                if matches!(outcome, Outcome::Complete) {
                    let user_ids: Vec<i64> = db
                        .query_all_raw(Statement::from_sql_and_values(
                            DbBackend::Postgres,
                            "SELECT DISTINCT user_id FROM user_notifications WHERE outbox_event_id = $1::bigint",
                            vec![id.into()],
                        ))
                        .await
                        .unwrap_or_default()
                        .into_iter()
                        .filter_map(|row| row.try_get::<i64>("", "user_id").ok())
                        .collect();
                    crate::services::realtime::notify_user_notifications_created(
                        &self.ctx, &user_ids,
                    );
                    crate::services::realtime::publish_throttled(
                        &self.ctx,
                        crate::services::realtime::RealtimeModule::Announcements,
                        "admin:notifications",
                        crate::services::realtime::EventAudience::AdminOnly,
                        std::time::Duration::from_secs(2),
                    );
                }
                log_run(id, Some(&claimed), label, error, started);
                Ok(())
            }
            Err(err) => {
                let code = outbox::error_code(&err);
                tracing::error!(
                    worker = "OutboxDispatchWorker",
                    outbox_event_id = id,
                    attempt,
                    error_code = code.as_str(),
                    "outbox result not written; the lease will expire and the sweep retries"
                );
                log_run(id, Some(&claimed), "error", Some(&code), started);
                Err(Error::Message(format!("outbox_write_failed:{code}")))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    const TEST_PAUSES: [Duration; 2] = [Duration::from_millis(1), Duration::from_millis(1)];

    #[test]
    fn loco_retry_is_off() {
        assert_eq!(OutboxDispatchWorker::max_retries(), 0);
    }

    #[test]
    fn write_pauses_are_200ms_then_1s() {
        assert_eq!(
            WRITE_PAUSES,
            [Duration::from_millis(200), Duration::from_secs(1)]
        );
    }

    #[test]
    fn payload_is_only_the_id() {
        assert_eq!(
            serde_json::to_string(&OutboxDispatchArgs { outbox_event_id: 9 }).unwrap(),
            r#"{"outbox_event_id":9}"#
        );
        assert_eq!(outbox::unique_key(9), "outbox:9");
    }

    #[test]
    fn outbox_dispatch_args_deserializes_v13_and_legacy_queue_payloads() {
        let v13: OutboxDispatchArgs = serde_json::from_str(r#"{"outbox_event_id":9}"#).unwrap();
        assert_eq!(v13, OutboxDispatchArgs { outbox_event_id: 9 });

        let legacy_with_speaker: OutboxDispatchArgs =
            serde_json::from_str(r#"{"outbox_event_id":9,"speaker_id":42,"speaker_name":"Minh"}"#)
                .unwrap();
        assert_eq!(
            legacy_with_speaker,
            OutboxDispatchArgs { outbox_event_id: 9 }
        );

        let legacy_with_nulls: OutboxDispatchArgs =
            serde_json::from_str(r#"{"outbox_event_id":9,"speaker_id":null,"speaker_name":null}"#)
                .unwrap();
        assert_eq!(legacy_with_nulls, OutboxDispatchArgs { outbox_event_id: 9 });
    }

    #[test]
    fn event_published_outbox_payload_is_backward_compatible() {
        let pid = uuid::Uuid::new_v4();

        let v13_json = serde_json::json!({ "event_pid": pid });
        let v13: EventPublishedOutboxPayload = serde_json::from_value(v13_json).unwrap();
        assert_eq!(v13.event_pid, Some(pid));
        assert_eq!(v13.speaker_id, None);
        assert_eq!(v13.speaker_name, None);
        assert_eq!(
            serde_json::to_value(&v13).unwrap(),
            serde_json::json!({ "event_pid": pid })
        );

        let legacy_int: EventPublishedOutboxPayload = serde_json::from_str(&format!(
            r#"{{"event_pid":"{pid}","speaker_id":42,"speaker_name":"Minh"}}"#
        ))
        .unwrap();
        assert_eq!(legacy_int.event_pid, Some(pid));
        assert_eq!(legacy_int.speaker_id, Some(serde_json::json!(42)));
        assert_eq!(legacy_int.speaker_name.as_deref(), Some("Minh"));

        let legacy_uuid_speaker: EventPublishedOutboxPayload = serde_json::from_str(&format!(
            r#"{{"event_pid":"{pid}","speaker_id":"{}","speaker_name":null}}"#,
            uuid::Uuid::new_v4()
        ))
        .unwrap();
        assert_eq!(legacy_uuid_speaker.event_pid, Some(pid));
        assert_eq!(legacy_uuid_speaker.speaker_name, None);

        let minimal_empty: EventPublishedOutboxPayload = serde_json::from_str("{}").unwrap();
        assert_eq!(minimal_empty, EventPublishedOutboxPayload::default());
    }

    #[tokio::test]
    async fn write_retries_three_times_then_gives_up() {
        let calls = AtomicUsize::new(0);
        let r = write_with(&TEST_PAUSES, || {
            calls.fetch_add(1, Ordering::SeqCst);
            async { Err::<u64, _>(DbErr::Custom("down".into())) }
        })
        .await;
        assert!(r.is_err());
        assert_eq!(calls.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn write_stops_at_the_first_success() {
        let calls = AtomicUsize::new(0);
        let r = write_with(&TEST_PAUSES, || {
            let n = calls.fetch_add(1, Ordering::SeqCst);
            async move {
                if n == 0 {
                    Err(DbErr::Custom("blip".into()))
                } else {
                    Ok(1)
                }
            }
        })
        .await;
        assert_eq!(r.unwrap(), 1);
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }
}
