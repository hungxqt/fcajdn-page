# Review: Workstream C (background jobs + email), pass 1

Commit reviewed: `d291884 phase1 ws-C: ...`. Uncommitted changes: none besides the untracked `review-a.*`/`review-b.*` files, which are not WS-C's.

Verdict: APPROVED. No blockers.

## Evidence checked

- **10.4.6 token issuance** (`src/services/auth_email.rs:82-146`):
  - Runs in `begin_locking_tx` (lock_timeout 3 s) with `find_by_id_for_update`.
  - Stale checks in pseudocode order: missing user, generation mismatch, status not active, already verified (verification only), request older than `auth_request_max_age_minutes`.
  - Stale jobs commit and return without writing anything.
  - Otherwise `tokens::generate()` produces the token. Only the SHA-256 digest and `*_sent_at` are written, then the transaction commits before any SMTP traffic.
  - `issue_token_if_current` keeps the contract signature.
  - The added `generation` field and `IssueOutcome` only add detail. No existing contract changes.
- **Worker** (`src/workers/auth_email.rs:76-206`):
  - Order is issue, then `AuthMailer::build_email`, then `tokio::time::timeout(send_timeout_seconds, AuthMailer::deliver_now)`, then `classify_send`.
  - Transient results return `Err(Error::Message("auth_email_retry:<code>"))`. These are a DB error before sending, SMTP 4xx, timeout, TLS, connection failure, or the elapsed timeout.
  - Permanent results (5xx, `ParseAddress`, `EmailSender`, no mailer, render error) and stale jobs return `Ok`.
  - Every log line carries `worker`, `user_pid`/`user_id`, `kind`, `generation`, `outcome` and a code. None carries the token, link or address.
- **Enqueue helper** (`src/workers/auth_email.rs:222-244`):
  - In BackgroundQueue mode it calls `queue_provider.enqueue_unique(class_name, queue, args, None, Some(settings.auth_email.priority), unique_key)`. A missing provider returns `QueueProviderMissing`.
  - In other modes it calls `perform_later`. In loco-rs 1.3.1 `bgworker/mod.rs:1028`, ForegroundBlocking runs the job inline and propagates its error. `identity::enqueue_after_commit` logs and swallows that error.
  - Priority is 100 in all four configs.
- **Retry policy registration**: `src/app.rs` `connect_workers` calls `register_with_retry_policy` with `max_retries`/`retry_backoff_seconds` from settings: 3/30 in dev, prod and test, and 3/1 in test_queue.
- **Queue config**: Postgres queue with reaper and retention is configured in dev and prod, and with reaper only in test_queue. WS-C recorded a clean dev boot with the worker registered.
- **Email rendering**:
  - `src/mailers/auth.rs` renders the templates with tera 2.4.0, the same lock entry loco-rs uses.
  - `html.t` applies `| escape_html` to `name` and `link`. The unit test with a `<script>` name passes.
  - Sending goes only through `deliver_now`. A grep of `src/` finds no `mail_template` or `.mail(` call.
  - The `magic_link` templates are gone.
- **Token exposure paths**:
  - **Job payload**: the payload is `{user_id, kind, generation}`. A unit test asserts the exact JSON, and the dev queue rows confirm it.
  - **Raw token**: it lives only in `RawToken` (masked `Debug`) and in the rendered `Email`. Both are dropped after the send.
  - **Render errors**: the error detail is never logged. Only `err.code()` reaches the log.
  - **lettre**: built without its `tracing` feature (`cargo tree -e features -i lettre`), so lettre itself logs nothing.
  - **Loco `send_now`**: on failure it logs `err.to_string()` (`mailer/mod.rs:273`). That text is lettre's error with the server's reply line. It does not include the message body or the token. A real server could echo the recipient address there. WS-C recorded this residual in V6, and the app cannot suppress it.
  - **Loco `EmailSender::mail`/`send`**: neither logs the message.
- **Tests**:
  - `tests/workers/auth_email.rs` has 12 tests. They cover a current request (verification and reset) whose token hash matches the stored hash, plus verified, suspended, too-old, superseded/future-generation and missing-user cases with no send.
  - The SMTP cases cover 451 returning `Err`, 550 returning `Ok`, and a hang returning `Err` after 2 s. A retry issues a new token and invalidates the old one. Registering through the API produces one delivery whose token verifies the email.
  - `tests/workers/mailpit.rs` sends over real SMTP to `localhost:1025`. It reads the message back through Mailpit's HTTP API, compares the token hash with the stored one, and deletes only its own message.
  - `tests/support/fake_smtp.rs` matches the 2.13 contract: `start(addr, script)`, all four `Reply` variants, recorded messages and a connection count.
- **WS-B test edits**: WS-C changed 3 assertions in `tests/requests/auth.rs`. This is outside the ownership table, but disclosed. It was needed because the ForegroundBlocking worker now issues tokens inline. The edited assertions still check that the planted token is revoked.
- **Recorded verification**:
  - The commit message records `cargo fmt --all -- --check` (exit 0), clippy with `-D warnings` (exit 0), and `cargo test --workspace` (24 lib and 56 integration tests passed, 0 failed).
  - `verification-notes.md` records V6, V10, the `mailer::template` `pub(crate)` discrepancy, V13 source notes with dev queue rows, and the dev end-to-end run with Mailpit.
  - V1, the V13 automated test and V16 belong to WS-D under the plan.

## Non-blocking notes (no action required for approval)

- `src/app.rs` `connect_workers` comment has the typo "ackoff".
- A NULL `requested_at` is treated as too old. This is stricter than the pseudocode but cannot occur for requests created by the Phase 1 API.
