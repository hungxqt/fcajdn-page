# Review E: Phase 5 WS-E (commit `0557272`)

**Verdict: APPROVED.** There are no BLOCKER or MAJOR findings. Six MINOR findings are listed below; they can go to integration or be dropped.

Scope:
- `tests/services/notification_concurrency.rs` (7 tests)
- `tests/security/notifications.rs` (4 tests)
- review-b MINOR-5 (two fault-injection tests in `tests/workers/outbox.rs`)
- review-d MINOR-1..3 (`src/services/email_notifications.rs`, `src/workers/send_email_notification.rs`, two request tests)
- the `pub(crate)` visibility changes
- `verification-notes.md` `## ws-E`

## Evidence

### Runs (this review)

| Run | Code | Result |
|---|---|---|
| `notification_concurrency` #1 | `0557272` | 7 passed, 8.07 s; publish vs revoke 18 / 32, overlap 50/50; RETRY-02 (a) 24/24, (b) 24/24; LEASE-03 variant 30/30 |
| Experiment A: publish-time `ON CONFLICT` removed | modified | `notification_concurrency` 7 passed (19 / 31); `outbox` filter 38 passed |
| Experiment B: fan-out CTE `ON CONFLICT` removed | modified | `notification_concurrency` 7 passed (17 / 33); `outbox` filter **2 failed**: `tc_fan_01_rerun_after_a_batch_with_a_lost_checkpoint` (outbox.rs:433) and `tc_fan_03_a_third_of_the_rows_already_exist` (outbox.rs:206, unique violation) |
| `notification_concurrency` #2 | `0557272` (reverted) | 7 passed, 8.82 s; 16 / 34, overlap 50/50; 24/24, 24/24, 30/30 |
| `security::notifications`, the 409 test, the existing-email signup test, `a_mailer_failure_is_render_error...` | `0557272` | 7 passed |
| `cargo fmt --all -- --check` | `0557272` | clean |

Both experiment edits were reverted by copying back the saved originals. Afterwards `git status --short` was empty, `git diff --stat` was empty, and `git ls-files --eol` showed `i/lf w/lf` for `src/services/events.rs` and `src/services/outbox.rs`.

**What the experiment shows.**
- **Publish-time clause (A).** No test in the repository fails without it, so it is unreachable through the service. `publish_tx` locks the event row (`lock_and_guard`), and a second publisher sees `Published` and returns before the INSERT (`src/services/events.rs:585-587`). TC-PUB-CON-01 proves "exactly one outbox row" through that lock and the state check, not through the dedupe key. The clause is defense in depth, and no test pins it (MINOR-1).
- **Fan-out clause (B).** It is pinned by WS-B's TC-FAN-01 and TC-FAN-03, but not by any `notification_concurrency` test. The kill-worker test doesn't need it: batch 2's rows are rolled back, the cursor stays at batch 1's end, and a plain INSERT also waits on the holder's uncommitted key.

### 1. TC-PUB-CON-01 and TC-SPK-CON-01

**TC-PUB-CON-01** (`notification_concurrency.rs:133-195`):
- 10 `publish` calls go through `together` (one Barrier, one task and connection each), 5 by the speaker and 5 by an admin.
- Asserted:
  - all 200 and no 5xx;
  - every response has the stored `published_at`;
  - exactly one outbox row for the event, and none other in the table;
  - the `dedupe_key` is `event.published:<id>`;
  - `processed` with `attempts = 1` and `recipients_created = eligible`;
  - one row per eligible recipient, with no duplicates;
  - every row is `sent` with `attempts = 1`;
  - mailer stub deliveries = eligible.
- The fixture has 40 mixed users with opted-out, unverified and suspended users interleaved.
- This matches 15.4 in full.

**TC-SPK-CON-01 (a)** (`:203-231`):
- `blocked_then` proves the publish waits on the speaker row using `pg_blocking_pids`.
- Asserted: 403 `forbidden`, the event is still a draft with no `published_at`, 0 outbox rows (event-scoped and table-wide), and 0 email rows.

