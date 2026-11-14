# Review: Phase 5 WS-C (commit `96d2fe2`)

**Scope:** `SendEmailNotificationWorker`, `services::email_notifications`, the `event_published` mailer and templates, `email_notification_sweep`, `purge_history`, the scheduler entries, and the review-b MINOR 1–4 fixes.

**Verdict:** **APPROVED.** No BLOCKER, no MAJOR, 6 MINOR.

The lease and fencing contract of 10.4.5 holds. Every SQL statement matches the design text, apart from parameter casts and the one recorded addition to (b). The worker never starts SMTP without a successful revalidate. Every post-claim write is fenced, and every release clears both lease columns. The fence experiment shows that a worker-level test catches a revalidate that is ignored.

## Evidence

### Gate (reviewer, clean tree)

`cargo test --workspace` (run after the experiment was reverted) gives exit 0:

- 112 unit tests;
- 404 integration tests, in 337.74 s.

Both counts match the worker's notes. The 404 integration tests include all 31 `email_notification` tests and the strengthened WS-B tests.

### Fence experiment (worker-level revalidate)

I edited one line of `src/workers/send_email_notification.rs:280` to read `svc::revalidate(...).await.map(|_| true)`. The statement still runs and still writes, but a 0-row result is treated as success, so the worker sends even after losing its lease.

Running `cargo test --test mod workers::email_notification` gave **30 passed, 1 failed**:

- **`tc_email_lease_02_the_worker_stops_before_smtp_when_its_lease_is_gone` FAILED**, at `tests/workers/email_notification.rs:1144` (no `email_lease_lost_before_send` in the logs).
- The SMTP assertion that follows (`env.smtp.messages().is_empty()`) guards the same path.
- The service-level TC-EMAIL-LEASE-02 still passes, as expected, because it calls `svc::revalidate` directly.

I restored the file from a byte copy. `git status --short` afterwards shows only the pre-existing untracked review files. So the "never send after a lost lease" rule is pinned at the worker level, as asked.

### 1. SQL fidelity (10.4.5, word for word)

| Stmt | Location | Result |
|---|---|---|
| (a0) defer | `src/services/email_notifications.rs:130-137` | Identical: CASE on `status = 'pending'` with `GREATEST(available_at, now() + make_interval(secs => $defer))`, `queued_at = NULL`, the same WHERE (`pending` OR `sending` with an expired lease). It does **not** touch `attempts`, the lease columns or `status`. |
| (a) claim | `:171-179` | Identical SET list (`attempts + 1`, `queued_at = NULL`, the new token, `now() + claim_lease`). Identical WHERE (`attempts < $max`, the due-`pending` OR expired-`sending` claim conditions) and RETURNING list. |
| (b) revalidate | `:338-342` | Identical, plus `message_id = $4` (deviation, judged below). WHERE is `status = 'sending' AND lease_token = $token`. The window is `send_timeout + persist_margin`. |
| (c) sent | `:386-389` | Identical. It clears both lease columns and the errors. |
| (d) skip | `:408-411` | Identical. |
| (e) transient | `:435-444` | Identical. Status and `failed_at` CASE on `attempts >= $max`, where `attempts` in SET is the pre-update (claimed) count. `LEAST($base * power(2, attempts - 1), $cap)`. **`send_started_at = CASE WHEN $outcome_unknown THEN send_started_at ELSE NULL END`.** It clears `lease_token`, `lease_expires_at` and `queued_at`. |
| (f) permanent | `:474-478` | Identical. **It clears `send_started_at`** and both lease columns. |
| (g) sweep close | `:500-505` | Identical. `last_error_code` is `outcome_unknown` when `send_started_at IS NOT NULL`, else `lease_expired`. The literal `last_error` matches, and both lease columns are cleared. |
| (h) sweep mark | `:512-523` | Identical to 10.4.4 (h), with the table changed and `sending` in place of `processing`: `attempts < $max`, the two-way due/expired OR, the `queued_at` / `requeue_after` condition, `ORDER BY id LIMIT … FOR UPDATE SKIP LOCKED`, and `RETURNING id`. |

Every time comparison uses `now()`.

**Deviation: (b) also writes `message_id`. This is safe.**

- It sits on the fenced path. A stale token writes nothing, and the service-level TC-EMAIL-LEASE-02 checks the column is `<b@test>`, not A's value.
- It is written before SMTP, so the column always names the message that may have left.
- The value is `<en-<pid>@<mail.domain>>`, a pure function of the row's pid and config. So rewriting it on every attempt is idempotent, and duplicate sends carry the same ID. TC-MAIL-04 and TC-EMAIL-LEASE-04 check both messages and the column.
- The one gap is that stability depends on `mail.domain` not changing between attempts (MINOR-2).

