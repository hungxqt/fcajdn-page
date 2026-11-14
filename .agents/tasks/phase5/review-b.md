# Review: Phase 5 WS-B (outbox write, OutboxDispatchWorker, outbox_sweep)

- **Commit:** `d09a397`
- **Reviewer:** fresh Opus. Read-only on source; one temporary experiment edit, reverted.
- **Verdict:** **APPROVED.** No BLOCKER, no MAJOR, 5 MINOR.

## Evidence

### Gate (re-run by the reviewer on the clean tree)

`cargo test --workspace` passes:

- 101 unit tests;
- 372 integration tests, in 284.28 s.

These match the worker's notes. The outbox-only run (`cargo test --test mod workers::outbox`) passes 28 of 28 in about 29 s.

### Fencing experiment

I made two temporary edits to `src/services/outbox.rs`. Each was reverted, and `git status` is clean afterwards.

1. **Checkpoint (c):** I replaced `AND lease_token = $4::uuid` with `AND $4::uuid IS NOT NULL`. **All 28 outbox tests still pass.**
   - This is expected and is **not** a test gap. (c) only runs inside `fan_out_batch_in_tx`, after (b) `renew_lease` has matched on `lease_token = $token` in the same transaction.
   - (b) holds the outbox row lock until COMMIT, so no claim can change the token between (b) and (c).
   - The fence on (c) is therefore defence in depth that no API path can observe. The design keeps it, and so does the code.
2. **Complete (d):** I replaced `AND lease_token = $2::uuid` with `AND $2::uuid IS NOT NULL`. **`tc_lease_02_a_worker_that_lost_its_lease_cannot_write_anything` fails** at `tests/workers/outbox.rs:1246`: `complete(token_a)` returned 1 instead of 0.
   - The same test also asserts 0 rows for `fail_transient`, `fail_permanent`, `renew_lease`, `fan_out_batch` and `fan_out_batch_in_tx` with the stale token.
   - It also checks that `updated_at` did not change.

Each fence that an API path can reach is covered by a test.

### 1. SQL fidelity: word-by-word comparison with 10.4.4 and 10.5.2

Every statement matches the design except for explicit parameter casts (`$n::bigint`, `::uuid`, `::integer`, `::double precision`). The casts are the V14 notes and change nothing.

| Stmt | Location | Result |
|---|---|---|
| (a) claim | `src/services/outbox.rs:111-122` | Identical: SET list, WHERE (`attempts < $max`, the pending/processing OR), `queued_at = NULL` and the RETURNING list. |
| (b) renew | `:156-159` | Identical: `status = 'processing' AND lease_token = $token`. |
| (c) checkpoint | `:266-270` | Identical. `$inserted_count` is `inserted_ids.len()`, which equals `cardinality(inserted_ids)`. |
| (d) complete | `:381-384` | Identical. It clears both lease columns and `last_error`. |
| (e) transient | `:405-413` | Equivalent: `LEAST($base::float8 * power(2, attempts - 1), $cap::float8)`.<br>• `attempts` in SET reads the pre-update value, which is the claimed count, exactly as in the design.<br>• Both CASEs are identical.<br>• It clears `lease_token`, `lease_expires_at` and `queued_at`. |
| (f) permanent | `:439-442` | Identical. It clears both lease columns. |
| (g) sweep close | `:464-467` | Identical. It clears both lease columns. |
| (h) sweep mark | `:474-485` | Identical: same subquery, `ORDER BY id LIMIT … FOR UPDATE SKIP LOCKED`, and `RETURNING id`. The ids are then sorted in Rust, which does no harm. |
| (i) enqueue | `:511-521`, `:537-559` | `perform_later_unique`, key `outbox:<id>`. A failure is counted and logged at `warn`. |
| publish INSERT | `src/services/events.rs:631-645` | Identical: `dedupe_key` `'event.published:' \|\| $1::bigint::text`, `jsonb_build_object('event_pid', $2::text)` and the bound subquery, all in the publish transaction. `RETURNING id` is added; with `ON CONFLICT DO NOTHING`, a conflict returns no row. |
| fan-out CTE | `src/services/outbox.rs:216-242` | Identical to 10.5.2: eligibility predicates, `> $cursor`, `<= $upper_bound`, `ORDER BY p.user_id ASC LIMIT`, the insert columns and values (`'pending', now(), now()`), `ON CONFLICT (dedupe_key) DO NOTHING`, and the three scalar subqueries. |

