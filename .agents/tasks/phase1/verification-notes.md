# Phase 1 verification notes

Entries follow the plan format (section 5). Each workstream appends only its own sections.

## Toolchain — Rust 1.95.0 on x86_64-pc-windows-msvc (ws-A)
Status: Resolved
Evidence:
- `rustup show active-toolchain` -> `1.95.0-x86_64-pc-windows-msvc (overridden by '...\web-source\rust-toolchain.toml')`
- `rustc -vV` -> `rustc 1.95.0 (59807616e 2026-04-14)`, `host: x86_64-pc-windows-msvc`
- `cargo build`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` all pass with this toolchain (linker `rust-lld` via `.cargo/config.toml`).
- loco-rs 1.3.1 MSRV is 1.94, so 1.95.0 is compatible.
Conclusion: The plan said to try the gnu host first. `channel = "1.95.0"` makes rustup install a new toolchain for the host triple it resolves by default, which on this machine is msvc (the "default" `stable-x86_64-pc-windows-gnu` toolchain is only the fallback for `stable`). The msvc build worked on the first attempt, so gnu was not tried for the application. `rust-toolchain.toml` records the msvc host in a comment; the channel itself has no triple so the Linux CI runner still works.
Other observation: `cargo install` of crates with C dependencies (`cargo-audit`, `cargo-deny`, the default `sea-orm-cli` with SQLite) fails to link with MSVC `link.exe` (exit 1120) because MSYS2 `gcc`/`cmake` on PATH compile the C parts. They were installed with `cargo +stable-x86_64-pc-windows-gnu install ...` from `%TEMP%` (outside the repo, so `rust-toolchain.toml` does not apply), and `sea-orm-cli` with `--no-default-features --features codegen,sqlx-postgres,runtime-tokio-rustls` (no SQLite).
Design-doc impact: none (environment detail, kept in README and `rust-toolchain.toml`).

## V2 — `loco new` wizard, template and Cargo pin (ws-A)
Status: Resolved with discrepancy
Evidence:
- `cargo install loco --version 1.3.1 --locked` -> `Installed package loco v1.3.1`; `loco --version` -> `loco 1.3.1`.
- Command (no prompts, nothing asked interactively):
  `loco new --path $env:TEMP\loco-gen-phase1 --name event_platform --db postgres --bg queue-postgres --assets none --os windows`
  Output: `Loco app generated successfully`, `database: You've selected postgres`, `workers: You've selected queue`.
- Source (installed crate `loco-1.3.1/src/wizard.rs`, `pub fn start`; upstream https://github.com/loco-rs/loco/blob/v1.3.1/loco-new/src/wizard.rs): when `--db`, `--bg` and `--assets` are all given, `start` returns `Selections { db, background, asset }` immediately, before the "What would you like to build?" template prompt. `Template::RestApi` itself is "chosen db + chosen bg + `AssetsOption::None`", so these flags produce exactly the "Rest API (with DB and user auth)" selections.
- The generator always writes into `<--path>/<--name>` and cannot target a non-empty directory, so the output was generated in a temp directory and copied into the repo root (`docs/` and `.agents/` untouched).
- Generated `Cargo.toml` (before pinning): `loco-rs = { version = "1.3", default-features = false }` under `[workspace.dependencies]`, `sea-orm = "2.0"`, `validator = "0.20"`, `edition = "2021"`, `ts-rs = "12"`.
- After pinning: `loco-rs = { version = "=1.3.1", default-features = false }`. `cargo tree -i loco-rs --depth 0` -> `loco-rs v1.3.1`; `Cargo.lock` resolves `sea-orm v2.0.4`, `tera v2.4.0` (used by loco-rs).
Conclusion: Passing all three of `--db postgres --bg queue-postgres --assets none` bypasses the wizard, so scaffolding is non-interactive and reproducible. Discrepancy against the plan: the generated manifest has the requirement `"1.3"`, not `"1.3.1"`; the exact pin `=1.3.1` was added by this workstream. Note for workstream C: loco-rs 1.3.1 uses `tera` 2.x, not 1.x, so the `tera` dependency for mail templates must be `2`.
Design-doc impact: section 0 (F-facts on scaffolding, if any) and 18.3 V2 status -> Resolved, with the note on the `"1.3"` requirement.

## V8 — `get_env` inside a YAML list element (ws-A)
Status: Resolved
Evidence: `config/production.yaml` has `allow_origins: ["<%= get_env(name="FRONTEND_ORIGIN") %>"]`. With `LOCO_ENV=production`, all required variables set to dummy values (`FRONTEND_ORIGIN=https://app.example.test`) and `PORT=5160`, `cargo run -- start` boots (`environment: production`, `listening on http://0.0.0.0:5160`). `OPTIONS /api/v1/auth/login` with `Origin: https://app.example.test` -> 200 with `Access-Control-Allow-Origin: https://app.example.test`, `Access-Control-Allow-Methods: GET,POST,PUT,PATCH,DELETE,OPTIONS`, `Access-Control-Allow-Headers: authorization,content-type,x-request-id`, `Access-Control-Max-Age: 600`.
Missing variable behaviour: with every required production variable unset, `LOCO_ENV=production cargo loco doctor` exits 1 with `environment variable \`HOST\` not found and no \`default\` was given` (Tera rendering error, first missing variable in file order).
Conclusion: Template rendering inside a list element works. A missing required variable stops the boot and names the variable.
Design-doc impact: 13.4 "Verify" first bullet -> Resolved.

