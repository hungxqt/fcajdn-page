# RFC 8058 One-Click Unsubscribe, PostgreSQL-Coordinated SMTP Rate Limiter & Playwright Browser E2E CI Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.
>
> **Execution boundary:** This document is a plan only. Do not implement code, run migrations, install dependencies, commit, or deploy until the user reviews this plan and explicitly authorizes execution. Resolve available equivalents of the template's skill names when implementation is requested. Do not modify `docs/SYSTEM_DESIGN.md`, `install.ps1`, or other plan files during planning.

**Goal:** Close three pre-scale operational, deliverability, and QA gaps (**Wave 3 — Finding 22**):
1. **RFC 8058 One-Click `List-Unsubscribe` (`Q15`, `F8`, `API-112`):** Emit `List-Unsubscribe` and `List-Unsubscribe-Post: List-Unsubscribe=One-Click` headers on marketing `event_published` emails and expose unauthenticated `POST /api/v1/notification-preferences/unsubscribe-one-click` (`API-112`) with zero query-string token leakage across Nginx and Rust logs, meeting Gmail/Yahoo bulk-sender inbox requirements (`docs/security-review.md:288`).
2. **PostgreSQL-Coordinated Multi-Replica SMTP Rate Limiter (`ADR-009` / `Q16`) & `scheduler` Split:** Replace the process-local `Mutex` token bucket in `src/services/rate_limiter.rs` with a single-row atomic PostgreSQL token bucket (`smtp_rate_limits (id = 1)`), gate **both** `SendEmailNotificationWorker` and `AuthEmailWorker` through it without adding Redis, and decouple `scheduler` (`replicas: 1`) from horizontally scalable `worker` (`replicas: N`) in `deploy/docker-compose.prod.yml` and `deploy/release.sh`.
3. **Playwright Real-Browser E2E Suite & CI Gate (`V76`):** Add a deterministic Playwright Chromium suite (`frontend/e2e/`) and `.github/workflows/ci.yaml` job running against the compiled Rust binary + PostgreSQL 17 + Mailpit + MinIO, enforcing zero `securitypolicyviolation` events, zero horizontal overflow at `375x812`, and full end-to-end lifecycle verification (`register -> Mailpit verify -> login -> apply & waitlist -> Admin review -> QR ticket check-in -> RFC 8058 one-click unsubscribe`).

**Architecture:**
- **Mailer transport bridge (`F8`):** `loco_rs::mailer::EmailHeaders` in `loco-rs = "=1.3.1"` only exposes `{ references, in_reply_to, message_id }`, whereas `loco_rs::mailer::EmailSender` exposes `pub transport: EmailTransport` (`EmailTransport::Smtp(lettre::AsyncSmtpTransport<lettre::Tokio1Executor>)` and `EmailTransport::Test(lettre::transport::stub::StubTransport)`). By referencing the exact `lettre = "0.11.23"` crate already compiled in `Cargo.lock` and dispatching `OutboundEmail` directly through `ctx.mailer`'s `EmailTransport`, `event_published` emails emit RFC 8058 headers over pooled SMTP **and** remain inspectable in `StubTransport` (`ctx.mailer.unwrap().deliveries()`) and `FakeSmtp` tests with zero new transitive crates.
- **Database-coordinated token bucket (`ADR-009`):** A singleton row `smtp_rate_limits (id = 1)` computes token refill (`clock_timestamp()`), burst capping (`smtp_burst`), refusal (`wait > max_wait` touches zero rows and consumes nothing), and negative-balance slot reservation (`0 < wait <= max_wait` spaces concurrent multi-replica callers evenly while holding the row lock for `< 0.2ms`, never across `tokio::time::sleep` or SMTP) in a single self-healing `INSERT ... ON CONFLICT (id) DO UPDATE ... WHERE ... RETURNING` statement.
- **Same-origin E2E harness (`ADR-024`, `V76`):** `config/development.yaml` gains the exact production `Content-Security-Policy` / security header overrides plus opt-in `SERVE_STATIC_SPA=true` static SPA serving so CI runs headless Chromium against the single compiled `event_platform-cli` binary on `http://127.0.0.1:5150` without fighting `enforce_production`'s `https://` origin refusal.

**Tech Stack:** Rust 1.95.0, Loco 1.3.1, Axum 0.8, SeaORM 2.0, `lettre` 0.11.23 (already in `Cargo.lock`), PostgreSQL 17, Mailpit `v1.33.1`, Chainguard MinIO, React 19, TypeScript 5.9, Vite 8.3, Vitest 5.1, `@playwright/test` (Chromium, devDependency only).

**Spec:** Wave 3 Finding 22 (`API-112`), `docs/SYSTEM_DESIGN.md` (`F8` line 120, `ADR-009` line 11132, `Q15`–`Q16` lines 11529–11530, `V76` line 11810), `docs/security-review.md:288`, `AGENTS.md`, and `.claude/skills/loco/{SKILL,doctrine,api-index}.md`. All new contracts in this document are **Proposed / Pending review**.

---

## Global constraints

