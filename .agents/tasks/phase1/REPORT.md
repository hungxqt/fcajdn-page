# Phase 1 report: Project Foundation

Date of verification: 2026-11-13. Repo: `C:\cmd-folder\fcaj-sharing\web-source`. Design source: `docs/SYSTEM_DESIGN.md` v1.2 (updated with the Phase 1 results, section 0.4, 6.1, 8.1, 10.6, 16, 18.3).

Every result below comes from a command run on the integrated project at the HEAD of the `phase1 ws-*` commits (Docker Compose stack up: `postgres:17` = PostgreSQL 17.12 on host port 55432, `axllent/mailpit:v1.33.1` on 1025/8025). Toolchain: Rust 1.95.0, host `x86_64-pc-windows-msvc`, `loco-rs = "=1.3.1"`.

## 1. Implemented modules and files

| Area | Files |
|---|---|
| Project and tooling | `Cargo.toml` (loco-rs `=1.3.1`, tera 2, argon2, sha2, rand 0.9; dev: tokio, mailparse, reqwest), `rust-toolchain.toml`, `.cargo/config.toml` (rust-lld), `.cargo/audit.toml`, `deny.toml`, `.rustfmt.toml`, `.gitignore`, `.env.example` (placeholders only), `README.md`, `docker-compose.yml`, `.github/workflows/ci.yaml` |
| Config | `config/development.yaml`, `config/test.yaml`, `config/test_queue.yaml` (real `BackgroundQueue`, `max_retries 3`, backoff 1 s), `config/production.yaml` (all secrets via `get_env`, no defaults) |
| App wiring | `src/app.rs` (hooks, worker registration with `register_with_retry_policy`, `retry_after_on_503` layer), `src/lib.rs`, `src/settings.rs` (`AppSettings`), `src/bin/*` |
| Errors and authz | `src/errors.rs` (`AppError`, `ErrorDetail` mapping, `From<DbErr>` classification), `src/authz/mod.rs` (`Role`, `Actor`) |
| Extractors | `src/extractors/valid_json.rs` (`ValidJson`, `ValidQuery`), `src/extractors/current_user.rs` (`CurrentUser`, `OptionalUser`, `RequireAdmin`) |
| Controllers, DTOs, views | `src/controllers/{auth,me}.rs`, `src/dtos/*`, `src/views/*` |
| Services | `src/services/identity.rs` (register, login, verify, reset, change password, suspend, logout-all), `src/services/tokens.rs` (OsRng 32 bytes, base64url, SHA-256), `src/services/auth_email.rs` (`issue_token`, `enqueue_auth_email`) |
| Models | `src/models/users.rs`, `src/models/_entities/*` (regenerated with sea-orm-cli 2.0.4) |
| Worker and mail | `src/workers/auth_email.rs` (`AuthEmailWorker`), `src/mailers/auth.rs` plus `welcome/` and `forgot/` templates (`subject.t`, `text.t`, `html.t`) |
| Tasks | `src/tasks/create_admin.rs` |
| Migrations | `migration/src/m20220101_000001_users.rs` (starter), `migration/src/m20261201_000001_extend_users.rs` |
| Tests | `tests/{models,requests,services,workers,queue,security,tasks}/*`, harness in `tests/support/{fake_smtp,log_capture,queue_harness,testkit}.rs` |
| Notes | `.agents/tasks/phase1/{PLAN,environment,verification-notes,REPORT}.md` |

Removed from the starter: magic-link routes and templates, the `/api/auth/*` routes, the `user:create`/`user:delete` tasks, the downloader worker.

## 2. Migrations

| Migration | Content |
|---|---|
| `m20220101_000001_users` | Starter `users` table (15 columns) |
| `m20261201_000001_extend_users` | 13 new columns: `role`, `status`, `status_reason`, `status_changed_at`, `status_changed_by`, `token_version`, `failed_login_attempts`, `locked_until`, `last_login_at`, `email_verification_generation`, `email_verification_requested_at`, `password_reset_generation`, `reset_requested_at`; `uq_users_pid`; CHECK `ck_users_role`, `ck_users_status`, `ck_users_status_reason`, `ck_users_counters`, `ck_users_email_lowercase`; FK `fk_users_status_changed_by` (ON DELETE SET NULL); index `ix_users_role_status` |

