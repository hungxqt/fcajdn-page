# Phase 5 checkpoint: Notifications (in progress)

Written 2026-11-14 as a checkpoint before the 5-hour usage quota runs out. Read with `PLAN.md` (decisions N1–N14) and `verification-notes.md` (ws-A..ws-D sections). If a session dies, resume from **§4 Next steps**.

## 1. Status

| Step | Commit(s) | Review | State |
|---|---|---|---|
| Plan | `b0ef859` | n/a | done |
| WS-A: schema, models, settings, unsubscribe tokens, rate limiter | `c1ed893`, `2c62db2` (review fixes) | `review-a.md`: APPROVED, 6 MINOR (4 fixed; 2 left for integration, see §3) | **done** |
| WS-B: outbox write on publish, `OutboxDispatchWorker`, `outbox_sweep` | `d09a397` | `review-b.md`: APPROVED, 5 MINOR (1–4 fixed in WS-C; 5 left for WS-E) | **done** |
| WS-C: `SendEmailNotificationWorker`, mail templates, `email_notification_sweep`, `purge_history` | `96d2fe2` | `review-c.md`: APPROVED, 6 MINOR (1–5 fixed in WS-D; 6 cosmetic) | **done** |
| WS-D: preferences API #11–13, signup opt-in, admin API #43–45 | `5a33449` | `review-d.md`: APPROVED, 5 MINOR (1–3 handed to WS-E; 4–5 go to integration) | **done** |
| WS-E: concurrency, fault injection, security | `0557272` | `review-e.md`: APPROVED, 6 MINOR (test strength, recorded in REPORT §5) | **done** |
| Integration | `phase5 verify` | — | **done** (see REPORT.md) |

Remote: `origin/main` is at `2660ce3` (end of Phase 4). The Phase 5 commits are **local only**; push when the user asks.

Last gate (WS-D worker, HEAD `5a33449`): fmt clean, clippy `-D warnings` clean, `cargo test --workspace` = **113 unit + 436 integration passed** (about 355 s).

## 2. Files changed in Phase 5 (`git diff --stat 2660ce3 5a33449`, 64 files, +11 007 / −40)

- **Schema:** `migration/src/m20261230_000001_notifications.rs` (all three tables, DDL identical to 19.2); entities `src/models/_entities/{notification_preferences,outbox_events,email_notifications}.rs`.
- **Models:** `src/models/{notification_preferences,outbox_events,email_notifications}.rs`.
- **Settings and config:**
  - `src/settings.rs`: every key in 13.4, plus boot validation.
  - `config/{development,test,test_queue,production}.yaml`: settings plus scheduler entries.
  - `README.md`, `.env.example`: the `UNSUBSCRIBE_TOKEN_SECRET` variable.
- **Services:**
  - `src/services/outbox.rs`: claim/renew/fan_out_batch/complete/fail_*/sweep.
  - `src/services/email_notifications.rs`: defer/claim/recheck_and_render/revalidate/send/mark_*/sweep/admin_retry/mask_email.
  - `src/services/{notification_preferences,admin_notifications,rate_limiter,unsubscribe_tokens}.rs`.
  - `src/services/events.rs`: outbox insert in `publish_in_tx`, enqueue in `after_publish_commit`.
  - `src/services/identity.rs`: stores the signup opt-in.
- **Workers:** `src/workers/{outbox_dispatch,send_email_notification}.rs`. `src/workers/auth_email.rs`: `classify_send` and `SendOutcome` are now `pub`.
- **Mail:** `src/mailers/event_notifications.rs` and `event_notifications/event_published/{subject,text,html}.t`.
- **Tasks:** `src/tasks/{outbox_sweep,email_notification_sweep,purge_history}.rs`.
- **API:**
  - Controllers: `src/controllers/{notification_preferences,admin_notifications}.rs`.
  - Views: `src/views/notifications.rs`.
  - Wiring: `src/app.rs`.
- **Tests:**
  - `tests/models/notifications.rs`
  - `tests/workers/{outbox,outbox_publish,email_notification}.rs`
  - `tests/requests/{notification_preferences,admin_notifications}.rs`
  - `tests/support/{mod,fake_smtp}.rs` (add-only)

## 3. Technical decisions (beyond PLAN N1–N14)

- **SQL follows design 10.4.4, 10.4.5 and 10.5.2 word for word.** Reviewers B and C checked every statement. Every write after a claim is fenced on `lease_token`, and every release clears both `lease_token` and `lease_expires_at`.
- **Verified checks:**
  - **V14:** `make_interval(secs => $n::double precision)` and `power()` work. Backoff measured: 60, 120, 240, 300, 300 s.
  - **V15:** the data-modifying CTE runs through SeaORM `query_one_raw`; `array_agg` comes back as `Vec<i64>`.
  - **V17:** a token bucket on `tokio::time`, with no new crate. Measured: 26 permits at 50/s took 512 ms against an ideal 500 ms.
- **Retries:** `OutboxDispatchWorker` and `SendEmailNotificationWorker` are registered with `queue.register`, so `max_retries = 0`. All retry logic lives in the DB.
- **Write wrapper:**
  - Outbox: 3 tries (200 ms, 1 s).
  - Email: 1 try plus 3 retries (200 ms, 1 s, 5 s). The design says "thử lại tối đa 3 lần" (retry at most 3 times).