- Follow `AGENTS.md`, `.claude/skills/loco/SKILL.md`, and `.claude/skills/loco/doctrine.md`.
- **“Generate, then edit.”** Generate the `smtp_rate_limits` migration via `cargo loco generate migration add_smtp_rate_limits` and regenerate SeaORM entities via `cargo loco db entities` (never hand-edit `src/models/_entities/`).
- **“Use the batteries.”** Zero new Rust crates enter `Cargo.lock` (`lettre 0.11.23` with `["builder", "hostname", "smtp-transport", "tokio1-rustls-tls"]` is already compiled by `loco-rs 1.3.1`; no Redis crate or external rate-limiter crate). On the frontend, add only `@playwright/test` under `devDependencies` (`frontend/package.json` runtime `dependencies` stay untouched).
- **“Fat model, slim controller.”** Keep the atomic token-bucket SQL on `src/models/smtp_rate_limits.rs`, thin async coordination in `src/services/rate_limiter.rs`, HMAC token verification and preference mutation in `src/services/{unsubscribe_tokens,notification_preferences}.rs`, and thin HTTP parsing/rendering in `src/controllers/notification_preferences.rs`.
- **Hard security, deliverability & operational invariants (CRITICAL):**
  1. **Marketing-only RFC 8058 headers:** Attach `List-Unsubscribe` and `List-Unsubscribe-Post: List-Unsubscribe=One-Click` **only** on opt-in marketing `event_published` notifications (and future marketing preference types in `NotificationType`)—**never** on the 10 transactional event/participation emails or the 3 `AuthMailer` emails. Keep the existing human-facing `${FRONTEND_URL}/unsubscribe?token=...` link in `event_published/{text,html}.t` alongside the headers.
  2. **Scanner-proof POST & zero token leakage on `API-112`:**
     - `GET` / `HEAD` on `/api/v1/notification-preferences/unsubscribe-one-click` MUST return `405 Method Not Allowed` with zero state mutation so email security link scanners cannot accidentally unsubscribe recipients (RFC 8058 §3.2).
     - `POST` MUST carry `List-Unsubscribe=One-Click` in `application/x-www-form-urlencoded` or `multipart/form-data` (bounded to `8 KiB`); missing/mismatched key-value pairs or unsupported content types fail with `400 invalid_request` before touching the DB.
     - Neither Nginx (`deploy/nginx/nginx.conf.template:7-18`, `$uri` path-only `log_format safe` + `limit_req_log_level info` below `error_log warn`), `SafeRequestLog` (`src/request_log.rs:48`, `req.uri().path()`), DTOs (no `Debug` derive on `OneClickUnsubscribeQuery`), nor error responses (`400 invalid_token` / `400 invalid_request`) may ever log or echo `?token=<opaque>`.
  3. **Zero lock held across sleep or SMTP & fail-closed DB rate limiting:**
     - `smtp_rate_limits::Model::try_acquire_permit` executes as a single autocommit SQL statement; `tokio::time::sleep(wait)` runs in Rust **after** the statement commits and releases the `id = 1` row lock.
     - In `AuthEmailWorker`, run a read-only eligibility precheck first (so stale/superseded jobs consume `0` permits) and acquire the `RateLimiter` permit **before** `auth_email::issue_token` so a throttled run never prematurely stamps `*_sent_at` or invalidates an existing link, keeping both Loco retries and `auth_email_sweep` (`*_sent_at IS NULL`) intact.
     - `REVOKE DELETE ON smtp_rate_limits FROM app_runtime;` in `deploy/postgres/harden.sql`; `App::truncate` resets row `id = 1` via `INSERT ... ON CONFLICT (id) DO UPDATE` (`INSERT`/`UPDATE` only).
  4. **Exact Loco 1.3.1 CLI flags for `worker` vs `scheduler`:**
     - Verified in `loco-rs-1.3.1/src/cli.rs:73-95, 128-143`: `worker` runs `["start", "--worker", "--no-banner"]` (scalable `replicas: ${WORKER_REPLICAS:-1}`), while `scheduler` runs `["scheduler"]` (**without** `--no-banner`, which `Commands::Scheduler` does not accept!), pinned to `replicas: 1`.