### 2. Ordering and lease safety (re-derived)

1. **Permit before claim.** `acquire_within(rate_limit_max_wait)` runs before `claim`. On failure, `write(defer)` runs and the outcome is `deferred`, with no claim and no attempt. `no_send_permit_defers_the_row_without_claiming_it` and TC-EMAIL-LEASE-01 assert `attempts = 0`, `available_at > now()` and no `sending` row.
2. **Claim.** `Ok(None)` is a no-op `Ok` (the permit is wasted, which is accepted). `Err` returns `Err` with nothing held. When `send_started_at` is set, the worker warns `email_outcome_unknown_resend`, including the `message_id`.
3. **Recheck and render** run in a single `tokio::time::timeout(email_prepare_timeout)` (`:229-233`). Render happens inside `recheck_and_render`.
   - Elapsed: (e) with `prepare_timeout`, `outcome_unknown = false`.
   - Skip: (d).
   - Permanent: (f).
   - DB error: `Err`, and the lease expires.
   - The boot check `claim_lease ≥ prepare_timeout + 10` keeps this stage inside the claim lease.
4. **Revalidate before any SMTP.** `svc::send` is called in exactly one production place (`send_email_notification.rs:307`), and only after `Ok(true)`. `Ok(false)` warns `email_lease_lost_before_send` and returns without sending. `Err` returns `Err` without sending.
   - Revalidate does not check `lease_expires_at > now()`, and neither does the design. That is correct: a matching token means nobody reclaimed the row, and (b) extends the lease atomically.
5. **SMTP** is bounded by `timeout(send_timeout)`, and `send_timeout` is less than the window `send_timeout + persist_margin` set by (b). So a normal send cannot be reclaimed mid-flight (TC-EMAIL-LEASE-03 variant).
6. **Every post-claim write is fenced.** (b), (c), (d), (e) and (f) all carry `lease_token = $token`, and each release clears both lease columns. A 0-row write logs `email_lease_lost_after_send` after SMTP, or `..._before_send` for the pre-SMTP writes.

I found no path that sends without a successful revalidate, and no write that is unfenced after the claim.

### 3. Classification (10.8)

`send` maps the Phase 1 `classify_send` (lettre 0.11.23 `is_permanent` / `is_transient` / `is_timeout` / `is_tls`):

| Case | Result |
|---|---|
| 5xx | (f) `smtp_permanent`. TC-MAIL-03 checks `send_started_at` is NULL. |
| 4xx | (e) `smtp_transient`, outcome known (TC-MAIL-04). |
| Connection or TLS | (e) `smtp_connection` / `smtp_tls`, outcome known. The codes differ from the design's `smtp_transient` (MINOR-3). |
| tokio timeout | (e) `timeout` with `outcome_unknown = true`. TC-MAIL-01 checks `send_started_at` is kept. |
| Address parse | (f) `invalid_address`. |
| Render, unknown timezone | (f) `render_error`, logged at `error` (`render_error_is_permanent`). |

**`smtp_timeout` treated as outcome-unknown: acceptable, and the conservative direction.**

- lettre's `is_timeout` is any `io::ErrorKind::TimedOut` in the source chain. That covers an OS connect timeout, where nothing was sent, as well as a read timeout after `DATA`.
- Treating both as unknown can only produce a spurious `email_outcome_unknown_resend` warn. It can never hide a possible duplicate.
- With lettre's default 60 s timeout and `send_timeout` 30 s, the tokio timeout normally fires first.
- One problem remains: the code is stored as `smtp_timeout`, which the duplicate metric in 10.10 does not count (MINOR-3).

**`last_error` never carries SMTP text or addresses.** (e) and (f) store the short code in both columns. The prepare timeout uses a fixed sentence, and (g) uses the design literal.

### 4. Write wrapper

The design text says two things:

- The pseudocode says "thử tối đa 3 lần (200 ms, 1 s, 5 s)".
- The stage table (line 2744) says "**thử lại** tối đa 3 lần", which means at most 3 *retries*.

Three listed pauses only make sense as three retries. So **1 + 3 tries is the correct reading**, and the implementation (`WRITE_PAUSES`, unit-tested at 4 calls) is right. Record the wording at integration, so the pseudocode reads "thử lại tối đa 3 lần".

