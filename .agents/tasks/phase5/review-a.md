# Phase 5 review A: schema, models, settings, tokens, rate limiter (`c1ed893`)

**Verdict: APPROVED.** There are no BLOCKER or MAJOR findings. Six MINOR findings follow:

- one design-semantics question on `consented_at` that WS-D builds on;
- one design gap in the 19.2 lease CHECK, to record at integration;
- one stale production config comment;
- one cosmetic migration string;
- one timing tolerance in a rate-limiter test that could flake on a stalled machine;
- one untested token edge case that WS-D must handle.

## Evidence

| Check | Result |
|---|---|
| Migration SQL vs design 19.2 | Mechanical `diff` of `docs/SYSTEM_DESIGN.md:4481-4573` against the `up` string of `migration/src/m20261230_000001_notifications.rs:16-108`: **byte-identical** |
| Live catalog (dev DB, `psql`) | `seaql_migrations` has `m20261230_000001_notifications`. `pg_constraint` shows 22 constraints. Every CHECK, unique and FK matches 19.2: `ON DELETE CASCADE` on `notification_preferences_user_id_fkey`, `ON DELETE SET NULL` on `email_notifications_outbox_event_id_fkey`, and `RESTRICT` on the `user_id`/`event_id` FKs. `pg_indexes` shows 15 indexes with the right partial predicates (`WHERE email_enabled = true`, `status = 'pending'`/`'processing'`/`'sending'`/`'failed'`) and `DESC` order. `\d` shows every type, default (`'{}'::jsonb`, `'pending'`, `0`, `now()`, identity) and nullability as in 19.2 |
| `down` | Ran the exact `down` SQL in `BEGIN … ROLLBACK` on dev: 0 tables and 0 dangling FKs left, all 3 tables back after the rollback. The order is right (email, then outbox, then preferences). The worker's notes also record a real `migrate → down → migrate` round trip |
| `cargo test --workspace` (my run, HEAD `c1ed893`) | rc 0. 94 unit + 344 integration passed, 0 failed, integration 250.36 s. Matches the worker's numbers |
| Line endings | `git ls-files --eol`: `i/lf w/lf` for all 30 changed files; no CR byte in any blob at `c1ed893` |
| Churn | `git diff --ignore-cr-at-eol --stat` on README, `.env.example` and configs: README 1 line (adds `UNSUBSCRIBE_TOKEN_SECRET`), `.env.example` +1, configs additions only. The `-`/`+` pairs in the plain diff (`MAILPIT_API_URL`, the CI line, `send_timeout_seconds: 2`) are CR removal only |
| Scope | 30 files, all in the WS-A rows of PLAN §1, plus a README/`.env.example` mention and a `tokio` `time`/`sync` feature (needed by the limiter; previously only enabled by unification). No worker, scheduler, controller or service other than the two new modules |
| `hmac` | `hmac = "0.12"` resolves to the existing `hmac 0.12.1` (digest 0.10, same as `sha2 0.10`). The lock diff is one line (`+ "hmac 0.12.1"` in the app's deps); still exactly two `hmac` packages (0.12.1 from loco-rs, 0.13.0 from sqlx), so no new copy |

## Checks

### 1. Migration vs 19.2

The SQL is identical to the design text, and the live catalog matches it (see Evidence). The FK constraint names are Postgres defaults (`*_fkey`), which is what 19.2 implies, since it uses inline `REFERENCES` without names. The tests assert those exact names.

### 2. Models

- **Hooks.**
  - All three models stamp `updated_at` on ActiveModel update and leave it alone on insert.
  - `email_notifications` sets `pid = new_v4()` on insert. This overwrites a caller's pid, the same as `users`, `events`, `event_registrations` and `speaker_applications`.
  - Nothing requires the hook. `pid` is `NOT NULL` with no DB default, the design fan-out CTE (`SYSTEM_DESIGN.md:3039-3046`) supplies `gen_random_uuid()` itself, and the test helper `email_notification_insert_sql` does the same. Raw-SQL inserts work without the hook (the constraint and FK tests prove it).
- **Enums.** `NotificationType`, `OutboxStatus` and `EmailStatus` match the CHECK lists exactly. An unknown DB status is `AppError::Internal`; an unknown preference type is `validation_failed/unknown_type`.
- **Keys.**
  - `outbox_events::event_published_dedupe_key(42)` gives `event.published:42`.
  - `recipient_dedupe_key("event_published", 7, 42)` gives `event_published:7:42`.
  - Both match 6.9/6.10, the CTE (`'event_published:' || $event_id || ':' || user_id`) and the 19.3 reconciliation query.
- **Upsert.**
  - It is a single `INSERT … ON CONFLICT (user_id, notification_type) DO UPDATE … RETURNING *`, so it is atomic and race-safe (no read-then-write).
  - Enabling stamps `consented_at = now()`. Disabling keeps it. A fresh disabled row has NULL.
  - It takes `&impl ConnectionTrait`, so it works inside the register transaction (N9).
  - See MINOR-1 for re-enabling a row that is already enabled.

### 3. Settings and boot validation

- **Keys.**
  - All 19 keys of the 13.4 `notifications` block are present, plus `unsubscribe_token_secret`, `outbox_retention_days` (30) and `email_retention_days` (180).
  - The `Default` values equal 13.4 exactly.
  - dev and production list every key with 13.4 values. dev has `max_sends_per_second: 50`, per 13.5; production has 10, per 13.4.
- **13.4 constraints.** All are implemented and named in the error: lease `>` 2 × statement timeout (strict), claim lease `>=` prepare + 10, persist margin `>=` 10, max wait `<=` 10, `*_max_attempts >= 1`. Unit tests cover each boundary on both sides. Validation runs inside `AppSettings::from_config`, which `after_context` calls, so a violation fails the boot.
- **Extras.**
  - Secret at least 16 bytes.
  - Retry bases, batch sizes, statement/prepare/send timeouts, `max_sends_per_second` and retention days all `> 0`.
  - `*_retry_max >= *_retry_base`.
  - All are sensible: each value of 0 would cause a degenerate loop, an empty batch or an instant purge.
  - Not covered: `rate_limit_defer_seconds` and `requeue_after_seconds` (0 is harmless, because the next pick-up is bounded by the 1-minute sweep) and `rate_limit_max_wait_seconds = 0` (legal per 13.4). I accept this.
- **Secrets.**
  - Production uses `get_env(name="UNSUBSCRIBE_TOKEN_SECRET")` with no default, the same pattern as `JWT_SECRET` (11.12).
  - An empty env value also fails, through the length check.
  - The dev default (`dev-only-fake-unsubscribe-secret-do-not-use`) and the test literal (`test-only-fake-unsubscribe-secret-0123456789`) are plainly fake.
  - The `Secret` newtype's `Debug` prints `Secret(***)`, and a unit test asserts that the value is absent from `{:?}` of the whole struct. Nothing in `src/` logs `ctx.config`.
- **Test configs.** `test.yaml` and `test_queue.yaml` both satisfy every check:
  - `send_timeout_seconds: 2`;
  - `max_sends_per_second: 1000`;
  - claim lease 60 ≥ prepare 10 + 10;
  - persist margin 30 ≥ 10;
  - outbox lease 300 > 120;
  - send window = 2 + 30 = 32 s.

  The boot test `boot_shares_the_rate_limiter_and_validated_settings` loads `test.yaml` through `after_context` and asserts these values.

### 4. Unsubscribe tokens

- **Format.** `base64url_nopad("<pid>:<type>") "." base64url_nopad(HMAC-SHA256(secret, payload))`, exactly as in 10.6 (`SYSTEM_DESIGN.md:3104`).
- **Verification.**
  - `Mac::verify_slice` is constant-time (`subtle`).
  - The MAC is checked before the payload is parsed, and every failure is `AppError::InvalidToken`.
  - There is a length cap of 512.
  - `URL_SAFE_NO_PAD` rejects padding and non-canonical trailing bits, so a token cannot be re-encoded.
  - There is no panic path: `new_from_slice` cannot fail for HMAC, and all splitting and decoding is fallible.
- **Malformed input covered by tests.** Empty, `.`, no dot, two dots, `=` separator, bad alphabet, whitespace, oversize, short/long/flipped tags, a forged payload with an old tag, and an authentic non-UUID/no-colon/empty-type payload.
- **Not covered.** Extra colons; see MINOR-6.

### 5. Rate limiter

- **Correctness.**
  - The bucket has capacity 1 and refills at `rate`.
  - The `tokio::sync::Mutex` is held only for arithmetic. The `sleep` happens after the guard is dropped (`rate_limiter.rs:57-76`), so waiters never serialise on the lock.
  - A waiter reserves its slot (the balance goes negative), so each permit is granted exactly once. I traced A at t0, then B and C at t0, then D at t0 + 1.5/r: they get t0, +1/r, +2/r, +3/r. No permit is double-granted, and there is no thundering herd.
  - `wait > max_wait` returns `false` before any mutation, so it is prompt and consumes nothing.
  - `from_secs_f64` cannot panic: the wait is always positive and bounded by `max_wait`, and the rate is at least 1.
- **Known, acceptable.** If the future is dropped mid-sleep, its reserved slot is lost. That under-uses the quota and never over-sends.
- **Tests.**
  - The lower bounds are physically safe: a sleep cannot return early.
  - The upper bounds are 3× ideal.
  - Two bounds are tighter than they need to be on a stalled machine; see MINOR-5.

### 6. Tests

- Every CHECK asserts SQLSTATE `23514` plus the exact constraint name:
  - outbox: 10 cases;
  - email: 10 cases;
  - preferences: type.
- Unique constraints assert `23505` plus the name (`uq_notification_preferences_user_type`, `uq_outbox_events_dedupe_key`, `uq_email_notifications_pid`, `uq_email_notifications_dedupe_key`).
- FKs assert `23503` plus the name, on insert and on `RESTRICT` delete. `CASCADE` (only the deleted user's rows go) and `SET NULL` (the row is kept, the link cleared, `event_id`/`user_id` untouched) are both proven.
- `ON CONFLICT DO NOTHING` returns 0 rows for both dedupe keys. The hooks, the truncate order and the boot wiring are all tested.
- **The worker's lone-`lease_token` note is correct.** `(status = 'processing') = (lease_token IS NOT NULL AND lease_expires_at IS NOT NULL)` is `false = false` on a pending row that has a token but no expiry, so the row is legal. That is a real gap worth recording; see MINOR-2.

### 7. Hygiene

- The truncate order is email, outbox, preferences, then the existing order (N12). The test passes it rows that would violate RESTRICT if the order were wrong.
- LF everywhere. The CRLF fixes are line-ending-only.
- No whole-file churn. Nothing out of scope.

## Findings

### MINOR-1: re-enabling an already-enabled preference moves `consented_at` forward

`src/models/notification_preferences.rs:68-69`

`consented_at = CASE WHEN EXCLUDED.email_enabled THEN now() …` re-stamps on every `true → true` upsert. The design defines `consented_at` as "Thời điểm bật gần nhất", the time it was last *turned on* (6.8, `SYSTEM_DESIGN.md:1145`). The `PUT /me/notification-preferences` body is the full list, so every settings save would restamp the consent of enabled types.

This has two effects:

- it rewrites the consent audit value;
- it hides users from the 19.3 reconciliation query, which filters on `p.consented_at < o.created_at` (`SYSTEM_DESIGN.md:4608`).

PLAN N9's wording ("sets consented_at=now() when a type is enabled") is ambiguous, so this is MINOR. It should be settled before WS-D builds on it.

**Fix:** stamp only on a transition:

```sql
consented_at = CASE WHEN EXCLUDED.email_enabled
                     AND (NOT notification_preferences.email_enabled
                          OR notification_preferences.consented_at IS NULL)
                    THEN now() ELSE notification_preferences.consented_at END
```

Add a test that an enabled → enabled upsert keeps `consented_at`.

### MINOR-2 (design gap): the 19.2 lease CHECK allows a half-lease on a non-leased row

- `migration/src/m20261230_000001_notifications.rs:55-56, 93-94`
- `docs/SYSTEM_DESIGN.md:4520, 4558`

The CHECK `(status = 'processing') = (lease_token IS NOT NULL AND lease_expires_at IS NOT NULL)` accepts a `pending`/`failed`/`processed` row that has a `lease_token` and a NULL `lease_expires_at`, or the reverse. That matters because these design statements fence on `lease_token = $token` alone, without `status`:

- outbox (c), (e) and (f) (`SYSTEM_DESIGN.md:2651, 2666, 2672`);
- email (d)–(g) (`:2786, 2791, 2801, 2808`).

If any future write cleared only one column, a stale worker still holding that token could checkpoint or terminate the row. Every statement in the design clears both columns together, so this is defence in depth, not a live bug. The worker was right not to deviate from the literal DDL (N1/A1).

**Fix:**

- *At integration:* record it in the design (18.3 or 19.2 notes), and consider a later migration adding `AND ((lease_token IS NULL) = (lease_expires_at IS NULL))` to both lease CHECKs.
- *WS-B and WS-C reviewers:* verify that every release statement nulls both columns.

### MINOR-3: production config header does not list the new required variable

`config/production.yaml:4-6`

The "Required variables" comment still lists only the Phase 1 set (and the file still says "Phase 1 subset of design section 13.4"). README and `.env.example` were updated; this comment was not.

**Fix:** add `UNSUBSCRIBE_TOKEN_SECRET` to the list.

### MINOR-4: the `down` SQL string has embedded runs of spaces

`migration/src/m20261230_000001_notifications.rs:115`

`"DROP TABLE IF EXISTS email_notifications;                  DROP TABLE …"` looks like a mangled line continuation. It is functionally correct; I checked it in a rolled-back transaction.

**Fix:** write it as a raw multi-line string or with `\` continuations, like the `up` block.

### MINOR-5: two rate-limiter test bounds are sensitive to scheduler stalls

`src/services/rate_limiter.rs:151, 155-159, 182`

In `returns_false_after_the_budget_and_consumes_nothing`, `waited >= 800ms` is measured from a `start` taken *after* the refusals. The permit is actually due 1 s after the first acquire. A stall of more than 200 ms between line 143 and line 155 shortens the wait and fails the test, even though the limiter is correct.

`start.elapsed() < 100ms` (line 151) and `done[0] <= 150ms` (line 182) are similarly tight upper bounds.

**Fix:**

- Take `t0` before the first acquire, and assert `t0.elapsed() >= 950ms` after the patient acquire. This lower bound is deterministic.
- Widen the immediacy check by using a 500 ms budget and asserting `< 500ms`.
- Widen `done[0]` to about 400 ms. Ordering is still proven by `done[3] >= 170ms`.

### MINOR-6: an authentic payload with extra colons verifies, and the type keeps the colon

`src/services/unsubscribe_tokens.rs:65-70`

`split_once(':')` on `<uuid>:event:published` returns the type `event:published`. Only the server can produce such a token, because the MAC is checked first, so this is not exploitable. But it is untested, and it pushes the catalogue check onto the caller.

**Fix:**

- Either reject a type that contains `:` (or that is not `[a-z_]+`) in `verify` and add the case to `authentic_but_malformed_payloads_are_rejected`, or keep the behaviour and add a test documenting it.
- *WS-D:* map a verified token whose type is not in the catalogue to `400 invalid_token`, not `validation_failed`.

## Notes for later workstreams

- `RateLimiter::acquire_within` returns `true` after the wait, and the caller then claims. A claim that finds nothing (the row was already taken) wastes one permit. That is acceptable (10.11), and WS-C need not refund it.
- `.env.example` recommends a secret of at least 32 bytes; boot enforces at least 16. That is consistent: one is a recommendation, the other a floor.
- `email_notifications::Model` derives `Serialize`, including `lease_token` and the full `recipient_email`. WS-D views must mask the address and must not serialise the entity directly (N10, N13).
