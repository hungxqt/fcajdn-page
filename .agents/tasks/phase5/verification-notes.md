# Phase 5 verification notes

Each workstream appends its own `## ws-X` section: what was built, commands run with their real results, deviations from PLAN.md, open issues.

## ws-A

### Built
- Migration `migration/src/m20261230_000001_notifications.rs` (one migration for the three tables, since they reference each other): the 19.2 DDL verbatim (all constraint and index names), raw SQL. `down` drops `email_notifications`, `outbox_events`, `notification_preferences` (`IF EXISTS`). Registered in `migration/src/lib.rs`.
- Entities regenerated with `cargo loco db entities` (sea-orm-cli 2.0.4). `users` and `events` gained `has_many` relations. Generated types:
  - `notification_preferences::Model`: `id: i64, user_id: i64, notification_type: String, email_enabled: bool, consented_at: Option<DateTimeWithTimeZone>, created_at, updated_at`. The unique `(user_id, notification_type)` appears as `unique_key = "uq_notification_preferences_user_type"`. FK to `users` is `on_delete = "Cascade"`.
  - `outbox_events::Model`: `id: i64, event_type, aggregate_type: String, aggregate_id: i64, dedupe_key: String (unique), payload: Json, status: String, attempts: i32, available_at, queued_at: Option, lease_token: Option<Uuid>, lease_expires_at: Option, fanout_upper_bound: Option<i64>, fanout_cursor: i64, recipients_created: i32, processed_at / failed_at: Option, last_error: Option<String>, created_at, updated_at`.
  - `email_notifications::Model`: `id: i64, pid: Uuid (unique), notification_type: String, user_id: i64, event_id: Option<i64>, outbox_event_id: Option<i64>, recipient_email: String, dedupe_key: String (unique), status: String, attempts: i32, available_at, queued_at: Option, lease_token: Option<Uuid>, lease_expires_at: Option, send_started_at / sent_at / failed_at: Option, skipped_reason / last_error_code / last_error / message_id: Option<String>, created_at, updated_at`. FKs: users `Restrict`, events `Restrict`, outbox_events `SetNull`.