The queue table `pg_loco_queue` is created by Loco at boot (no migration).

Executed: `cargo loco db status` (both migrations Applied), `cargo loco db migrate` ("No pending migrations"), `\d users` in `psql` shows all 28 columns, constraints and index above, `seaql_migrations` holds the 2 versions. ws-B ran `db migrate` / `db down` / `db migrate` on the dev database (down restores the 15 starter columns).

## 3. Available API endpoints

Output of `cargo loco routes`:

| # | Method and path | Notes |
|---|---|---|
| 1 | `POST /api/v1/auth/register` | 202, identical answer for new and existing email |
| 2 | `POST /api/v1/auth/verify-email` | 200 / 400 `invalid_token` |
| 3 | `POST /api/v1/auth/resend-verification` | 202, 60 s request spacing |
| 4 | `POST /api/v1/auth/login` | 200 + Bearer JWT (24 h, claim `tv`); 401 `invalid_credentials`, 403 `email_not_verified` / `account_suspended` |
| 5 | `POST /api/v1/auth/forgot-password` | 202 |
| 6 | `POST /api/v1/auth/reset-password` | 200 / 400 |
| 7 | `POST /api/v1/auth/logout-all` | 204 |
| 8 | `GET /api/v1/me` | |
| 9 | `PATCH /api/v1/me` | |
| 10 | `POST /api/v1/me/password` | returns a new JWT, revokes the old ones |
| - | `GET /_ping`, `/_health`, `/_readiness` | Loco built-ins |

Task: `cargo loco task create_admin email:<address>`.

## 4. Local startup commands

```powershell
docker compose up -d --wait              # PostgreSQL 17 (host port 55432) + Mailpit (SMTP 1025, UI/API 8025)
cargo loco db migrate                    # also runs on boot in development
cargo loco start --server-and-worker     # API on http://localhost:5150
cargo loco doctor
cargo loco task create_admin email:admin@example.test
# checks
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace                   # needs the Compose stack; about 90 s for the integration binary
```

`README.md` has the details (ports, databases `event_platform_development`, `event_platform_test`, `event_platform_test_queue`, reset with `docker compose down -v`).

## 5. Tests executed and results

All commands run in the repo root with the Compose stack up.

| Command | Result |
|---|---|
| `cargo fmt --all -- --check` | exit 0 |
| `cargo clippy --workspace --all-targets -- -D warnings` | exit 0, no warnings |
| `cargo test --workspace` | lib: **30 passed, 0 failed**; `tests/mod.rs` (integration): **99 passed, 0 failed**, 85.69 s. No test ignored, none filtered. Log: `target/verify-test.log` |
| `cargo loco db status` / `db migrate` | both migrations Applied; no pending |
| `cargo loco doctor` (development) | exit 0: SeaORM CLI, DB connection, postgres queue, dependencies all OK |
| `cargo audit` (gnu toolchain) | exit 0, 1 allowed warning (`unsafe-libyaml` RUSTSEC-2024-0449, transitive via loco-gen); RUSTSEC-2026-0459 ignored because `libsqlite3-sys` is lock-file only (`cargo tree -i` prints nothing) |
| `cargo deny check` | advisories ok, bans ok, licenses ok, sources ok |
| Live server run (`cargo loco start --server-and-worker`, development) | see below |

Live server run (this verification step, data deleted afterwards):

- Boot log: `environment: development`, `listening on http://localhost:5150`, `worker is online`, `Registering background worker worker="AuthEmailWorker"`.
- `GET /_ping`, `/_health`, `/_readiness`: 200 `{"ok":true}`.
- `POST register` 202; `POST login` before verification 403 `email_not_verified`.
- Mailpit HTTP API (`/api/v1/search?query=to:<email>`): subject "Xác minh địa chỉ email của bạn", a 43-character token extracted from the link.
- `POST verify-email` 200; reuse of the same token 400 `invalid_token`; `POST login` 200 with `expires_in=86400`; `GET /me` 200; `PATCH /me` 200; `GET /me` without a token 401 `{"error":"unauthorized","description":...}`.
- `POST forgot-password` 202; Mailpit received "Đặt lại mật khẩu của bạn" with a 43-character token; `POST reset-password` 200; the pre-reset JWT then gets 401; reusing the reset token 400; login with the new password 200; `POST logout-all` 204; that JWT then gets 401.
- `select ... from pg_loco_queue`: 2 rows, `AuthEmailWorker`, priority 100, `unique_key` `auth:verification:3:1` and `auth:password_reset:3:1`, `completed`, `attempts 0`, `task_data` exactly `{"kind", "user_id", "generation"}`. Query for rows containing `token`, `@`, `http` or a 43-character token-like string: **0 rows**.
- Server log (36,339 bytes, debug level): does not contain the recipient address, `token=`, `verify-email?`, or either password. The worker logged `auth email job finished ... kind="verification" generation=1 outcome="sent"` and the same for `password_reset`.