On timing:

- The pauses total 6.2 s, which fits `email_persist_margin_seconds` (default 30, boot minimum 10) when the statements are fast.
- No hard bound exists if each try blocks for up to the pool `acquire_timeout`. Correctness does not depend on one, because the writes are fenced by token, not by expiry (see Notes).

### 5. Mail

| Check | Result |
|---|---|
| No `online_url` | The context has no `online_url` local (`event_notifications.rs:97-122`). The integration test uses an online event with a secret meet URL and checks neither the decoded text nor the raw message contains it. |
| Escaping | Every value in `html.t` uses `\| escape_html`: name, title, `starts_at_local`, `location_label`, venue, speaker, and the three URLs. TC-MAIL-07 checks `&lt;script&gt;` and no `<script>` in the html part; the text part is verbatim. The subject has CR/LF stripped. |
| `Message-ID` | `<en-<pid>@<domain>>` via `EmailHeaders.message_id`, which Loco passes to lettre's `MessageId` header as-is. TC-MAIL-04 and TC-EMAIL-LEASE-04 show it is the same on both messages. |
| Recipient | The recipient is `users.email` (current), not `recipient_email` (`the_users_current_address_is_used_not_the_stored_one`). |
| Unsubscribe URL | It verifies with `unsubscribe_tokens::verify`, for the right user pid and type, and a tampered token fails. |
| `starts_at_local` | `with_timezone(chrono_tz::Tz)` from the stored `timestamptz`, so DST is handled correctly. The unit test checks 12:00 UTC → `14/12/2026 19:00 Asia/Ho_Chi_Minh`. An unknown zone gives `render_error`. |
| `Mailer::mail*` | Never used. `EventNotificationMailer` only reaches `deliver_now`, which calls `send_now` synchronously. |
| `preferences_url` | `{frontend_url}/settings/notifications`. The design names the local but gives no path. **Record it in 10.6 at integration**, and keep the frontend route aligned. |

### 6. Tasks

- **`email_notification_sweep`** runs (g) then (h), then enqueues each returned id with `perform_later_unique` and key `email:<id>`. Enqueue failures are counted and logged at `warn`. TC-RETRY-04 covers both the dead-queue path and the task path.
- **`purge_history`** deletes in batches of 1000, one autocommit `DELETE … WHERE id IN (SELECT … ORDER BY id LIMIT n FOR UPDATE SKIP LOCKED)` at a time.
  - Outbox: only `processed` rows, by `processed_at` older than 30 d.
  - Email: by `created_at` older than 180 d.
  - Both are tested, including the `ON DELETE SET NULL` link and batches of 2 (2 + 2 + 1, idempotent).
  - **Deviation: emails are deleted in any status.** 6.12 indeed sets no status condition, and the purpose is PII retention (Q11). Even so, deleting a `sending` row can race a live worker, and deleting a `pending` row drops a due email. That is MINOR-1.
- **Scheduler entries**:
  - dev and prod: `email_notification_sweep` `run every 1 minute`, and `purge_history` `0 0 3 * * * *`.
  - The 7-field cron starts with a digit, so Loco 1.3.1 passes it to `cron::Cron::parse` directly (`scheduler.rs:347`).
  - `outbox_sweep` is not duplicated.
- **The worker's scheduler finding is confirmed against Loco 1.3.1** (`cli.rs:1024-1046`, `boot.rs:504-560`, `scheduler.rs:224,295`):
  - `start --all`, or `--server-and-worker --scheduler`, gives `StartMode::All`: server, worker and scheduler.
  - `--scheduler` alone gives `ServerAndScheduler`, with no worker.
  - `--server-and-worker` gives no scheduler.
  - Each job is a subprocess `<current_exe> task <name>` with `LOCO_ENV` set.
  - Dev uses `BackgroundQueue`, so the subprocess enqueues and the main process's worker loop runs the job.
  - **Integration should use `cargo loco start --all`.**

### 7. Review-b MINOR items

| Item | Status |
|---|---|
| MINOR-1 | Closed. `classify_fan_out_error` maps every `outbox:*` custom error to `Permanent`: bound missing, cursor missing, `fanout_select_returned_no_row`, `batch_too_large`. SQLSTATE and other errors stay `Transient`. A unit test covers it. That is acceptable given `ck_outbox_events_fanout_bound`. |
| MINOR-2 | Closed. The `RestoreQueueTable` drop guard renames the table back over a fresh connection on a helper thread. It uses the same DB, because `config/test_queue.yaml` points `database` and `queue` at the same URI. The test also starts with `DROP TABLE IF EXISTS pg_loco_queue_down`. |
| MINOR-3 | Closed. `event_id` (`aggregate_id`) is on every post-claim line, and the claim-error and write-error paths now log `outcome="error"`. A new log test covers the processed and noop lines. |
| MINOR-4 | Closed. `#[doc(hidden)]`, plus the "test seam" doc. |

