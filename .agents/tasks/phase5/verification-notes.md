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

## ws-C

### Built
- `src/services/email_notifications.rs` (design 10.4.5, SQL copied statement for statement, bound parameters, every comparison on `now()`): `defer` (a0), `claim` (a), `recheck_and_render`, `revalidate` (b), `send`, `mark_sent` (c), `skip` (d), `fail_transient` (e, with `outcome_unknown`), `fail_permanent` (f), `sweep` (g then h, ids sorted), `sweep_and_enqueue`, `enqueue` (`perform_later_unique`, key `email:<id>`), `admin_retry(ctx, pid) -> Result<Model, AppError>` (the single N10 `UPDATE ... WHERE status='failed' RETURNING *`, then enqueue after commit; `NotFound` for an unknown pid, `InvalidStateTransition{from: <status>, to: "pending"}` otherwise), plus `write`/`write_with` (the retry wrapper), `mask_email` (`l***@example.com`, for WS-D's #44) and `error_code`. Every release statement clears both lease columns; every write after the claim carries `lease_token = $token`.
  - `recheck_and_render` is one read-only SELECT (email row + user + event + speaker + preference). Skip reasons in this order: `event_not_published` (event missing or not `published`), `user_inactive` (not `active` or not verified), `opted_out` (no row or disabled). A render error or unknown timezone is `Permanent("render_error")`, logged `error`. The recipient is the user's **current** `users.email`.
  - `send` wraps `Mailer::deliver_now` in `timeout(send_timeout)` and classifies with the Phase 1 `classify_send` (now `pub`, with `SendOutcome`, in `workers/auth_email.rs`). `SendResult::Transient{outcome_unknown}` is true for `timeout` and `smtp_timeout`.
- `src/workers/send_email_notification.rs`: `perform` composes the services in the order of the pseudocode: rate limiter `acquire_within(rate_limit_max_wait)` before the claim (failure: `defer`, outcome `deferred`, no claim, no attempt); claim (warn `email_outcome_unknown_resend` when `send_started_at` is set); recheck + render inside `timeout(email_prepare_timeout)` (elapsed: transient `prepare_timeout`, outcome known); revalidate (0 rows: warn `email_lease_lost_before_send`, no send); send; fenced write (0 rows: warn `email_lease_lost_after_send`, or `..._before_send` for the pre-SMTP writes). `Err` only for a failed claim, recheck, revalidate or result write after the retries (the lease expires and the sweep recovers it). Exactly one structured `info` per run (`worker`, `email_notification_id`, `event_id`, `attempt`, `outcome` in `sent|retry|failed|skipped|noop|deferred` plus `lease_lost|error`, `duration_ms`, `error_code`), including the `Err` paths. No address, body or token is logged (`mask_email` exists for the admin list). `SendEmailArgs` and `max_retries() == 0` unchanged.
- `src/mailers/event_notifications.rs` + `src/mailers/event_notifications/event_published/{subject,text,html}.t`: tera render like `mailers::auth`. Locals per 10.6 (`recipient_name`, `event.{title,starts_at_local,location_type,location_label,venue_name}`, `speaker.name`, `event_url = {frontend_url}/events/<pid>`, `preferences_url = {frontend_url}/settings/notifications`, `unsubscribe_url = {frontend_url}/unsubscribe?token=<issue(...)>`). `starts_at_local` is formatted with `chrono-tz` (`14/12/2026 19:00 Asia/Ho_Chi_Minh`). **No `online_url` local exists.** Every user value in `html.t` uses `| escape_html`. The subject has CR/LF replaced by a space. `Message-ID: <en-<email pid>@<mail.domain>>` via `EmailHeaders.message_id`, stored in `email_notifications.message_id` (same value on every attempt, brackets included). `EventNotificationMailer` implements `Mailer` only to reach `deliver_now`; `Mailer::mail*` is never used.
- Tasks: `src/tasks/email_notification_sweep.rs` (g, h, then enqueue each id), `src/tasks/purge_history.rs` (`purge(db, s, batch_size)`, 1000 rows per statement; emails by `created_at` older than `email_retention_days`, outbox rows only `processed` older than `outbox_retention_days` by `processed_at`). Both registered in `register_tasks`. `scheduler:` entries in `config/development.yaml` and `config/production.yaml`: `email_notification_sweep` (`run every 1 minute`), `purge_history` (`0 0 3 * * * *`); the `outbox_sweep` entry is not duplicated. `cargo loco scheduler --list` shows all four jobs.
- Review-b MINOR items closed:
  1. NULL bound: `classify_fan_out_error` maps `outbox:*` custom errors (missing bound, missing cursor, empty select) to `FanOutResult::Permanent`, everything else to `Transient`; unit test. The DDL `ck_outbox_events_fanout_bound` makes a NULL bound unreachable for the only allowed event type, so the test is a unit test of the classifier, not a DB test.
  2. `tests/workers/outbox_publish.rs`: `RestoreQueueTable` drop guard (renames `pg_loco_queue_down` back over a fresh connection on a helper thread if the body panics or the total timeout drops the future); the test also starts with `DROP TABLE IF EXISTS pg_loco_queue_down`.
  3. `outbox_dispatch.rs`: the per-run line includes `event_id` (the row's `aggregate_id`; 0 when nothing was claimed), and the claim-failure and write-failure paths now emit an `outcome="error"` line. New test `the_per_run_log_line_names_the_outbox_row_and_the_event` (covers the processed and noop lines; the two error paths are not reachable without fault injection, WS-E).
  4. `fan_out_batch_in_tx` is `#[doc(hidden)]` with a "test seam: production code must call `fan_out_batch`" doc.

### Tests
`tests/workers/email_notification.rs` (31 tests, registered in `tests/workers/mod.rs`; every body has the 90 s `within` timeout; SMTP is the scripted fake server through `with_smtp`, so DB state and message counts/contents are asserted). Add-only helpers in `tests/support/fake_smtp.rs`: `ReceivedMessage::{part, header}`.
- TC-WRK-01, 02 (also TC-RETRY-02 (b): two concurrent `perform`, one delivery, `attempts = 1`), 04 (service-level sweep marks `queued_at`, worker reclaims, `attempts = 2`, new token); TC-WRK-03 is covered by the WS-B TC-FAN-02/03.
- TC-MAIL-01 (timeout: `pending`, `timeout`, `send_started_at` kept, backoff 55-61 s), 02 (`failed` at max attempts, sweep ignores), 03 (550: `failed`, `smtp_permanent`, `send_started_at` NULL), 04 (451 then 250: `Message-ID` identical on both messages and in the column), 05 (`opted_out`), 06 (`event_not_published`), 07 (html part has `&lt;script&gt;`, never `<script>`; text part verbatim).
- TC-RETRY-03 (5 attempts, waits 60/120/240/480 within 2 s, 6th run and sweep no-ops), TC-RETRY-04 (failed attempt; sweep with a dead queue sets `queued_at` and the row is not reselected; then the `email_notification_sweep` task sends, `attempts = 2`).
- TC-EMAIL-LEASE-01 (limiter 1/s, wait 1 s, lease 3 s, 20 rows, 4 tasks: sent rows `attempts = 1`, others `pending`, `attempts = 0`, deferred; no `sending` row; message count equals sent count; no `email_lease_lost*` log), 02 (service level: A claim, expire, B claim/render/revalidate/send/mark_sent, then A's revalidate and every write return 0; and through the real worker: the worker is held in the recheck by an `ACCESS EXCLUSIVE` lock on `events`, the test steals the row, the worker logs `email_lease_lost_before_send` and does not send, B finishes), 03 (10 claimers x 100 rounds behind a `Barrier`, exactly one winner each round; variant: a revalidated lease cannot be claimed or swept, window = `send_timeout + persist_margin`), 04 (A sends and never persists; sweep, B logs `email_outcome_unknown_resend`, resends: 2 messages with the same `Message-ID`, `sent`, `attempts = 2`; variant `attempts = max`: sweep closes the row `failed` / `outcome_unknown`, plus `lease_expired` when no send started).
- Also: skip reasons and their precedence (event, then account, then preference; suspended, unverified, no event, no preference row), the current address is used (`recipient_email` untouched), no `online_url` / meet URL anywhere in the mail, the unsubscribe link in text and html verifies with `unsubscribe_tokens::verify` (right user pid and type; a tampered token fails), render error (unknown timezone) is permanent, no permit defers by `rate_limit_defer_seconds` with no claim and `attempts = 0` (and the row is sent once a permit exists), `prepare_timeout` (recheck blocked by a table lock), one `info` line per run with the right outcome and no address/token in the worker's lines, admin retry (reset, enqueue failure only logged, `InvalidStateTransition`, `NotFound`, then sent), sweep task, `purge_history` (31 d processed outbox purged; 29 d processed, failed and pending kept; 181 d email purged, 179 d kept; an email that referenced a purged outbox row lives on with a NULL reference) and batches of 2 (2+2+1, idempotent).
- Adjusted WS-B tests: none failed once mail really sends (they use `queue_down` or only asserted counts). Their assertions were strengthened instead: TC-PUB-01, `publishing_through_the_api_dispatches_inline_in_foreground_mode` and TC-OBX-01 now also assert every email row is `sent` with `attempts = 1` and that the stub mailer got exactly that many deliveries.
- Fence experiment: removing the `lease_token` check from (c) and (b) makes both TC-EMAIL-LEASE-02 tests fail (reverted).

### Scheduler alongside the server in dev (read from Loco 1.3.1 `src/cli.rs`, `src/boot.rs`, `src/scheduler.rs`; the server was not started)
- `cargo loco start --all` (or `-a`) = `StartMode::All`: server, Loco worker loop and scheduler in one process. `start --server-and-worker --scheduler` is also `All`. `start --scheduler` alone = server + scheduler **without** the worker (`ServerAndScheduler`); `start --worker --scheduler` = worker + scheduler (`WorkerAndScheduler`). `start --server-and-worker` (what the dev setup used so far) has **no** scheduler (`run_scheduler: false`), so no sweep runs there.
- `boot::start` does `tokio::spawn(scheduler.run())` when `run_scheduler` is set; the scheduler reads `config.scheduler` of the environment. Each job is a **subprocess** (`<current exe> task <name>` with `LOCO_ENV` set; `output: stdout` in the config) started at each cron tick, so a sweep is its own short process that enqueues into `pg_loco_queue`, and the worker loop of the main process runs the jobs. A standalone scheduler is `cargo loco scheduler` (add `--list` to print the jobs, `--name`/`--tag` to select).
- For the integration step: run `cargo loco start --all`, publish, and watch `outbox_sweep` / `email_notification_sweep` stdout every minute. A 7-field cron (`0 0 3 * * * *`) is accepted (its first character is a digit, so Loco does not pass it through `english-to-cron`).

### Commands and results
- `cargo fmt --all -- --check`: OK.
- `cargo clippy --workspace --all-targets -- -D warnings`: clean.
- `cargo test --workspace`: 112 unit passed (baseline 101, +11), 404 integration passed (baseline 372, +32: 31 in `email_notification.rs`, 1 in `outbox.rs`), 0 failed (integration run 330.9 s).
- `cargo test --test mod workers::email_notification`: 31 passed in about 21 s. `cargo test --test mod workers::outbox`: 29 passed. `cargo loco scheduler --list` (dev): 4 jobs listed.

### Deviations and notes
- (b) `revalidate` also sets `message_id = $4` (the design SQL does not say where the stored `Message-ID` is written; this is the last statement before SMTP, on the fenced path). Everything else in (a0)-(h) is the design text plus parameter casts.
- `write()` wrapper: first try plus retries after 200 ms, 1 s and 5 s (4 tries, 6.2 s, inside `email_persist_margin_seconds`). The design text says "3 lan (200 ms, 1 s, 5 s)"; I read the three pauses as three retries. WS-B's outbox wrapper keeps 3 tries with 200 ms and 1 s (its pseudocode lists two pauses).
- `fail_transient` / `fail_permanent` store the same short code in `last_error_code` and `last_error` (SMTP error text can carry the address; no raw error text is stored).
- `smtp_timeout` (lettre's own timeout) is treated as outcome-unknown like the tokio timeout; `last_error_code` keeps its original name.
- `purge_history` deletes e-mails of every status past retention (6.12/N11 give no status condition).
- `preferences_url` is `{frontend_url}/settings/notifications` (the design names the local but gives no path); keep that route or change the constant in `mailers/event_notifications.rs`.
- No contract signature changed; PLAN.md is untouched.
- For WS-D: `email_notifications::admin_retry(ctx, pid: Uuid) -> Result<Model, AppError>` is the whole #45 body (404 and 409 `invalid_state_transition` come out as `AppError`; it returns the row as it is after the inline job in ForegroundBlocking, so a request test sees `sent` there); `email_notifications::mask_email` is the masking for #44. The unsubscribe link is `unsubscribe_tokens::issue(secret, user_pid, "event_published")`.
- For WS-E: the lease and concurrency primitives are public (`claim`, `revalidate`, `mark_sent`, ...); TC-EMAIL-LEASE-03 here already runs 10 x 100; TC-RETRY-02 (b) here is one round, to be looped. The helpers `env` and `rcpt` in `tests/workers/email_notification.rs` are private to that file; promote them if the concurrency file needs them.

## ws-D

### Built
- **Signup (N9):** `identity::register_in_tx` upserts `event_published` (enabled, `consented_at = now()`) through `notification_preferences::Model::upsert` inside the register transaction when `subscribe_event_announcements` is true; no row otherwise. The response is identical (test compares the three bodies). Phase 1 TODO removed.
- **Services:** `services/notification_preferences.rs` (`list`, `update`, `unsubscribe`) and `services/admin_notifications.rs` (`event_summary`, `list_emails`, `retry`, `EmailFilter`, `EmailSort`). Views in `views/notifications.rs`. Controllers `notification_preferences.rs` and `admin_notifications.rs` (generated with `--auth`, stubs removed).
- **#11/#12:** all catalogue types, defaults `false`/`null`. PUT validates the whole list first: unknown type is `validation_failed` `errors.type[0].code = unknown_type`; duplicate is `duplicate_type`; nothing is applied on error. Missing, null or mistyped fields are `invalid_request`. Empty list is 200, no change. Upsert in one transaction, full list returned.
- **#13:** verify, `NotificationType::from_str` (unknown maps to `invalid_token`), unknown user pid maps to `invalid_token`; upsert disabled (keeps `consented_at`; a missing row is created disabled). Idempotent.
- **#43:** exactly the 12 keys of 8.8. Outbox found by `dedupe_key = event.published:<id>`; counts by one `GROUP BY status`. No outbox: `outbox_status`, `outbox_attempts`, `fanout_cursor`, `fanout_upper_bound` and `recipients_created` are null (recipients_created is an outbox column), counts 0. **`fanout_cursor` and `fanout_upper_bound` are internal user-id positions**, returned as numbers because 8.8 lists them.
- **#44:** `status` (default `failed`; bad value: `validation_failed` `invalid_status`), `event_id` (malformed: `validation_failed` `invalid_event_id`; unknown: empty page), `sort` `-created_at`/`-failed_at` with `id DESC` tiebreak, `fetch_page`, events batch-loaded with one `IN` query. `recipient_email` masked; no `message_id`, no numeric ids.
- **#45:** `admin_retry`, 202 with the reset row (`pending`) plus its event. Not failed: 409 `invalid_state_transition`; unknown or malformed id: 404.

### Review-c MINOR items closed
1. `purge_history` deletes emails only in `sent`, `failed`, `skipped`. New test `purge_history_never_deletes_pending_or_sending_rows`; the batch test now uses `sent` rows.
2. Stored `message_id` wins: used for revalidate, and written into the mail header in `recheck_and_render`. Test `the_stored_message_id_survives_a_domain_change`.
3. `send` maps codes through `to_send_result`: `smtp_timeout` becomes `timeout` (outcome unknown, keeps `send_started_at`); `smtp_connection`, `smtp_tls`, `mailer_error` become `smtp_transient`; `message_build_error` and `mailer_not_configured` become `render_error`, logged at `error`. `classify_send` is unchanged (auth emails). Unit test added.
4. `admin_retry` returns the `UPDATE ... RETURNING` row. Worker test and request test assert the response says `pending` and the DB then shows `sent`.
5. The error log after failed result writes carries `email_notification_id` and `message_id` (Report now has `id` and `message_id`). No dedicated test (needs a failing DB write).

### `cargo loco routes` (new lines)
```
GET  /api/v1/admin/email-notifications
POST /api/v1/admin/email-notifications/{notification_id}/retry
GET  /api/v1/admin/events/{event_id}/notification-summary
GET,PUT /api/v1/me/notification-preferences
POST /api/v1/notification-preferences/unsubscribe
```

### Commands and results
- `cargo fmt --all -- --check`: clean.
- `cargo clippy --workspace --all-targets -- -D warnings`: clean.
- `cargo test --workspace`: 113 unit passed; 436 integration passed (baseline 404; +30 request tests, +2 worker tests), 0 failed, 355 s. Exit 0.
- New files: `tests/requests/{notification_preferences,admin_notifications}.rs` (end-to-end test: opted-in signup + admin publish gives one `sent` row via the stub mailer, the non-opted-in user gets none, and #43/#44 agree).

### Deviations
None to contract signatures; PLAN.md untouched. `recipients_created` is null (not 0) without an outbox.

### For WS-E
- Admin list and summary expose no unmasked address, `message_id`, or numeric ids except the two fan-out positions; add them to the security test.
- Unsubscribe errors never echo the token (tested); log-capture checks for the unsubscribe endpoint are not written.
- `tests/requests/admin_notifications.rs` has helpers `email_row` and `FAILED` that can be reused.

## ws-E: concurrency, fault injection, security, review MINOR items

### Test inventory (14 new integration tests; 113 unit unchanged; baseline 436 integration, now 450)

`tests/services/notification_concurrency.rs` (7):

| Test | What it proves |
|---|---|
| `tc_pub_con_01_ten_publishes_one_outbox_row_one_email_per_recipient` | 10 simultaneous publishes (5 speaker, 5 admin): all 200, one `published_at`, exactly 1 outbox row (`event.published:<id>`), 1 `sent` row (attempts 1) and 1 mail per eligible recipient (40 mixed users, interleaved opted-out / unverified / suspended). |
| `tc_spk_con_01_a_a_refused_publish_writes_no_outbox_row` | `blocked_then` (pg_blocking_pids): publish waits on the held users row, revoke commits, 403, event draft, 0 outbox rows. |
| `tc_spk_con_01_c_publish_vs_revoke_leaves_an_outbox_row_exactly_when_it_published` | 50 rounds, Barrier + alternating busy-wait offset; each round (200, published, exactly 1 outbox) or (403, draft, 0 outbox). Overlap 50/50 rounds (floor 40 %). Split logged only: 17 to 19 published first, 31 to 33 refused over the 10 loop runs. |
| `tc_retry_02_a_looped_concurrent_dispatchers_claim_the_row_once` | 24 rounds x 6 concurrent `OutboxDispatchWorker::perform` on one row: attempts = 1, one row per recipient, no duplicate. Overlap 24/24. |
| `tc_retry_02_b_looped_concurrent_senders_deliver_once` | 24 rounds x 6 concurrent `SendEmailNotificationWorker::perform` on one row, real SMTP to the fake server: exactly 1 delivery, `sent`, attempts = 1. Overlap 24/24. |
| `tc_email_lease_03_variant_nobody_claims_after_a_revalidate` | 30 rounds x 10 claimers after A claimed and revalidated: nobody wins, A keeps lease and attempts = 1. Overlap 30/30. |
| `acceptance_kill_the_dispatcher_mid_fan_out_and_restart` | Design 16 acceptance (below). |

Calls in flight are at most 10 (pool 25). Every test has a total timeout.

**Kill-worker acceptance, how the worker is stopped mid fan-out.** `fanout_batch_size = 5`, 60 mixed users (about 40 eligible), a publish with the queue down. A helper transaction inserts, uncommitted, the `email_notifications` row that batch 2 would insert for its first user. Batch 2's `INSERT .. ON CONFLICT DO NOTHING` then waits on it (proven by `pg_blocking_pids`), after batch 1 committed (asserted: `recipients_created = 5`, cursor > 0, 5 rows). The task is aborted and its backend `pg_terminate_backend`-ed, then the helper rolls back. Then: lease expiry, `outbox::sweep_and_enqueue` (marks the row), the dispatcher again, the email sweep and the inline workers. Asserted: outbox `processed`, `attempts = 2`, one row per eligible recipient, no duplicate dedupe key or user, users above the fan-out bound (signed up after publish) have no row, every row `sent` with attempts 1, the fake SMTP server saw exactly one mail per distinct address.

`tests/security/notifications.rs` (4):
- Whole flow on the real queue (publish, fan-out, one sent, one 550 permanent, one 451 transient, unsubscribe): every `pg_loco_queue` row is one integer id under the right key and contains no `@`, token, title or body text; the log (TRACE, all targets) contains the sent / failed / retry run lines and none of the 4 addresses (including the speaker who logs in), the unsubscribe token, the title or any body line.
- #43, #44 (every status filter), #45: only masked addresses, no `message_id` key or value, numbers only under counter / fan-out / pagination keys, no secret-looking key.
- #11, #12, #13 (and the #13 error body): no secret-looking key, no ids, token never echoed.
- Forged tokens: all 256 single-bit flips of the MAC and every payload bit fail `verify`; through the endpoint, other user's pid with A's MAC, A's payload with B's MAC, wrong secret, empty parts, flipped bits all give `400 invalid_token` with the `notification_preferences` table byte-identical; the genuine token still works and only for its own user.

### E3: review items

- **review-b MINOR-5**, two tests in `tests/workers/outbox.rs`, both with an `Undo` guard (cleanup SQL runs on a helper thread if the body panics or times out):
  - `an_unknown_event_type_fails_permanently_at_the_worker`: the DDL CHECK `ck_outbox_events_type` makes an unknown type impossible, so the test drops that one constraint, inserts an `event.other` row, runs the worker (`failed`, `last_error = unknown_event_type`, lease cleared, no fan-out, second run is a no-op, run line logged), then deletes the row and re-adds the constraint.
  - `perform_returns_err_when_the_result_cannot_be_written_and_the_sweep_recovers`: a `BEFORE UPDATE ... WHEN (NEW.status = 'processed')` trigger raising an exception makes the completion write fail on all 3 tries. Asserted: `Err(outbox_write_failed..)`, elapsed >= 1.1 s, row still `processing` with its lease and the finished fan-out, an ERROR log line and no address in the logs; then the trigger is dropped, lease expired, sweep, second run gives `processed`, attempts 2, no duplicate rows.
- **review-d MINOR-1**: the unreachable `recipient_missing` is now `Prepared::Permanent("render_error")` with an `error` log naming the row (no invented code outside 6.10).
- **review-d MINOR-2**: `to_send_result` and `send` take the row id (`send(ctx, s, email_notification_id, &email)`); the `render_error` error log carries `email_notification_id`. Test `a_mailer_failure_is_render_error_and_its_log_names_the_row` (a context copy with `mailer = None`).
- **review-d MINOR-3**: the retry-409 test now asserts `errors == {from: <status>, to: "pending"}`; the existing-email opt-in test compares the full `(status, body)` with a new-email opt-in registration.

Test-support changes: `tests/workers/mod.rs` makes `outbox` `pub(crate)`; `tests/services/mod.rs` makes `event_concurrency` `pub(crate)` and its race harness items (`race`, `together`, `publish`, `revoke`, `blocked_then`, `world`, `Overlap`, ...) `pub(crate)`; `eligible_count` and `assert_no_duplicates` are `pub(crate)` in `outbox.rs`. No helper moved.

### Production bugs found

None. The only `src/` changes are the two review-d MINOR fixes above (`src/services/email_notifications.rs`, `src/workers/send_email_notification.rs`).

### Skipped

Nothing from the brief. TC-EMAIL-LEASE-03 (a 10 x 100 claim race) already existed; the new test adds the "after revalidate" variant at scale.

### Stability

`cargo test --test mod notification_concurrency` run 10 times in a row (7 tests each):

| Run | Result | Time | publish vs revoke split (published / refused), overlap |
|---|---|---|---|
| 1 | 7 passed | 8.37 s | 19 / 31, 50 of 50 |
| 2 | 7 passed | 8.06 s | 18 / 32, 50 of 50 |
| 3 | 7 passed | 7.95 s | 19 / 31, 50 of 50 |
| 4 | 7 passed | 7.76 s | 17 / 33, 50 of 50 |
| 5 | 7 passed | 7.77 s | 18 / 32, 50 of 50 |
| 6 | 7 passed | 7.94 s | 18 / 32, 50 of 50 |
| 7 | 7 passed | 7.76 s | 17 / 33, 50 of 50 |
| 8 | 7 passed | 7.72 s | 19 / 31, 50 of 50 |
| 9 | 7 passed | 9.09 s | 17 / 33, 50 of 50 |
| 10 | 7 passed | 8.09 s | 18 / 32, 50 of 50 |

`cargo test --workspace`, 3 full runs: 113 unit + 450 integration passed each time, 0 failed (integration 360.4 s, 370.6 s, 361.3 s). `cargo fmt --all -- --check` and `cargo clippy --workspace --all-targets -- -D warnings` clean. Flakes: none observed.

One expectation failed during development (not a flake): the whole-flow security test assumed the sent / failed / retry replies went to recipients in id order; the queue order decides, so the test now compares the sorted set.