**TC-SPK-CON-01 (c)** (`:233-291`):
- 50 rounds. Each round uses `race(.., staggered = true)` (Barrier plus an alternating spin offset), on a fresh draft, with the speaker reinstated.
- The revoke must return 200.
- Publish 200 requires the event to be `published` with exactly one outbox row carrying the right key.
- Publish 403 requires `forbidden`, a draft, no `published_at` and 0 outbox rows.
- Any other status panics.
- Only serialisable states are accepted. The split is only logged; overlap is checked by `Overlap::finish` with a floor of 40 %.
- Not asserted: `users.role = 'user'` after each round (MINOR-5).

### 2. TC-RETRY-02 (a)/(b)

`spread` (`:71-98`):
- Spawns n tasks released from one `tokio::sync::Barrier` with a rotating 0–600 µs spin.
- Records `(start, end)` for each task and reports overlap only when the latest start is before the earliest end.
- Every `perform` gets its own pool connection on a 4-thread runtime.
- Overlap was 24/24 in both of my runs.

**(a)** (`:302-353`): 24 rounds × 6 `OutboxDispatchWorker::perform` on a fresh event. Asserted: `processed`, `attempts = 1`, `recipients_created` = eligible, lease cleared, row count = eligible, no duplicates.

**(b)** (`:357-423`): 24 rounds × 6 `SendEmailNotificationWorker::perform`, each on a new row. Real SMTP goes to `FakeSmtp`, and `smtp.messages().len() == round + 1` counts deliveries at the fake server, not in the DB. Each row ends `sent` with `attempts = 1`.

This is real concurrency, and it matches 15.4.

### 3. Kill-worker acceptance (`:555-771`)

**Is the simulation faithful?** Yes.
- A killed process means its PG connection disappears and Postgres rolls back the open batch transaction, including that transaction's lease renewal and checkpoint. The test reproduces exactly that: `abort()` stops the Rust side, and `pg_terminate_backend` makes the server roll back.
- The lease stays held, as it would after a crash. The test then expires the lease, runs `outbox::sweep_and_enqueue` (`marked == [id]`) and a second `perform`, the "restart".
- Holding batch 2 with a conflicting uncommitted insert is a deterministic and valid stop point. The dedupe key format `'event_published:<event>:<user>'` matches the CTE at `src/services/outbox.rs:238`.
- `lock_timeout` is 3 s for each batch. Detection and the abort take a few tens of ms, so the timeout cannot fire first, and `!dispatcher.is_finished()` is asserted.

**Is batch 1 committed and batch 2 uncommitted?** Yes.
- Batch 1: `recipients_created == 5`, `fanout_cursor > 0` and `email_count == 5`, all read on another connection, so committed.
- Batch 2 is uncommitted: after the kill, the row is still `processing` with `recipients_created == 5`.
- Not re-asserted: `email_count` right after the kill (MINOR-3).

**Could `pg_terminate_backend` hit the wrong backend?** No, in practice.
- `waiter[0]` is the only backend with `wait_event_type = 'Lock'` that has `holder_pid` in `pg_blocking_pids`. All tests are serial, so no other session can be waiting on the helper.
- The backend cannot exit before the terminate. It is blocked on the helper's lock, and the helper rolls back only after `pg_terminate_backend`. A backend whose client has gone keeps waiting until it next reads or writes, so its pid cannot be reused yet.
- Not asserted: that `pg_terminate_backend` returned `true`, or that the backend is gone after the 5 s loop (MINOR-3).

**Is everything restored on panic?**
- The `holder` is a `DatabaseTransaction`. If it is dropped by a panic or the timeout, sea-orm and sqlx roll it back when the connection is returned.
- The settings change from `tune` lives in the shared store of this boot only.
- No schema is altered. Nothing else needs restoring.