- Models (`src/models/{notification_preferences,outbox_events,email_notifications}.rs`):
  - `NotificationType` (`ALL`, `as_str`, `FromStr`; an unknown value is `AppError::validation("type", "unknown_type", ..)`), `OutboxStatus`, `EmailStatus`, plus `status_enum()` on the outbox and email models.
  - `before_save`: `updated_at = now` on update (all three); `pid = new_v4()` on insert (email only; the caller's pid is overwritten).
  - Preferences: `Model::find_for_user(db, user_id) -> Vec<Model>` (ordered by type), `Model::upsert(db, user_id, NotificationType, enabled) -> Model` (one `INSERT .. ON CONFLICT DO UPDATE .. RETURNING *`: enabling sets `consented_at = now()`, disabling keeps it, a new disabled row has NULL), `Model::is_enabled(db, user_id, NotificationType) -> bool`. All take `&impl ConnectionTrait`, so a transaction works.
  - Key helpers: `outbox_events::event_published_dedupe_key(event_id)` gives `event.published:<id>`; consts `outbox_events::{EVENT_PUBLISHED, AGGREGATE_EVENT}`; `email_notifications::recipient_dedupe_key(type, event_id, user_id)` gives `event_published:<e>:<u>`. Finders: `outbox_events::Model::{find_by_id, find_by_dedupe_key}`, `email_notifications::Model::{find_by_pid, find_by_id}`.
- `App::truncate` order: `email_notifications`, `outbox_events`, `notification_preferences`, then the existing order (test `truncate_hook_clears_notification_tables_first`).
- Settings (`src/settings.rs`): `NotificationSettings` has all 13.4 keys plus `unsubscribe_token_secret`, `outbox_retention_days` (30), `email_retention_days` (180); `#[serde(default)]` on the struct, defaults are the 13.4 values. `unsubscribe_token_secret` is a `Secret` newtype (`expose()`, `Debug` prints `Secret(***)`), default empty, which fails validation. `NotificationSettings::validate()` is called by `AppSettings::from_config`, which `after_context` calls, so a violation fails the boot; the message contains `settings.notifications.<key>`. Config files updated: dev (`get_env UNSUBSCRIBE_TOKEN_SECRET` with a fake default), test and test_queue (fixed fake literal, `send_timeout_seconds: 2`, `max_sends_per_second: 1000`), production (`get_env(name="UNSUBSCRIBE_TOKEN_SECRET")`, no default). `.env.example` and README list the new variable.
- `src/services/unsubscribe_tokens.rs`: `issue(secret: &str, user_pid: Uuid, notification_type: &str) -> String`, `verify(secret: &str, token: &str) -> Result<(Uuid, String), AppError>` (`AppError::InvalidToken` for every failure). `hmac` `verify_slice` (constant time), MAC checked before the payload is parsed, length cap 512.
- `src/services/rate_limiter.rs`: `RateLimiter::new(max_per_second)`, `acquire_within(Duration) -> bool`, `RateLimiter::get(&AppContext) -> Result<Arc<RateLimiter>>`. Stored by `after_context` as `Arc<RateLimiter>` in `shared_store`.
- Tests: `tests/models/notifications.rs` (12), add-only helpers in `tests/support/mod.rs` (`preference_insert_sql`, `outbox_insert_sql`, `email_notification_insert_sql`), 12 settings unit tests, 7 token unit tests, 5 rate limiter unit tests, enum and key unit tests in the three models.

### hmac version
`hmac = "0.12"` (resolves to 0.12.1, the copy loco-rs already uses; it uses digest 0.10, the same as the direct `sha2 0.10`). `Cargo.lock` still has exactly two `hmac` packages (0.12.1 and 0.13.0 from sqlx), so no new copy was added. I also added `"time", "sync"` to the direct `tokio` features (the limiter needs them; before they were enabled only through feature unification).

### Migration round trip (dev DB)
`cargo loco db migrate` (applied `m20261230_000001_notifications`), `cargo loco db down` (rolled it back), `cargo loco db migrate` (applied again). All three succeeded. The dev DB is left migrated.

### Rate limiter accuracy (measured with `cargo test --lib rate_limiter -- --nocapture`)
- 1 task, 26 permits at 50/s: 511.7 ms (ideal 500 ms).
- 5 tasks x 6 permits at 50/s: 588.2 ms (ideal 580 ms).
- Design: bucket size 1, refilled at `rate`, so permits are evenly spaced (at most rate + 1 in any one-second window). A waiter reserves its slot (the balance goes negative), so waiters queue in order. A caller whose wait exceeds the budget gets `false` and consumes nothing (tested: the refusal is immediate, then a patient caller still gets the permit after about 1 s).
- Test bounds are loose (for example 450 to 1500 ms) to stay stable on a loaded machine; the whole limiter suite takes about 1 s.

### Commands and results
- `cargo fmt --all -- --check`: OK.
- `cargo clippy --workspace --all-targets -- -D warnings`: clean.
- `cargo test --workspace`: 94 unit passed (baseline 66, +28), 344 integration passed (baseline 332, +12), 0 failed.

### Deviations and notes
- One migration instead of three (PLAN allowed it).
- Extra boot constraints beyond 13.4 (all name the key): `unsubscribe_token_secret` at least 16 characters; retry bases, batch sizes, statement/prepare/send timeouts, `max_sends_per_second` and both retention days greater than 0; `*_retry_max_seconds >= *_retry_base_seconds`. Reason: a zero base or batch size would misbehave later. The 13.4 constraints are implemented as written (strict `>` for the outbox lease, `>=` for the others).
- A lone `lease_token` (with `lease_expires_at` NULL) on a non-leased row is legal under the DDL `ck_*_lease` (both sides evaluate to false), so the tests only assert the real violations (leased status with no lease; both lease columns set on a non-leased row).
- Timestamps in the hook tests are truncated to microseconds (Postgres precision) before comparing round trips.
- `config/test.yaml` and `config/test_queue.yaml` had a stray CRLF line (index was `mixed`); they are LF now. `.env.example` and `README.md` lost one stray CRLF each for the same reason.
- Scheduler entries and workers are not touched (WS-B and WS-C own them). The production config was not boot-tested with real env vars (no production environment here); `get_env` without a default is the same pattern as `JWT_SECRET`.
- No contract signature changed; PLAN.md is untouched.

### ws-A review fixes

Closed MINOR-1, MINOR-3, MINOR-5 and MINOR-6 of `review-a.md`. MINOR-2 (lease CHECK gap) and MINOR-4 (cosmetic spaces in `down`) are left for the integration step, as instructed.

- MINOR-1: `notification_preferences::Model::upsert` now stamps `consented_at` only when the preference turns on: `CASE WHEN EXCLUDED.email_enabled AND NOT notification_preferences.email_enabled THEN now() ELSE notification_preferences.consented_at END`, still one `ON CONFLICT` statement. `preference_hooks_and_helpers` now also asserts that true to true keeps `consented_at` (and that false to true after a disable still moves it forward).
- MINOR-3: `config/production.yaml` header lists `UNSUBSCRIBE_TOKEN_SECRET` among the required variables.
- MINOR-5: rate limiter timing tests measure from the first acquire (the permit is due 1 s after it, not after the refusals). Upper bounds were widened: 1500 to 4000 ms and 1800 to 5000 ms in the two throughput tests; the refusal check is now "under 900 ms" (a sleep would take about 1 s); the permit must arrive between 900 and 1950 ms after the first acquire (the upper bound still catches refusals that wrongly reserved slots, which would push it to 2 s or more); the queueing test dropped its `done[0] <= 150 ms` bound for `done[0] >= 30 ms`, keeping `done[3] >= 170 ms`.
- MINOR-6: `unsubscribe_tokens::verify` rejects a payload whose type part contains `:` (`InvalidToken`). `authentic_but_malformed_payloads_are_rejected` gained `<uuid>:event:published` and `<uuid>:event_published:`.

Gate results:
- `cargo fmt --all -- --check`: OK.
- `cargo clippy --workspace --all-targets -- -D warnings`: clean.
- `cargo test --workspace`: 94 unit passed, 344 integration passed, 0 failed (counts unchanged: only assertions were added).

## ws-B

### Built
- `src/services/outbox.rs` (design 10.4.4 / 10.5.2, SQL copied statement for statement, bound parameters, every comparison on `now()`):
  - `claim` (a), `renew_lease` (b), `fan_out_batch_in_tx` (b, event status, CTE, (c); no commit, no timeouts: the "die before COMMIT" seam), `fan_out_batch` (own transaction, `SET LOCAL lock_timeout = '3s'`, `SET LOCAL statement_timeout = '<fanout_statement_timeout_seconds>s'`, commit unless `LeaseLost`), `fan_out_event_published` (the loop; after each commit `perform_all_later(SendEmailNotificationWorker, inserted_ids)`, errors logged at `warn` and ignored), `complete` (d), `fail_transient` (e), `fail_permanent` (f), `sweep` (g then h, ids sorted), `sweep_and_enqueue` (g, h, i), `enqueue` (`perform_later_unique`, key `outbox:<id>`).
  - Result types: `Claimed`, `Renewed`, `BatchStep::{LeaseLost, Done, Progress{selected_count, batch_last_user_id, inserted_ids}}`, `FanOutResult`, `SweepReport`. Every fenced write returns the rows written (0 = lease lost). Every release statement (d, e, f, g) clears both `lease_token` and `lease_expires_at` (review-a MINOR-2). `last_error` holds only `db_error:<sqlstate>` style codes (no row values).
- `src/workers/outbox_dispatch.rs`: `OutboxDispatchArgs { outbox_event_id }`; `OutboxDispatchWorker::perform` composes the services: claim, fan-out, and the `write()` wrapper (3 tries, 200 ms then 1 s pauses). 0 rows or `LeaseLost` logs `warn` `outbox_lease_lost` and returns `Ok`; a result that cannot be written after 3 tries logs `error` and returns `Err`; a failing claim returns `Err` too. Structured `info` per run: `worker`, `outbox_event_id`, `attempt`, `outcome` (`noop`, `processed`, `retry`, `failed`, `lease_lost`), `duration_ms`, `error_code`. Unit tests: `max_retries() == 0` (TC-RETRY-02 (c), for both workers), payload shape, the write wrapper (3 tries / stop at first success), the pauses.
- `src/workers/send_email_notification.rs`: **placeholder** for WS-C: `SendEmailArgs { email_notification_id }` (+ `unique_key()` = `email:<id>`); `SendEmailNotificationWorker::perform` returns `Ok(())`.
- `src/services/events.rs`: `publish_in_tx` keeps its signature and stays the commit-only seam. It delegates to a private `publish_tx` that, only on the draft to published transition, runs the 10.4.4 `INSERT ... ON CONFLICT (dedupe_key) DO NOTHING RETURNING id` (bound `(SELECT COALESCE(max(id),0) FROM users)`, payload `{"event_pid": ...}`) in the same transaction. `publish` calls `after_publish_commit(ctx, outbox_id)` (now async) only when a row was written, so a re-publish enqueues nothing. A failed enqueue logs `warn` ("enqueue of the outbox job failed after publish; outbox_sweep will pick it up") and never changes the 200.
- `src/tasks/outbox_sweep.rs` (`outbox_sweep`: (g), (h), then `perform_later_unique` per id; enqueue failures are counted and logged), registered in `register_tasks`; `scheduler:` entry `outbox_sweep` (`run every 1 minute`) in `config/development.yaml` and `config/production.yaml`.
- `src/app.rs` `connect_workers`: `queue.register(OutboxDispatchWorker)` and `queue.register(SendEmailNotificationWorker)` (Loco `max_retries` 0).

### Tests
Files: `tests/workers/outbox.rs`, `tests/workers/outbox_publish.rs` (registered in `tests/workers/mod.rs`).
- Service and worker:
  - claim conditions (not due, owned, processed, failed, out of attempts, takeover of an expired lease);
  - TC-RETRY-01; TC-RETRY-02 (4 concurrent `perform` on one row);
  - TC-FAN-01 (2500 users, batch 1000, 1000 pre-inserted: 3 non-empty batches by log count, `recipients_created = 1500`);
  - TC-FAN-02 (both variants: dies after commit 1, dies before commit 1; `sweep_and_enqueue` runs the replacement inline);
  - TC-FAN-03 (every third row exists; 3 non-empty batches, `recipients_created = 2500 - 833`);
  - TC-FAN-04 (13 009 users in one statement, 10 007 eligible, design `batch_size` 1000, 50 new users after batch 3: 12 selections, 11 non-empty, no rows for ineligible users or `id > bound`);
  - TC-FAN-BOUND-01 (a) and (b) with a real open transaction (`publish_in_tx` sets the bound);
  - eligibility filter (opted out, no preference row, unverified, suspended, `id > bound`); cancelled event (before the first batch and between batches);
  - backoff 60/120/240/300/300 then `failed`; permanent failure;
  - a real transient failure through the worker (the test holds an `ACCESS EXCLUSIVE` table lock, the batch INSERT hits the 3 s `lock_timeout`, `last_error = db_error:55P03`, a retry reaches `processed`);
  - sweep (g) and (h) (batch limit, order, `requeue_after_seconds`, never-selected rows);
  - TC-LEASE-01 (lease 3 s, 10 batches, 1 s pause between, B probes every 200 ms for about 10 s and never claims);
  - TC-LEASE-02; TC-LEASE-03 (A is a spawned task aborted after 2 batches; A's rows deleted to prove B resumes from the checkpoint) and its `attempts = max` variant.
- Publish side:
  - TC-PUB-01 outbox part (3 publishes: 1 row with the right `dedupe_key`, payload and `fanout_upper_bound`; `published_at` unchanged; no extra attempt);
  - a failed or refused publish writes nothing (TC-PUB-03);
  - TC-PUB-04 (API create and edit of a draft, 3 `outbox_sweep` task runs: no outbox, no emails, no deliveries);
  - TC-OBX-01 (`publish_in_tx` only, then the `outbox_sweep` task through `run_task`); TC-OBX-02;
  - a real-queue test: publish enqueues one `OutboxDispatchWorker` job with `unique_key = outbox:<id>` and payload `{"outbox_event_id": id}`; the started worker completes it, and the batch enqueues 4 `SendEmailNotificationWorker` jobs whose payload is `{"email_notification_id": id}` only.
- Large populations are one `generate_series` statement (a CTE inserting users and preferences together, `gen_random_uuid()` for pid and api_key, password `'x'`); no per-user hashing. Every test is wrapped in a 90 s timeout. `tests/support/` was not changed.
- `ForegroundBlocking` runs `perform_later*` inline. Tests that must stop in the middle call the service functions directly. Tests that call `perform` and must not run the email worker use `queue_down(ctx)` (a context clone with `BackgroundQueue` and no provider): the batch's `perform_all_later` then fails, is logged and ignored, which is also the intended failure mode. Settings are overridden per test with `ctx.shared_store.insert(Arc::new(settings))` (`tune`).

### TC-OBX-02 approach
`QueueHarness` (the real `BackgroundQueue`, `config/test_queue.yaml`, worker loop not started). `ALTER TABLE pg_loco_queue RENAME TO pg_loco_queue_down` around the request makes `enqueue_unique` fail with a database error, like an unreachable queue; the table is renamed back right after the request. Rejected: `workers.mode = BackgroundQueue` with the `queue` section removed (Loco refuses to boot: "no `queue` configuration is present"), and an unreachable queue URI (the boot fails). After the request the test asserts: 200, `warn` logged, outbox `pending` with `attempts = 0` and `queued_at` NULL, nothing in the queue. It then runs `sweep_and_enqueue` (queue restored), which enqueues the unique job `outbox:<id>`.

### V14 and V15 (design 18.3)
- V14 (verified): `make_interval(secs => $n::double precision)` with a bound `f64` works in claim, renew, (e) and the sweep. `LEAST($base::double precision * power(2, attempts - 1), $cap::double precision)` (the integer exponent resolves to `power(double precision, double precision)`) gives 60, 120, 240, 300, 300 s with a cap of 300 (backoff test, tolerance 2 s). Every parameter carries an explicit cast (`$1::bigint`, `$2::integer`, `$1::uuid`) so a parameter that is reused or compared to a column has one unambiguous type.
- V15 (verified): the fan-out CTE (`WITH batch AS (...), ins AS (INSERT ... RETURNING id) SELECT ...`) runs through SeaORM `query_one_raw` on a transaction. `selected_count` reads as `i64`, `batch_last_user_id` as `Option<i64>`, and `coalesce(array_agg(id), '{}')` as `Vec<i64>` (`postgres-array` is already enabled). The CTE's INSERT is visible to the checkpoint UPDATE in the same transaction, and a dropped transaction (TC-FAN-02 variant) leaves neither rows nor checkpoint.

### Deviations and notes
- `publish_in_tx` keeps its signature. The outbox id for the enqueue comes from a private `publish_tx` (so the hook is skipped on a re-publish) instead of a lookup by `dedupe_key`.
- `fan_out_batch` returns `Progress` with the inserted ids; the loop enqueues after the commit. The enqueue is not inside `fan_out_batch`, so tests of the service never run the email worker.
- `fan_out_batch_in_tx` is an extra public seam (no commit, no timeouts), used by the "die before COMMIT" variant of TC-FAN-02 and by TC-LEASE-02.
- No contract signature changed; PLAN.md is untouched.
- For WS-C:
  - `SendEmailNotificationWorker` and `SendEmailArgs` live in `src/workers/send_email_notification.rs`: replace the body of `perform`, keep the args.
  - In `ForegroundBlocking` the fan-out runs the email worker inline for every inserted id. Once the body is real, tests that publish through the API with opted-in users (`tc_pub_01...`, `publishing_through_the_api...`, TC-OBX-01 and the TC-FAN tests that call `outbox_sweep`/`sweep_and_enqueue`) will send through the stub mailer and may need adjusting. The tests that call `perform` use `queue_down(ctx)` and are unaffected.
  - `tests/workers/outbox.rs` exports `queue_down`, `tune`, `bulk_users`, `published_event`, `add_outbox`, `within` for reuse.
- For WS-E: TC-RETRY-02 (a) is covered here with 4 tasks and one round; WS-E should loop it. The fan-out kill test can reuse `fan_out_batch` + `expire_lease` + `sweep_and_enqueue` (TC-LEASE-03 here does it with `tokio::spawn` and `abort`).

### Commands and results
- `cargo fmt --all -- --check`: OK.
- `cargo clippy --workspace --all-targets -- -D warnings`: clean.
- `cargo test --workspace`: 101 unit passed (baseline 94, +7), 372 integration passed (baseline 344, +28), 0 failed (integration run 302.85 s).