- Future verification commands before completion:
  - `cargo fmt --all -- --check`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo test --workspace`
  - `cargo deny check`
  - `npm.cmd --prefix frontend run lint`
  - `npm.cmd --prefix frontend test`
  - `npm.cmd --prefix frontend run build`
  - `npm.cmd --prefix frontend run test:e2e`

---

## 1. Verified baseline and scope

Inspected on 2026-11-18. Recheck before implementation.

| Existing file / component | Verified current behavior | Gap addressed by Finding 22 |
|---|---|---|
| `.claude/skills/loco/api-index.md` (lines 592–610, 1148–1187), `Cargo.lock` (line 2331) & `loco-rs-1.3.1/src/mailer/email_sender.rs` (lines 18–30, 142–152, 222–233) | `EmailHeaders` only supports `references`, `in_reply_to`, and `message_id` (`F8`). However, `EmailSender` has `pub transport: EmailTransport` with `pub` variants `Smtp(lettre::AsyncSmtpTransport<Tokio1Executor>)` and `Test(lettre::transport::stub::StubTransport)`, backed by `lettre 0.11.23`. | Build `lettre::Message` with `List-Unsubscribe` + `List-Unsubscribe-Post` raw headers when `ExtraMailHeaders` are present and send directly through `ctx.mailer`'s `EmailTransport` (`Smtp` and `Test` both work seamlessly). |
| `src/mailers/event_notifications.rs` (lines 262–306, 619–648) | `build_event_published` embeds `${FRONTEND_URL}/unsubscribe?token=${token}` in `text.t` / `html.t` and sets only `Message-ID`. | Add `build_event_published_outbound` attaching RFC 8058 headers while keeping `build_event_published -> Result<Email, AppError>` intact for existing callers/tests. |
| `src/controllers/notification_preferences.rs` (lines 59–74) & `src/services/{notification_preferences,unsubscribe_tokens}.rs` | Exposes `API-13` (`POST /api/v1/notification-preferences/unsubscribe` expecting JSON `{"token": "..."}`). `unsubscribe_tokens::verify` already checks `MAX_TOKEN_LEN = 512` and constant-time HMAC-SHA256. | Add `API-112` (`POST /api/v1/notification-preferences/unsubscribe-one-click?token=...`) accepting `List-Unsubscribe=One-Click` form/multipart POSTs and reusing `notification_preferences::unsubscribe`. |
| `deploy/nginx/nginx.conf.template` (lines 7–18, 120–125) & `src/request_log.rs` (lines 40–54) | Nginx `log_format safe` logs `$uri` (path without query string) and sets `limit_req_log_level info` below `error_log warn`; `SafeRequestLog` logs `req.uri().path()` only. | Query-string `?token=` is already excluded from Nginx and Rust access logs; enforce `Cache-Control: no-store`, no `Debug` on query DTO, and `TRACE`-level log-capture regression test. |
| `src/services/rate_limiter.rs` (lines 1–80), `src/workers/send_email_notification.rs` (lines 189–206) & `src/workers/auth_email.rs` (lines 78–146) | `RateLimiter` uses an in-process `tokio::sync::Mutex<State>` (`burst = 1.0`) and only gates `SendEmailNotificationWorker`; `AuthEmailWorker` bypasses `RateLimiter` completely. | Coordinate permits across all worker replicas and **both** email workers via `smtp_rate_limits (id = 1)` in PostgreSQL with configurable `max_sends_per_second` + `smtp_burst`. |
| `deploy/docker-compose.prod.yml` (lines 291–309), `deploy/release.sh` (lines 186–194, 262–264) & `tests/queue/db_roles.rs` (lines 150–230) | `worker` runs `["start", "--worker", "--scheduler", "--no-banner"]` pinned to `replicas: 1` because cron jobs would duplicate if scaled. | Split `worker` (`["start", "--worker", "--no-banner"]`, `replicas: ${WORKER_REPLICAS:-1}`) and `scheduler` (`["scheduler"]`, `replicas: 1`); update `release.sh` and `db_roles.rs`. |
| `frontend/package.json`, `frontend/vite.config.ts`, `config/development.yaml` & `.github/workflows/ci.yaml` | `tests_e2e/` uses `axum-test` and `frontend` uses Vitest `jsdom`; zero real-browser Playwright tests or CI gate exist (`V76` remains `Partially Verified`). | Add `@playwright/test` (`frontend/e2e/`), production-parity CSP + opt-in static SPA serving in `config/development.yaml`, and an `e2e-browser` CI job in `.github/workflows/ci.yaml`. |

### Proposed product & operational defaults (for user review)

1. **API numbering (`API-112`):** Allocates **`API-112`** (`POST /api/v1/notification-preferences/unsubscribe-one-click`) per the Wave 3 API registry (`API-98..101` Finding 14, `API-102..111` Findings 15–21). Existing SPA `/unsubscribe?token=...` continues calling JSON `API-13` unchanged.
2. **Default `smtp_burst: 1` (`1..=100` configurable):** Preserves existing even-spacing semantics (`rate_limiter.rs` V17: at most `max_sends_per_second + 1` sends in any 1-second window) out of the box, while letting operators raise `settings.notifications.smtp_burst` (e.g., `5` or `14`) to match their Amazon SES burst allowance without code changes.
3. **Cross-plan coordination with Wave 3 Finding 21 (`375px` `.app-header-inner` overflow):** As recorded in `docs/SYSTEM_DESIGN.md:11779`, `.app-header-inner` on `main` currently measures `406px > 375px` at `375x812` and is owned by Wave 3 Finding 21 (`AppShell.tsx` / `global.css`). Task 4 below sequences the full-document `scrollWidth <= innerWidth` assertion on `.app-header` right after Finding 21 (with a minimal fallback guard documented if Plan 22 is executed standalone first).

---

## 2. Backend domain, Mailer & SQL contracts

### 2.1. RFC 8058 `List-Unsubscribe` delivery via `lettre 0.11.23` & `ctx.mailer` (`Q15`, `F8`)

1. **`Cargo.toml` dependency entry (zero new crates in `Cargo.lock`):**
   ```toml
   # RFC 8058 List-Unsubscribe / List-Unsubscribe-Post headers (Q15, design F8):
   # `loco_rs::mailer::EmailHeaders` in 1.3.1 only exposes `references`, `in_reply_to`, and
   # `message_id`. Reuses the exact `lettre` 0.11.23 copy and features `loco-rs` already compiles.
   lettre = { version = "0.11.23", default-features = false, features = ["builder", "hostname", "smtp-transport", "tokio1-rustls-tls"] }
   ```
2. **`ExtraMailHeaders` & `OutboundEmail` (`src/mailers/event_notifications.rs`):**
   ```rust
   /// Additional RFC 5322 / RFC 8058 headers not supported by `loco_rs::mailer::EmailHeaders` (F8).
   #[derive(Debug, Clone, Default, PartialEq, Eq)]
   pub struct ExtraMailHeaders {
       pub list_unsubscribe: Option<String>,
       pub list_unsubscribe_post: Option<String>,
   }

   impl ExtraMailHeaders {
       #[must_use]
       pub const fn is_empty(&self) -> bool {
           self.list_unsubscribe.is_none() && self.list_unsubscribe_post.is_none()
       }
   }

   #[derive(Debug, Clone)]
   pub struct OutboundEmail {
       pub email: Email,
       pub extra_headers: ExtraMailHeaders,
   }
   ```
   - `EventNotificationMailer::build_event_published_outbound(settings, input) -> Result<OutboundEmail, AppError>` mints `token` once via `unsubscribe_tokens::issue(...)`, renders `email` (`text.t` / `html.t` keeping `${frontend}/unsubscribe?token=${token}`), and populates:
     - `list_unsubscribe`: `Some(format!("<{frontend}/api/v1/notification-preferences/unsubscribe-one-click?token={token}>"))`
     - `list_unsubscribe_post`: `Some("List-Unsubscribe=One-Click".to_string())`
   - `EventNotificationMailer::build_event_published(settings, input) -> Result<Email, AppError>` delegates to `Self::build_event_published_outbound(settings, input).map(|o| o.email)` so all existing unit and worker tests remain 100% source-compatible.
   - `EventNotificationMailer::deliver_outbound(ctx: &AppContext, outbound: &OutboundEmail) -> loco_rs::Result<()>`:
     - When `outbound.extra_headers.is_empty()` (all 10 transactional notification types): delegates directly to `Self::deliver_now(ctx, &outbound.email).await`.
     - When `extra_headers` are present (`event_published`): constructs `lettre::Message` identically to `loco_rs::mailer::EmailSender::mail` (`MultiPart::alternative_plain_html`, `from`, `to`, `cc`, `bcc`, `reply_to`, `References`, `In-Reply-To`, `Message-ID`, `Subject`), attaches `HeaderValue::new(HeaderName::new_from_ascii_str("List-Unsubscribe"), ...)` and `HeaderValue::new(HeaderName::new_from_ascii_str("List-Unsubscribe-Post"), ...)` (stripping any `\r`/`\n`), and dispatches via `&ctx.mailer`:
       - `EmailTransport::Smtp(xp) => xp.send(msg).await?` (preserves `loco_rs::Error::Smtp` classification in `classify_send` and reuses Loco's SMTP pool).
       - `EmailTransport::Test(xp) => xp.send(&msg)...` (records the full MIME message including RFC 8058 headers into `ctx.mailer.unwrap().deliveries()`).

### 2.2. Token privacy guarantees across Nginx & Rust (`SEC-06`, Design §11.13)

- **Nginx (`deploy/nginx/nginx.conf.template`):** Verified safe as-is—`log_format safe` (line 7) logs `$uri` (normalized path without `$args`), and `limit_req_log_level info` (line 18) suppresses `$request_uri` logging to `error_log` (`warn`). Add a regression assertion in `tests/requests/notification_preferences.rs` (or `tests/queue/db_roles.rs`) verifying `nginx.conf.template` never logs `$request_uri` or `$args` in `log_format`.
- **Rust middleware (`src/request_log.rs`):** Verified safe as-is—`SafeRequestLog` records `req.uri().path()` only.
- **Handler extraction (`src/controllers/notification_preferences.rs`):**
  - `struct OneClickUnsubscribeQuery { token: String }` deliberately omits `#[derive(Debug)]`.
  - Extract query via `axum::extract::Query::<OneClickUnsubscribeQuery>::try_from_uri(req.uri())` mapped on failure to `AppError::InvalidRequest("missing one-click unsubscribe token".into())` (never passing `QueryRejection` text to logs or responses).
  - Emit `Cache-Control: no-store` on both `API-13` and `API-112`.

### 2.3. PostgreSQL-coordinated SMTP `RateLimiter` (`ADR-009` / `Q16`)

1. **Migration (`migration/src/m20261118_000001_add_smtp_rate_limits.rs`):**
   ```sql
   SET LOCAL lock_timeout = '5s';

   CREATE TABLE smtp_rate_limits (
     id         smallint PRIMARY KEY,
     tokens     double precision NOT NULL,
     updated_at timestamptz NOT NULL DEFAULT now(),
     CONSTRAINT ck_smtp_rate_limits_singleton CHECK (id = 1),
     CONSTRAINT ck_smtp_rate_limits_tokens_finite
       CHECK (tokens NOT IN ('NaN'::double precision, 'Infinity'::double precision, '-Infinity'::double precision))
   );

   INSERT INTO smtp_rate_limits (id, tokens, updated_at)
   VALUES (1, 1.0, clock_timestamp())
   ON CONFLICT (id) DO NOTHING;
   ```