Test coverage by design test case (integration binary, all passed in the 99):

| Test case | Tests |
|---|---|
| TC-AUTH-01 | `requests::auth::tc_auth_01_login_with_unverified_email_is_403` |
| TC-AUTH-02 | `requests::auth::tc_auth_02_five_failures_lock_the_account` |
| TC-AUTH-03 | `requests::auth::tc_auth_03_old_token_is_revoked_by_password_reset` |
| TC-AUTH-04 | `requests::auth::tc_auth_04_expired_verification_token_is_rejected` |
| TC-AUTH-05 | `requests::auth::tc_auth_05_register_response_is_identical_for_existing_email`, `tc_auth_05_forgot_and_resend_responses_are_identical` |
| TC-AUTHMAIL-01 | `queue::retry::tc_authmail_01_third_run_delivers_and_only_the_last_token_works` (real queue, SMTP script 451, 451, 250) |
| TC-AUTHMAIL-02 | `workers::stale::tc_authmail_02_resend_supersedes_the_first_verification_job`, `..._variant_verified_before_the_second_job_runs` |
| TC-AUTH-STALE-01 | `workers::stale::tc_auth_stale_01_password_change_invalidates_a_pending_reset_job` |
| TC-AUTH-STALE-02 | (a) `workers::stale::tc_auth_stale_02a_only_the_newer_job_issues_a_token_in_both_orders`; (b) `queue::unique::tc_auth_stale_02b_two_reset_requests_become_two_jobs_and_only_the_newer_sends` |
| TC-AUTH-STALE-03 | `workers::stale::tc_auth_stale_03_retry_after_a_delivered_but_timed_out_mail_does_not_reissue` |
| TC-AUTH-STALE-04 | `queue::reaper::tc_auth_stale_04_reaped_job_finishes_as_stale` |
| TC-AUTH-STALE-05 | `workers::stale::tc_auth_stale_05a_*`, `tc_auth_stale_05b_*` |
| TC-QUEUE-RETRY-01 | `queue::retry::tc_queue_retry_01_always_451_runs_four_times_then_fails` |
| JWT expiry and revocation | `requests::jwt::*` (9 tests: 24 h lifetime, expired 401, forged/alg none, deleted user, suspension, `RequireAdmin`), `requests::auth::logout_all_revokes_every_token`, `requests::me::change_password_returns_a_new_session_and_revokes_the_old_one` |
| Concurrency | `services::concurrency::*` (7 tests: 10 parallel registrations, 10 forgot-password, 10 resends, 10 wrong passwords, 5 parallel verifications, 5 parallel resets, login vs. reset deadlock check) |
| Mailpit | `workers::mailpit::verification_mail_lands_in_mailpit_and_its_token_matches_the_stored_hash` (Mailpit HTTP API) |
| Payload and log security | `security::payload::tokens_links_addresses_and_passwords_stay_out_of_the_queue_the_users_table_and_the_logs`, `workers::auth_email::tests::payload_is_exactly_user_id_kind_generation` |
| Errors and validation | `requests::errors::*` (V12 table, `ValidJson`/`ValidQuery`, 503 with `Retry-After`), `services::db_errors::*` (real `23505`, `23514`, `55P03`), 30 unit tests including `errors::tests::*` |

Failure history: ws-D saw one earlier failure (an over-limit upload reset on Windows loopback). It was fixed by sending over-limit bodies through the mock transport; 40 repeated runs of those tests had 0 failures, and ws-D's three consecutive full runs plus this verification run are green. No test was skipped or deselected.