### 8. Tests

- All 31 tests use the 90 s `within` (31 of 31). DB state is asserted throughout. SMTP goes through the scripted fake server, and message counts and contents are asserted.
- Covered: TC-WRK-01, 02 (also TC-RETRY-02 (b)) and 04; TC-MAIL-01..07; TC-RETRY-03 and 04; TC-EMAIL-LEASE-01..04 with both variants.
  - TC-WRK-03 is covered by TC-FAN-02 and TC-FAN-03.
  - Also covered: the skip precedence, the current address, no `online_url`, the unsubscribe link, the render error, the deferral, the prepare timeout, the log line, admin retry, the sweep task and purge.
- **The strengthened WS-B tests are still meaningful.** TC-PUB-01, TC-OBX-01 and the foreground API test now also assert `sent` with `attempts = 1`, and that the stub delivery count equals the row count. That proves the real worker ran exactly once per row. (The SQL literal is cosmetically broken; see MINOR-6.)
- Nit: TC-WRK-04's `assert_ne!(Some(old_token), after.lease_token)` is trivially true once the row is `sent`, because `lease_token` is NULL. "New token" is implied by `attempts = 2` and the successful fenced write, so no change is required.

### 9. Logging and security

- **One `info` per run.** It is emitted in `perform` after `run` returns, so it covers every path, including `Err`. Fields: `worker`, `email_notification_id`, `event_id`, `attempt`, `outcome`, `duration_ms`, `error_code`.
- **No address, body or token** appears in any worker log. The test checks `@rcpt.test` and `unsubscribe` are absent. The render-error log carries only `err.code()`.
- **The payload is `{"email_notification_id": n}`** (unit test). `mask_email` exists for #44.
- The `error` log after the write retries carries neither the row id nor the `message_id` asked for by 10.4.5 (MINOR-5).

### 10. Hygiene

- `git ls-files --eol`: all 23 changed files are `i/lf w/lf`.
- `git diff --stat d09a397 96d2fe2`: 23 files, +3391/−17, all within WS-C ownership or the assigned review-b items. `tests/support/fake_smtp.rs` is add-only.
- The `auth_email.rs` change is exactly two `pub` keywords (`SendOutcome`, `classify_send`), with no behaviour change.

## Findings

### MINOR-1: `purge_history` deletes in-flight email rows

`src/tasks/purge_history.rs:35`

The email purge has no status condition. A `pending` or `sending` row older than 180 days is rare, but it can exist: for example, an admin retry of an old `failed` row resets `attempts` but keeps `created_at`.

- If the row is `sending`, the purge races a live worker. The mail goes out, the fenced write finds 0 rows, the worker logs `email_lease_lost_after_send`, and no record is left.
- If the row is `pending`, a due email is silently dropped.

A non-terminal row reaches a terminal state within minutes, so excluding it does not weaken retention.

**Fix:**

- Add `AND status IN ('sent','failed','skipped')` to the email purge subquery, and add a test with a 181-day `pending` row that is kept.
- Record "terminal rows only" in 6.12 at integration.

### MINOR-2: `Message-ID` stability depends on `mail.domain` not changing

- `src/workers/send_email_notification.rs:279`
- `src/mailers/event_notifications.rs:141`

The ID is recomputed on every attempt from the current config, and the stored `claimed.message_id` is ignored. A domain change between attempts, such as a config rollout during a retry window, changes the ID and overwrites the column. That breaks "giữ nguyên qua mọi lần thử" (10.6).

**Fix:**

- Use `claimed.message_id.clone().unwrap_or_else(|| message_id(&app_settings, claimed.pid))` both for the header and for the value passed to (b).
- That means passing it into `build_event_published`, through `EventPublishedMail`.

### MINOR-3: `last_error_code` drifts from the 6.10 / 10.8 vocabulary, and `smtp_timeout` escapes the duplicate metric

- `src/services/email_notifications.rs:369-376`
- `src/workers/auth_email.rs:198-208`

The notification table can receive codes that are not in the 6.10 list:

- `smtp_connection`, `smtp_tls`, `smtp_timeout`, `mailer_error`, `message_build_error`, `mailer_not_configured`;
- `recipient_missing` (from `recheck_and_render`).

The 10.10 "possible duplicate" query counts `last_error_code IN ('timeout','outcome_unknown')`. So an outcome-unknown `smtp_timeout` row keeps `send_started_at` but is not counted.

Also, `Error::EmailSender` should be `render_error`, logged at `error` (10.8). Today it is `message_build_error`, with only the per-run `info` line.

**Fix:** in `send()`, map the notification codes to the design vocabulary:

- `smtp_connection`, `smtp_tls` and `mailer_error` → `smtp_transient`;
- `smtp_timeout` → `timeout`;
- `message_build_error` and `mailer_not_configured` → `render_error`, plus a `tracing::error!`.

Leave `classify_send` unchanged for `AuthEmailWorker`. Alternatively, keep the codes and record the extended vocabulary in 6.10 and the 10.10 query at integration.

### MINOR-4: `admin_retry` returns the re-read row, not the reset row

`src/services/email_notifications.rs:637-638`

8.8 #45 specifies "`202` bản ghi với `status: "pending"`". The function re-reads the row after the enqueue. In `BackgroundQueue` that can race a worker (poll interval 1 s) and return `sending`, or even `sent`, from an HTTP endpoint whose contract says `pending`. In ForegroundBlocking it always returns `sent`.

The behaviour then depends on worker timing, and WS-D's #45 inherits it.

**Fix:** return the `RETURNING *` row (`row`). Tests that want the post-send state re-read it. Update the WS-C note for WS-D accordingly.

### MINOR-5: the `error` log after the write retries lacks the row id and `message_id`

`src/workers/send_email_notification.rs:161-166`

The pseudocode says: "vẫn lỗi DB -> log error (kèm message_id)". The `error` line carries only `worker`, `attempt` and `error_code`. The per-run `info` line has the id, but an operator looking for the possible duplicate needs the `message_id` on the error itself.

**Fix:**

- Pass `id` and the `message_id` (`Option<&str>`, `None` before revalidate) into `finish_write`.
- Add `email_notification_id` and `message_id` to the `tracing::error!`.

### MINOR-6: cosmetic breakage in the strengthened WS-B assertions

`tests/workers/outbox_publish.rs:116`, `:250`, `:487`, and `:321`

1. The three SQL literals contain a run of 22 spaces (`email_notifications                      WHERE`), apparently a lost `\` continuation. The lines are 148 characters long.
2. The TC-OBX-02 comment at `:321` was extended to 135 characters.

Both still work.

**Fix:** use `"... email_notifications \` with the next line starting `WHERE ..."`, and rewrap the comment.

## Notes (no action, or for integration)

- **Design wording:**
  - 10.4.5 pseudocode: change "thử tối đa 3 lần" to "thử lại tối đa 3 lần", to match the stage table and the code.
  - 10.6: record the `preferences_url` path.
  - 10.4.5 (b): record that `message_id` is written there.
- **Design gap, not a code issue.** 10.8 classifies "mất kết nối" as (e) with the outcome known, but a connection lost after `DATA` and before the `250` is as ambiguous as a timeout. The code follows the design. Consider `outcome_unknown = true` for connection errors that happen after `DATA` started (lettre cannot tell us which), or document the gap among the duplicate slots of 10.8.
- **The write wrapper has no hard total bound.** A hung pool could take 4 × `acquire_timeout` plus 6.2 s, which is more than the margin. That is safe, because every write is fenced by token and a reclaim makes the late write 0 rows, logged `email_lease_lost_after_send`. Wrapping `svc::write` in `timeout(persist_margin)` would make the "tổng trong email_persist_margin" text literal.
- **Transient writes after a resend clear the marker.** A `prepare_timeout` or skip on a row whose earlier send was outcome-unknown clears `send_started_at` (e) or leaves it on a `skipped` row (d). Both behaviours are the design text.
- **The 0-row ambiguous commit** (review-b note) applies to the email writes too. It can produce a false `email_lease_lost_after_send`, but the state stays correct.
- **For WS-E:** loop TC-RETRY-02 (b) and TC-EMAIL-LEASE-03. Promote the `env` and `rcpt` helpers if the concurrency file needs them.

## Final state

I made one temporary edit for the experiment and reverted it. `git status --short` shows only the pre-existing `?? .agents/tasks/phase5/review-{a,b}.{md,json}` and this review's own two files. No source, test or config changes remain.