## V9 — `secure_headers` together with CORS (ws-A)
Status: Resolved (re-check the login route once workstream B adds it)
Evidence:
- Development, `OPTIONS /_ping` with `Origin: http://localhost:3000`, `Access-Control-Request-Method: GET`: 200, `Access-Control-Allow-Origin: http://localhost:3000`, `Access-Control-Allow-Methods/Headers/Max-Age` as configured, plus the `github` preset headers: `Content-Security-Policy`, `Strict-Transport-Security: max-age=631138519`, `X-Content-Type-Options: nosniff`, `X-Frame-Options: sameorigin`, `X-XSS-Protection: 0`, `X-Request-ID`.
- `GET /_ping` with an Origin header: `Access-Control-Allow-Origin: http://localhost:3000`, `Access-Control-Expose-Headers: x-request-id,retry-after,location`, and the same secure headers.
- Production preflight: see V8 (CORS headers present).
Conclusion: Both middlewares are active together. Observed difference: in development, `OPTIONS /api/v1/auth/login` currently returns the 404 HTML fallback without CORS headers because the route does not exist yet (Loco's development fallback answers before CORS). The production config produced the CORS preflight response even for a missing route. Browser preflights to existing routes work in development, as the `/_ping` test shows; workstream B/integration should repeat the preflight on `/api/v1/auth/login`.
Design-doc impact: none; optional note under the middleware configuration that a key-present middleware needs `enable: true` (already stated in 13.4).

## Infrastructure decisions and deviations (ws-A)
- Docker Desktop on this host cannot bind-mount `C:\cmd-folder\...` ("path is not shared from the host"). `docker/postgres/init/01-create-databases.sql` from the plan was replaced by an inline Compose `configs:` entry (`content:`) mounted at `/docker-entrypoint-initdb.d/01-create-databases.sql`. Verified: `\l` lists `event_platform_development`, `event_platform_test`, `event_platform_test_queue`.
- Mailpit image pinned to `axllent/mailpit:v1.33.1` (latest release tag at the time; `docker pull` succeeded). `/api/v1/info` returned version `v1.33.1`.
- PostgreSQL 17.12 on host port 55432.
- `cargo loco doctor` reports `postgres queue: failed (relation "pg_loco_queue" does not exist)` until the first server boot creates the table; after one `start --server-and-worker` it is clean (SeaORM CLI, DB connection, queue, dependencies all ✅). The `sea-orm-cli` check needs the CLI installed.
- `config/test.yaml` sets `database.max_connections: 25`, `connect_timeout: 5000`, `acquire_timeout: 10000` (the starter's 500 ms connect timeout is too tight for 25-way concurrency tests).
- `cargo audit`: `libsqlite3-sys 0.37.0` (RUSTSEC-2026-0459) appears only as a `Cargo.lock` entry (optional sqlx-sqlite dependency); `cargo tree -i libsqlite3-sys` prints "nothing to print", so it is not compiled. It is ignored in `.cargo/audit.toml`. `unsafe-libyaml` (RUSTSEC-2024-0449, unmaintained notice) is transitive via loco-gen 1.3.1 and is reported as an allowed warning; it is listed in `deny.toml` `[advisories] ignore` with the reason.
- The generated `AGENTS.md` and `.claude/` are kept as generated. `AGENTS.md` suggests "fat model, slim controller"; the design (section 5) puts business logic in `services/`, which is the rule for this project.

## V3 — `updated_at` auto-maintenance (ws-B)
Status: Resolved
Evidence:
- Source, loco-rs 1.3.1 `src/schema.rs` lines 34-37 (`timestamps_tz`): `created_at` and `updated_at` are created with `DEFAULT CURRENT_TIMESTAMP` only. No trigger is created anywhere in `loco-rs` or the starter migration (`grep TRIGGER` finds only unrelated code in `controller/monitoring.rs` and `notifications/mod.rs`).
- Source, sea-orm 2.0.4 `src/entity/active_model.rs` line 1058: the documented way to maintain `updated_at` is `self.updated_at = Set(...)` inside `ActiveModelBehavior::before_save`. SeaORM does not do it on its own.
- Implementation: `src/models/users.rs` `before_save` sets `updated_at = now` when `insert == false`. Every raw SQL statement on `users` (`identity::record_failed_login`, `identity::logout_all`) sets `updated_at = now()` explicitly. Tests that plant state with raw SQL do not rely on `updated_at`.
- Test `models::users::v3_updated_at_is_maintained_by_before_save_only`: an ActiveModel update advances `updated_at` (passes); a raw `UPDATE users SET name = ...` leaves it unchanged (passes), which proves there is no trigger. `requests::me::patch_me_updates_and_trims_the_name` and `requests::auth::reset_password_updates_counters_clears_state_and_is_single_use` assert it through the API.
Conclusion: Neither Loco nor SeaORM maintains `updated_at` on update. The app does it in `before_save` and in raw SQL. Updates that bypass `before_save` (`update_many`, raw SQL) must set it themselves.
Design-doc impact: 6.1 row "Timestamp": replace the **[Verify]** with the result above; 18.3 V3 -> Resolved.

## V9 follow-up — preflight on an existing API route (ws-B)
Status: Resolved
Evidence: development server, `OPTIONS /api/v1/auth/login` with `Origin: http://localhost:3000`, `Access-Control-Request-Method: POST`, `Access-Control-Request-Headers: content-type,authorization` -> 200 with `Access-Control-Allow-Origin: http://localhost:3000`, `Access-Control-Allow-Methods: GET,POST,PUT,PATCH,DELETE,OPTIONS`, `Access-Control-Allow-Headers: authorization,content-type,x-request-id`, `Access-Control-Max-Age: 600`, plus the `github` secure headers (`Content-Security-Policy`, `Strict-Transport-Security`, `X-Content-Type-Options`, `X-Frame-Options`, ...), `X-Request-ID`.
Conclusion: The open point from ws-A is closed: CORS and secure headers work together on a real API route.
Design-doc impact: none.

## V13 — first observation of the enqueue helper (ws-B; ws-D owns the test evidence)
Status: Open (ws-D completes)
Evidence: dev server (`LOCO_ENV=development`, `workers.mode: BackgroundQueue`), `POST /api/v1/auth/register` with a new email returned 202, then
`select name, priority, unique_key, status, task_data from pg_loco_queue` ->
`AuthEmailWorker | 100 | auth:verification:1:1 | queued | {"kind": "verification", "user_id": 1, "generation": 1}`. A second register with the same email returned the same 202 and enqueued nothing. The row was deleted afterwards; the worker is not registered until ws-C.
Conclusion: `Queue::enqueue_unique` through `ctx.queue_provider` stores class name `AuthEmailWorker`, priority 100 and the generation-bearing unique key. The payload holds exactly `user_id`, `kind`, `generation`.
Design-doc impact: none yet.

## Implementation notes and deviations (ws-B)
- Entity regeneration: `cargo loco db entities` worked with the installed `sea-orm-cli 2.0.4` and produced the 13 new columns plus a self-referencing `Relation::SelfRef` for `fk_users_status_changed_by`. The generator also adds `#[sea_orm(unique)]` to `pid` (from `uq_users_pid`).
- Migration `m20261201_000001_extend_users`: `cargo loco db migrate`, `cargo loco db down`, `cargo loco db migrate` round-trip on the dev database (down restores the 15 starter columns). The FK is named `fk_users_status_changed_by` (the 19.2 DDL declares it inline, unnamed).
- Loco 1.3.1 implements JWT itself (`src/auth/jwt.rs`, HMAC on `hmac` + `sha2`, no `jsonwebtoken`). `validate` rejects `exp < now`, an `aud` claim, a wrong `alg`, and a bad signature. `UserClaims { pid, exp, #[serde(flatten)] claims }`, so `tv` is read from `claims.claims`.
- `rand` 0.9: `OsRng` implements `TryRngCore`, so `tokens::generate` uses `OsRng.try_fill_bytes` and panics if the OS RNG is unavailable (no fallback to a weaker source).
- Password bounds (12 to 128) and name bounds (2 to 100) are constants in `src/models/users.rs` (`validator` attributes need literals or consts), not settings. Discrepancy against 13.4 `password_min_length`/`password_max_length`.
- `subscribe_event_announcements` is accepted and validated but not stored; `notification_preferences` is a Phase 5 table. A comment in `register_in_tx` marks the place.
- `register_in_tx` hashes the password before it looks the email up, so a new and an existing address cost the same time (design 7.2 hashes only for new emails; this removes a timing side channel). Argon2 runs in `spawn_blocking`.
- `RegisterParams` lives in `src/models/users.rs` (as in the starter) and not in `identity.rs`, so the service does not need to import controller types.
- `Validatable` for `users::ActiveModel` now validates only values that are `Set` (the starter version called `as_ref()` on every field, which panics for a partial ActiveModel).
- `From<DbErr> for AppError` is still ws-A's `Internal` mapping: a `lock_timeout` (`55P03`) currently returns 500 instead of 503 until ws-D completes the classification.
- Request DTOs for login/reset/me do not derive `Debug` because they hold passwords.
- Every Phase 1 TC owned by this workstream passes: TC-AUTH-01 (`tc_auth_01_*`), TC-AUTH-02, TC-AUTH-03, TC-AUTH-04, TC-AUTH-05 (register, forgot, resend variants). Concurrency, stale-job and queue tests are ws-C/ws-D.

## V6 — lettre error classification used by AuthEmailWorker (ws-C)
Status: Resolved
Evidence:
- Loco 1.3.1 `src/errors.rs:129`: `Smtp(#[from] lettre::transport::smtp::Error)` (also `EmailSender(lettre::error::Error)` and `ParseAddress(AddressError)`). `EmailSender::send` (`src/mailer/email_sender.rs:225`) does `xp.send(msg).await?`, so an SMTP reply or connection failure arrives as `Error::Smtp`.
- lettre 0.11.23 `src/transport/smtp/error.rs` has `is_transient()` (line 46), `is_permanent()` (51), `is_timeout()` (56), `is_tls()` (76), `is_response()`, `is_client()`, `status()`. The design names `is_transient`/`is_permanent` are correct. The error `Kind` enum is crate-private, so classification uses these predicates only.
- `src/workers/auth_email.rs::classify_send`: `is_permanent` -> permanent; `is_transient`, `is_timeout`, `is_tls`, other `Smtp` (connection, network, client, response) -> transient; `ParseAddress`, `EmailSender` (message build) and "no email sender configured" -> permanent; `tokio::time::timeout` elapsed -> transient `timeout`; anything else -> transient.
- Tests (fake SMTP, `tests/workers/auth_email.rs`): `smtp_451_makes_perform_return_err_so_loco_retries` (`Err("auth_email_retry:smtp_transient")`), `smtp_550_ends_ok_without_retry` (`Ok`), `smtp_that_never_answers_times_out_after_send_timeout` (`Err("auth_email_retry:timeout")` after 2 s, `send_timeout_seconds: 2`). All pass.
Conclusion: The design's classification works as written against Loco 1.3.1 and lettre 0.11.23.
Residual: `Mailer::deliver_now` -> `send_now` logs every failure itself at `error` level (`err = <error text>`, "mailer error"). For SMTP failures the text is the server reply line. The app's own fake server does not echo addresses; a real server could echo the recipient into that Loco log line. The app cannot suppress it. The AuthEmailWorker's own log lines never contain the address, link or token.
Design-doc impact: 10.8 first `[Verify]` -> Resolved (predicates exist, wrapped as `Error::Smtp`); add a sentence that Loco logs the SMTP error text at `error` level.

## V10 — swapping the mailer in an `AppContext` for tests (ws-C)
Status: Resolved
Evidence: `AppContext::into_builder` (loco-rs 1.3.1 `src/app.rs:358`) carries every component over; `AppContextBuilder::mailer(EmailSender)` replaces the mailer; `EmailSender::smtp(&SmtpMailer{ .. })` builds a transport. `tests/workers/auth_email.rs::with_smtp` uses it; the worker is then built with `AuthEmailWorker::build(&ctx2)`. Used by 6 worker tests and by the Mailpit test (`localhost:1025`). All pass.
Conclusion: The plan's approach works without touching framework internals. `AppContext` is `#[non_exhaustive]`, so struct-update syntax does not compile; the builder is the supported route.
Design-doc impact: 15.x test notes: mention `into_builder().mailer(..)`.

## `mailer::template` is `pub(crate)` (ws-C)
Status: Resolved with discrepancy
Evidence: loco-rs 1.3.1 `src/mailer/mod.rs:6` is `pub(crate) mod template;`; only `Mailer::mail_template*` methods use it, and those send (`mail_template` enqueues `MailerWorker` with the rendered mail; `mail_template_now` is a `Mailer::mail*` method). `Template::new_with_shared`, named in design 5.8/10.6, is not callable from the app.
Resolution: `src/mailers/auth.rs` renders `subject.t`/`text.t`/`html.t` itself with `tera` 2.x (`Cargo.toml`: `tera = "2"`, same major as loco-rs, lock resolves 2.4.0, no extra features) from `include_dir!` directories, builds `loco_rs::mailer::Email` and sends with `AuthMailer::deliver_now`. No `Mailer::mail*` call exists in `src/` (`Get-ChildItem src -Recurse -Filter *.rs | Select-String 'mail_template|::mail\(|Mailer::mail|\.mail\('` finds only the `mailer::Mailer` import).
Escaping: `Tera::default()` autoescapes only `.html/.htm/.xml` template names; ours are `html.t`, so there is no autoescape. Every user-supplied value in `html.t` uses `| escape_html` explicitly. Unit test `mailers::auth::tests::user_supplied_name_is_escaped_in_html_only` renders a `<script>` name and asserts `&lt;script&gt;` in HTML and the verbatim text in the plain-text part (passes). This resolves the `[Verify]` in 10.6.
Design-doc impact: 5.8 and 10.6: replace `Template::new_with_shared` with "app renders with tera"; 10.6 `[Verify]` (escaping) -> Resolved: no autoescape for `.t` files, explicit `| escape_html` required.

## V13 — source notes for `enqueue_auth_email` (ws-C; ws-D owns the automated test)
Status: Open (ws-D completes)
Evidence:
- loco-rs 1.3.1 `src/bgworker/mod.rs:964` `BackgroundWorker::perform_later_unique` calls `p.enqueue_unique(Self::class_name(), Self::queue(), args, tags_option, None, key)`: priority is hard-wired to `None`. `Queue::enqueue_unique` (line 680) accepts a priority, so `enqueue_auth_email` calls the queue directly.
- Dev run (BackgroundQueue, worker registered, `cargo loco start --server-and-worker`): register -> `select name, priority, unique_key, status, attempts, task_data::text from pg_loco_queue` ->
  `AuthEmailWorker | 100 | auth:verification:2:1 | completed | 0 | {"kind": "verification", "user_id": 2, "generation": 1}`; forgot-password -> `AuthEmailWorker | 100 | auth:password_reset:2:1 | completed | 0 | {"kind": "password_reset", "user_id": 2, "generation": 1}`. Boot log: `Registering background worker worker="AuthEmailWorker"`.
Design-doc impact: none yet.

## Worker registration, reaper and retention (ws-C)
Status: Resolved
Evidence: `App::connect_workers` calls `queue.register_with_retry_policy(AuthEmailWorker::build(ctx), RetryPolicy { max_retries: settings.auth_email.max_retries, backoff: Duration::from_secs(settings.auth_email.retry_backoff_seconds) })` (`src/app.rs`). loco-rs 1.3.1 `register_with_retry_policy` (`src/bgworker/mod.rs:640`) is best effort: on a provider without retries it only logs a warning. The Postgres provider accepts the policy. The development config (`queue.reaper`, `queue.retention`) boots without error with the Postgres queue (`environment: development`, `modes: server, worker`, `worker is online`). Retry timing assertions (V1) are ws-D's TC-QUEUE-RETRY-01.
Design-doc impact: none.

## Dev end-to-end with Mailpit (ws-C, C5)
Status: Resolved
Evidence (development environment, Compose Postgres + Mailpit v1.33.1, `cargo loco start --server-and-worker`):
- `POST /api/v1/auth/register` -> 202 with the generic message. Mailpit search `to:<email>` found 1 message, subject `Xác minh địa chỉ email của bạn`; the text part contains `http://localhost:3000/verify-email?token=<43 chars>`.
- Worker log: `auth email job finished worker="AuthEmailWorker" user_pid="6431fcb3-..." kind="verification" generation=1 outcome="sent"`.
- The complete server log (debug level, `target/dev-server.log`) contains neither the raw token, nor the recipient address, nor the string `verify-email?token`.
- `POST /api/v1/auth/verify-email` with the token from the mail -> 200 `email_verified`; `POST /api/v1/auth/login` -> 200 `expires_in=86400`; `GET /api/v1/me` -> 200 `UserView`.
- `POST /api/v1/auth/forgot-password` -> 202; Mailpit received `Đặt lại mật khẩu của bạn` with a `http://localhost:3000/reset-password?token=` link; queue rows as in V13.
- The test data (user, queue rows, Mailpit messages) was deleted afterwards.

## Implementation notes and deviations (ws-C)
- `issue_token_if_current` keeps the contract signature; the worker uses the richer `issue_token` -> `IssueOutcome::{Issued, Stale{user_pid, reason}}` so the stale log line can carry `user_pid` and a `reason` (`generation_mismatch`, `not_active`, `already_verified`, `request_too_old`, `user_missing`). Stale reasons are logged at `info`.
- A missing `requested_at` (NULL) counts as "request too old": a job without an accepted request must not send.
- Tests of ws-B changed (3 assertions in `tests/requests/auth.rs`): with `ForegroundBlocking` the worker now runs inline inside the API call and issues a token, so "token is NULL after register/forgot/resend" became "token is present / differs from the planted one". No behaviour of ws-B was changed. In `ForegroundBlocking` an inline `perform` error would surface through `enqueue_auth_email`, but `enqueue_after_commit` swallows and logs it, so the API answer is unchanged.
- `Cargo.toml`: `tera = "2"` (plan said "same major as loco-rs": 2.x, matching the ws-A note); dev-dependencies `tokio` (net/io-util/time/macros/sync features, for the fake SMTP server), `mailparse` 0.16 (decode quoted-printable/base64 bodies when extracting the token in tests), `reqwest` 0.12 with `rustls-tls` (Mailpit HTTP API).
- Fake SMTP binds `127.0.0.1:0` in worker tests (ephemeral port, no clash with the fixed `127.0.0.1:2526` that ws-D's queue tests use through `test_queue.yaml`).
- No change was needed to `config/*.yaml`.

## V1 — Loco queue retry semantics on the PostgreSQL queue (ws-D)
Status: Resolved
Evidence:
- Source (loco-rs 1.3.1): `src/bgworker/sql.rs:217` `handle_failure` calls `record_attempt` (`pg.rs:53`, `UPDATE pg_loco_queue SET attempts = attempts + 1 ... RETURNING attempts`); while `attempts <= policy.max_retries` it calls `retry_job` (`pg.rs:63`, `requeue_unless_twin` from `processing`, on twin -> `cancelled`) with `run_at = now + RetryPolicy::delay(attempts)` (`bgworker/mod.rs:124`, `backoff * 2^(attempts-1)`, capped at 1 h); otherwise `fail_job` (`pg.rs:675`) sets `failed` and merges `{"error": <text>}` into `task_data`. `register_with_retry_policy` (`mod.rs:640`) stores the policy per class name.
- Test `queue::retry::tc_queue_retry_01_always_451_runs_four_times_then_fails` (real `BackgroundQueue`, `config/test_queue.yaml`: `max_retries 3`, `retry_backoff_seconds 1`, fake SMTP always `451`; poller every 20 ms). Snapshots printed by the test (`cargo test tc_queue_retry_01 -- --nocapture`):
  `attempts=1 status=queued run_at-in=0.99s`, `attempts=2 status=queued run_at-in=1.90s`, `attempts=3 status=queued run_at-in=3.88s`, `attempts=4 status=failed`. Expected delays 1 s, 2 s, 4 s (+-0.5 s): met. SMTP: 4 messages on 4 connections; no fifth run after 2.5 s more. Final row: `status=failed`, `attempts=4`, `task_data = {user_id, kind, generation, error: "auth_email_retry:smtp_transient"}` (the error text is a code: no address, no token).
- Test `queue::retry::tc_authmail_01_third_run_delivers_and_only_the_last_token_works` (script `451, 451, 250`): row `completed`, `attempts = 2`, `priority = 100`, `task_data` keys exactly `generation, kind, user_id`; three distinct tokens were mailed; `email_verification_token = sha256(third token)`; the first two tokens -> 400 `invalid_token`; the third -> 200; `email_verification_generation` stays 1.
- Test `queue::reaper::tc_auth_stale_04_reaped_job_finishes_as_stale`: the reaper requeue does not count an attempt (`attempts = 0` after requeue and completion), confirming F5.
Conclusion: Retry behaves as designed: 4 runs in total, delays `backoff * 2^(n-1)`, `attempts` counts failed runs, final state `failed`. A failed row keeps its payload and gains an `error` key; the app's error text is a fixed code.
Design-doc impact: 18.3 V1 -> Resolved (add the snapshot numbers); 15.4.1 TC-QUEUE-RETRY-01 / TC-AUTHMAIL-01: note that a failed row also carries `error` in `task_data` (only the success path has exactly the three payload keys).

## V12 — Loco JSON rejection paths vs the `ValidJson` body shape (ws-D)
Status: Resolved with discrepancy
Evidence: `tests/requests/errors.rs` (`valid_json_reports_every_rejection_as_invalid_request`, `valid_json_body_over_the_default_limit_is_413_invalid_request`, `v12_rejection_paths_table`; print the table with `cargo test v12_rejection_paths_table -- --nocapture`). Loco 1.3.1 maps `Error::JsonRejection` to `{"error":"Bad Request"}` (no `description`) and `Error::BadRequest` to `{"error":"Bad Request","description":...}`, but no route of this app can produce them because `ValidJson`/`ValidQuery` convert every rejection first.

| Request | Status | Body |
|---|---|---|
| malformed JSON, wrong types, missing field, empty body, `text/plain`, form content type (all through `ValidJson` on `/api/v1/auth/login`) | 400 | `{"error":"invalid_request","description":"Yêu cầu không hợp lệ."}` (never echoes the input) |
| invalid values (validator) | 400 | `{"error":"validation_failed","description":...,"errors":{"<field>":[{"code","message"}]}}` (no `value`/`params`) |
| body over the 2 MB default (test config) and over 1 MB (`limit_payload 1mb`, `DefaultBodyLimit`) | 413 | `{"error":"invalid_request","description":...}` |
| `ValidQuery`: bad type, missing field | 400 | `invalid_request`; out of range -> `validation_failed` |
| unknown route `GET /api/v1/does-not-exist` | 404 | **not ErrorDetail**: Loco's fallback middleware HTML page (`text/html`), enabled by default |
| wrong method (`GET /auth/login`, `POST /me`) | 405 | **not ErrorDetail**: empty body (axum router) |
| `timeout_request` (Loco `TimeOut` layer, 200 ms vs a 2 s handler) | 408 | **not ErrorDetail**: empty body |
| handler panic with `catch_panic` | 500 | `{"error":"internal_server_error","description":"Internal Server Error"}` |
| JWT problems (missing/garbage/expired/forged/revoked) | 401 | Loco `{"error":"unauthorized","description":"You do not have permission to access this resource"}` |
| lock timeout (real `55P03`) | 503 | `{"error":"service_unavailable",...}` + `Retry-After: 1` |

Additional observations: (a) the Axum `Json` extractor reports data errors as 422 and a wrong content type as 415; `ValidJson` folds both into 400 `invalid_request` as in 8.1. (b) Over real HTTP an over-limit body makes the server answer 413 and close the socket while the client is still uploading; on Windows loopback the client occasionally sees a connection reset instead of the response (1 flaky run in 4 full runs). The tests send over-limit bodies through axum-test's mock transport (`support::mock_server`) to avoid it. (c) The test config has no `limit_payload`; Loco applies a 2 MB default (`middleware/limit_payload.rs`), development.yaml sets 1 MB.
Conclusion: Every JSON, query and validation rejection reaches the client in the `ErrorDetail` shape. The paths that still bypass it are 404 (HTML fallback), 405 (empty), 408 (empty) and transport-level resets for oversized uploads. 12.2 already says clients branch on status for 408; the same applies to 404-on-unknown-route and 405.
Design-doc impact: 8.1/12.2: state that unknown routes (HTML fallback page, configurable via `fallback`) and wrong methods (405, empty body) are not in `ErrorDetail` shape; 18.3 V12 -> Resolved with discrepancy.

## V13 — `Queue::enqueue_unique` via `ctx.queue_provider` (ws-D, completes the ws-B/ws-C notes)
Status: Resolved
Evidence: test `queue::unique::v13_enqueue_auth_email_writes_class_priority_and_unique_key`:
- Two identical `enqueue_auth_email` calls -> one row: `name = AuthEmailWorker` (`AuthEmailWorker::class_name()`), `priority = 100`, `status = queued`, `unique_key = auth:verification:<id>:1`, `task_data = {"user_id":<id>,"kind":"verification","generation":1}`. Calling `Queue::enqueue_unique` directly with the same key returns `Some(<same row id>)`; generation 2 creates a second row with key `...:2`, priority 100.
- `AuthEmailWorker::perform_later_unique(ctx, args, key)` (Loco's own helper) stores `priority = 0`: `bgworker/mod.rs:964` passes `None` for the priority. This is why `enqueue_auth_email` calls `Queue::enqueue_unique` itself.
- After `start_worker`, the registered worker consumes all three jobs (`completed`).
Conclusion: As designed.
Design-doc impact: 18.3 V13 -> Resolved; 10.4.6 note that `perform_later_unique` cannot set a priority in 1.3.1.

## V16 — `requeue_unless_twin` with generation keys, retry and reaper (ws-D)
Status: Resolved
Evidence (source: `pg.rs:392` `QUEUED_TWIN`, `pg.rs:401` `requeue_unless_twin`, `pg.rs:835` `requeue`; unique index `pg_loco_queue_unique_queued ON (name, unique_key) WHERE status='queued' AND unique_key IS NOT NULL`, `pg.rs:388`):
- `queue::unique::tc_auth_stale_02b_two_reset_requests_become_two_jobs_and_only_the_newer_sends`: two reset requests 61 s apart (before the worker ran) -> two queued rows with keys `auth:password_reset:<id>:1` and `:2`; both `completed`; one mail (generation 2).
- `queue::reaper::tc_auth_stale_04_reaped_job_finishes_as_stale` (TC-AUTH-STALE-04): stuck `processing` row (`updated_at` 2 min old), password changed meanwhile -> reaper requeues it (same row id), the worker ends it `completed`, no token, no mail, `attempts = 0`.
- `queue::unique::v16_retry_cancels_a_job_whose_twin_is_queued_but_not_other_generations`: a job whose retry finds a queued twin with the same key becomes `cancelled` (`attempts = 1`); the twin is not cancelled; a job with another generation key (`...:2`) is untouched (`completed`).
- `queue::reaper::v16_reaper_cancels_a_stuck_job_when_its_twin_is_queued`: reaper -> stuck job `cancelled`, twin stays `queued`.
- `queue::reaper::v16_reaper_does_not_cancel_a_stuck_job_because_of_another_generation`: stuck generation-1 job with a queued generation-2 job of the same user and kind -> the stuck job is requeued and completes (no `cancelled` row).
Conclusion: Cancellation happens only for identical keys, i.e. identical generation; different generations never cancel each other. The generation in the key is what makes this safe.
Design-doc impact: 18.3 V16 -> Resolved; 10.4.6 text is correct as written.

## Error mapping, 503 and validation details (ws-D)
Status: Resolved
Evidence:
- `src/errors.rs` `From<DbErr>`: SQLSTATE `55P03`, `40001`, `40P01` and connection problems (`ConnectionAcquire`, `Conn`, sqlx `Io`/`Tls`/`PoolTimedOut`/`PoolClosed`/`WorkerCrashed`) -> `ServiceUnavailable`; `CONSTRAINT_ERRORS` consulted for constraint violations (empty in Phase 1); `DbErr::Custom(<json>)` written by model hooks (`before_save` validation) is unpacked into `validation_failed`; everything else -> `Internal`. For database-reported errors only the SQLSTATE and constraint name are kept in the internal detail, because the driver text contains row values (unique violation text includes the email). Unit tests per branch (`errors::tests::*`) and real PostgreSQL errors in `tests/services/db_errors.rs` (`23505`, `23514`, `55P03`).
- `ModelError::Validation` is converted to the `{field: [{code, message}]}` shape and drops validator `params` (the starter converted to `{field: <raw ModelValidationErrors>}` with `params.value`).
- `Retry-After: 1` on every 503: `Hooks::after_routes` adds `axum::middleware::map_response(errors::retry_after_on_503)`. Test `requests::errors::lock_timeout_is_503_service_unavailable_with_retry_after`: another transaction holds `FOR UPDATE` on the user row, `POST /api/v1/auth/forgot-password` waits the 3 s `lock_timeout` -> 503, body `service_unavailable`, header `Retry-After: 1`; after the lock is released the same call is 202 without the header.
Design-doc impact: 5.7: note the `DbErr::Custom` unpacking and the redaction of database error text in logs.

## Other findings during testing (ws-D)
- `TestServer` over Loco's router uses a real HTTP transport (`into_make_service_with_connect_info`); its futures are not `Send`, so concurrency tests use `tokio::task::LocalSet` + `spawn_local`. DB work is still concurrent (own pooled connection per request, Argon2 on the blocking pool).
- A global `tracing` subscriber with a reloadable filter (`tests/support/log_capture.rs`) captures TRACE logs of all targets for `security::payload`. Neither lettre nor sqlx logged any token, link, address or password.
- `Error::into_response` logs every error at `error` level, including 4xx (known, see plan section 5); not worked around.
- Mailer swap (`into_builder().mailer(..)`) works for the stale tests (V10 reuse): `workers::auth_email::with_smtp`.

## ws-D test inventory and results
Command: `cargo fmt --all -- --check` (exit 0); `cargo clippy --workspace --all-targets -- -D warnings` (exit 0); `cargo test --workspace` three consecutive times, Compose Postgres 17 + Mailpit up: each run `30 passed` (lib) + `99 passed` (integration binary `mod`), 0 failed, about 86 s for the integration binary. One earlier run failed (over-limit upload reset on Windows, fixed by `mock_server`; see V12 observation (b)).
New in ws-D (43 tests): `requests::errors` 7, `requests::jwt` 9, `workers::stale` 9, `queue::retry` 2, `queue::unique` 3, `queue::reaper` 3, `services::concurrency` 7, `services::db_errors` 2, `security::payload` 1, plus 6 new unit tests in `errors::tests`.
Test-case coverage: TC-AUTHMAIL-01 (`queue::retry`), TC-AUTHMAIL-02 + variant (`workers::stale`), TC-AUTH-STALE-01, 02 (a) both orders, 03, 05 (a), 05 (b) (`workers::stale`), TC-AUTH-STALE-02 (b) (`queue::unique`), TC-AUTH-STALE-04 (`queue::reaper`), TC-QUEUE-RETRY-01 (`queue::retry`).
