# Phase 5 report: Notifications

Date: 2026-11-14. Repo `C:\cmd-folder\fcaj-sharing\web-source`, branch `main`, remote `origin` (https://github.com/hungxqt/fcajdn-page.git). Design: `docs/SYSTEM_DESIGN.md` v1.2. The Phase 5 results are in 0.8. Other sections changed: 6.12 (purge rule), 10.4.5 (write-wrapper wording), 10.6 (`preferences_url`), 16 (status) and 18.3 (V8, V14, V15, V17 verified). The detailed checkpoint is in `PROGRESS.md`.

With this phase, **all 45 API endpoints in design 8.2 are implemented**, and Haiku confirmed 45/45 against the routes. Phase 5 was the last feature phase. Phase 6, production readiness, remains.

## 1. How it was built

Five workstreams ran one after another:
- Sonnet workers built each workstream.
- A fresh Opus reviewer checked each one.
- Opus wrote the plan and did the integration.
- Haiku did the route check.

The 5-hour usage limit stopped one worker partway through. It was resumed after the reset, and nothing was lost.

| WS | Scope | Commits | Review |
|---|---|---|---|
| A | 3 tables, models, settings with boot validation, unsubscribe tokens (HMAC), rate limiter | `c1ed893`, `2c62db2` | Approved, 6 MINOR (4 fixed, 2 recorded) |
| B | Outbox write on publish, `OutboxDispatchWorker` (fan-out in batches with a lease and checkpoint), `outbox_sweep` | `d09a397` | Approved, 5 MINOR (fixed in C and E) |
| C | `SendEmailNotificationWorker`, mail templates, `email_notification_sweep`, `purge_history` | `96d2fe2` | Approved, 6 MINOR (fixed in D) |
| D | #11–13 preferences and unsubscribe, signup opt-in, #43–45 admin | `5a33449` | Approved, 5 MINOR (fixed in E or recorded) |
| E | Concurrency, kill-worker acceptance, fault injection, security | `0557272` | Approved, 6 MINOR (test strength; see §5) |

## 2. Endpoints added

| # | Route | Notes |
|---|---|---|
| 11, 12 | `GET`/`PUT /api/v1/me/notification-preferences` | full catalogue; `unknown_type` and `duplicate_type` are validated as a whole before anything is written; `consented_at` changes only on off→on |
| 13 | `POST /api/v1/notification-preferences/unsubscribe` | guest; HMAC token; any failure → `invalid_token`; idempotent |
| 43 | `GET /api/v1/admin/events/{id}/notification-summary` | the 12 keys from 8.8 |
| 44 | `GET /api/v1/admin/email-notifications` | masked addresses; filters, sort, pagination |
| 45 | `POST /api/v1/admin/email-notifications/{id}/retry` | 202 with the reset row (`pending`); 409 if the row isn't `failed` |

## 3. Verification

| Check | Result |
|---|---|
| fmt, clippy `-D warnings` | clean |
| `cargo test --workspace` (orchestrator, HEAD `0557272`) | 113 unit + 450 integration passed (387 s). Before that, WS-E ran it 3 times, all green. Phase 4 baseline: 66 + 332. |
| Acceptance (design 16) | Every listed test case passes. The kill-worker case: batch 1 committed, batch 2 blocked and its backend terminated, then a rerun. Every in-range recipient ended with exactly one `sent` email, and each address was mailed once. |
| Concurrency stability | `notification_concurrency` passed 10 runs in a row. Publish vs revoke split about 18/32, with full overlap. |
| Lock and fencing experiments (reviewers) | Removing the lease check from complete (d) makes TC-LEASE-02 fail. Making revalidate always succeed makes TC-EMAIL-LEASE-02 fail. Removing `ON CONFLICT` from the fan-out CTE makes TC-FAN-01 and TC-FAN-03 fail. |
| Real Mailpit run (`cargo loco start --all`) | Users registered with and without opt-in, then an admin published. The opted-in user got the email: the HTML-escaped title appeared, there was no `online_url`, and the `Message-ID` was `en-<pid>@localhost`. The link token unsubscribed through #13, including a second time. The user who didn't opt in got nothing. #43 showed `processed` with `sent = 1`. |
| Scheduler (V8) | `outbox_sweep` was seen firing on schedule at 05:15:00 UTC. It took the reset `pending` row and enqueued it, and the worker processed it. No duplicate email was sent: still 1 row and 1 Mailpit message. |
| Reconciliation (19.3) | All queries empty. `check_registration_counters` reports 0 mismatches. |
| Route check | 45/45 (Haiku). |

## 4. Recorded in the design (0.8)

- The SQL matches the design text word for word, and every release clears both lease columns.
- The revalidate step (b) also writes `message_id`, which is reused on later attempts.
- The write wrapper does one try, then retries up to 3 times.
- `last_error` holds a short code only.
- `preferences_url` is `${FRONTEND_URL}/settings/notifications`.
- Purge deletes only emails in a terminal state.
- The scheduler runs only with `start --all` or `cargo loco scheduler`.
- The lease CHECK has a gap: it allows a token with no expiry. Nothing writes that state.
- V8, V14, V15 and V17 are verified.

## 5. Deferred / open

- **review-e MINOR (test strength only, no behaviour change):**
  - The publish-time `ON CONFLICT` is not pinned by a test. It can't be reached anyway, because of the event lock and the already-published early return.
  - `Undo::drop` has no `lock_timeout`.
  - The kill step doesn't assert `pg_terminate_backend`'s result.
  - The kill test runs its first pass with the queue down.
  - TC-SPK-CON-01 (c) doesn't check `role` or `published_at` on every round.
  - One long doc line.
- **Cosmetic:** stray whitespace in a few SQL strings.
- **Phase 6:**
  - load tests (Q1);
  - SES out of the sandbox, with SPF/DKIM/DMARC (Q16);
  - `List-Unsubscribe` (Q15);
  - DB roles;
  - Dockerfile and release process;
  - backup and PITR;
  - runbooks;
  - monitoring queries (10.10).
- **Runtime:** the full integration suite now takes about 6.5 minutes.