2. **Least-privilege DB hardening (`deploy/postgres/harden.sql` & `src/app.rs`):**
   - Append to `deploy/postgres/harden.sql`:
     ```sql
     -- Wave 3 (ADR-009): shared multi-replica SMTP token bucket singleton is updated in place, never deleted.
     REVOKE DELETE ON smtp_rate_limits FROM app_runtime;
     ```
   - In `App::truncate` (`src/app.rs`), call `crate::models::smtp_rate_limits::Model::reset_singleton(&ctx.db, 1.0).await?;` (`INSERT INTO smtp_rate_limits (id, tokens, updated_at) VALUES (1, $1, clock_timestamp()) ON CONFLICT (id) DO UPDATE SET tokens = EXCLUDED.tokens, updated_at = EXCLUDED.updated_at`), resetting test state between runs using only `INSERT`/`UPDATE`.
3. **Single-statement self-healing token bucket (`src/models/smtp_rate_limits.rs`):**
   - Given `rate = f64::from(max_sends_per_second.max(1))`, `burst = f64::from(smtp_burst.max(1))`, and `max_wait_secs = max_wait.as_secs_f64()`:
     ```sql
     INSERT INTO smtp_rate_limits (id, tokens, updated_at)
     VALUES (1, $2::double precision - 1.0, clock_timestamp())
     ON CONFLICT (id) DO UPDATE
        SET tokens = LEAST(
                $2::double precision,
                smtp_rate_limits.tokens
                  + GREATEST(0.0, EXTRACT(EPOCH FROM (clock_timestamp() - smtp_rate_limits.updated_at)))
                    * $1::double precision
            ) - 1.0,
            updated_at = clock_timestamp()
      WHERE (
                1.0 - LEAST(
                    $2::double precision,
                    smtp_rate_limits.tokens
                      + GREATEST(0.0, EXTRACT(EPOCH FROM (clock_timestamp() - smtp_rate_limits.updated_at)))
                        * $1::double precision
                )
            ) <= ($3::double precision * $1::double precision)
     RETURNING GREATEST(0.0, -tokens / $1::double precision) AS wait_secs
     ```
   - **Why this single statement is race-free and self-healing:**
     - Uses `clock_timestamp()` (not `now()`) so a worker waking from row-lock contention measures real elapsed wall-clock time rather than its pre-lock `transaction_timestamp()`, with `GREATEST(0.0, ...)` guarding NTP steps.
     - If row `id = 1` was truncated, `INSERT` creates `(1, burst - 1.0, clock_timestamp())` and returns `wait_secs = 0.0` in one round-trip (avoiding the PostgreSQL MVCC trap where a `WITH ins AS (INSERT ...)` CTE row is invisible to an outer `UPDATE` on the same table).
     - If `(1.0 - refilled) > max_wait_secs * rate`, the `DO UPDATE ... WHERE` predicate is `false`: `0` rows are modified (`None` returned), `0` tokens are reserved, and `0` dead tuples are written.
     - If `(1.0 - refilled) <= max_wait_secs * rate`, `tokens` becomes `refilled - 1.0`:
       - When `refilled >= 1.0`, `tokens >= 0.0` and `wait_secs = 0.0` (immediate send, up to `burst` permits).
       - When `refilled < 1.0`, `tokens < 0.0` reserves the caller's slot and `wait_secs = -tokens / rate = (1.0 - refilled) / rate <= max_wait_secs`; the caller releases the DB connection immediately and sleeps `Duration::from_secs_f64(wait_secs)` in Tokio.
