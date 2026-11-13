//! Harness for tests that need the real `BackgroundQueue` (plan 2.13): boots the app in the
//! `test_queue` environment (`config/test_queue.yaml`: PostgreSQL queue, Loco worker loop, short
//! retry backoff, SMTP to `127.0.0.1:2526`), starts a scripted fake SMTP server on that port, and
//! reads `pg_loco_queue` rows.
//!
//! The worker loop is started explicitly (`start_worker`) so a test can enqueue several jobs
//! before any of them runs.
// Not every test file uses every helper.
#![allow(dead_code)]

use std::{sync::Arc, time::Duration};

use chrono::{DateTime, Utc};
use event_platform::app::App;
use loco_rs::{
    app::{AppContext, Hooks},
    bgworker::Queue,
    boot::StartMode,
    environment::Environment,
    TestServer,
};
use sea_orm::{ConnectionTrait, DbBackend, Statement};
use serde_json::Value;
use tokio::task::JoinHandle;

use super::{
    fake_smtp::{FakeSmtp, Reply},
    testkit::app_server,
};

/// Fixed SMTP address in `config/test_queue.yaml`.
pub const SMTP_ADDR: &str = "127.0.0.1:2526";

/// One row of `pg_loco_queue`.
#[derive(Debug, Clone)]
pub struct QueueRow {
    pub id: String,
    pub name: String,
    pub status: String,
    pub attempts: i32,
    pub run_at: DateTime<Utc>,
    pub unique_key: Option<String>,
    pub priority: i32,
    pub task_data: Value,
    /// The whole row serialised as JSON text, for "this string appears nowhere" checks.
    pub raw: String,
}

pub struct QueueHarness {
    pub ctx: AppContext,
    pub server: TestServer,
    pub smtp: FakeSmtp,
    queue: Arc<Queue>,
    worker: Option<JoinHandle<()>>,
}

impl QueueHarness {
    /// Boot the app in `test_queue` mode. The worker loop is not running yet.
    pub async fn boot(script: Vec<Reply>) -> Self {
        let smtp = FakeSmtp::start(SMTP_ADDR, script).await;
        let env = Environment::Any("test_queue".to_string());
        let config = App::load_config(&env).await.expect("test_queue config");
        let boot = App::boot(StartMode::ServerAndWorker, &env, config)
            .await
            .expect("boot test_queue app");
        let server = app_server(&boot);
        let ctx = boot.app_context;
        let queue = ctx.queue_provider.clone().expect("queue provider");
        Self {
            ctx,
            server,
            smtp,
            queue,
            worker: None,
        }
    }

    /// Start the Loco worker loop (dequeue, run handler, retry/complete/fail, reaper).
    pub fn start_worker(&mut self) {
        assert!(self.worker.is_none(), "worker already running");
        let queue = self.queue.clone();
        self.worker = Some(tokio::spawn(async move {
            if let Err(err) = queue.run(vec![]).await {
                panic!("queue worker stopped with an error: {err}");
            }
        }));
    }

    /// Stop the worker loop and wait for it.
    pub async fn stop(&mut self) {
        let _ = self.queue.shutdown();
        if let Some(handle) = self.worker.take() {
            let _ = tokio::time::timeout(Duration::from_secs(20), handle).await;
        }
    }

    pub fn queue(&self) -> &Arc<Queue> {
        &self.queue
    }

    /// Every row of `pg_loco_queue`, oldest first.
    pub async fn rows(&self) -> Vec<QueueRow> {
        let results = self
            .ctx
            .db
            .query_all_raw(Statement::from_string(
                DbBackend::Postgres,
                "SELECT id::text AS id, name::text AS name, status::text AS status, \
                        attempts::int4 AS attempts, run_at, unique_key::text AS unique_key, \
                        priority::int4 AS priority, task_data::text AS task_data, \
                        row_to_json(q)::text AS raw \
                 FROM pg_loco_queue q ORDER BY created_at, id",
            ))
            .await
            .expect("select pg_loco_queue");
        results
            .into_iter()
            .map(|r| QueueRow {
                id: r.try_get("", "id").unwrap(),
                name: r.try_get("", "name").unwrap(),
                status: r.try_get("", "status").unwrap(),
                attempts: r.try_get("", "attempts").unwrap(),
                run_at: r.try_get("", "run_at").unwrap(),
                unique_key: r.try_get("", "unique_key").unwrap(),
                priority: r.try_get("", "priority").unwrap(),
                task_data: serde_json::from_str(&r.try_get::<String>("", "task_data").unwrap())
                    .unwrap(),
                raw: r.try_get("", "raw").unwrap(),
            })
            .collect()
    }

    pub async fn row(&self, id: &str) -> QueueRow {
        self.rows()
            .await
            .into_iter()
            .find(|r| r.id == id)
            .unwrap_or_else(|| panic!("no queue row {id}"))
    }

    /// Poll until `done(rows)` is true, or panic with the rows after `timeout`.
    pub async fn wait_until(
        &self,
        what: &str,
        timeout: Duration,
        done: impl Fn(&[QueueRow]) -> bool,
    ) -> Vec<QueueRow> {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let rows = self.rows().await;
            if done(&rows) {
                return rows;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "timed out waiting for {what}; rows: {rows:#?}"
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// Wait until the row with this unique key has the given status.
    pub async fn wait_for_status(
        &self,
        unique_key: &str,
        status: &str,
        timeout: Duration,
    ) -> QueueRow {
        let rows = self
            .wait_until(&format!("{unique_key} to be {status}"), timeout, |rows| {
                rows.iter()
                    .any(|r| r.unique_key.as_deref() == Some(unique_key) && r.status == status)
            })
            .await;
        rows.into_iter()
            .find(|r| r.unique_key.as_deref() == Some(unique_key) && r.status == status)
            .expect("row")
    }
}

impl Drop for QueueHarness {
    fn drop(&mut self) {
        let _ = self.queue.shutdown();
        if let Some(handle) = self.worker.take() {
            handle.abort();
        }
    }
}