## 6. Verification items resolved

Details are in `docs/SYSTEM_DESIGN.md` section 0.4 and `.agents/tasks/phase1/verification-notes.md`.

| Item | Result | Evidence |
|---|---|---|
| V1 queue retry | Resolved. 4 runs with `max_retries 3`; delay `backoff * 2^(n-1)`; final `failed` | `tc_queue_retry_01` snapshots (backoff 1 s): `attempts=1 queued run_at-in=0.99s`, `attempts=2 ... 1.90s`, `attempts=3 ... 3.88s`, `attempts=4 failed`; 4 SMTP connections, no fifth run. Source `sql.rs handle_failure`, `pg.rs record_attempt/retry_job`. Discrepancy: a `failed` row also holds an `error` key in `task_data` (fixed code string, no address or token) |
| V2 `loco new` | Resolved with discrepancy. `loco new --db postgres --bg queue-postgres --assets none --os windows` runs without prompts; `wizard::start` returns before the template question when all 3 flags are given, and those 3 selections are the "Rest API (with DB and user auth)" template | `loco 1.3.1` installed; generated manifest has `loco-rs = { version = "1.3" }`, pinned to `=1.3.1` (`cargo tree -i loco-rs --depth 0` -> `loco-rs v1.3.1`) |
| V3 `updated_at` | Resolved. Neither Loco nor SeaORM maintains it; no trigger | `timestamps_tz` uses `DEFAULT CURRENT_TIMESTAMP` only; test `models::users::v3_updated_at_is_maintained_by_before_save_only` (ActiveModel update advances it, raw `UPDATE` does not). App sets it in `before_save` and in its raw SQL |
| V12 JSON rejections | Resolved with discrepancy | `requests::errors::v12_rejection_paths_table`. All JSON/query/validation errors come out as `ErrorDetail`. Outside it: 404 for unknown routes (HTML fallback), 405 (empty body), 408 (empty body); 401 JWT errors use Loco's body (still `error` + `description`). Axum's own 422/415 are folded into 400 `invalid_request` by `ValidJson` |
| V13 `Queue::enqueue_unique` | Resolved | `queue::unique::v13_enqueue_auth_email_writes_class_priority_and_unique_key`; live queue rows above: `AuthEmailWorker`, priority 100, key `auth:<kind>:<id>:<gen>`. `perform_later_unique` stores priority 0 (`bgworker/mod.rs:964` passes `None`), which is why the helper calls the queue directly |
| V16 `requeue_unless_twin` | Resolved | `queue::unique::v16_retry_cancels_a_job_whose_twin_is_queued_but_not_other_generations`, `queue::reaper::v16_reaper_cancels_a_stuck_job_when_its_twin_is_queued`, `v16_reaper_does_not_cancel_a_stuck_job_because_of_another_generation`, `tc_auth_stale_04`. Only identical `unique_key` cancels; the reaper does not count an attempt |
| Resolved early (not required) | V5 (`html.t` not autoescaped; explicit `escape_html`), V6 (lettre `is_transient`/`is_permanent`; Loco logs the SMTP error text itself), V9 (CORS + secure headers on `/api/v1/auth/login`), V10 (`into_builder().mailer(..)`), V8 partly (`get_env` in a YAML list; the scheduler syntax stays for Phase 5) | `verification-notes.md` |
| Other discrepancy | `loco_rs::mailer::template` is `pub(crate)`, so design 5.8/10.6 `Template::new_with_shared` is unusable | The app renders with `tera` 2.x and sends with `deliver_now`; no `Mailer::mail*` call in `src/` |

## 7. Remaining blockers and uncertainties

