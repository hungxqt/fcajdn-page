# Phase 5 Implementation Plan: Notifications

Source of truth: `docs/SYSTEM_DESIGN.md` v1.2. This is the largest and riskiest phase, so read the design carefully before editing.

**Design sections to read:**
- **Requirements and tables:** 2.4.1, 2.6 (FR-NOTI-01..07), 6.8–6.10 (tables), 6.12 (retention)
- **Endpoints and flows:** 8.4 (#11–13), 8.8 (#43–45), 9.5 (sequence)
- **Background jobs:** **10.1–10.13 (all of it)**: components, enqueue, outbox, retry/lease contract, SQL (a)–(i) for both tables, pseudocode, defaults, fan-out algorithm and proofs, templating, error classification, logging, rate limiting
- **Config:** 13.4 (`settings.notifications` keys and boot checks), 13.5
- **Tests:** 15.3 (TC-PUB-04, TC-WRK-01..04, TC-OBX-01..02, TC-MAIL-01..07), 15.4 (TC-FAN-01..04, TC-RETRY-01..04, TC-LEASE-01..03, TC-SPK-CON-01, TC-PUB-CON-01), 15.4.1 (TC-EMAIL-LEASE-01..04, TC-FAN-BOUND-01), 15.5
- **Roadmap and appendix:** 16 Phase 5 (acceptance), 18.3 (V8, V14, V15, V17), 19.2 DDL (~line 4481), 19.3 (the reconciliation queries for outbox and lease)

**Project context to read:**
- `AGENTS.md`
- `.agents/HANDOFF.md` §2.3–2.5 (conventions)
- `.agents/tasks/phase4/REPORT.md`
- Existing code to build on:
  - `src/workers/auth_email.rs` and `src/services/auth_email.rs`: worker pattern, `deliver_now` with timeout, error classification
  - `src/mailers/auth.rs`: tera 2.x rendering, `escape_html`
  - `src/services/events.rs`: `publish_in_tx` and the **`after_publish_commit` hook**
  - `src/settings.rs`
  - `src/app.rs`: `connect_workers`, `after_context`
  - `tests/support/{fake_smtp,queue_harness,log_capture}.rs`
  - `tests/services/{event_concurrency,registration_concurrency}.rs`: the race harness

**Logistics:**
- Paths: `<root>` = `C:/cmd-folder/fcaj-sharing/web-source`. Shells: PowerShell 7 and Bash.
- Give cargo commands a timeout of at least 1 200 000 ms.
- The dev server is stopped. Do not start it.
- Order: **WS-A → review → WS-B → review → WS-C → review → WS-D → review → WS-E → review → integration**, strictly sequential.
- Opus reviewers may hit the 5-hour usage limit. If a review stops, the orchestrator resumes it after the reset.

---

## 0. Decisions

| # | Decision |
|---|---|
| N1 | **Follow the design SQL literally.** Claim, renew, checkpoint, complete, transient, permanent, sweep (10.4.4 (a)–(i), 10.4.5 (a0)–(h)), the publish-time outbox insert and the fan-out CTE (10.5.2) are implemented exactly as written: parameterised `Statement::from_sql_and_values` or sea-query, all time comparisons using Postgres `now()`. Record V14 (`make_interval(secs => …)` with a `double precision` param, `power()`) and V15 (data-modifying CTE through SeaORM `query_one`, `array_agg` result) in the notes. |
| N2 | **Loco retry is off for these workers.** `OutboxDispatchWorker` and `SendEmailNotificationWorker` are registered with `queue.register(...)` (`max_retries = 0`). The unit test asserts `max_retries() == 0` (TC-RETRY-02 (c)). Payloads hold internal ids only. Unique keys are `outbox:<id>` and `email:<id>`. Enqueue `perform_later_unique` after commit, and log `warn` on failure. Fan-out uses `perform_all_later` for each batch's inserted ids. |
| N3 | **Service seams for tests.** Each worker's steps are public service functions, so tests can "stop in the middle" (design 15.4.1). There are no test hooks in production code.<br>• Outbox: `services::outbox::{claim, renew_lease, fan_out_batch, complete, fail_transient, fail_permanent, sweep}`. The worker `perform` composes them.<br>• Email: `services::email_notifications::{defer, claim, recheck_and_render, revalidate, send, mark_sent, skip, fail_transient, fail_permanent, sweep, admin_retry}`. |
| N4 | **Publish writes the outbox (10.4.4).**<br>• `publish_in_tx` inserts the `outbox_events` row with `fanout_upper_bound = (SELECT COALESCE(max(id),0) FROM users)` and `ON CONFLICT (dedupe_key) DO NOTHING`, in the same transaction, only on the draft → published transition. Re-publishing an already published event writes nothing.<br>• `after_publish_commit` enqueues `OutboxDispatchWorker` (unique `outbox:<id>`). A failed enqueue is logged `warn`, and the response stays 200 (TC-OBX-02).<br>• The returned event and its response are unchanged. |
| N5 | **Settings.**<br>• `settings.notifications` gets every 13.4 key, plus `unsubscribe_token_secret`, `outbox_retention_days` (30) and `email_retention_days` (180).<br>• `after_context` validates the 13.4 constraints. A violation fails the boot with the key name.<br>• `unsubscribe_token_secret`: dev has a fake default via `get_env`, test has a fixed fake value, production uses `get_env` with no default.<br>• `config/test.yaml` uses small values where the tests need them. Individual tests can override by building settings explicitly. |
| N6 | **Rate limiter (V17).** A small in-process token bucket on `tokio::time` (`src/services/rate_limiter.rs`), shared via `shared_store`, with `acquire_within(Duration) -> bool`. No new crate. Unit tests cover rate accuracy and the timeout. Auth emails do not go through it (10.11). |
| N7 | **Mail.**<br>• Templates live in `src/mailers/event_notifications/event_published/{subject,text,html}.t`, rendered with tera 2.x like `src/mailers/auth.rs`.<br>• Every user value in `html.t` uses `\| escape_html` (TC-MAIL-07).<br>• Locals per 10.6: `starts_at_local` is formatted with `chrono-tz` from `event.timezone`; `event_url` and `unsubscribe_url` use `settings.frontend_url`. **No `online_url`.**<br>• `Message-ID: <en-<pid>@<settings.mail.domain>>`, the same on every attempt.<br>• Send with `deliver_now` inside `tokio::time::timeout(send_timeout)`, and classify the result with the Phase 1 helper (10.8). Never `Mailer::mail*`. |
| N8 | **Unsubscribe token** (10.6): `base64url(user_pid ":" type) "." base64url(HMAC-SHA256(secret, payload))`. Use the `hmac` crate, which is already in the tree via loco-rs; add it as a direct dependency with the same major version. Verification is constant-time (`verify_slice`). The token never expires. A bad token returns `400 invalid_token`. |
| N9 | **Preferences.**<br>• Signup with `subscribe_event_announcements = true` inserts `notification_preferences(event_published, email_enabled=true, consented_at=now())` in the register transaction. This replaces the Phase 1 TODO.<br>• `GET /me/notification-preferences` lists every catalogue type, using `email_enabled: false` and `consented_at: null` where no row exists.<br>• `PUT` takes `{preferences:[{type, email_enabled}]}`. An unknown type or a duplicate type returns `validation_failed`. It upserts, and sets `consented_at=now()` when a type is enabled; disabling keeps `consented_at`.<br>• `POST /notification-preferences/unsubscribe` takes `{token}` and returns `200 {type, email_enabled:false}`. It is idempotent. |
| N10 | **Admin endpoints.**<br>• **#43** `GET /admin/events/{id}/notification-summary` returns the exact 8.8 keys. An event without outbox returns null outbox fields and zero counts.<br>• **#44** `GET /admin/email-notifications`:<br>  • filters: `status` (default `failed`), `event_id`;<br>  • `sort`: `-created_at` or `-failed_at`, with an `id` tiebreak;<br>  • pagination;<br>  • items: `id` (pid), `status`, `recipient_email` masked (`l***@example.com`), `attempts`, `last_error_code`, `last_error`, `event {id, title}`, timestamps.<br>• **#45** `POST …/{id}/retry` is a single `UPDATE … WHERE status='failed'` (`attempts=0`, `available_at=now()`, `queued_at=now()`, errors cleared), then an enqueue after commit. It returns `202` with the row. Any other status returns `409 invalid_state_transition`. |
| N11 | **Tasks.**<br>• `outbox_sweep` and `email_notification_sweep` implement steps (g) and (h) and enqueue each returned id.<br>• `purge_history` hard-deletes `outbox_events` that are `processed` and older than `outbox_retention_days` (by `processed_at`), and `email_notifications` older than `email_retention_days` (by `created_at`), in batches.<br>• Add all three to the `scheduler:` blocks per 13.4 (`run every 1 minute` ×2, cron `0 0 3 * * * *`). |
| N12 | **Truncate and lock order.**<br>• `App::truncate` order: `email_notifications`, `outbox_events`, `notification_preferences`, then the existing order.<br>• Outbox and email rows are locked only inside worker transactions, never together with events, users or registrations (5.6).<br>• The publish transaction inserts the outbox row while it holds the event lock. That is an insert, not a lock wait. |
| N13 | **Logging (10.10).** Structured `info` per run: `worker`, `outbox_event_id` / `email_notification_id`, `attempt`, `outcome`, `duration_ms`, `error_code`. The named warns: `outbox_lease_lost`, `email_lease_lost_before_send`, `email_lease_lost_after_send`, `email_outcome_unknown_resend`. Never log email bodies, unsubscribe tokens or full addresses (mask them). |
| N14 | **Commits.** Local only, prefixed `phase5 ws-X: …`. Stage files by name, use LF line endings, and end the message with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`. Never push or touch git config. |

---

## 1. File ownership

| Path | Owner |
|---|---|
| 3 migrations (or 1, design-equivalent), entities, `src/models/{notification_preferences,outbox_events,email_notifications}.rs`, `src/settings.rs` + boot validation, config `settings.notifications` blocks, `src/services/{unsubscribe_tokens,rate_limiter}.rs`, `Cargo.toml` (`hmac`), `App::truncate`, `tests/models/notifications.rs` | A |
| `src/services/outbox.rs`, `src/workers/outbox_dispatch.rs`, outbox write in `src/services/events.rs` (`publish_in_tx`, `after_publish_commit`), `src/tasks/outbox_sweep.rs`, worker registration in `src/app.rs`, `tests/workers/outbox*.rs` | B |
| `src/services/email_notifications.rs`, `src/workers/send_email_notification.rs`, `src/mailers/event_notifications.rs` + templates, `src/tasks/{email_notification_sweep,purge_history}.rs`, scheduler config entries, `tests/workers/email_notification*.rs` | C |
| Preferences (#11–13) and signup storage in `src/services/identity.rs`, admin #43–45, their controllers, views and request tests | D |
| `tests/services/notification_concurrency.rs` and other fault-injection and acceptance tests, `tests/security/notifications.rs`, bug fixes | E |
| `tests/support/*` | Any WS may **add** to it. Never change existing signatures. |
| `.agents/tasks/phase5/verification-notes.md` | Each WS appends `## ws-X`. |
| `docs/SYSTEM_DESIGN.md`, `REPORT.md`, `.agents/HANDOFF.md` | Integration only. |

---

## 2. Workstreams

**Gate after every WS:** `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, all green, with the real output recorded. Then append the notes and make one commit.

### WS-A: schema, models, settings, tokens, rate limiter

- A1. Migrations implementing the 19.2 DDL exactly for the three tables, with `down`. Round trip on dev. Regenerate the entities. Update truncate (N12).
- A2. Models:
  - `before_save` hooks for `updated_at` (and `pid` where the app sets it);
  - status enums;
  - `notification_preferences` helpers: `find_for_user`, `upsert`, `is_enabled(user_id, type)`.
- A3. Settings and boot validation (N5), with unit tests for every constraint violation.
- A4. Unsubscribe token module (N8), with unit tests for the round trip, tampering, a wrong secret and malformed input.
- A5. Rate limiter (N6), with unit tests.
- A6. `tests/models/notifications.rs`: every CHECK, unique constraint and FK action (`ON DELETE CASCADE` for preferences, `SET NULL` for the outbox FK on email) with SQLSTATE and constraint names, plus the hooks.

### WS-B: outbox write and OutboxDispatchWorker

- B1. Outbox write in `publish_in_tx`, plus enqueue in `after_publish_commit` (N4).
- B2. `services::outbox` (N1, N3), `OutboxDispatchWorker` (pseudocode 10.4.4 and 10.5.2, including the `write()` retry wrapper: 3 tries, 200 ms then 1 s), registration (N2), and the `outbox_sweep` task.
  - Each batch runs in its own transaction with `SET LOCAL lock_timeout '3s'` and `statement_timeout = fanout_statement_timeout_seconds`.
  - A cancelled event ends the run as `Done`.
  - Inserted emails get `queued_at = now()`.
  - After commit, call `perform_all_later` on the inserted ids, ignoring and logging errors.
  - **In WS-B, `SendEmailNotificationWorker` does not exist yet.** Add a minimal placeholder worker in `src/workers/send_email_notification.rs` that returns `Ok(())`, so enqueue compiles and runs in ForegroundBlocking. WS-C replaces its body.
- B3. Tests (`tests/workers/outbox*.rs`):
  - publish writes exactly one outbox row with the right `fanout_upper_bound`, payload and dedupe key;
  - re-publish writes no new row;
  - TC-PUB-01 (outbox part);
  - TC-PUB-04: a draft never produces an outbox, even after sweeps;
  - TC-OBX-01: commit without enqueue (call `publish_in_tx` only), then sweep, gives a `processed` outbox and email rows;
  - TC-OBX-02: enqueue fails and the API still returns 200 with the outbox `pending`. Use a context or queue that fails, and record how;
  - claim conditions, including not yet due, already owned, already done and out of attempts;
  - TC-FAN-01..04;
  - TC-RETRY-01 and 02 (outbox halves);
  - TC-LEASE-01..03;
  - TC-FAN-BOUND-01;
  - sweep steps (g) and (h);
  - backoff and terminal `failed`;
  - eligibility filter: opted out, unverified, suspended, `id > bound`.

### WS-C: SendEmailNotificationWorker, mail, sweeps, purge

- C1. `services::email_notifications` (N1, N3) and the worker (pseudocode 10.4.5): rate limiter before claim → defer (a0); claim; outcome-unknown warn; recheck (event published, user active and verified, preference enabled) and render inside `email_prepare_timeout`; revalidate (b); SMTP inside `send_timeout`; classify; write with retries (200 ms, 1 s, 5 s).
- C2. Mailer and templates (N7). Tasks `email_notification_sweep` and `purge_history` (N11). Scheduler config entries.
- C3. Tests. Use `tests/support/fake_smtp.rs`, and `into_builder().mailer(..)` per V10 to point the worker at the fake server.
  - TC-WRK-01..04;
  - TC-MAIL-01..07;
  - TC-RETRY-02 (b), 03, 04;
  - TC-EMAIL-LEASE-01..04;
  - skip reasons;
  - `Message-ID` stable across attempts;
  - no `online_url` in the mail;
  - the unsubscribe link verifies;
  - purge deletes only rows past retention.

### WS-D: preferences API, signup storage, admin API

- D1. Signup storage and #11–13 (N9), and admin #43–45 (N10). Controllers use `cargo loco generate controller … --auth`; remove the stubs. Every route must appear in `cargo loco routes`.
- D2. Request tests:
  - signup with and without opt-in;
  - GET lists every type, PUT validation (unknown type, duplicate type), `consented_at` behaviour;
  - unsubscribe: valid, tampered, wrong type, repeated;
  - #43 exact keys and counts;
  - #44 masking, filters, sorts, pagination, non-admin 403;
  - #45 `failed` → 202 then a send, any other status → 409, unknown id → 404;
  - the end-to-end flow: opt-in user + publish → `email_notifications` row → sent through the stub mailer.

### WS-E: concurrency, fault injection, acceptance, security

- E1. `tests/services/notification_concurrency.rs`:
  - TC-PUB-CON-01 in full: 10 concurrent publishes give exactly 1 outbox, and after the workers run, exactly one email row per recipient;
  - TC-SPK-CON-01 in full: publish vs revoke. No outbox when publish returns 403, exactly 1 when it returns 200;
  - TC-RETRY-02 (a) and (b): concurrent `perform` on one row;
  - TC-EMAIL-LEASE-03: 10 claimers × 100 rounds;
  - the "kill worker mid fan-out, restart" acceptance case (abort the task after N batches, expire the lease, sweep, rerun) gives exactly one row per in-range recipient, all sent;
  - use the existing race harness conventions.
- E2. `tests/security/notifications.rs`:
  - payloads (`pg_loco_queue.task_data`) contain only ids;
  - logs contain no full email, token or body (use `log_capture`);
  - #44 never shows an unmasked address;
  - unsubscribe tokens can't be forged;
  - views contain no numeric ids.
- E3. Close the review MINOR items assigned to WS-E. Run the notification concurrency file 10× and the full suite 3×. Fix flakes at the root.

### Integration (orchestrator)

- Gate; Haiku route check.
- **Real Mailpit run:** start the server with the worker, plus the scheduler (`cargo loco scheduler` or `start --all`, whichever WS-C confirms). Opt in a user, publish, and confirm the email arrives in Mailpit with a working unsubscribe link. Observe a scheduled sweep run (V8 done).
- 19.3 reconciliation queries.
- Design doc 0.8, 16 status, 18.3 (V8, V14, V15, V17). REPORT, HANDOFF, commit. Push only if the user asks. Restart the server.

---

## 3. Review protocol

Same as earlier phases. A fresh Opus reviewer works read-only on source and writes `review-X.md` and `review-X.json` here. BLOCKER or MAJOR findings go back to the worker. WS-B and WS-C reviewers must re-derive the lease and fencing invariants from 10.4 and 10.5 and check each SQL statement against the design text.