All time comparisons use `now()`. No process clock is used.

### 2. Fencing (re-derived)

- **Writes after claim.** (b), (c), (d), (e) and (f) all carry `lease_token = $token`. (b) and (d) also require `status = 'processing'`, as the design does.
- **Release statements clear both lease columns** (review-a MINOR-2). That covers (d), (e), (f) and (g). No statement writes only one of the two columns:
  - claim sets both;
  - renew changes only the expiry;
  - (h) touches neither.
- **A stale worker cannot write after a new claim.** A claim succeeds only when `lease_expires_at <= now()` and always installs a new token. After that:
  - every later write by the old token matches 0 rows;
  - a batch transaction that already holds the row lock finishes first; renew has just extended the lease, so the competing claim fails (10.5.3, "Stale worker").
- **`renew_lease` is the first data statement of each batch transaction** (`fan_out_batch_in_tx:196`). Only the two `SET LOCAL` statements come before it, as in the design.

### 3. Fan-out

- **The cursor comes from `batch`, not `ins`.** `batch_last_user_id = max(user_id) FROM batch` (`:241`, `:258`).
- **The checkpoint is atomic with the inserts.** It is the same transaction, and the commit happens only in `fan_out_batch`.
  - TC-FAN-02 variant: if the transaction is dropped before commit, there are no rows and the cursor stays 0.
- **Cancelled event.** The event status is checked after renew. Any status other than `published` gives `Done`; the transaction commits and the worker completes the row.
  - Both cases are tested: cancelled before the first batch, and cancelled between batches.
- **`SET LOCAL`** for `lock_timeout = '3s'` and `statement_timeout = '<n>s'` (`:305-311`). The value is a `u64` from settings, so it cannot be used for injection.
- **The bound is inclusive:** `<= $2` (`:225`).
- **`perform_all_later` runs only after commit.** `fan_out_event_published` calls `enqueue_emails` only on `Progress`, which `fan_out_batch` returns after `tx.commit()`. An error is logged at `warn` and ignored.
- **Termination.** On a non-empty batch the cursor strictly increases, and the bound is fixed. An empty selection, a status other than `published`, LeaseLost or Err each end the loop. TC-FAN-04 checks exactly 12 selections and caps the loop at 12.
- **`fan_out_batch_in_tx` has no production caller other than `fan_out_batch`.** I grepped `src/`: the only callers are `services/outbox.rs:312` and tests. No production path can skip the timeouts (see MINOR-4 on visibility).
- **Error path.** When `fan_out_batch_in_tx` returns `Err`, the `?` drops the transaction. I verified that sqlx 0.9 `PoolConnection::drop` spawns `return_to_pool`, which pings and so flushes the queued ROLLBACK promptly.
  - The lock-timeout test shows the following `fail_transient` succeeds.

### 4. Publish path

- **Outbox insert:** only on draft → published, inside the publish transaction. The `Published` early return gives `(event, None)` before any write. Cancelled and completed are refused with 409 before any write, and that is tested.
- **The bound** is `(SELECT COALESCE(max(id),0) FROM users)` inside the INSERT, so it is read in the same transaction (TC-FAN-BOUND-01 asserts `k + 1`).
- **Re-publish:** no row and no enqueue, because `after_publish_commit` runs only on `Some(outbox_id)`. TC-PUB-01 asserts one row and `attempts = 1` after three publishes.
- **`after_publish_commit`** runs after `tx.commit()`. An `Err` is logged at `warn`, and the result is still `Ok(event)`. TC-OBX-02 asserts 200, the warn, outbox `pending` with `attempts = 0` and `queued_at` NULL, and an empty queue.
- **Phase 3 concurrency tests** (`tests/services/event_concurrency.rs`) still pass in the full run: TC-SPK-CON-01 (a), (b) and (c), TC-PUB-CON-01, and cancel vs publish.