- **CI not executed remotely.** `.github/workflows/ci.yaml` (fmt, clippy, test with Postgres and Mailpit services, audit/deny) exists, but the repo has no remote, so it has never run. The commands it runs were run locally (section 5). "CI green" in the Phase 1 deliverables is therefore unconfirmed.
- **Production config only partly exercised in this step.** `config/production.yaml` was verified by ws-A (boot with dummy variables, CORS preflight, doctor naming the missing variable). It was not re-run here, and no real production database, TLS or SES was used. Production hosting, Multi-AZ and SES region/quota remain undecided (design 18.0).
- **Mail passes through Loco's logging.** `Mailer::deliver_now` logs failed sends at `error` level with the SMTP error text. A real SMTP server may echo the recipient address in that text. The app cannot suppress it; the app's own log lines do not contain addresses, links or tokens.
- **`Error::into_response` in Loco logs every error, including 4xx, at `error` level** (not changed).
- **Windows loopback flake for over-limit uploads** (server answers 413 and closes while the client is still uploading). Tests use the mock transport; real clients may see a connection reset instead of 413.
- **`subscribe_event_announcements`** is accepted and validated but not stored, since `notification_preferences` is a Phase 5 table (marked in `register_in_tx`).
- **Password (12-128) and name (2-100) bounds** are constants in `src/models/users.rs`, not `AppSettings` (design 13.4 lists settings).
- **Starter columns kept.** `magic_link_token` and `magic_link_expiration` remain in the `users` table (migration of the starter is untouched); no route uses them.
- **Development/test fixtures hold fake secrets.** `config/test.yaml` and `config/test_queue.yaml` have a base64 JWT secret that decodes to a "test-only, do not use in production" string; `src/fixtures/users.yaml` has fake `api_key` values. No production secret exists in the repo; `.env` is git-ignored; `config/production.yaml` has no defaults for secrets.
- **Docker Desktop on this host cannot bind-mount the repo path**, so the database init SQL is an inline Compose `configs:` entry.
- **Tool installs on Windows:** `cargo-audit`, `cargo-deny` and the default `sea-orm-cli` do not link with MSVC `link.exe` here (MSYS2 `gcc` on PATH); they were installed with the gnu toolchain.
- Git identity: the verification commit was made without any `git config` change (result in the commit message).

## 8. Phase 2 readiness

Ready, with the two caveats in section 7 (remote CI never run; production environment untested here).

- The extension points Phase 2 needs exist: `authz::{Role, Actor}`, `CurrentUser`/`OptionalUser`/`RequireAdmin` (the `Actor` is built from the stored role and status on every request), `AppError` with the `ErrorDetail` mapping and a `CONSTRAINT_ERRORS` table (empty in Phase 1, for constraint-name mapping), `ValidJson`/`ValidQuery`, `services/` layering with `*_in_tx` plus after-commit enqueue, `suspend` in `identity` (bumps `token_version` and `password_reset_generation`), the `status_*` columns and `ix_users_role_status`.
- Phase 2 adds migrations after `m20261201_000001_extend_users` and uses the lock order in design 5.6 (`speaker_applications` before `events` before `users`).
- The user table already supports `role = speaker`; there is no endpoint that can set it yet.
- No event publication feature exists in the code.

## Acceptance criteria (design section 16, Phase 1) with evidence

| Criterion | Status | Evidence |
|---|---|---|
| TC-AUTH-01..05 pass | Met | Section 5 table; part of the 99 passing integration tests |
| TC-AUTHMAIL-01..02 pass | Met | `queue::retry::tc_authmail_01_*`, `workers::stale::tc_authmail_02_*` |
| TC-AUTH-STALE-01..05 pass | Met | `workers::stale`, `queue::unique`, `queue::reaper` tests listed above |
| TC-QUEUE-RETRY-01 passes | Met | `queue::retry::tc_queue_retry_01_*` on the real PostgreSQL `BackgroundQueue` |
| `pg_loco_queue.task_data` of auth email jobs has no token | Met | Test `security::payload::*` and the live query (0 matching rows; keys exactly `kind`, `user_id`, `generation`) |
| `cargo loco doctor` clean in development | Met | exit 0, all four checks OK (after the first boot created `pg_loco_queue`) |
| `401`/`403` in the `ErrorDetail` shape | Met | Live: 403 `{"error":"email_not_verified","description":...}`, 401 `{"error":"unauthorized","description":...}`; `requests::jwt::*` and `requests::errors::*` |
| No secret in the repo | Met with note | `.env.example` has placeholders; `.env` ignored; production config has no secret defaults; test-only fake secrets noted in section 7 |
| Deliverables: repo, 3 environment configs, users migration, auth + me API | Met | Sections 1-3 |
| Deliverable: CI green | Not confirmed | Workflow file present, never run remotely (section 7) |