4. **Settings & Worker integration (`src/settings.rs`, `src/services/rate_limiter.rs`, `src/workers/{send_email_notification,auth_email}.rs`):**
   - Add `pub smtp_burst: u32` to `NotificationSettings` (default `1`, validated `1..=100` in `NotificationSettings::validate`; set explicitly in `config/{development,test,production}.yaml`).
   - `RateLimiter::new(max_sends_per_second: u32, burst: u32)` in `Hooks::after_context` (`src/app.rs:68`).
   - `RateLimiter::acquire_within<C: ConnectionTrait>(&self, db: &C, max_wait: Duration) -> std::result::Result<bool, DbErr>`.
   - **`SendEmailNotificationWorker` (`src/workers/send_email_notification.rs:190`):**
     - `Ok(true)` -> proceed to `svc::claim`.
     - `Ok(false)` -> `svc::defer(db, s, id)` (`outcome = "deferred"`, 0 attempts consumed).
     - `Err(err)` -> `db_error("rate_limit", &err)` (`outcome = "error"`, row unclaimed so sweep retries).
   - **`AuthEmailWorker` (`src/workers/auth_email.rs:82` & `src/services/auth_email.rs`):**
     - Add `auth_email::check_eligible_readonly(&self.ctx, &args) -> Result< Option<StaleReason>, AppError >` (read-only autocommit check matching `issue_token`'s staleness rules without locking or mutating `users`). If `Some(reason)`, log `outcome = "stale_or_ineligible"` and return `Ok(())` without consuming an SMTP permit.
     - Call `limiter.acquire_within(&self.ctx.db, Duration::from_secs(settings.notifications.rate_limit_max_wait_seconds)).await`:
       - `Ok(true)` -> proceed to `auth_email::issue_token` (re-checking under `users FOR UPDATE`), `AuthMailer::build_email`, and `AuthMailer::deliver_now`.
       - `Ok(false)` -> log `warn` (`outcome = "retry"`, `reason = "rate_limited"`) and return `Err(Error::Message("auth_email_retry:rate_limited".into()))` (`*_sent_at` remains `NULL`, so both Loco retry and `auth_email_sweep` recover cleanly).
       - `Err(db_err)` -> log `warn` (`outcome = "retry"`, `reason = "rate_limit_db_error"`) and return `Err(Error::Message("auth_email_retry:rate_limit_db_error".into()))`.

### 2.4. `worker` & `scheduler` split (`deploy/docker-compose.prod.yml` & `deploy/release.sh`)

- **`deploy/docker-compose.prod.yml`:**
  - `worker`:
    ```yaml
    worker:
      <<: *app
      networks: [backend]
      mem_limit: ${WORKER_MEM_LIMIT:-512m}
      pids_limit: ${WORKER_PIDS_LIMIT:-512}
      command: ["start", "--worker", "--no-banner"]
      stop_grace_period: 30s
      environment:
        <<: *app-env
      deploy:
        replicas: ${WORKER_REPLICAS:-1}
      depends_on:
        db-grants: {condition: service_completed_successfully}
        mailpit: {condition: service_healthy, required: false}
        proxy-certs: {condition: service_completed_successfully}
        minio-init: {condition: service_completed_successfully, required: false}
    ```
  - `scheduler` (new singleton service directly below `worker`):
    ```yaml
    # Exactly one replica: spawns short-lived `<cli> task <name>` subprocesses per config/production.yaml.
    # Note: Loco 1.3.1 `Commands::Scheduler` does not accept `--no-banner`.
    scheduler:
      <<: *app
      networks: [backend]
      mem_limit: ${SCHEDULER_MEM_LIMIT:-256m}
      pids_limit: ${SCHEDULER_PIDS_LIMIT:-256}
      command: ["scheduler"]
      stop_grace_period: 30s
      environment:
        <<: *app-env
        DB_MAX_CONNECTIONS: ${SCHEDULER_DB_MAX_CONNECTIONS:-2}
        QUEUE_MAX_CONNECTIONS: ${SCHEDULER_QUEUE_MAX_CONNECTIONS:-2}
      deploy:
        replicas: 1
      depends_on:
        db-grants: {condition: service_completed_successfully}
        mailpit: {condition: service_healthy, required: false}
        proxy-certs: {condition: service_completed_successfully}
        minio-init: {condition: service_completed_successfully, required: false}
    ```
- **`deploy/release.sh` & `deploy/.env.prod.example`:**
  - Document optional `WORKER_REPLICAS=1`, `SCHEDULER_MEM_LIMIT=256m`, `SCHEDULER_PIDS_LIMIT=256` in `deploy/.env.prod.example`.
  - Update `deploy/release.sh` maintenance stop/rm/ps checks (`api worker scheduler`) so `scheduler` cannot hold `app_runtime` sessions open during `--maintenance`, and update step `4/6` to `compose up -d --no-deps --force-recreate worker scheduler`.

---

## 3. HTTP API contract (`API-112`)

### `API-112` — `POST /api/v1/notification-preferences/unsubscribe-one-click`

- **Authentication:** Public (unauthenticated; the constant-time HMAC-SHA256 `token` query parameter is the capability credential, per RFC 8058 §3.2 & §4).
- **Method enforcement:** Registered with `post(...)` only. `GET`, `HEAD`, `PUT`, `DELETE` return `405 Method Not Allowed` with zero side effects.
- **Query string:** `?token=<base64url(payload).base64url(hmac)>`
- **Request headers & body (RFC 8058 §3.2):**
  - Body size cap: `8192` bytes (`413 payload_too_large` if exceeded, enforced via `axum::extract::DefaultBodyLimit::max(8192)` / `axum::body::to_bytes(body, 8192)` mapped to `AppError::PayloadTooLarge`).
  - Accepted `Content-Type` values (parsed via `axum::extract::Form<Vec<(String, String)>>` and `axum::extract::Multipart`, both already enabled in `Cargo.toml`):
    1. `application/x-www-form-urlencoded` (with optional `; charset=utf-8`): URL-decoded key/value pairs MUST contain key `List-Unsubscribe` (ASCII case-insensitive) with exact value `"One-Click"`.
    2. `multipart/form-data; boundary=...`: multipart form fields (at most 8 parts) MUST contain a field named `List-Unsubscribe` (ASCII case-insensitive) with exact text `"One-Click"`.
  - Missing/other `Content-Type` or missing `List-Unsubscribe=One-Click` pair returns `400 Bad Request` (`{"error": "invalid_request", "description": "Yêu cầu không hợp lệ."}`).
- **Response `200 OK` (`Cache-Control: no-store`):**
  ```json
  {
    "type": "event_published",
    "email_enabled": false
  }
  ```
  - Idempotent: repeated one-click POSTs keep `email_enabled = false` and preserve historical `consented_at`.
- **Error responses (`ErrorDetail` JSON, never echoing `token`):**
  - `400 invalid_request`: missing `?token=`, wrong/missing `Content-Type`, or body missing `List-Unsubscribe=One-Click`.
  - `400 invalid_token`: tampered MAC, wrong secret, malformed payload, unknown user `pid`, or notification type outside `NotificationType` (`MAX_TOKEN_LEN = 512`).
  - `413 payload_too_large`: body exceeds `8192` bytes.

---

## 4. Playwright Real-Browser E2E Suite & CI Gate (`V76`)

### 4.1. Same-origin server & CSP parity (`config/development.yaml`)

Update `config/development.yaml` `server.middlewares`:
1. Add `secure_headers.overrides` matching `config/production.yaml` (interpolating `<%= get_env(name="STORAGE_PUBLIC_ORIGIN", default="http://localhost:9000") %>` in `connect-src`) so `style-src 'self'`, `script-src 'self'`, `worker-src 'self' blob:`, `img-src 'self' blob:`, `object-src 'none'`, `base-uri 'none'`, `form-action 'self'`, `frame-ancestors 'none'`, and `Permissions-Policy: "camera=(self), microphone=()"` are enforced in real browsers during both local development and CI E2E.
2. Add opt-in `static` middleware controlled by `SERVE_STATIC_SPA`:
   ```yaml
   static:
     enable: <% if get_env(name="SERVE_STATIC_SPA", default="false") == "true" %>true<% else %>false<% endif %>
     must_exist: false
     precompressed: false
     folder:
       uri: "/"
       path: "frontend/dist"
     fallback: "frontend/dist/index.html"
   ```

### 4.2. Playwright project layout (`frontend/e2e/`)

- **`frontend/playwright.config.ts`:**
  - `testDir: './e2e'`, `fullyParallel: false`, `workers: 1` (shares live PostgreSQL + Mailpit deterministically), `retries: process.env.CI ? 1 : 0`, `timeout: 45_000`.
  - `use`: `baseURL: process.env.E2E_BASE_URL ?? 'http://127.0.0.1:5150'`, `trace: 'retain-on-failure'`, `screenshot: 'only-on-failure'`, Chromium project (`Desktop Chrome`, plus explicit `page.setViewportSize({ width: 375, height: 812 })` in mobile tests).
- **`frontend/e2e/helpers.ts`:**
  - `attachCspAndErrorGuards(page)`: injects `page.addInitScript` recording every `securitypolicyviolation` event (`violatedDirective`, `blockedURI`, `sourceFile`, `lineNumber`) onto `window.__cspViolations`, listens to `page.on('pageerror', ...)`, and exposes `assertCleanPage(page)` asserting `0` CSP violations and `0` uncaught page errors after every route transition.
  - `waitForMailpitMessage(mailpitUrl, recipientEmail)`: polls `GET ${mailpitUrl}/api/v1/search?query=to:${recipientEmail}` and returns full message JSON + `GET /api/v1/message/${id}/headers` map.
  - `assertNoHorizontalOverflow(page)`: evaluates `({ scrollWidth: document.documentElement.scrollWidth, innerWidth: window.innerWidth })` and asserts `scrollWidth <= innerWidth`.
- **Three focused spec files:**
  1. **`frontend/e2e/csp-and-routes.spec.ts` (Requirement 3.1 — Zero CSP Violations):**
     - Visits `/events`, `/events?view=calendar` (verifying lazy `@fullcalendar/react` chunk load + month grid render), `/events/:id` (overview + program tabs), `/login`, `/register`, `/forgot-password`, `/unsubscribe`, authenticated `/me`, `/settings/notifications`, `/me/participations`, `/me/participations/:id/ticket` (`<QRCodeSVG>`), and Admin routes (`/admin/events`, `/admin/registrations`, `/admin/waitlist`, `/admin/review`, `/admin/users`, `/admin/check-in` including QR scanner panel idle/manual UI, `/admin/notifications`, `/admin/settings`).
     - Asserts HTTP response header `content-security-policy` contains `style-src 'self'` and `script-src 'self'`, and `assertCleanPage(page)` reports `0` `securitypolicyviolation` events and `0` `pageerror`s on every screen.
     - *(Note: If Chromium reports any `style-src 'self'` violation on legacy inline `style={{ ... }}` attributes in `RegisterPage.tsx` / `UnsubscribePage.tsx` / `AppShell.tsx`, replace those 4 occurrences with utility classes in `global.css` as part of Task 4.)*
  2. **`frontend/e2e/mobile-viewport.spec.ts` (Requirement 3.2 — `375x812` Zero Horizontal Overflow):**
     - Sets viewport `{ width: 375, height: 812 }`.
     - Navigates across `/events` (cards + calendar narrow list view), `/events/:id`, `/login`, `/register`, `/me`, `/me/participations/:id/ticket`, `/admin/users`, and `/admin/check-in`, asserting `document.documentElement.scrollWidth <= window.innerWidth` (`<= 375`) and `0` CSP violations on every page.
     - *(Sequencing guard with Wave 3 Finding 21: Finding 21 owns the `.app-header-inner` responsive fix for `406px -> <= 375px`. If Plan 22 is implemented before Finding 21 lands, apply the minimal `@media (max-width: 480px)` flex-wrap/compact gap rule on `.app-header-inner` so the `375x812` gate passes immediately without conflicting with Finding 21.)*
  3. **`frontend/e2e/lifecycle-and-unsubscribe.spec.ts` (Requirement 3.3 + Pillar 1 — Full Lifecycle & RFC 8058 E2E, closing `V76` & `Q15`):**
     - **Step A (Admin event setup):** Pre-seeded Admin logs in via `/login`, creates a `capacity = 1` event via `/admin/events/new` (with `starts_at = now + 90m` so both registration and the `[starts_at - 2h, ends_at)` check-in window are open), and publishes it.
     - **Step B (User A register -> Mailpit verify -> login -> apply):** User A submits `/register` with `"Nhận email thông báo khi có sự kiện mới được công bố"` checked -> fetches verification link from Mailpit -> opens `/verify-email?token=...` in Chromium -> logs in on `/login` -> opens `/events/:id` and submits attendee application (`pending`).
     - **Step C (Admin review & User B waitlist `V76`):** Admin approves User A on `/admin/registrations` (`1/1` capacity filled, ticket issued). User B registers -> verifies via Mailpit -> logs in -> visits `/events/:id` (now full), joins the **Waiting List** (`waitlisted`), and sees waitlist status & position on `/events/:id` and `/me/participations`, while Admin sees User B on `/admin/waitlist`.
     - **Step D (QR ticket render & Admin check-in):** User A opens `/me/participations/:id/ticket`, verifies `<QRCodeSVG>` (`svg.ticket-qr-svg`) and formatted ticket code render cleanly; Admin opens `/admin/check-in?event_id=...`, submits User A's ticket code, verifies `"Đã ghi nhận check-in"` admission banner, and User A refreshes `/me/participations/:id/ticket` to see `"Đã ghi nhận tham dự"`.
     - **Step E (Live RFC 8058 One-Click Unsubscribe):** Admin publishes a second event -> Mailpit receives `event_published` email for opted-in User A -> test reads Mailpit headers (`List-Unsubscribe` + `List-Unsubscribe-Post: List-Unsubscribe=One-Click`), sends an unauthenticated `POST` (`Content-Type: application/x-www-form-urlencoded`, body `List-Unsubscribe=One-Click`) to the URI inside `<...>`, asserts `200 OK`, and reloads `/settings/notifications` as User A to confirm `event_published` is now disabled.

### 4.3. GitHub Actions CI gate (`.github/workflows/ci.yaml`)

Add job `e2e-browser` in `.github/workflows/ci.yaml`:
- Services: `postgres:17`, `axllent/mailpit:v1.33.1`, `cgr.dev/chainguard/minio@sha256:634c989a2f1029162fc2676c263caa181213b9410449968532f750a6fb77532d` (matching existing `test` job).
- Steps:
  1. Checkout Node 22 + Rust 1.95.0 (`Swatinem/rust-cache@v2` + npm cache + Playwright Chromium browser cache).
  2. `npm ci && npm run build` in `frontend/`, plus `npx playwright install --with-deps chromium`.
  3. Create `event_platform_e2e` DB & MinIO bucket `event-platform-e2e`.
  4. `cargo build --locked --bin event_platform-cli`.
  5. Run `./target/debug/event_platform-cli db migrate`, seed an active verified user + `./target/debug/event_platform-cli task create_admin email:e2e-admin@example.test`, and start `./target/debug/event_platform-cli start --all --no-banner` (`LOCO_ENV=development`, `SERVE_STATIC_SPA=true`, `FRONTEND_URL=http://127.0.0.1:5150`, `PORT=5150`, `BINDING=127.0.0.1`).
  6. Poll `http://127.0.0.1:5150/_readiness` until `200 OK` (max 30s).
  7. Run `npm run test:e2e` in `frontend/`.
  8. Upload `frontend/playwright-report/` and `frontend/test-results/` via `actions/upload-artifact@v4` with `if: failure()`.

---

## 5. File and interface map

| File | Planned change |
|---|---|
| `Cargo.toml` | Expose existing `lettre = "0.11.23"` (`default-features = false`, `features = ["builder", "hostname", "smtp-transport", "tokio1-rustls-tls"]`) directly to `event_platform` (zero `Cargo.lock` additions). |
| `src/mailers/event_notifications.rs` | Add `ExtraMailHeaders`, `OutboundEmail`, `build_event_published_outbound`, and `deliver_outbound` using `ctx.mailer`'s `EmailTransport::{Smtp, Test}`; keep `build_event_published` backward-compatible. |
| `src/services/email_notifications.rs` | Update `Prepared::Ready(Box<OutboundEmail>)` and `send(...)` to call `EventNotificationMailer::deliver_outbound` while preserving `Message-ID` override and `classify_send` error mapping. |
| `src/controllers/notification_preferences.rs` | Add `POST /api/v1/notification-preferences/unsubscribe-one-click` (`API-112`) supporting `application/x-www-form-urlencoded` and `multipart/form-data` `List-Unsubscribe=One-Click`, `8 KiB` cap, no-`Debug` query struct, and `Cache-Control: no-store`. |
| `migration/src/m20261118_000001_add_smtp_rate_limits.rs` & `migration/src/lib.rs` | Create singleton table `smtp_rate_limits (id = 1)` seeded with `(1, 1.0, clock_timestamp())`. |
| `src/models/_entities/smtp_rate_limits.rs`, `src/models/smtp_rate_limits.rs` & `src/models/mod.rs` | Generated SeaORM entity + `Model::try_acquire_permit` and `Model::reset_singleton` atomic SQL helpers. |
| `src/settings.rs` & `config/{development,test,production}.yaml` | Add `NotificationSettings.smtp_burst: u32` (default `1`, `1..=100`); add production-parity CSP `secure_headers.overrides` and opt-in `SERVE_STATIC_SPA` `static` block to `config/development.yaml`. |
| `src/services/rate_limiter.rs` & `src/app.rs` | Replace in-memory `Mutex` bucket with DB-backed `RateLimiter::acquire_within(&self, db, max_wait) -> Result<bool, DbErr>`; wire `smtp_burst` in `Hooks::after_context` and `Model::reset_singleton` in `App::truncate`. |
| `src/services/auth_email.rs` & `src/workers/{auth_email,send_email_notification}.rs` | Add `check_eligible_readonly` + `RateLimiter::acquire_within` before `issue_token` in `AuthEmailWorker`; handle `Result<bool, DbErr>` in `SendEmailNotificationWorker`. |
| `deploy/postgres/harden.sql`, `deploy/docker-compose.prod.yml`, `deploy/.env.prod.example` & `deploy/release.sh` | Add `REVOKE DELETE ON smtp_rate_limits FROM app_runtime;`; split `worker` (`start --worker --no-banner`, scalable replicas) and `scheduler` (`scheduler`, `replicas: 1`); update `release.sh` stop/restart targets. |
| `tests/requests/notification_preferences.rs`, `tests/workers/{email_notification,auth_email,mailpit}.rs` & `tests/queue/db_roles.rs` | Add `API-112` RFC 8058 + `TRACE` log-privacy tests, `FakeSmtp`/`StubTransport`/Mailpit RFC 8058 header assertions, multi-`AppContext` DB rate-limiter tests, and `scheduler` + `smtp_rate_limits` role-hardening tests. |
| `frontend/package.json`, `frontend/vite.config.ts`, `frontend/eslint.config.js`, `frontend/tsconfig.json`, `frontend/tsconfig.e2e.json` & `frontend/playwright.config.ts` | Add `@playwright/test` (`test:e2e`), scope Vitest `include` to `src/**`, ignore Playwright artifacts in ESLint, and type-check `e2e/` in `tsc -b`. |
| `frontend/e2e/{helpers.ts,csp-and-routes.spec.ts,mobile-viewport.spec.ts,lifecycle-and-unsubscribe.spec.ts}` & `.github/workflows/ci.yaml` | Real-browser Playwright Chromium suite + `e2e-browser` CI gate with failure trace/screenshot artifacts. |

---

## 6. Implementation tasks

### Task 1: RFC 8058 `List-Unsubscribe` headers on `event_published` & `API-112` one-click endpoint

**Files:**
- Modify: `Cargo.toml`, `src/mailers/event_notifications.rs`, `src/services/email_notifications.rs`, `src/controllers/notification_preferences.rs`, `tests/requests/notification_preferences.rs`, `tests/workers/{email_notification,mailpit}.rs`

- [ ] **Step 1: Write failing unit, `FakeSmtp`, `StubTransport`, and HTTP request tests:**
  - In `src/mailers/event_notifications.rs`: assert `build_event_published_outbound` sets `List-Unsubscribe: <https://app.example.test/api/v1/notification-preferences/unsubscribe-one-click?token=...>` (whose token verifies via `unsubscribe_tokens::verify`) and `List-Unsubscribe-Post: List-Unsubscribe=One-Click`, while transactional builders (`build_attendee_application_received`, `build_event_reminder_24h`, etc.) leave `extra_headers.is_empty() == true`.
  - In `tests/workers/email_notification.rs`: assert `SendEmailNotificationWorker` delivers `List-Unsubscribe` and `List-Unsubscribe-Post` over `FakeSmtp` **and** `StubTransport` (`ctx.mailer.unwrap().deliveries()`) on `event_published` mails, preserves `Message-ID` across retries, and omits `List-Unsubscribe*` on transactional mails.
  - In `tests/requests/notification_preferences.rs`: test `API-112` (`POST /api/v1/notification-preferences/unsubscribe-one-click?token=...`) across:
    1. `application/x-www-form-urlencoded` (`List-Unsubscribe=One-Click`) -> `200 OK` idempotent, disables `event_published`, preserves `consented_at`, sets `Cache-Control: no-store`.
    2. `multipart/form-data` (`List-Unsubscribe` = `One-Click`) -> `200 OK`.
    3. `GET` and `HEAD` -> `405` without mutating `notification_preferences`.
    4. JSON body, empty POST body, or `List-Unsubscribe=SomethingElse` -> `400 invalid_request` without mutating `notification_preferences`.
    5. Tampered/oversized/unknown-user token -> `400 invalid_token` without echoing the token.
    6. `log_capture` at `TRACE` level + static check on `deploy/nginx/nginx.conf.template` -> raw token never appears in Rust logs, HTTP bodies, or Nginx `log_format`.
- [ ] **Step 2: Implement `lettre` message header bridge in `EventNotificationMailer::deliver_outbound` and `API-112` handler in `src/controllers/notification_preferences.rs`.**
- [ ] **Step 3: Run `cargo test --lib event_notifications`, `cargo test --test mod requests::notification_preferences`, `cargo test --test mod workers::email_notification`, and `cargo deny check`** and verify green (confirming `Cargo.lock` has zero added crates).

### Task 2: `smtp_rate_limits` migration, SeaORM model, DB hardening & multi-replica `RateLimiter`

**Files:**
- Create: `migration/src/m20261118_000001_add_smtp_rate_limits.rs`, `src/models/_entities/smtp_rate_limits.rs`, `src/models/smtp_rate_limits.rs`
- Modify: `migration/src/lib.rs`, `src/models/_entities/{mod,prelude}.rs`, `src/models/mod.rs`, `src/settings.rs`, `config/{development,test,production}.yaml`, `src/services/rate_limiter.rs`, `src/app.rs`, `deploy/postgres/harden.sql`

- [ ] **Step 1: Generate migration (`cargo loco generate migration add_smtp_rate_limits`), write SQL `up`/`down`, apply migration, and run `cargo loco db entities`.**
- [ ] **Step 2: Write failing unit & PostgreSQL concurrency tests** in `src/services/rate_limiter.rs` and `tests/models/` covering:
  1. `NotificationSettings::validate` rejects `smtp_burst = 0` or `smtp_burst > 100`.
  2. Single-limiter and **two-separate-`RateLimiter`-instances** (simulating 2 worker replicas sharing one PostgreSQL `DatabaseConnection`) enforce the combined `max_sends_per_second` ceiling without rate multiplication.
  3. `smtp_burst > 1` allows immediate burst up to `smtp_burst` before spacing subsequent callers at `1 / rate`.
  4. Refusal when `wait > max_wait` returns `Ok(false)` immediately and consumes zero tokens.
  5. Missing row `id = 1` (after manual `DELETE` / `TRUNCATE`) self-heals on the very next `acquire_within` in one query.
- [ ] **Step 3: Implement `smtp_rate_limits::Model::{try_acquire_permit, reset_singleton}`, `RateLimiter::acquire_within`, `App::truncate` reset, and `harden.sql` `REVOKE DELETE`.**
- [ ] **Step 4: Run `cargo test rate_limiter` and `cargo test settings`** and verify green.

### Task 3: Gate `SendEmailNotificationWorker` & `AuthEmailWorker` + split `worker` / `scheduler`

**Files:**
- Modify: `src/services/auth_email.rs`, `src/workers/{auth_email,send_email_notification}.rs`, `deploy/docker-compose.prod.yml`, `deploy/.env.prod.example`, `deploy/release.sh`, `tests/workers/{auth_email,email_notification}.rs`, `tests/queue/db_roles.rs`

- [ ] **Step 1: Write failing worker & role-hardening tests:**
  - In `tests/workers/auth_email.rs`:
    1. When `smtp_rate_limits` has exhausted its `max_wait` budget, `AuthEmailWorker::perform` returns `Err("auth_email_retry:rate_limited")`, sends `0` SMTP messages, and leaves `email_verification_sent_at` / `reset_sent_at` `NULL` (so both Loco retry and `auth_email_sweep` recover it).
    2. Stale/superseded `AuthEmailWorker` jobs exit `Ok(())` via `check_eligible_readonly` **without** consuming permits from `smtp_rate_limits`.
    3. Concurrent `SendEmailNotificationWorker` + `AuthEmailWorker` runs share the single `smtp_rate_limits` budget.
  - In `tests/queue/db_roles.rs`:
    1. Assert `deploy/docker-compose.prod.yml` defines separate `worker` (`["start", "--worker", "--no-banner"]`) and `scheduler` (`["scheduler"]`, `replicas: 1`) services, both inheriting `<<: *app-env` without overriding `DATABASE_URL`/`QUEUE_URL`.
    2. Assert `harden.sql` includes `smtp_rate_limits`, and on live PostgreSQL 17 verify `app_runtime` CAN `INSERT`/`UPDATE` `smtp_rate_limits (id = 1)` via `try_acquire_permit` and CANNOT `DELETE FROM smtp_rate_limits`.
- [ ] **Step 2: Implement `check_eligible_readonly` + `RateLimiter` gating in `AuthEmailWorker`, `Result<bool, DbErr>` handling in `SendEmailNotificationWorker`, and the `worker` / `scheduler` split in `deploy/docker-compose.prod.yml` & `deploy/release.sh`.**
- [ ] **Step 3: Run `cargo test --test mod workers` and `cargo test --test mod queue`** and verify green.

### Task 4: Playwright harness, `config/development.yaml` CSP/static parity & browser specs (`V76`)

**Files:**
- Create: `frontend/playwright.config.ts`, `frontend/tsconfig.e2e.json`, `frontend/e2e/helpers.ts`, `frontend/e2e/csp-and-routes.spec.ts`, `frontend/e2e/mobile-viewport.spec.ts`, `frontend/e2e/lifecycle-and-unsubscribe.spec.ts`
- Modify: `config/development.yaml`, `frontend/package.json`, `frontend/vite.config.ts`, `frontend/eslint.config.js`, `frontend/tsconfig.json` *(plus minimal CSS class replacements if Chromium flags inline `style` or if Finding 21's `.app-header-inner` `375px` fix has not landed yet)*

- [ ] **Step 1: Configure `@playwright/test`, Vitest `include: ['src/**/*.{test,spec}.{ts,tsx}']`, `tsconfig.e2e.json`, ESLint ignores, and `config/development.yaml` (`secure_headers.overrides` + `SERVE_STATIC_SPA`).**
- [ ] **Step 2: Write the 3 Playwright specs (`csp-and-routes.spec.ts`, `mobile-viewport.spec.ts`, `lifecycle-and-unsubscribe.spec.ts`)** covering all public/auth/`/me`/FullCalendar/QR/`/admin` routes, `0` `securitypolicyviolation` events, `375x812` `scrollWidth <= innerWidth`, full `register -> Mailpit -> login -> apply/waitlist -> Admin approve -> QR check-in`, and live Mailpit RFC 8058 `List-Unsubscribe=One-Click` POST verification.
- [ ] **Step 3: Run `npm.cmd --prefix frontend run lint`, `npm.cmd --prefix frontend test`, `npm.cmd --prefix frontend run build`, and `npm.cmd --prefix frontend run test:e2e`** against a local `event_platform-cli start --all --no-banner` (`SERVE_STATIC_SPA=true`) instance and verify 100% green.

### Task 5: GitHub Actions `e2e-browser` CI job & full workspace verification

**Files:**
- Modify: `.github/workflows/ci.yaml`

- [ ] **Step 1: Add the `e2e-browser` job to `.github/workflows/ci.yaml`** (PostgreSQL 17 + Mailpit `v1.33.1` + Chainguard MinIO, `frontend/dist` build, `event_platform-cli` build + `db migrate` + `task create_admin` + background `start --all --no-banner` with `/_readiness` wait, `npm run test:e2e`, and `actions/upload-artifact@v4` on failure).
- [ ] **Step 2: Run all repository quality gates:**
  - `cargo fmt --all -- --check`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo test --workspace`
  - `cargo deny check`
  - `npm.cmd --prefix frontend run lint`
  - `npm.cmd --prefix frontend test`
  - `npm.cmd --prefix frontend run build`
  - `npm.cmd --prefix frontend run test:e2e`

---

## 7. Completion criteria & review questions for user

Before authorizing implementation, please confirm if these details look right:

1. **`API-112` (`POST /api/v1/notification-preferences/unsubscribe-one-click`) & marketing-only RFC 8058 headers:** Emits `List-Unsubscribe` and `List-Unsubscribe-Post: List-Unsubscribe=One-Click` exclusively on opt-in `event_published` announcements (keeping human-clickable `/unsubscribe?token=...` in the body and existing JSON `API-13` for the SPA), while rejecting `GET`/`HEAD` (`405`) so email link scanners cannot trigger accidental unsubscribes. Confirm?
2. **PostgreSQL `smtp_rate_limits` token bucket with `smtp_burst: 1` default (`1..=100`):** Coordinates both `SendEmailNotificationWorker` and `AuthEmailWorker` across multiple `worker` replicas without adding Redis, and splits `scheduler` (`replicas: 1`) from scalable `worker` (`replicas: ${WORKER_REPLICAS:-1}`) in `deploy/docker-compose.prod.yml`. Keep `smtp_burst: 1` as the default?
3. **Same-origin Playwright Chromium CI gate (`e2e-browser`):** Runs against the compiled `event_platform-cli` binary serving `frontend/dist` with production-identical `Content-Security-Policy` headers + PostgreSQL 17 + Mailpit + MinIO on every PR/push. Confirm?
