//! The publish side of the outbox (design 10.2, 10.3, 10.4.4): TC-PUB-01 (outbox part),
//! TC-PUB-03 (no outbox), TC-PUB-04, TC-OBX-01 and TC-OBX-02.
//!
//! TC-OBX-02 approach: the real `BackgroundQueue` (`QueueHarness`, `config/test_queue.yaml`,
//! worker loop not started) with the `pg_loco_queue` table renamed for the duration of the
//! request, so `enqueue_unique` fails with a database error exactly like an unreachable queue.
//! (Loco refuses to boot `BackgroundQueue` without a `queue` section, and an unreachable queue
//! URI fails the boot.)

use event_platform::{
    app::App,
    authz::Actor,
    models::{_entities::outbox_events, outbox_events::event_published_dedupe_key},
    services::{events, outbox},
};
use std::time::Duration;

use loco_rs::{boot::run_task, task, testing::prelude::*};
use sea_orm::{ConnectionTrait, EntityTrait};
use serde_json::{json, Value};
use serial_test::serial;

use crate::{
    support::{
        app_server, create_speaker, fake_smtp::Reply, insert_event, log_capture, login,
        queue_harness::QueueHarness, row, valid_event_body, TEST_PASSWORD,
    },
    workers::outbox::{bulk_users, email_count, int, outbox_row, sql, tune, within},
};

async fn outbox_rows(ctx: &loco_rs::app::AppContext) -> Vec<outbox_events::Model> {
    outbox_events::Entity::find().all(&ctx.db).await.unwrap()
}

fn stub_deliveries(ctx: &loco_rs::app::AppContext) -> usize {
    ctx.mailer
        .as_ref()
        .expect("mailer")
        .deliveries()
        .messages
        .len()
}

async fn sweep_task(ctx: &loco_rs::app::AppContext) {
    run_task::<App>(
        ctx,
        Some(&"outbox_sweep".to_string()),
        &task::Vars::default(),
    )
    .await
    .expect("outbox_sweep task");
}

async fn draft(ctx: &loco_rs::app::AppContext, speaker_id: i64) -> (String, i64) {
    let pid = insert_event(ctx, speaker_id, Some(speaker_id), "draft", &[]).await;
    let id = row(ctx, &pid).await.id;
    (pid, id)
}