**Do the final assertions match design 16** ("publish rồi kill worker giữa fan-out, khởi động lại → mọi người nhận trong phạm vi có đúng một bản ghi và email được gửi")? Yes.
- outbox `processed` with `attempts = 2`;
- `recipients_created` = eligible, rows = eligible, no duplicate dedupe key or user;
- users created after the publish (above `fanout_upper_bound`, opted in and verified) have 0 rows;
- after the email sweep, every row is `sent` with `attempts = 1`;
- FakeSmtp saw exactly `eligible` messages, with `eligible` distinct recipients.

One limit: the first run has the queue down, so no batch 1 mail is sent before the kill. "No re-send of an already sent mail after restart" is not exercised (MINOR-4).

### 4. Fault-injection tests (`tests/workers/outbox.rs:1426-1623`)

**Is the restore guaranteed?** Yes.
- Both tests arm `Undo` before altering the schema.
- On the normal path, `finish` runs the cleanup on the test's connection before any assertion. A failing assertion therefore never leaves the schema altered.
- On a panic in setup or `perform`, or on the 90 s `within` timeout, the future is dropped. `Drop` then runs the idempotent cleanup on a new connection, in a helper thread with its own runtime, and joins it.
- `RESTORE_TYPE_CHECK` re-adds `CHECK (event_type IN ('event.published'))`, identical to `migration/src/m20261230_000001_notifications.rs:53`.

**Is the schema change isolated?** Yes. All 449 async tests in the `mod` binary carry `#[serial]`. The only non-serial test is a sync `#[test]` (`tests/models/events.rs:261`) that doesn't touch the DB. Nothing runs while the schema is altered.

**What if the restore fails?** The impact is low.
- `config/test.yaml:36` sets `dangerously_recreate: true`. Loco 1.3.1 `db::converge` then runs `Migrator::fresh` and `up` on every `boot_test` / `request` (`loco-rs-1.3.1/src/db/migrate.rs:21-24`, `boot.rs:464`). The next test's boot drops and recreates every table.
- A dropped CHECK or a leftover trigger therefore cannot persist and cannot quietly weaken the A6 CHECK tests.
- The only residue that survives `fresh` is the plpgsql function `ws_e_fail_processed()`, which is harmless without its trigger. Its only effect is that the next run of that test fails loudly at `CREATE FUNCTION`, and that run's `Undo` then drops it.
- One weakness: `Drop` swallows errors and sets no `lock_timeout` (MINOR-2).

**What the tests assert.**
- **Unknown type:** `failed`, `attempts = 1`, `last_error = unknown_event_type`, `failed_at`, lease and `queued_at` cleared, no fan-out, the second run is a no-op, and the run line carries `failed` and `unknown_event_type`.
- **Write fault:** `Err(outbox_write_failed..)` after at least 1.1 s (3 tries); the row is still `processing` with its lease, `attempts = 1`, 4 rows created; an `ERROR` line is logged and no address appears in the logs. Recovery gives `processed` with `attempts = 2` and no duplicates.
- Together these close review-b MINOR-5 (1) and (2).

### 5. Security tests

- **Payloads.** `QueueHarness::rows()` reads real `pg_loco_queue` rows (`task_data::text`, `row_to_json(q)`).
  - The outbox job is checked as soon as it is queued (`{"outbox_event_id": id}`).
  - After the run, every row is checked: one integer key with the right name, and no `@`, `unsubscribe`, `token`, greeting or title in the raw row.
  - The `>= 3` email jobs assertion makes it non-vacuous.
- **Logs.** `log_capture::start()` switches the global subscriber to `EnvFilter("trace")` for all targets before the boot, and stops only after the unsubscribe.
  - The flow covers publish, fan-out, 250, 550 and 451 replies, the speaker's login and the unsubscribe.
  - It is non-vacuous: it asserts `outbox dispatch finished`, `email notification run finished`, and `outcome="sent"` / `"failed"` / `"retry"`. The list of body lines to look for is asserted non-empty.
  - The forbidden list holds the 4 full addresses, the real token taken from the delivered mail, the title, the greeting, the footer and the body lines.
  - Note: `database.enable_logging: false` in `test.yaml`, so sqlx statement text is not part of the TRACE stream. Production SQL binds parameters, so this is not a gap.