### 5. Worker

- **`max_retries() == 0` for both workers.** It is unit-tested, and both are registered with `queue.register` (`src/app.rs:107-112`).
- **`write()`** makes 3 tries, pausing 200 ms and then 1 s. It is unit-tested for 3 calls when every try fails and for stopping at the first success.
  - **0 rows:** warn `outbox_lease_lost`, then `Ok`, with nothing overwritten.
  - **Still `Err` after the retries:** log `error`, then return `Err`.
- **Payloads hold ids only.** This is unit-tested, and also checked on the real queue: the `task_data` keys of the email jobs are `outbox_event_id` and `email_notification_id`.
- **Logging (N13).** Each run emits a structured `info` with `worker`, `outbox_event_id`, `attempt`, `outcome`, `duration_ms` and `error_code`.
  - `last_error` and `error_code` are value-free codes (`db_error:<sqlstate>`).
  - TC-FAN-01 asserts that no address reaches the logs. See MINOR-3 for the missing fields.

### 6. Tests

- **TC coverage:** TC-PUB-01 (outbox), TC-PUB-03, TC-PUB-04, TC-OBX-01, TC-OBX-02, TC-FAN-01..04, TC-FAN-BOUND-01 (a) and (b), TC-RETRY-01, TC-RETRY-02 (a) and (c), TC-LEASE-01..03 plus the variant, sweep (g) and (h), backoff to terminal, a real `55P03` transient, and eligibility.
  - Every test asserts DB state.
  - Every test has a 90 s total timeout (`within`).
- **Bulk data.**
  - TC-FAN-04: 13 009 users with residues {0, 1, 2} mod 13 ineligible. That is 1000 × 10 + 7 (residues 3..9 of 13001..13009) = 10 007, and the test asserts the count with SQL first.
  - TC-FAN-01, 02 and 03 use 2500 users; the pre-inserted sets are the first 1000 by id, and every third (833).
- **TC-OBX-02 rename approach.** It is safe in practice. The comment claims it is panic-safe, but it is not (see MINOR-2).
  - While the table is renamed, the only code that runs is the HTTP request. The worker loop has not started, and `#[serial]` stops other tests in this binary from running.
  - If the restore is skipped, `pg_loco_queue_down` stays in `event_platform_test_queue`. The next `QueueHarness::boot` runs `dangerously_recreate`, which drops all tables (sea-orm-migration `fresh`); Loco then recreates `pg_loco_queue`. So later tests are not broken, and the next run heals itself.
  - Verified after the full run: `event_platform_test_queue` contains only `pg_loco_queue`.

### 7. Hygiene

- `git ls-files --eol`: all 15 files are `i/lf w/lf`. `git diff --stat 2c62db2 d09a397` shows only the scoped files and no whole-file churn. `tests/support/` is untouched.
- The placeholder email worker is clearly marked: the module doc and the body comment both say it is a WS-C replacement.
- **Scheduler:** `outbox_sweep` runs `run every 1 minute` in development and production (design 13.4). `english-to-cron` supports the `every N minute(s)` forms. Test configs have no scheduler, which is correct.
- **Ownership:** PLAN §1 lists "scheduler config entries" under WS-C, but N11 and B2 cover `outbox_sweep`. Adding only the outbox entry is reasonable. WS-C must add its two entries and must not duplicate this one.

## Findings

### MINOR-1: a NULL `fanout_upper_bound` is retried as transient

`src/services/outbox.rs:168-173`