// ---------------------------------------------------------------------------------------------
// TC-PUB-01 (outbox part)
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn tc_pub_01_publish_three_times_writes_exactly_one_outbox_row() {
    within(async {
        let boot = boot_test::<App>().await.unwrap();
        let ctx = boot.app_context.clone();
        let speaker = create_speaker(&ctx, "pub01@example.test").await;
        let actor: Actor = speaker.to_actor().unwrap();
        bulk_users(
            &ctx,
            "p1",
            1,
            3,
            "CASE i WHEN 2 THEN 'opted_out' ELSE 'ok' END",
        )
        .await;
        let (pid, event_id) = draft(&ctx, speaker.id).await;
        let expected_bound = int(&ctx, "SELECT max(id) FROM users").await;

        let first = events::publish(&ctx, &actor, &pid).await.unwrap();
        // A user who registers after the publish is above the bound.
        bulk_users(&ctx, "p1late", 1, 1, "'ok'").await;
        let second = events::publish(&ctx, &actor, &pid).await.unwrap();
        let third = events::publish(&ctx, &actor, &pid).await.unwrap();
        assert_eq!(first.published_at, second.published_at);
        assert_eq!(first.published_at, third.published_at);

        let rows = outbox_rows(&ctx).await;
        assert_eq!(
            rows.len(),
            1,
            "one outbox row, however often it is published"
        );
        let o = &rows[0];
        assert_eq!(o.event_type, "event.published");
        assert_eq!(o.aggregate_type, "event");
        assert_eq!(o.aggregate_id, event_id);
        assert_eq!(o.dedupe_key, event_published_dedupe_key(event_id));
        assert_eq!(o.dedupe_key, format!("event.published:{event_id}"));
        assert_eq!(o.payload, json!({ "event_pid": pid }));
        assert_eq!(o.fanout_upper_bound, Some(expected_bound));
        // ForegroundBlocking ran the dispatch job inline after the first commit.
        assert_eq!(o.status, "processed");
        assert_eq!(o.attempts, 1, "re-publishing enqueued nothing more");
        assert_eq!(o.recipients_created, 2);
        assert_eq!(email_count(&ctx, event_id).await, 2);
        // WS-C: the email worker is real, so the inline jobs sent the mails through the stub
        // mailer and nothing is left pending.
        assert_eq!(
            int(
                &ctx,
                &format!(
                    "SELECT count(*) FROM email_notifications                      WHERE event_id = {event_id} AND status = 'sent' AND attempts = 1"
                )
            )
            .await,
            2
        );
        assert_eq!(ctx.mailer.as_ref().unwrap().deliveries().count, 2);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn publish_that_fails_or_is_refused_writes_no_outbox_row() {
    within(async {
        let boot = boot_test::<App>().await.unwrap();
        let ctx = boot.app_context.clone();
        let speaker = create_speaker(&ctx, "pub-fail@example.test").await;
        let actor = speaker.to_actor().unwrap();

        // starts_in_past: validation fails after the lock, before any write.
        let past = insert_event(
            &ctx,
            speaker.id,
            Some(speaker.id),
            "draft",
            &[
                ("starts_at", "now() - interval '1 day'"),
                ("ends_at", "now() - interval '22 hours'"),
            ],
        )
        .await;
        assert!(events::publish(&ctx, &actor, &past).await.is_err());

        // TC-PUB-03: a cancelled event is refused with a 409.
        let cancelled = insert_event(&ctx, speaker.id, Some(speaker.id), "cancelled", &[]).await;
        let err = events::publish(&ctx, &actor, &cancelled).await.unwrap_err();
        assert_eq!(err.code(), "invalid_state_transition");

        assert!(outbox_rows(&ctx).await.is_empty());
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// TC-PUB-04
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn tc_pub_04_a_draft_never_produces_an_outbox_or_an_email() {
    within(async {
        let boot = boot_test::<App>().await.unwrap();
        let ctx = boot.app_context.clone();
        let server = app_server(&boot);
        create_speaker(&ctx, "pub04@example.test").await;
        bulk_users(&ctx, "p4", 1, 5, "'ok'").await; // opted-in users exist
        let token = login(&server, "pub04@example.test", TEST_PASSWORD).await;

        // Create, then edit, a draft through the API.
        let created = server
            .post("/api/v1/events")
            .authorization_bearer(&token)
            .json(&valid_event_body())
            .await;
        assert_eq!(created.status_code(), 201, "{}", created.text());
        let body: Value = serde_json::from_str(&created.text()).unwrap();
        let id = body["id"].as_str().expect("event id").to_string();
        let patched = server
            .patch(&format!("/api/v1/events/{id}"))
            .authorization_bearer(&token)
            .json(&json!({ "title": "Edited draft" }))
            .await;
        assert_eq!(patched.status_code(), 200, "{}", patched.text());

        // Sweeps find nothing, however often they run.
        for _ in 0..3 {
            sweep_task(&ctx).await;
        }
        assert!(outbox_rows(&ctx).await.is_empty());
        assert_eq!(
            int(&ctx, "SELECT count(*) FROM email_notifications").await,
            0
        );
        assert_eq!(stub_deliveries(&ctx), 0);
        assert_eq!(row(&ctx, &id).await.status, "draft");
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// TC-OBX-01
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn tc_obx_01_commit_without_enqueue_is_recovered_by_the_sweep() {
    within(async {
        let boot = boot_test::<App>().await.unwrap();
        let ctx = boot.app_context.clone();
        let speaker = create_speaker(&ctx, "obx01@example.test").await;
        let actor = speaker.to_actor().unwrap();
        bulk_users(
            &ctx,
            "o1",
            1,
            6,
            "CASE i WHEN 2 THEN 'opted_out' WHEN 3 THEN 'unverified' WHEN 4 THEN 'suspended' ELSE 'ok' END",
        )
        .await;
        let (pid, event_id) = draft(&ctx, speaker.id).await;

        // `publish_in_tx` is the commit-only seam: the enqueue step after the commit is skipped,
        // which is what a crash (or a queue outage) between the two looks like.
        let event = events::publish_in_tx(&ctx, &actor, &pid).await.unwrap();
        assert_eq!(event.status, "published");
        let o = outbox_rows(&ctx).await;
        assert_eq!(o.len(), 1);
        assert_eq!(o[0].status, "pending");
        assert_eq!((o[0].attempts, o[0].queued_at), (0, None));
        assert_eq!(email_count(&ctx, event_id).await, 0);

        // The task, in ForegroundBlocking, runs the job inline.
        sweep_task(&ctx).await;
        let o = outbox_row(&ctx, o[0].id).await;
        assert_eq!(o.status, "processed");
        assert_eq!(o.recipients_created, 3);
        assert_eq!(email_count(&ctx, event_id).await, 3, "o1, o5, o6 are eligible");
        // WS-C: the email worker is real, so the inline jobs sent the mails through the stub
        // mailer and nothing is left pending.
        assert_eq!(
            int(
                &ctx,
                &format!(
                    "SELECT count(*) FROM email_notifications                      WHERE event_id = {event_id} AND status = 'sent' AND attempts = 1"
                )
            )
            .await,
            3
        );
        assert_eq!(ctx.mailer.as_ref().unwrap().deliveries().count, 3);
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// TC-OBX-02
// ---------------------------------------------------------------------------------------------

/// Drop guard for the queue-table rename of TC-OBX-02. If the body panics (or the total timeout
/// drops the future) while `pg_loco_queue` is renamed, `drop` renames it back over a fresh
/// connection on a helper thread (a drop cannot await), so no later test sees a missing queue.
struct RestoreQueueTable {
    uri: String,
    armed: bool,
}

impl RestoreQueueTable {
    fn new(uri: &str) -> Self {
        Self {
            uri: uri.to_string(),
            armed: true,
        }
    }

    /// The test restored the table itself.
    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for RestoreQueueTable {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let uri = self.uri.clone();
        let _ = std::thread::spawn(move || {
            let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            else {
                return;
            };
            runtime.block_on(async move {
                if let Ok(db) = sea_orm::Database::connect(uri).await {
                    let _ = db
                        .execute_unprepared(
                            "DO $$ BEGIN IF to_regclass('pg_loco_queue_down') IS NOT NULL AND to_regclass('pg_loco_queue') IS NULL THEN ALTER TABLE pg_loco_queue_down RENAME TO pg_loco_queue; END IF; END $$",
                        )
                        .await;
                }
            });
        })
        .join();
    }
}

#[tokio::test]
#[serial]
async fn tc_obx_02_a_failing_enqueue_does_not_change_the_200() {
    within(async {
        // The real BackgroundQueue (config/test_queue.yaml, worker loop not started). The queue
        // table is renamed for the duration of the request, so `enqueue_unique` fails with a
        // database error exactly like an unreachable queue; the rename is undone afterwards
        // (and by `RestoreQueueTable` if the body panics or the test times out). (Loco refuses to boot BackgroundQueue without a queue
        // section, and an unreachable queue URI fails the boot, so this is the clean way.)
        let h = QueueHarness::boot(vec![Reply::Accept250]).await;
        let ctx = h.ctx.clone();
        let speaker = create_speaker(&ctx, "obx02@example.test").await;
        bulk_users(&ctx, "o2", 1, 3, "'ok'").await;
        let (pid, event_id) = draft(&ctx, speaker.id).await;
        let token = login(&h.server, "obx02@example.test", TEST_PASSWORD).await;

        // Leftover of an earlier aborted run, if any.
        sql(&ctx, "DROP TABLE IF EXISTS pg_loco_queue_down").await;
        let mut restore = RestoreQueueTable::new(&ctx.config.database.uri);
        sql(
            &ctx,
            "ALTER TABLE pg_loco_queue RENAME TO pg_loco_queue_down",
        )
        .await;
        log_capture::start();
        let response = h
            .server
            .post(&format!("/api/v1/events/{pid}/publish"))
            .authorization_bearer(&token)
            .await;
        let logs = log_capture::stop();
        sql(
            &ctx,
            "ALTER TABLE pg_loco_queue_down RENAME TO pg_loco_queue",
        )
        .await;
        restore.disarm();
        let (status, text) = (response.status_code().as_u16(), response.text());

        assert_eq!(status, 200, "{text}");
        let body: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(body["status"], "published");
        assert!(
            logs.contains("WARN") && logs.contains("enqueue of the outbox job failed"),
            "expected a warn about the failed enqueue:
{logs}"
        );
        let o = outbox_rows(&ctx).await;
        assert_eq!(o.len(), 1);
        assert_eq!(
            (o[0].status.as_str(), o[0].attempts, o[0].queued_at),
            ("pending", 0, None)
        );
        assert_eq!(email_count(&ctx, event_id).await, 0);
        assert!(h.rows().await.is_empty(), "nothing was enqueued");

        // The sweep recovers it (the queue is back): a unique job `outbox:<id>` is enqueued.
        let s = tune(&ctx, |_| {});
        let report = outbox::sweep_and_enqueue(&ctx, &s).await.unwrap();
        assert_eq!(report.marked, vec![o[0].id]);
        assert_eq!(report.enqueue_failures, 0);
        let rows = h.rows().await;
        assert_eq!(rows.len(), 1);
        assert_eq!(
            rows[0].unique_key.as_deref(),
            Some(format!("outbox:{}", o[0].id).as_str())
        );
    })
    .await;
}

/// The happy path on the real queue: publish enqueues one unique job whose payload is only the
/// id; the registered worker (Loco `max_retries` 0) fans out and completes; the email jobs of
/// the batch are enqueued after the batch commit.
#[tokio::test]
#[serial]
async fn publish_enqueues_a_unique_id_only_job_and_the_worker_completes_it() {
    within(async {
        let mut h = QueueHarness::boot(vec![Reply::Accept250]).await;
        let ctx = h.ctx.clone();
        let speaker = create_speaker(&ctx, "obxq@example.test").await;
        bulk_users(&ctx, "q1", 1, 4, "'ok'").await;
        let (pid, event_id) = draft(&ctx, speaker.id).await;
        let token = login(&h.server, "obxq@example.test", TEST_PASSWORD).await;

        let response = h
            .server
            .post(&format!("/api/v1/events/{pid}/publish"))
            .authorization_bearer(&token)
            .await;
        assert_eq!(response.status_code(), 200, "{}", response.text());
        let outbox_id = int(&ctx, "SELECT id FROM outbox_events").await;
        let rows = h.rows().await;
        let job = rows
            .iter()
            .find(|r| r.name == "OutboxDispatchWorker")
            .expect("outbox job queued");
        assert_eq!(
            job.unique_key.as_deref(),
            Some(format!("outbox:{outbox_id}").as_str())
        );
        assert_eq!(job.task_data, json!({ "outbox_event_id": outbox_id }));

        h.start_worker();
        h.wait_for_status(
            &format!("outbox:{outbox_id}"),
            "completed",
            Duration::from_secs(30),
        )
        .await;
        h.wait_until("4 email jobs", Duration::from_secs(30), |rows| {
            rows.iter()
                .filter(|r| r.name == "SendEmailNotificationWorker")
                .count()
                == 4
        })
        .await;
        h.stop().await;

        assert_eq!(outbox_row(&ctx, outbox_id).await.status, "processed");
        assert_eq!(email_count(&ctx, event_id).await, 4);
        for r in h
            .rows()
            .await
            .iter()
            .filter(|r| r.name == "SendEmailNotificationWorker")
        {
            let keys: Vec<&str> = r
                .task_data
                .as_object()
                .unwrap()
                .keys()
                .map(String::as_str)
                .collect();
            assert_eq!(keys, vec!["email_notification_id"], "ids only");
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn publishing_through_the_api_dispatches_inline_in_foreground_mode() {
    within(async {
        let boot = boot_test::<App>().await.unwrap();
        let ctx = boot.app_context.clone();
        let server = app_server(&boot);
        let speaker = create_speaker(&ctx, "pubapi@example.test").await;
        bulk_users(&ctx, "pa", 1, 2, "'ok'").await;
        let (pid, event_id) = draft(&ctx, speaker.id).await;
        let token = login(&server, "pubapi@example.test", TEST_PASSWORD).await;

        let response = server
            .post(&format!("/api/v1/events/{pid}/publish"))
            .authorization_bearer(&token)
            .await;
        assert_eq!(response.status_code(), 200, "{}", response.text());
        // The response body is the unchanged event view: no outbox detail leaks into it.
        let text = response.text();
        assert!(
            !text.contains("outbox") && !text.contains("fanout"),
            "{text}"
        );
        let o = outbox_rows(&ctx).await;
        assert_eq!(o.len(), 1);
        assert_eq!(o[0].status, "processed");
        assert_eq!(email_count(&ctx, event_id).await, 2);
        // WS-C: the email worker is real, so the inline jobs sent the mails through the stub
        // mailer and nothing is left pending.
        assert_eq!(
            int(
                &ctx,
                &format!(
                    "SELECT count(*) FROM email_notifications                      WHERE event_id = {event_id} AND status = 'sent' AND attempts = 1"
                )
            )
            .await,
            2
        );
        assert_eq!(ctx.mailer.as_ref().unwrap().deliveries().count, 2);
    })
    .await;
}