- **#43–45.** The scans are seeded with real values to find:
  - an unmasked recipient `lan.nguyen@rcpt.test`;
  - a `message_id` `<en-0a1b2c3d-secret@mail…>` on three rows;
  - fan-out positions 4242 and 4343;
  - one row in each of the 5 statuses.
  - Assertions: masked `l***@rcpt.test` on every item; no `<en-` or `secret@mail` in any response; numbers only under counter, fan-out or pagination keys; `listed >= 5`; the #45 reset row is checked too.
- **Forgery.**
  - At the service level, every single-bit flip of the 32-byte MAC (256 flips) and of every payload bit fails.
  - At the endpoint, `400 invalid_token` and a byte-identical `row_to_json` snapshot of `notification_preferences` are checked for:
    - B's pid with A's MAC;
    - A's payload with B's MAC;
    - the wrong secret, for A and for B;
    - an empty MAC or an empty payload;
    - 6 MAC bit flips and 4 payload bit flips.
  - Control: A's real token works, and B is untouched.
- **Views.** #11, #12, #13 and the #13 error have no secret-looking key, no numbers and no echoed token.

### 6. Review fixes

- **review-d MINOR-1** (`src/services/email_notifications.rs:253-261`): `Prepared::Permanent("render_error")` plus `tracing::error!(email_notification_id, error_code)`. The doc comment on the `Permanent` variant is updated. The change is minimal and correct.
- **review-d MINOR-2** (`:379-411`): `send` gains `email_notification_id: i64`, which is passed only to `to_send_result` and logged only on the `render_error` branch.
  - The classification is unchanged; the unit test calls are updated with `1`.
  - The worker passes the same `id` it claimed (`src/workers/send_email_notification.rs:320`).
  - Five test call sites pass `r.id`.
  - Behaviour is unchanged.
  - New test `a_mailer_failure_is_render_error_and_its_log_names_the_row`: with `mailer = None`, the row ends `failed/render_error`, the ERROR line carries `email_notification_id=<id>` and no address, and no SMTP traffic happens.
- **review-d MINOR-3:**
  - `tests/requests/admin_notifications.rs:660-664` asserts `errors == {from: name, to: "pending"}` for every non-failed status.
  - `tests/requests/notification_preferences.rs:142-158` compares the full `(status, body)` of an existing-email opt-in with a new-email opt-in.
  - Both are correct and minimal.
- **review-b MINOR-5:** see §4.

### 7. Stability

The worker's 10× table is plausible:
- 7.7–9.1 s per run;
- a split of 17–19 published against 31–33 refused, consistent with the "khoảng 17/33" that the Phase 3 status table in the design records for TC-SPK-CON-01 (c) (`docs/SYSTEM_DESIGN.md:136`);
- overlap 50/50.

My two clean runs: 8.07 s and 8.82 s, both 7/7, with splits 18/32 and 16/34, and full overlap. The two experiment runs were also 7/7. No flake was seen.

### 8. Hygiene

- `git diff --stat 067eb5f 0557272` is identical to the commit (13 files). There is no unrelated churn.
- `git ls-files --eol` shows `i/lf w/lf` on all 13 files. `cargo fmt --check` is clean.
- **Visibility.**
  - `tests/workers/mod.rs` makes `outbox` `pub(crate)`.
  - `tests/services/mod.rs` makes `event_concurrency` `pub(crate)`.
  - In `outbox.rs`, `eligible_count` and `assert_no_duplicates` become `pub(crate)`.
  - In `event_concurrency.rs`, the items imported by the new file become `pub(crate)`, plus `Out` / `Job`, which the exported signatures need.
  - `ev` and `unit` (`event_concurrency.rs:55,59`) became `pub(crate)` without a user outside the module. This is harmless and not worth a finding.
- **Ownership.** The WS-C files are touched only for the assigned review-d fixes. `PLAN.md` and the design doc are untouched.

