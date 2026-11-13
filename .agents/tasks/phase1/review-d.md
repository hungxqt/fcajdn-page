# Review: Phase 1 Workstream D (security + testing)

Commit reviewed: `7bd9e9c phase1 ws-D: error mapping, Retry-After, security and queue tests` (only WS-D commit). Uncommitted changes: only the review-a/b/c files, none in WS-D scope.

Verdict: **APPROVED**. No blockers found.

## Evidence checked

- **Recorded verification.** The commit message and `verification-notes.md` ("ws-D test inventory and results") record the gate:
  - `cargo fmt --all -- --check` exited 0.
  - `cargo clippy --workspace --all-targets -- -D warnings` exited 0.
  - `cargo test --workspace` ran 3 consecutive times. Each run passed 30 lib tests and 99 integration tests, 0 failed, with Compose Postgres 17 and Mailpit up.
  - One earlier flaky run is disclosed (an over-limit upload got a connection reset on Windows loopback). The fix, mock transport for oversized bodies, is in `tests/support/testkit.rs:24`.
  - I did not rerun the suites.
- **`src/errors.rs`, `From<DbErr>`.**
  - SQLSTATE `55P03`/`40001`/`40P01` map to `ServiceUnavailable`.
  - `ConnectionAcquire`, `Conn` and the sqlx Io/Tls/Pool errors map to `ServiceUnavailable`.
  - `CONSTRAINT_ERRORS` is consulted and is empty in Phase 1.
  - Everything else maps to `Internal`, which matches plan 2.1 and design 5.7.
  - Database-reported text is reduced to SQLSTATE plus constraint name, so the email in a unique violation is not logged. Design 5.7 says "log in full", but 11.13 forbids addresses in logs; the deviation is recorded in the notes for the integration step.
  - `identity::register` still matches `23505` on the raw `DbErr` before conversion (`src/services/identity.rs:149`), so the change does not affect it.
  - `AuthEmailWorker` uses only `err.code()` (`src/workers/auth_email.rs:105`), so the 503 reclassification only changes the retry reason string.
- **`From<ModelError>` and `DbErr::Custom`.** Both now use the `{field:[{code,message}]}` shape without `params`/`value`. Unit tests cover them.
- **`Retry-After` layer** (`src/app.rs` `after_routes`, `errors::retry_after_on_503`).
  - Loco 1.3.1 `boot.rs:572` applies `after_routes` to the full router, so every 503 gets the header.
  - A unit test covers the layer function.
  - An end-to-end test produces a real `55P03`: `requests::errors::lock_timeout_is_503_service_unavailable_with_retry_after`.
- **ValidJson/ValidQuery and V12.**
  - The tests cover malformed JSON, wrong types, a missing field, form and `text/plain` content types, an empty body, the 413 at the 2 MB default and at the 1 MB `limit_payload`, and ValidQuery type, missing and range errors.
  - The input is never echoed.
  - The V12 table records the paths that bypass `ErrorDetail`: 404 HTML fallback, empty-body 405 and empty-body 408.
  - The case "missing Content-Type" is not sent literally. axum produces the same `MissingJsonContentType` rejection for a wrong content type, so the code path is covered.
- **Account status and `token_version`** (`tests/requests/jwt.rs`):
  - expiry, foreign key, tampered payload, `alg:none`, deleted user;
  - `suspend_in_tx` gives 401 for the old token, a dead reset link, a 403 login and generation +1;
  - a direct suspension gives 403 `account_suspended`;
  - `OptionalUser` never downgrades a bad header to guest;
  - `RequireAdmin` gives 403 `forbidden` to user and speaker and 200 to admin;
  - a missing `tv` and a non-integer `tv` are covered in `tests/requests/auth.rs:845-860`;
  - revocation after reset, logout-all and change-password is covered in WS-B's `auth.rs` and `me.rs`.
- **Named test cases against design 15.3/15.4/15.4.1.**
  - TC-AUTH-01..05: `tests/requests/auth.rs` (WS-B), present with their IDs.
  - TC-AUTH-STALE-01, 02 (a) both orders, 03 (fake SMTP `AcceptThenHang`), 05 (a) (10 rounds behind a `Barrier`) and 05 (b): `tests/workers/stale.rs`. 05 (b) asserts that exactly one sent token matches the stored hash, that the other token gets `invalid_token`, that the token is set exactly when `sent_at` is set, and that the generation is unchanged.
  - TC-AUTHMAIL-02 and its verified-before-J2 variant: `tests/workers/stale.rs`.
  - TC-QUEUE-RETRY-01: `tests/queue/retry.rs`, on the real `BackgroundQueue` via `QueueHarness` (`test_queue` env, `queue.run()` worker loop, fake SMTP on 2526). It asserts `attempts=n`, `status=queued` and `run_at` within ±0.5 s of `2^(n-1)` s for n=1..3, then `attempts=4, failed`, 4 SMTP messages and no fifth run.
  - TC-AUTHMAIL-01: the `451,451,250` run asserts `completed`, `attempts=2`, payload keys exactly `user_id,kind,generation`, hash = sha256(last token), earlier tokens 400 and generation 1.
  - TC-AUTH-STALE-02 (b): `tests/queue/unique.rs`.
  - TC-AUTH-STALE-04: `tests/queue/reaper.rs`, reaper requeue then stale `completed`.
- **V13 and V16** have queue-row evidence for priority 100 vs `perform_later_unique` storing 0, twin cancellation on retry and in the reaper, and no cancellation across generations.
- **Concurrency** (`tests/services/concurrency.rs`):
  - 10 registrations give 1 user and identical 202s;
  - 10 forgot-password calls give generation 1 and 1 mail;
  - 5 resets with one token give one 200 and 400s, with `token_version` +1 once;
  - 10 wrong-password logins give all 401 and a lock, with the counter in [0,5);
  - a mixed reset/login/forgot run has no 5xx.
- **Payload security** (`tests/security/payload.rs`): queue rows, the `users` table and a TRACE-level capture of all targets contain no token, link, recipient address, password or JWT. A sanity check confirms the capture is not empty.

## Non-blocking observations (no change required)

- TC-QUEUE-RETRY-01 asserts the SMTP connection count only as `1..=4`; the design's evidence column says "4 connections". The exact-4 message count and the no-fifth-run check prove the run count. `verification-notes.md` reports 4 connections observed.
- WS-D changed `src/app.rs` only in the planned `after_routes` hunk plus a comment typo fix in `connect_workers`, and the commit message discloses both.