`renew_lease` turns a NULL bound into `DbErr::Custom("outbox:fanout_upper_bound_missing")`. The fan-out loop then treats that as `Transient`, so the row is retried 6 times (about 31 minutes) before it becomes `failed`.

A row with no bound can never succeed, so the condition is permanent. Publish always sets the bound, so this happens only after manual inserts.

**Fix:** map this case (and `outbox:fanout_cursor_missing`) to `FanOutResult::Permanent`. One way: have `fan_out_event_published` check `error_code(&err).starts_with("outbox:")`. Another: carry a typed error.

### MINOR-2: the TC-OBX-02 comment says the rename is panic-safe, but no guard exists

`tests/workers/outbox_publish.rs:243-247` (comment), `:255-271` (rename and restore)

The restore is a plain statement after the request. A panic or a `within` timeout during the request skips it.

As shown above, the effect heals itself through `dangerously_recreate` and breaks no later test. Still, the comment is false.

**Fix:** run the request inside `AssertUnwindSafe(fut).catch_unwind()` (or `tokio::spawn` and await the `JoinHandle`), then restore unconditionally before re-raising. Also, or instead, start the test with `DROP TABLE IF EXISTS pg_loco_queue_down`. At minimum, correct the comment.

### MINOR-3: the per-run log omits `event_id`, and the two `Err` paths emit no per-run `info`

- `src/workers/outbox_dispatch.rs:71-87`
- `:113-122`
- `:180-190`

10.10 lists `event_id` among the per-run fields, and `claimed.aggregate_id` is available.

The claim-failure path and the write-failure path log `warn` or `error` without `outcome` or `duration_ms`. So the "one `info` per run" metric undercounts the failed runs.

**Fix:**

- Pass `event_id` (the `aggregate_id`) to `log_run` after the claim.
- On the two `Err` paths, call `log_run(id, attempt, "error", Some(code), started)` before returning.

### MINOR-4: the unguarded seam `fan_out_batch_in_tx` is part of the public API

`src/services/outbox.rs:189-194`

It sets neither `lock_timeout` nor `statement_timeout`. Today it has no production caller apart from `fan_out_batch`, which I verified. However, a future caller in `src/` could reach the outbox row lock with no timeouts.

**Fix:** mark it `#[doc(hidden)]` and add `/// Test seam: production code must call fan_out_batch`. Alternatively, have it assert that the timeouts are set: `SHOW lock_timeout` must not be `0`.

### MINOR-5: two worker-level paths are tested only through services or helpers

`tests/workers/outbox.rs` has no test for either of these paths:

1. `OutboxDispatchWorker::perform` on an outbox row with an unknown `event_type`, which should end `failed` with `last_error = unknown_event_type` and the lease cleared. Only `fail_permanent` is tested directly.
2. `perform` returning `Err` when the result write fails after 3 tries. Only `write_with` is unit-tested.

**Fix:**

- For (1), add a `perform` test on a row inserted with `event_type = 'event.other'`.
- For (2), the WS-E fault-injection work can cover it. For example: claim, then `LOCK TABLE outbox_events` from another transaction while a short `lock_timeout` makes all three tries of (d) fail. Then assert `Err`, and assert the row is still `processing` with its lease.

## Notes (no action)

- **A false lease-lost warn can follow an ambiguous commit.** If an attempt commits but its response is lost, `write()` retries. The retry matches 0 rows and logs `outbox_lease_lost` even though the row is correctly finished. The design's wrapper has the same property; the state stays correct.
- **TC-RETRY-02 (a) runs one round with 4 tasks.** WS-E loops it, as the notes say.
- **`ForegroundBlocking` runs the email worker inline per batch.** Once WS-C makes the email worker real, the tests that publish through the API will send through the stub mailer. The notes flag this for WS-C.

## Final state

`git status --short` shows only `?? .agents/tasks/phase5/review-a.{md,json}` (pre-existing) and this review's own two files. No source, test or config changes remain.