## Findings

### MINOR-1: no test pins the publish-time `ON CONFLICT (dedupe_key) DO NOTHING`

`src/services/events.rs:639`

Experiment A: removing the clause leaves `notification_concurrency` (7/7) and the `outbox` filter (38/38) green. The event `FOR UPDATE` lock and the `Published` early return already make a second insert impossible through the service. A later refactor that drops the lock or the state check would therefore lose the second guard without any test noticing.

**Fix:** add a deterministic test in `tests/workers/outbox_publish.rs`:
1. Pre-insert an `outbox_events` row with `dedupe_key = 'event.published:<id>'` for a draft event.
2. Call `events::publish`.
3. Expect 200 / `published`, still exactly one outbox row (the pre-existing one, unchanged), and no dispatcher enqueued (`publish_tx` returns `None`).

### MINOR-2: the `Undo` drop path can hang and fails silently

`tests/workers/outbox.rs:1451-1471`

- `Drop` blocks the test's current-thread runtime with `join()`. The cleanup DDL (`ALTER TABLE` / `DROP TRIGGER`) needs an `ACCESS EXCLUSIVE` lock on `outbox_events`, and no `lock_timeout` is set.
- On the timeout path, a dropped in-flight worker transaction may hold a lock that only that same blocked runtime can release, by returning and rolling back the connection. The test then hangs instead of failing.
- Connect and execute errors are discarded with `let _`.
- The effect of a failed restore is bounded, because `dangerously_recreate: true` recreates the schema at the next boot (see §4).

**Fix:**
- Prefix both cleanup constants with `SET lock_timeout = '5s'; `.
- `eprintln!` any connect or execute error in `Drop`.
- Use `CREATE OR REPLACE FUNCTION` at line 1563, so a stray function left over from a killed run doesn't fail the next run.

### MINOR-3: the kill step's effects are not asserted

`tests/services/notification_concurrency.rs:664-689`

- The result of `SELECT pg_terminate_backend(..)` is ignored.
- The 200 × 25 ms wait for the backend to disappear ends silently if the backend is still alive.
- `email_count` is not re-checked after the kill.

The final assertions would still catch a wrong outcome, but a terminate that did nothing would turn the test into "abort only" without anyone noticing.

**Fix:**
- Assert that `pg_terminate_backend` returned `true`.
- After the loop, assert that the pid is no longer in `pg_stat_activity`.
- Assert `email_count(&live, event_id) == 5` before the restart.

### MINOR-4: the kill test never sends a batch 1 mail before the kill

`tests/services/notification_concurrency.rs:622-631`

The first dispatcher runs with `queue_down`, so batch 1's rows are still `pending` at the kill. The test proves one row per recipient and one mail per address, but not that a mail already sent before the crash is not sent again after the restart. A real worker would usually have delivered batch 1 by then.

**Fix:** run the first dispatcher with the live context (inline `ForegroundBlocking`), so batch 1's 5 mails go to FakeSmtp before batch 2 blocks. Assert `smtp.messages().len() == 5` at the mid-point. The final `messages.len() == eligible` and distinct-address assertions then prove there was no re-send.

### MINOR-5: TC-SPK-CON-01 (c) does not assert the role in every round

`tests/services/notification_concurrency.rs:267-282`

Design 15.4 TC-SPK-CON-01 expects `users.role = user` in both branches, and the Phase 3 version asserts it (`event_concurrency.rs:738`). The new rounds check only that the revoke answered 200. The 200 branch also doesn't assert `published_at.is_some()`.

**Fix:** after each round, assert `reload(&w.ctx, w.speaker.id).await.role == "user"`. In the 200 branch, assert `event.published_at.is_some()`.

### MINOR-6: an overlong doc-comment line

`src/services/email_notifications.rs:380`

The new `send` doc line is 134 characters, and rustfmt does not wrap comments. This is the same class of issue as review-d MINOR-4.

**Fix:** wrap it at 100 characters.