- **`message_id`:**
  - Format: `<en-<pid>@<mail.domain>>`.
  - Written by revalidate (b).
  - Reused on later attempts.
- **`last_error`** stores the short code, never raw SMTP text. lettre's `smtp_timeout` counts as `timeout` (outcome unknown).
- **`purge_history`** deletes only terminal emails (`sent`, `failed`, `skipped`) older than 180 days, and outbox rows that are `processed` and older than 30 days.
- **`preferences_url`** = `{frontend_url}/settings/notifications`. This is our choice; record it in design 10.6.
- **Unsubscribe token:**
  - Format: `base64url(pid:type).base64url(HMAC)`, using `hmac` 0.12, which loco-rs already depends on.
  - A type part containing `:` is rejected.
  - Every failure returns `invalid_token`.
- **`consented_at`** changes only when a preference goes from off to on.
- **Scheduler:** it runs only with `cargo loco start --all` (server, worker and scheduler) or with `cargo loco scheduler`. The dev server has been started with `--server-and-worker`, which runs **no sweeps**. Each scheduled job runs as a subprocess, `<exe> task <name>`.
- **Admin #43:** `fanout_cursor` and `fanout_upper_bound` are returned as numbers; they are internal user-id positions. For an event with no outbox, `recipients_created` is `null`.
- **TC-OBX-02:** simulates an enqueue failure by renaming `pg_loco_queue` around the request. A drop guard `RestoreQueueTable` puts the table back.
- **Items to record in the design at integration:**
  - (review-a MINOR-2) The lease CHECK allows a `lease_token` without `lease_expires_at`. Nothing writes that state today; consider `(lease_token IS NULL) = (lease_expires_at IS NULL)`.
  - (review-a MINOR-4) Stray whitespace in the down SQL. Cosmetic.
  - (review-c MINOR-6) Stray whitespace in a few test SQL strings. Cosmetic.
  - Reword the pseudocode in 10.4.5 to "thử lại tối đa 3 lần" (retry at most 3 times).
  - (b) also writes `message_id`.
  - The `preferences_url` path.
  - The `purge_history` status rule in 6.12.
  - The scheduler only runs with `start --all`.

## 4. Next steps

1. **Wait for `review-d.md` / `review-d.json`.** If the reviewer was cut off by the quota, resume it after the reset with SendMessage. If that's not possible, start a new Opus reviewer using the brief in this conversation:
   - commit `5a33449`;
   - check the signup opt-in, #11–13, #43–45 and the review-c fixes;
   - re-check `mask_email` on edge cases;
   - confirm signing up with an existing email doesn't change any preference;
   - confirm unsubscribe doesn't create a row for an unknown user.

   Fix any BLOCKER or MAJOR finding before moving on. MINOR findings go to WS-E.
2. **WS-E (Sonnet), per PLAN §2 WS-E:** `tests/services/notification_concurrency.rs`, `tests/security/notifications.rs`.
   - TC-PUB-CON-01 in full: 10 concurrent publishes → 1 outbox → 1 email per recipient.
   - TC-SPK-CON-01 in full: no outbox when publish returns 403, exactly 1 when it returns 200.
   - TC-RETRY-02 (a)/(b) in a loop.
   - TC-EMAIL-LEASE-03 at large scale.
   - The kill-worker-mid-fan-out acceptance case. Reuse `tokio::spawn` + `abort`, `expire_lease` and `sweep_and_enqueue` from `tests/workers/outbox.rs`.
   - Security: payloads hold only ids; logs contain no email, token or body; #43/#44 show no unmasked address, `message_id` or numeric ids beyond the two fan-out positions; unsubscribe tokens can't be forged.
   - Close review-b MINOR-5: a worker test for an unknown `event_type` and for `Err` after the write retries fail.
   - Run the notification concurrency file 10×, then the full suite 3×.
3. **Opus review of WS-E.**
4. **Integration (Opus orchestrator):**
   - Gate, then a Haiku route check (all 45 endpoints, #1–45).
   - Real Mailpit run with **`cargo loco start --all`**: register with opt-in → verify → admin publishes an event → the email arrives in Mailpit (no `online_url`; the unsubscribe link works through #13) → watch a scheduled `outbox_sweep` / `email_notification_sweep` run (V8 done).
   - Run the 19.3 reconciliation queries.
   - Update the design: new 0.8, 16 Phase 5 status, 18.3 V8/V14/V15/V17, plus the items in §3.
   - Write `REPORT.md`, update `.agents/HANDOFF.md`, commit `phase5 verify: …`.
   - Restart the dev server, preferably with `--all` so the sweeps run.
5. Push when the user asks. After that comes Phase 6 (production readiness) or the frontend.

## 5. Operating notes

- **Quota:** the 5-hour limit has stopped both Opus reviewers and Sonnet workers. Resume the same agent with SendMessage after the reset; its uncommitted work stays in the working tree.
- **Order:** keep workstreams sequential, because they share one test DB and Windows locks the exe.
- **Dev server:** it is stopped. Stop it before any `cargo build`.
- **Untracked files:** the `review-*.md/json` files stay untracked until the integration commit.
