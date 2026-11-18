# Application-Layer Per-User, Per-Target & Campus-NAT-Safe HTTP Rate Limiting Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.
>
> **Execution boundary:** This document is a plan only. Do not implement code, run migrations, install dependencies, commit, or deploy until the user reviews this plan and explicitly authorizes execution. Resolve available equivalents of the template's skill names when implementation is requested. Do not modify `docs/SYSTEM_DESIGN.md`, `install.ps1`, `docs/superpowers/2026-11-17-feature-recommendations.md`, or other plan files during planning.

**Goal:** Add privacy-preserving, multi-replica-safe, WAL-free application-layer HTTP rate limiting (`UNLOGGED TABLE http_rate_limits`) across unauthenticated auth/token routes and authenticated user/check-in mutations (**Wave 4 — Finding 28**, **zero new API IDs**), eliminating university/venue Wi-Fi NAT false positives (`PROXY_AUTH_RATE: 10r/m → 60r/m`), blocking distributed multi-IP credential/email-bombing attacks per target email, and preventing bogus check-in ticket scans (`API-71`) from acquiring exclusive `events FOR UPDATE` locks.

**Architecture:**
1. **WAL-Free PostgreSQL Token Bucket (`ADR-009` compliant, zero Redis):** Create `UNLOGGED TABLE http_rate_limits (bucket_key VARCHAR(160) PRIMARY KEY, tokens DOUBLE PRECISION, updated_at TIMESTAMPTZ, expires_at TIMESTAMPTZ)` owned by `NOSUPERUSER` `app_owner`. Because the table is `UNLOGGED`, PostgreSQL skips WAL generation and PITR archive bloat (`< 1ms` shared-buffer PK upsert), auto-truncates cleanly on crash recovery, and is batch-pruned daily by `purge_history` (`WHERE expires_at < now() ... FOR UPDATE SKIP LOCKED`).
2. **HMAC-SHA256 Blinded Keys (Zero PII at Rest):** Derive a domain-separated 256-bit subkey (`HMAC-SHA256(secret, "fcaj-http-rl-v1:subkey")`) using `hmac 0.12` + `sha2 0.10` already in `Cargo.toml`. Unauthenticated keys store only 128-bit truncated MAC hex (`ip_hmac:<hex32>:<scope>` over canonical IPv4 or `/64`-normalized IPv6 from `RemoteIP`, and `email_hmac:<hex32>:<scope>` over normalized lowercase email)—never plaintext emails or IP addresses. Authenticated mutations key on `user:<actor.id>:<scope>`.
3. **Header-Preserving `429 Retry-After` Responses & `API-71` Pre-Lock Guard:** Because `loco_rs::Error::CustomError` drops custom headers and logs every `4xx` at `ERROR` level (`SEC-06`), `RateLimitExceeded` converts directly into an Axum `Response` carrying `429 Too Many Requests`, `Retry-After: <seconds>`, `Cache-Control: no-store`, and `{"error": "rate_limited", "description": "..."}` (matching Nginx `@rate_limited`), backed by an `after_routes` safety net. On `API-71` (`event_check_ins::Model::admit`), a fast unlocked existence check on `events` + `event_tickets` (`JOIN event_participations`) rejects unknown/cross-event ticket codes with `404` **before** opening `begin_locking_tx` or locking `events FOR UPDATE`, paired with a `120/min` scan budget and `20/min` invalid-credential penalty bucket.

**Tech Stack:** Existing Rust 1.95.0, Loco 1.3.1, Axum 0.8, SeaORM 2.0, PostgreSQL 17 (`UNLOGGED TABLE`), `hmac` 0.12, `sha2` 0.10, `hex` 0.4, Nginx 1.28, React 19, TypeScript 5.9, Vitest. Zero new Cargo crates and zero new npm packages.

**Spec:** Wave 4 Finding 28 (zero new `/api/v1/*` API IDs; hardens `API-01..06`, `API-09..10`, `API-12..13`, `API-17`, `API-20..21`, `API-24..25`, `API-58..59`, `API-65`, `API-71`, `API-74`, `API-79..80` in place + adds `http_rate_limited_1h` & `http_rate_limit_active_buckets` to `ops_report`), `docs/SYSTEM_DESIGN.md` (`ADR-009`, §11.10, §11.13, §11.15), `docs/security-review.md` (`SEC-02`, `SEC-03`, `SEC-06`, `SEC-08`, `Q17`), `AGENTS.md`, and `.claude/skills/loco/{SKILL,doctrine,api-index}.md`. All new contracts in this document are **Proposed / Pending review**.

---

## Global constraints

- Follow `AGENTS.md`, `.claude/skills/loco/SKILL.md`, and `.claude/skills/loco/doctrine.md`.
- **“Generate, then edit.”** Generate the migration via `cargo loco generate migration add_http_rate_limits` and regenerate SeaORM entities via `cargo loco db entities` (never hand-edit `src/models/_entities/`).
- **“Use the batteries.”** Add zero Cargo crates and zero npm packages (`hmac = "0.12"`, `sha2 = "0.10"`, `hex = "0.4"`, and `loco_rs::controller::middleware::remote_ip::RemoteIP` are already compiled in `Cargo.toml`).
- **“Fat model, slim controller.”** Keep atomic token-bucket SQL, non-consuming penalty-bucket `peek` SQL, metric counter upserts, and expired-bucket batch deletion on `src/models/http_rate_limits.rs`; unlocked check-in credential pre-validation on `src/models/event_check_ins.rs`; HMAC key derivation, scope policy evaluation, and `RateLimitExceeded` response building in `src/services/http_rate_limit.rs`; and 2–4 line guard calls in `src/controllers/*.rs`. No `std::env::var` in application code (`ctx.config` / `AppSettings` only) and no `.unwrap()` in handlers.
- **Hard security, database & operational invariants (CRITICAL):**
  1. **Zero PII in `http_rate_limits` or logs (`SEC-06`, Design §11.13):** Never persist or log plaintext email addresses, raw client IP addresses, or ticket codes. `email_hmac` and `ip_hmac` keys store only 32-char hex prefixes (128 bits) of domain-separated `Hmac<Sha256>` digests. Structured `429` log events emit only `scope`, `bucket_kind` (`"ip_hmac" | "email_hmac" | "user"`), and `retry_after_secs` at `INFO` level.
  2. **Pre-Argon2id & pre-lock enforcement (`SEC-08`, `SEC-02`):** On `register` (`API-01`), `login` (`API-04`), `reset-password` (`API-06`), `me/password` (`API-10`), and `me/email-ownership/requests` (`API-58`), rate-limit checks MUST execute **before** `hash_blocking` / `verify_blocking` / `dummy_verify` and **before** `begin_locking_tx` so `429` rejections consume zero Argon2 semaphore permits (~19 MiB RAM each) and zero `users FOR UPDATE` row locks.
  3. **Zero user-existence enumeration (`SEC-16` / `tc_auth_05`):** On `register` (`API-01`), `resend-verification` (`API-03`), `login` (`API-04`), and `forgot-password` (`API-05`), `email_hmac` evaluates identically before `users` is queried—existing and non-existent target emails share the exact same `5/min` (`burst = 3`) threshold and `429` response.
  4. **`NOSUPERUSER` `app_owner` & `deploy/postgres/harden.sql` compatibility (`V42`):**
     - Raw SQL migrations MUST NOT include manual `BEGIN;` / `COMMIT;` statements (SeaORM wraps migrations in its own transaction) and MUST start with `SET LOCAL lock_timeout = '5s';`.
     - `CREATE UNLOGGED TABLE http_rate_limits` requires only schema `CREATE` privilege held by `NOSUPERUSER` `app_owner` (`deploy/postgres/roles.sql:16, 20, 24`).
     - `deploy/postgres/roles.sql:30-31` grants `SELECT, INSERT, UPDATE, DELETE` on new `public` tables to `app_runtime`. **Do NOT `REVOKE DELETE` on `http_rate_limits` in `deploy/postgres/harden.sql`** because `purge_history` runs as `app_runtime` and deletes expired buckets (`WHERE expires_at < now()`), matching `outbox_events` and `email_notifications` (`deploy/postgres/harden.sql:3-5`).
     - Add `truncate_table(&ctx.db, http_rate_limits::Entity).await?;` to `App::truncate` in `src/app.rs`.
  5. **Preserve existing `API-54` hourly avatar error code:** Keep `AvatarError::RateLimited` (`"too_many_requests"` on `PUT /api/v1/me/avatar` in `src/controllers/avatars.rs:106-113`) unchanged so existing `tests/requests/avatars.rs` contracts remain 100% intact.
  6. **Preserve strict `Content-Security-Policy` (`config/production.yaml:53`):** Any frontend error-display helper refinements stay in TypeScript modules with zero inline styles or script changes.
- Future verification commands before completion:
  - `cargo fmt --all -- --check`
  - `cargo clippy --all-targets -- -D warnings`
  - `cargo test`
  - `npm.cmd --prefix frontend run lint`
  - `npm.cmd --prefix frontend test`
  - `npm.cmd --prefix frontend run build`

---

## 1. Verified baseline and scope

Inspected on 2026-11-18. Recheck before implementation.

| Existing file / component | Verified current behavior | Gap addressed by Finding 28 |
|---|---|---|
| `src/client_ip.rs` (lines 1–63), `config/{production,test}.yaml` & `config/development.yaml` | `ClientIpLog` logs `RemoteIP` (`Forwarded`, `Socket`, `None`) at `debug` level; line 4 notes *"Nothing in the app reads it (rate limiting is at the edge)"*. `production.yaml:74-76` and `test.yaml:15-17` enable `remote_ip` (`RightmostXForwardedFor`); `development.yaml` omits `remote_ip`. | Consume `RemoteIP` in `src/services/http_rate_limit.rs` (canonical IPv4 + `/64` IPv6 prefix + HMAC blinding); enable `remote_ip: { enable: true, source: ConnectInfo }` in `config/development.yaml`. |
| `src/services/rate_limiter.rs` (lines 1–80) | Process-local `tokio::sync::Mutex` token bucket (`max_sends_per_second`) used strictly by `SendEmailNotificationWorker` (and upgraded in Wave 3 Plan 22 to `smtp_rate_limits` for outbound SMTP). | Separate concern: add `http_rate_limits` (`UNLOGGED`) + `services::http_rate_limit` dedicated to inbound HTTP request budgets across multi-replica `api` containers. |
| `deploy/nginx/nginx.conf.template` (lines 12–18, 93–106, 137–143), `deploy/nginx/Dockerfile` (lines 8–11), `deploy/docker-compose.prod.yml` (lines 334–337) & `deploy/.env.prod.example` (lines 88–91) | `zone=auth` keys on `$binary_remote_addr` at `10r/m` (`burst=5`) covering `/api/v1/auth/` and `= /api/v1/me/password`; `zone=api` is `300r/m` (`burst=50`). `@rate_limited` returns `429 {"error":"rate_limited","description":"Too many requests. Try again later."}`. `proxy_intercept_errors` is `off` (default), and `deploy/nginx/api-headers.conf` hides `Cache-Control`/`HSTS` (re-adding `Cache-Control: no-store` with `always`) while passing upstream `Retry-After` through untouched. | Raise `PROXY_AUTH_RATE` to `60r/m` and `PROXY_AUTH_BURST` to `20` so 50–200 students sharing one campus/venue NAT IPv4 do not hit false `429`s, while enforcing `5/min` (`burst=3`) per `email_hmac` across all IPs on `/auth/*` and `5/min` (`burst=3`) per `user:<id>` on `/me/password` (`SEC-02`). |
| `src/errors.rs` (lines 531–688, 977–993) & `src/app.rs` (lines 112–117) | `From<AppError> for loco_rs::Error` maps domain errors to `Error::CustomError(status, ErrorDetail)`, which strips headers; `after_routes` adds `Retry-After: 1` only on `503`. | Build `429` responses directly via `RateLimitExceeded::into_response()` (`StatusCode::TOO_MANY_REQUESTS`, dynamic `Retry-After: <secs>`, `Cache-Control: no-store`, `{"error": "rate_limited", ...}`) + add a `429` fallback header guard in `after_routes`. |
| `src/controllers/auth.rs` (lines 72–135) & `src/services/identity.rs` (lines 241–260) | `register`, `verify_email`, `resend_verification`, `login`, `forgot_password`, `reset_password` have zero app-layer rate limits; `register`, `login`, and `reset_password` invoke Argon2id (`hash_blocking` / `verify_blocking`) immediately after `ValidJson`. | Enforce `ip_hmac` (`60/min`, burst `20`) + `email_hmac` (`5/min`, burst `3`) on `API-01, 03, 04, 05` and `ip_hmac` (`60/min` + `auth_token` `20/min`, burst `10`) on `API-02, 06` **before** Argon2id or DB writes. |
| `src/controllers/{me,notification_preferences,registrations,speaker_submissions,feedback}.rs` | Authenticated mutations (`API-09..10`, `API-12`, `API-17`, `API-20..21`, `API-24..25`, `API-58..59`, `API-65`, `API-74`, `API-79..80`) and public `API-13` (`unsubscribe`) rely solely on Nginx's `300r/m` per-IP ceiling. | Enforce scoped `user:<actor.id>:<scope>` budgets on authenticated mutations and `ip_hmac` on `API-13`. |
| `src/controllers/admin_check_ins.rs` (lines 122–154) & `src/models/event_check_ins.rs` (lines 358–402) | `CheckInModel::admit_with_receipt_at` calls `begin_locking_tx(db)` and `events::Model::find_by_pid_for_update(&tx, event_pid)` (lines 377–382) **before** checking if `ticket_code` exists in `event_tickets` (lines 384–393). Guessed/wrong-event 20-char hex codes serialize on the exclusive `events` row lock at up to `300r/m` per IP. | Add unlocked existence pre-check on `events` + `event_tickets` (`JOIN event_participations`) before `begin_locking_tx` so bogus codes return `404` with **zero row locks**, plus `120/min` (`burst=40`) scan budget and `20/min` (`burst=10`) invalid-credential penalty bucket on `API-71`. |
| `src/tasks/purge_history.rs` (lines 26–57) & `src/services/ops.rs` (lines 14–44, 197–290) | `purge_history` deletes expired `email_notifications` and `outbox_events`; `OpsSnapshot` tracks outbox, email, queue, and domain invariants with zero HTTP `429` telemetry. | Purge expired `http_rate_limits` rows in `PurgeHistory::run` (`FOR UPDATE SKIP LOCKED`) and expose `http_rate_limited_1h` + `http_rate_limit_active_buckets` in `OpsSnapshot`. |
| `frontend/src/lib/api.ts` (lines 203–232) & `frontend/src/lib/errors.ts` (lines 98–99, 393–448) | `apiFetch` already parses `Retry-After` into `ApiError.retryAfterSeconds`, and `ERROR_MESSAGES.rate_limited` maps to Vietnamese copy, but only `getCheckInErrorMessage` appends the `retryAfterSeconds` countdown (`getFriendlyErrorMessage` drops it). | Surface `retryAfterSeconds` consistently in `getFriendlyErrorMessage` for `429` responses while avoiding duplicate countdown text in `getCheckInErrorMessage`. |

### Complete Endpoint Rate-Limit Budget Matrix (`production.yaml` & `development.yaml`)

| Scope key (`<scope>`) | Target endpoints | Bucket key pattern(s) (checked in order) | Sustained rate | Burst | Rationale |
|---|---|---|---|---|---|
| `auth_ip` | `API-01` (`/auth/register`), `API-02` (`/auth/verify-email`), `API-03` (`/auth/resend-verification`), `API-04` (`/auth/login`), `API-05` (`/auth/forgot-password`), `API-06` (`/auth/reset-password`) | `ip_hmac:<hex32>:auth_ip` | `60 / min` (`1.0/s`) | `20` | Matches `PROXY_AUTH_RATE=60r/m` (`burst=20`): lets 20–60 students behind one university/venue NAT sign in or register concurrently without collision while stopping single-IP floods before `email_hmac` rows are created. |
| `auth_register_email` | `API-01` (`POST /api/v1/auth/register`) | `email_hmac:<hex32>:auth_register_email` | `5 / min` | `3` | Stops distributed botnets from flooding Argon2id + registration emails to a target address (`SEC-03` / `Q17`). |
| `auth_login_email` | `API-04` (`POST /api/v1/auth/login`) | `email_hmac:<hex32>:auth_login_email` | `5 / min` | `3` | Throttles distributed multi-IP credential stuffing before Argon2id runs, complementing the 5-failure 15-min DB account lockout. |
| `auth_resend_email` | `API-03` (`POST /api/v1/auth/resend-verification`) | `email_hmac:<hex32>:auth_resend_email` | `5 / min` | `3` | Blocks unauthenticated verification-resend spam before locking `users`. |
| `auth_forgot_email` | `API-05` (`POST /api/v1/auth/forgot-password`) | `email_hmac:<hex32>:auth_forgot_email` | `5 / min` | `3` | Blocks distributed password-reset floods before locking `users`. |
| `auth_token_ip` | `API-02` (`/auth/verify-email`), `API-06` (`/auth/reset-password`) | `ip_hmac:<hex32>:auth_token_ip` | `20 / min` | `10` | Bounds unauthenticated token-redemption and reset-password Argon2id attempts per IP while accommodating shared NATs. |
| `public_unsubscribe_ip` | `API-13` (`POST /api/v1/notification-preferences/unsubscribe`) *(+ Wave 3 `API-112` one-click hook)* | `ip_hmac:<hex32>:public_unsubscribe_ip` | `30 / min` | `15` | Bounds unauthenticated HMAC token verification floods without blocking corporate mail-gateway bursts. |
| `sensitive_account` | `API-10` (`POST /api/v1/me/password`), `API-58` (`POST /api/v1/me/email-ownership/requests`), `API-59` (`POST /api/v1/me/email-ownership/confirm`) | `user:<actor.id>:sensitive_account` | `5 / min` | `3` | Compensates for raising Nginx `zone=auth` (`= /api/v1/me/password`) from `10r/m` to `60r/m`, hardening `SEC-02` per-user across all IPs before Argon2id runs. |
| `profile_write` | `API-09` (`PATCH /api/v1/me`), `API-12` (`PUT /api/v1/me/notification-preferences`) | `user:<actor.id>:profile_write` | `20 / min` | `10` | Prevents rapid authenticated profile/preference write loops. |
| `registration_write` | `API-17` (`POST /events/{id}/registrations`), `API-65` (`POST /events/{id}/waitlist`), `API-20` (`POST /me/registrations/{id}/cancel`) | `user:<actor.id>:registration_write` | `20 / min` | `10` | Protects `events FOR UPDATE` seat/waitlist locking transactions from per-user mutation loops. |
| `submission_write` | `API-21` (`POST /events/{id}/speaker-submissions`), `API-24` (`PATCH /me/speaker-submissions/{id}`), `API-25` (`POST /me/speaker-submissions/{id}/withdraw`), `API-74` (`PATCH /me/speaker-submissions/{id}/slide-sharing`) | `user:<actor.id>:submission_write` | `15 / min` | `8` | Bounds speaker proposal creation, edit, and withdrawal mutations per user. |
| `feedback_write` | `API-79` (`PUT /events/{id}/my-feedback`), `API-80` (`PUT /events/{id}/program/{sub_id}/my-feedback`) | `user:<actor.id>:feedback_write` | `30 / min` | `15` | Allows comfortable interactive star/comment edits across multiple sessions while blocking automated PUT floods. |
| `checkin_scan` | `API-71` (`POST /api/v1/admin/events/{event_id}/check-ins`) — all attempts | `user:<actor.id>:checkin_scan` | `120 / min` (`2.0/s`) | `40` | Supports high-throughput door QR scanning (`1 scan / 0.5s` sustained, `40` burst) per Admin / check-in volunteer. |
| `checkin_invalid` | `API-71` (`POST /api/v1/admin/events/{event_id}/check-ins`) — malformed or `404 ticket_not_found` credentials only | `user:<actor.id>:checkin_invalid` | `20 / min` | `10` | Non-consuming `peek` before lookup + token consumption **only** on invalid/unknown ticket credentials: valid scans never consume this bucket, while brute-force 20-char ticket guessing is cut off after burst `10` (`20/min`). |

### Proposed product & operational defaults (for user review)

1. **Zero new API IDs:** Finding 28 hardens existing endpoints in place with standardized `429 rate_limited` + `Retry-After` responses, preserving `API-113..130` for sibling Wave 4 plans.
2. **Shared-secret fallback with domain separation (`key_secret` optional):** `settings.http_rate_limit.key_secret` is optional (`""` by default, or set via `RATE_LIMIT_KEY_SECRET`); when empty, `HttpRateLimiter` derives an independent 256-bit HMAC subkey from `settings.notifications.unsubscribe_token_secret` via `HMAC-SHA256(secret, "fcaj-http-rl-v1:subkey")`, avoiding mandatory `.env.prod.local` churn on upgrade while supporting independent secret rotation when configured.
3. **Active SQL path in `config/test.yaml` with non-interfering ceilings:** `settings.http_rate_limit.enabled: true` across **all three** environments (`development`, `test`, `production`), with `per_minute: 10000, burst: 10000` in `config/test.yaml` so every existing integration test exercises the real `UNLOGGED TABLE http_rate_limits` query path without false `429`s, while `tests/requests/http_rate_limits.rs` overrides `AppSettings` in `ctx.shared_store` to test exact production budgets and `Retry-After` math.

---

## 2. Backend schema, SQL & cryptographic contracts

### 2.1. Migration: `UNLOGGED TABLE http_rate_limits` (`migration/src/m20261903_000001_add_http_rate_limits.rs`)

Generate via `cargo loco generate migration add_http_rate_limits` (placed at the end of `Migrator::migrations()` in `migration/src/lib.rs`). Omit manual `BEGIN` / `COMMIT` and lead with `SET LOCAL lock_timeout = '5s';`:

```sql
SET LOCAL lock_timeout = '5s';

CREATE UNLOGGED TABLE http_rate_limits (
  bucket_key VARCHAR(160) PRIMARY KEY,
  tokens     DOUBLE PRECISION NOT NULL,
  updated_at TIMESTAMPTZ NOT NULL,
  expires_at TIMESTAMPTZ NOT NULL,
  CONSTRAINT ck_http_rate_limits_bucket_key_len
    CHECK (char_length(bucket_key) BETWEEN 3 AND 160),
  CONSTRAINT ck_http_rate_limits_tokens_bounds
    CHECK (
      tokens NOT IN (
        'NaN'::double precision,
        'Infinity'::double precision,
        '-Infinity'::double precision
      )
      AND tokens >= 0.0
    )
);

CREATE INDEX ix_http_rate_limits_expires
  ON http_rate_limits (expires_at);
```

- **`down` migration (disposable/dev databases only):** `DROP TABLE IF EXISTS http_rate_limits;`.
- **PostgreSQL 17 role verification (`deploy/postgres/{roles,harden}.sql`):**
  - `app_owner` (`NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION`, owner of `public` schema) executes `CREATE UNLOGGED TABLE` with zero superuser privileges.
  - `ALTER DEFAULT PRIVILEGES FOR ROLE app_owner IN SCHEMA public GRANT SELECT, INSERT, UPDATE, DELETE ON TABLES TO app_runtime;` (`roles.sql:30-31`) automatically grants `SELECT, INSERT, UPDATE, DELETE` to `app_runtime`.
  - Update the header comment in `deploy/postgres/harden.sql` (lines 3–5) to document `http_rate_limits` alongside `outbox_events` and `email_notifications` as runtime-purged tables (**no `REVOKE DELETE` on `http_rate_limits`**).
  - Add `truncate_table(&ctx.db, http_rate_limits::Entity).await?;` at the top of `App::truncate` in `src/app.rs` (line 173).

### 2.2. Cryptographic Key Blinding & `RemoteIP` Normalization (`src/services/http_rate_limit.rs`)

1. **Subkey derivation (`Hooks::after_context` in `src/app.rs`):**
   - Construct `HttpRateLimiter` once at boot and store `Arc<HttpRateLimiter>` in `ctx.shared_store`:
     ```rust
     type HmacSha256 = hmac::Hmac<sha2::Sha256>;
     const SUBKEY_DOMAIN_TAG: &[u8] = b"fcaj-http-rl-v1:subkey";

     pub struct HttpRateLimiter {
         subkey: [u8; 32],
         rate_limited_total: std::sync::atomic::AtomicU64,
     }
     ```
   - `master_secret`: `settings.http_rate_limit.key_secret.expose()` if non-empty, else `settings.notifications.unsubscribe_token_secret.expose()`.
   - `subkey = HMAC-SHA256(master_secret, SUBKEY_DOMAIN_TAG)` (`[u8; 32]`).
2. **Blinded bucket key constructors (all `<= 160` ASCII chars, zero PII):**
   - **Canonical IP (`canonical_ip_tag(ip: RemoteIP) -> Option<String>`):**
     - `RemoteIP::Forwarded(addr) | RemoteIP::Socket(addr)`:
       - Unwrap IPv4-mapped IPv6 (`::ffff:a.b.c.d`) via `match addr { IpAddr::V4(v4) => IpAddr::V4(v4), IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(IpAddr::V6(v6), IpAddr::V4) }`.
       - For `IpAddr::V4(v4)`: `"v4:{v4}"` (e.g., `"v4:203.0.113.7"`).
       - For `IpAddr::V6(v6)`: if `v6.is_loopback()` (`::1`), `"v6:::1"`; otherwise zero octets `8..16` (`let mut oct = v6.octets(); oct[8..16].fill(0); format!("v6net64:{}/64", Ipv6Addr::from(oct))`) so SLAAC privacy-address rotation within one `/64` cannot bypass IP limits.
     - `RemoteIP::None`: returns `None`. When `settings.http_rate_limit.enforce_unresolved_ip` is `true` (default `true` in `production.yaml`, `false` in `development.yaml`/`test.yaml`), maps to `"ip:unresolved"` (emitting a rate-limited `tracing::warn!` that `RemoteIP` was unresolved); when `false`, skips `ip_hmac` checks for in-process test callers without `X-Forwarded-For` while still enforcing `email_hmac` and `user:<id>` buckets.
   - **`ip_bucket_key(&self, canonical_ip: &str, scope: RateLimitScope) -> String`:**
     - `tag = HMAC-SHA256(&self.subkey, format!("ip:{canonical_ip}").as_bytes())` -> `hex32 = hex::encode(&tag[..16])` -> `format!("ip_hmac:{hex32}:{}", scope.as_str())`.
   - **`email_bucket_key(&self, email: &str, scope: RateLimitScope) -> String`:**
     - Normalizes `let norm = email.trim().to_lowercase();` -> `tag = HMAC-SHA256(&self.subkey, format!("email:{norm}").as_bytes())` -> `hex32 = hex::encode(&tag[..16])` -> `format!("email_hmac:{hex32}:{}", scope.as_str())`.
   - **`user_bucket_key(user_id: i64, scope: RateLimitScope) -> String`:**
     - `format!("user:{user_id}:{}", scope.as_str())` (`actor.id` is an internal `BIGINT`, never PII).

### 2.3. Single-Round-Trip Atomic Token Bucket & Penalty `peek` SQL (`src/models/http_rate_limits.rs`)

Given `BucketRule { per_minute: u32, burst: u32 }`:
- `rate_per_sec = f64::from(rule.per_minute.max(1)) / 60.0`
- `burst = f64::from(rule.burst.max(1))`
- `ttl_secs = (burst / rate_per_sec).ceil().max(60.0) + 60.0` (once idle for `burst / rate_per_sec`, the bucket has refilled to full `burst`, so expiring it thereafter loses zero state).

1. **`Model::check_and_consume(db, bucket_key, rate_per_sec, burst, ttl_secs) -> Result<BucketVerdict, AppError>` (`BucketVerdict { allowed: bool, retry_after_secs: u64 }`):**
   Executes in **1 single SQL round-trip** with zero WAL writes and **zero dead tuples on rejected floods**:
   ```sql
   WITH clock AS MATERIALIZED (
     SELECT clock_timestamp() AS ts
   ),
   attempt AS (
     INSERT INTO http_rate_limits (bucket_key, tokens, updated_at, expires_at)
     SELECT
       $1::varchar,
       GREATEST(0.0, $3::double precision - 1.0),
       clock.ts,
       clock.ts + make_interval(secs => $4::double precision)
     FROM clock
     ON CONFLICT (bucket_key) DO UPDATE
        SET tokens = GREATEST(
              0.0,
              LEAST(
                $3::double precision,
                CASE
                  WHEN http_rate_limits.expires_at <= (SELECT ts FROM clock) THEN $3::double precision
                  ELSE http_rate_limits.tokens
                       + GREATEST(0.0, EXTRACT(EPOCH FROM ((SELECT ts FROM clock) - http_rate_limits.updated_at)))
                         * $2::double precision
                END
              ) - 1.0
            ),
            updated_at = GREATEST(http_rate_limits.updated_at, (SELECT ts FROM clock)),
            expires_at = GREATEST(http_rate_limits.updated_at, (SELECT ts FROM clock))
                         + make_interval(secs => $4::double precision)
      WHERE LEAST(
              $3::double precision,
              CASE
                WHEN http_rate_limits.expires_at <= (SELECT ts FROM clock) THEN $3::double precision
                ELSE http_rate_limits.tokens
                     + GREATEST(0.0, EXTRACT(EPOCH FROM ((SELECT ts FROM clock) - http_rate_limits.updated_at)))
                       * $2::double precision
              END
            ) >= 1.0
     RETURNING tokens
   )
   SELECT
     EXISTS (SELECT 1 FROM attempt) AS allowed,
     CASE
       WHEN EXISTS (SELECT 1 FROM attempt) THEN 0::bigint
       ELSE COALESCE(
         (
           SELECT GREATEST(
             1::bigint,
             CEIL(
               GREATEST(
                 0.0,
                 1.0 - LEAST(
                   $3::double precision,
                   http_rate_limits.tokens
                     + GREATEST(0.0, EXTRACT(EPOCH FROM (clock.ts - http_rate_limits.updated_at)))
                       * $2::double precision
                 )
               ) / $2::double precision
             )::bigint
           )
           FROM http_rate_limits, clock
           WHERE http_rate_limits.bucket_key = $1::varchar
         ),
         GREATEST(1::bigint, CEIL(1.0 / $2::double precision)::bigint)
       )
     END AS retry_after_secs
   ```
   - **Concurrency & MVCC correctness:**
     - `WITH clock AS MATERIALIZED (SELECT clock_timestamp() AS ts)` samples real wall-clock time once per statement, guaranteeing identical `ts` across `INSERT`, `DO UPDATE SET`, `WHERE`, and `SELECT`.
     - When `refilled >= 1.0` (or row is new / expired), `attempt` inserts or updates 1 row and returns `allowed = true, retry_after_secs = 0` without executing the `ELSE` branch.
     - When `refilled < 1.0`, `DO UPDATE ... WHERE` is `false`: **0 heap tuples are modified** (preventing HOT/B-tree bloat under a botnet flood), `allowed = false`, and the `ELSE` PK lookup computes `CEIL((1.0 - refilled) / rate)` clamped to `>= 1` (with `COALESCE(..., CEIL(1.0 / rate))` handling the exact microsecond race where a concurrent first-insert drove `tokens` to `0.0` outside the outer snapshot).

2. **`Model::peek_bucket(db, bucket_key, rate_per_sec, burst) -> Result<BucketVerdict, AppError>` (for `API-71` `checkin_invalid` pre-check):**
   - Single read-only PK `SELECT` (`0` writes): if no row exists or `expires_at <= clock_timestamp()` or `refilled >= 1.0`, returns `BucketVerdict { allowed: true, retry_after_secs: 0 }`; otherwise returns `BucketVerdict { allowed: false, retry_after_secs: ceil((1.0 - refilled) / rate).max(1) }`.

3. **`Model::record_rejection_metric(db) -> Result<(), DbErr>` & `Model::purge_expired(db, batch_size) -> Result<u64, DbErr>`:**
   - When a request is rate-limited (`429`), `HttpRateLimiter` increments both its in-memory `AtomicU64` (`rate_limited_total`) and a coarse minute-bucket counter in `http_rate_limits`:
     `bucket_key = format!("metric:rl_429:{epoch_minute}")` (`INSERT INTO http_rate_limits (bucket_key, tokens, updated_at, expires_at) VALUES ($1, 1.0, clock_timestamp(), clock_timestamp() + interval '2 hours') ON CONFLICT (bucket_key) DO UPDATE SET tokens = http_rate_limits.tokens + 1.0, updated_at = clock_timestamp()`). At most 60 `metric:rl_429:*` rows exist per hour across all replicas, giving `ops_report` exact multi-replica `http_rate_limited_1h` visibility with zero extra tables and zero WAL writes. (Best-effort: metric upsert errors log a `debug` event and never turn a `429` into a `500`.)
   - `Model::purge_expired(db, batch_size)` loops deleting batches of `batch_size` (`1000`):
     ```sql
     DELETE FROM http_rate_limits
      WHERE bucket_key IN (
        SELECT bucket_key
          FROM http_rate_limits
         WHERE expires_at < now()
         ORDER BY expires_at ASC
         LIMIT $1::bigint
         FOR UPDATE SKIP LOCKED
      )
     ```

### 2.4. `API-71` Pre-Lock Credential Existence Check (`src/models/event_check_ins.rs`)

In `src/models/event_check_ins.rs` (`Model::admit_with_receipt_at`, lines 367–394):
1. Add a reusable unlocked pre-check helper supporting canonical ticket codes (used by both `CheckInMethod::Qr` and `CheckInMethod::Manual` today) as well as participation/registration UUIDs (`CheckInCredentialRef::RegistrationPid(Uuid)` for future/companion check-in flows):
   ```rust
   pub enum CheckInCredentialRef<'a> {
       TicketCode(&'a str),
       RegistrationPid(Uuid),
   }

   /// Fast unlocked existence check executed BEFORE `begin_locking_tx` / `events FOR UPDATE`
   /// so guessed or wrong-event credentials return `404` (`NotFound` or `TicketNotFound`)
   /// without contending on the hot `events` exclusive row lock during door check-in.
   pub async fn precheck_credential_exists_unlocked<C: ConnectionTrait>(
       db: &C,
       event_pid: Uuid,
       credential: CheckInCredentialRef<'_>,
   ) -> Result<(), AppError>
   ```
   - For `CheckInCredentialRef::TicketCode(ticket_code)`:
     ```sql
     SELECT
       EXISTS (
         SELECT 1
           FROM event_tickets et
           INNER JOIN event_participations ep ON ep.id = et.participation_id
          WHERE et.ticket_code = $2::varchar
            AND ep.event_id = e.id
       ) AS matched
     FROM events e
     WHERE e.pid = $1::uuid
     ```
   - For `CheckInCredentialRef::RegistrationPid(reg_pid)`:
     ```sql
     SELECT
       EXISTS (
         SELECT 1
           FROM event_participations ep
          WHERE ep.pid = $2::uuid
            AND ep.event_id = e.id
       ) AS matched
     FROM events e
     WHERE e.pid = $1::uuid
     ```
   - Outcome mapping (preserving 100% identical error codes & precedence to lines 380–393):
     - `None` (`event_pid` does not exist in `events`) -> `Err(AppError::NotFound)` (`404 not_found`).
     - `Some(false)` (event exists, but credential does not exist or belongs to another event) -> `Err(AppError::TicketNotFound)` (`404 ticket_not_found`).
     - `Some(true)` -> proceed into `let tx = begin_locking_tx(db).await?;` and acquire locks in the **unchanged canonical global lock order**: `events FOR UPDATE` → `event_participations FOR UPDATE` → detail row (`attendee_applications` / `speaker_submissions`) `FOR UPDATE` → *(Finding 23 `event_staff_assignments FOR SHARE` when present)* → `users FOR SHARE` (`sorted_unique_pair`) → live eligibility & `[starts_at - 2h, ends_at)` window check → `event_check_ins` insert.

### 2.5. Settings & Boot Validation (`src/settings.rs` & `config/{development,test,production}.yaml`)

Add `#[serde(default)] pub http_rate_limit: HttpRateLimitSettings` to `AppSettings`:

```rust
pub const MIN_RATE_LIMIT_SECRET_LEN: usize = 16;
pub const MIN_PRODUCTION_RATE_LIMIT_SECRET_LEN: usize = 32;
pub const MAX_BUCKET_PER_MINUTE: u32 = 100_000;
pub const MAX_BUCKET_BURST: u32 = 100_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct BucketRule {
    pub per_minute: u32,
    pub burst: u32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct HttpRateLimitSettings {
    pub enabled: bool,
    /// Optional dedicated HMAC secret (`RATE_LIMIT_KEY_SECRET`); empty falls back to
    /// `settings.notifications.unsubscribe_token_secret` with `"fcaj-http-rl-v1:subkey"` domain separation.
    pub key_secret: Secret,
    /// True in production: maps `RemoteIP::None` to a shared fallback bucket + warning log.
    pub enforce_unresolved_ip: bool,
    pub auth_ip: BucketRule,
    pub auth_email: BucketRule,
    pub auth_token_ip: BucketRule,
    pub public_unsubscribe_ip: BucketRule,
    pub sensitive_account: BucketRule,
    pub profile_write: BucketRule,
    pub registration_write: BucketRule,
    pub submission_write: BucketRule,
    pub feedback_write: BucketRule,
    pub checkin_scan: BucketRule,
    pub checkin_invalid: BucketRule,
}
```

- **Boot validation (`HttpRateLimitSettings::validate` & `enforce_production`):**
  - Every `BucketRule` requires `1..=MAX_BUCKET_PER_MINUTE` and `1..=MAX_BUCKET_BURST` (failing boot with `"settings.http_rate_limit.<rule>.per_minute must be between 1 and 100000"`).
  - If `!key_secret.expose().is_empty()`, require `>= 16` bytes in `validate()` and `>= 32` bytes in `production_findings()` (`"RATE_LIMIT_KEY_SECRET is shorter than 32 bytes"`), never echoing the secret value.
  - In `enforce_production` (`src/settings.rs:863`), require `settings.http_rate_limit.enabled == true` and `settings.http_rate_limit.enforce_unresolved_ip == true` so production cannot accidentally boot with app-layer rate limiting disabled.
- **Environment YAML files:**
  - `config/production.yaml`: `enabled: true`, `enforce_unresolved_ip: true`, `key_secret: <%= get_env(name="RATE_LIMIT_KEY_SECRET", default="") %>`, and exact budget matrix values from §1.
  - `config/development.yaml`: add `remote_ip: { enable: true, source: ConnectInfo }` under `server.middlewares`; `http_rate_limit` with `enabled: true`, `enforce_unresolved_ip: false`, and exact budget matrix values from §1.
  - `config/test.yaml`: `enabled: true`, `enforce_unresolved_ip: false`, and `per_minute: 10000, burst: 10000` on all scopes so existing request suites exercise the real `UNLOGGED TABLE http_rate_limits` code path with zero false `429`s.

### 2.6. Observability (`src/services/ops.rs`) & Retention (`src/tasks/purge_history.rs`)

- **`OpsSnapshot` (`src/services/ops.rs`):**
  - Add `pub http_rate_limited_1h: i64` and `pub http_rate_limit_active_buckets: i64` (informational gauges; do **not** add to `OpsSnapshot::breaches()` so external `429` bot traffic never fails deployment health gates in `deploy/release.sh`).
  - Query in `ops::collect_snapshot`:
    ```sql
    SELECT
      COALESCE(SUM(tokens)::bigint, 0) FILTER (
        WHERE bucket_key LIKE 'metric:rl_429:%'
          AND updated_at > now() - interval '1 hour'
      ) AS http_rate_limited_1h,
      COUNT(*) FILTER (
        WHERE bucket_key NOT LIKE 'metric:%'
          AND expires_at > now()
      ) AS http_rate_limit_active_buckets
    FROM http_rate_limits
    ```
  - Also expose `HttpRateLimiter::rate_limited_total(&self) -> u64` (`Ordering::Relaxed`) for Wave 4 Plan 26's Prometheus `GET /_metrics` exporter.
- **`PurgeHistory` (`src/tasks/purge_history.rs`):**
  - Keep `purge(&ctx.db, &settings.notifications, PURGE_BATCH_SIZE)` signature intact for existing callers/tests, and call `let http_rate_limits = crate::models::http_rate_limits::Model::purge_expired(&app_context.db, PURGE_BATCH_SIZE).await?;` in `PurgeHistory::run`, logging `http_rate_limits` alongside `outbox_events` and `email_notifications`.

---

## 3. HTTP `429 Retry-After` response & Nginx edge coordination contracts

### 3.1. Axum `RateLimitExceeded` Response & `after_routes` Safety Net

1. **`RateLimitExceeded` (`src/services/http_rate_limit.rs`):**
   ```rust
   pub const RATE_LIMITED_ERROR_CODE: &str = "rate_limited";
   pub const RATE_LIMITED_DESCRIPTION: &str =
       "Bạn thao tác quá nhanh. Vui lòng chờ một lát rồi thử lại.";

   #[derive(Debug, Clone, Copy, PartialEq, Eq)]
   pub struct RateLimitExceeded {
       pub scope: RateLimitScope,
       pub retry_after_secs: u64,
   }

   impl axum::response::IntoResponse for RateLimitExceeded {
       fn into_response(self) -> axum::response::Response {
           let secs = self.retry_after_secs.max(1);
           let mut resp = (
               axum::http::StatusCode::TOO_MANY_REQUESTS,
               axum::Json(serde_json::json!({
                   "error": RATE_LIMITED_ERROR_CODE,
                   "description": RATE_LIMITED_DESCRIPTION,
               })),
           )
               .into_response();
           if let Ok(val) = axum::http::HeaderValue::from_str(&secs.to_string()) {
               resp.headers_mut()
                   .insert(axum::http::header::RETRY_AFTER, val);
           }
           resp.headers_mut().insert(
               axum::http::header::CACHE_CONTROL,
               axum::http::HeaderValue::from_static("no-store"),
           );
           resp
       }
   }
   ```
2. **Ergonomic controller helpers (`src/services/http_rate_limit.rs`):**
   - `check_ip(ctx, ip: RemoteIP, scope: RateLimitScope) -> Result<Option<Response>, AppError>`
   - `check_auth_ip_and_email(ctx, ip: RemoteIP, email: &str, email_scope: RateLimitScope) -> Result<Option<Response>, AppError>` (checks `AuthIp` first, then `email_scope` — if either rejects, logs `INFO` without PII, records `metric:rl_429`, and returns `Ok(Some(exceeded.into_response()))`)
   - `check_auth_ip_and_token(ctx, ip: RemoteIP) -> Result<Option<Response>, AppError>` (checks `AuthIp`, then `AuthTokenIp`)
   - `check_user(ctx, user_id: i64, scope: RateLimitScope) -> Result<Option<Response>, AppError>`
   - `check_checkin_pre_admit(ctx, user_id: i64) -> Result<Option<Response>, AppError>` (consumes `CheckinScan` `120/min`, then `peek`s `CheckinInvalid` `20/min`)
   - `record_checkin_invalid_credential(ctx, user_id: i64) -> Result<Option<Response>, AppError>` (called in `admin_check_ins::create` ONLY when `CheckInParams::into_normalized` fails or `CheckInModel::admit_for_view` returns `Err(AppError::TicketNotFound)`: consumes 1 token from `CheckinInvalid`; if depleted, returns `Ok(Some(429 Response))` overriding `400`/`404`, otherwise returns `Ok(None)` so the caller renders the normal `400`/`404` validation/not-found error!)
   - In controllers, a check is a single clean guard:
     ```rust
     if let Some(limited) =
         http_rate_limit::check_auth_ip_and_email(&ctx, ip, &params.email, RateLimitScope::AuthLoginEmail).await?
     {
         return Ok(limited);
     }
     ```
3. **Defense-in-depth `after_routes` mapper (`src/errors.rs:979` & `src/app.rs:114`):**
   - Extend `retry_after_on_503` (keeping its public function name or aliasing for backward compatibility) so any `StatusCode::TOO_MANY_REQUESTS` (`429`) response missing `Retry-After` receives `Retry-After: 1` and `Cache-Control: no-store`.

### 3.2. Nginx Edge Alignment (`PROXY_AUTH_RATE=60r/m`, `PROXY_AUTH_BURST=20`)

- Update defaults in all three proxy config surfaces:
  1. `deploy/docker-compose.prod.yml` (lines 334–335):
     `PROXY_AUTH_RATE: ${PROXY_AUTH_RATE:-60r/m}` and `PROXY_AUTH_BURST: ${PROXY_AUTH_BURST:-20}`
  2. `deploy/nginx/Dockerfile` (lines 8–9):
     `PROXY_AUTH_RATE=60r/m` and `PROXY_AUTH_BURST=20`
  3. `deploy/.env.prod.example` (lines 88–89):
     `PROXY_AUTH_RATE=60r/m` and `PROXY_AUTH_BURST=20` (with comment explaining Campus-NAT outer IP budget + app-layer `5/min` `email_hmac` & `user:<id>` inner enforcement)
  4. `deploy/nginx/nginx.conf.template` (lines 12, 141): update header comment to `60 r/min with burst 20` and set `@rate_limited` fallback `add_header Retry-After 2 always;`.
- **Verified Nginx header pass-through:** Because `proxy_intercept_errors` is `off` in `nginx.conf.template` and `deploy/nginx/api-headers.conf` hides only `Strict-Transport-Security` and `Cache-Control` (re-emitting `Cache-Control: no-store` with `always`), upstream Axum `429` JSON bodies and dynamic `Retry-After: <seconds>` headers reach the browser intact without being overwritten by `@rate_limited`.

### 3.3. Frontend `429 Retry-After` Error Formatting (`frontend/src/lib/errors.ts`)

- In `frontend/src/lib/errors.ts`:
  - Update `getFriendlyErrorMessage(err)` so when `err instanceof ApiError && err.status === 429 && typeof err.retryAfterSeconds === 'number' && Number.isFinite(err.retryAfterSeconds) && err.retryAfterSeconds > 0`, it returns `${base} Vui lòng thử lại sau ${Math.ceil(err.retryAfterSeconds)} giây.`.
  - Update `getCheckInErrorMessage(err)` (lines 397–406) to append `Vui lòng thử lại sau ... giây.` **only** for non-`429` errors carrying `retryAfterSeconds` (such as `503`), preventing duplicate countdown sentences on `429` check-in errors.

---

## 4. Cross-wave compatibility notes

- **Wave 2 Plan 8 (`API-87..90` verified email change & account deactivation):** `API-87..90` check current password via Argon2id and plug directly into `RateLimitScope::SensitiveAccount` (`5/min`, `burst = 3`).
- **Wave 3 Plan 19 (Admin TOTP MFA):** TOTP verification endpoints can share `auth_ip` + `sensitive_account` (`5/min`, `burst = 3`) using `HttpRateLimiter`.
- **Wave 3 Plan 22 (`API-112` RFC 8058 one-click unsubscribe):** Shares `RateLimitScope::PublicUnsubscribeIp` (`30/min`, `burst = 15`) alongside `API-13`.
- **Wave 4 Plan 23 (`event_staff_assignments` — `check_in_staff`):** `check_checkin_pre_admit` and `record_checkin_invalid_credential` key on `actor.id`, automatically protecting `API-71` whether called by a global `Admin` or a scoped student `check_in_staff` volunteer; `precheck_credential_exists_unlocked` runs before any lock acquisition so volunteers scanning wrong tickets never block `events FOR UPDATE`.
- **Wave 4 Plan 26 (OpenMetrics `GET /_metrics`):** Consumes `OpsSnapshot.http_rate_limited_1h`, `OpsSnapshot.http_rate_limit_active_buckets`, and `HttpRateLimiter::rate_limited_total()`.
- **Wave 4 Plan 27 (`API-126` public certificate verify) & Plan 30 (`API-130` offline check-in batch sync):** `API-126` can call `check_ip(..., RateLimitScope::PublicCertificateVerify)` if desired, and `API-130` batch sync invokes `CheckInModel::admit` inside savepoints without per-item HTTP handler overhead while benefiting from `precheck_credential_exists_unlocked`.

---

## 5. File and interface map

| File | Planned change |
|---|---|
| `migration/src/m20261903_000001_add_http_rate_limits.rs` & `migration/src/lib.rs` | Create `UNLOGGED TABLE http_rate_limits` (`bucket_key`, `tokens`, `updated_at`, `expires_at`, finite/non-negative `CHECK`s) + `ix_http_rate_limits_expires` under `SET LOCAL lock_timeout = '5s';`. |
| `src/models/_entities/http_rate_limits.rs`, `src/models/_entities/{mod,prelude}.rs`, `src/models/http_rate_limits.rs` & `src/models/mod.rs` | Generated SeaORM entity + `Model::{check_and_consume, peek_bucket, record_rejection_metric, purge_expired}` atomic SQL methods. |
| `src/models/event_check_ins.rs` | Add `CheckInCredentialRef` + `Model::precheck_credential_exists_unlocked` and call it in `Model::admit_with_receipt_at` **before** `begin_locking_tx` / `events::Model::find_by_pid_for_update`. |
| `src/settings.rs` & `config/{development,test,production}.yaml` | Add `BucketRule` and `HttpRateLimitSettings` to `AppSettings` + boot/production validation; enable `remote_ip: { enable: true, source: ConnectInfo }` in `config/development.yaml`. |
| `src/services/http_rate_limit.rs` & `src/services/mod.rs` | Implement `HttpRateLimiter` (`Hmac<Sha256>` subkey derivation, IPv4 + IPv6 `/64` canonicalization, `email_hmac` / `ip_hmac` / `user` bucket keys, `RateLimitScope`, `RateLimitExceeded` `IntoResponse`, and controller guard helpers). |
| `src/app.rs`, `src/client_ip.rs` & `src/errors.rs` | Register `Arc<HttpRateLimiter>` in `Hooks::after_context`, add `http_rate_limits::Entity` to `App::truncate`, update `src/client_ip.rs` doc comment, and add `429` header fallback to `retry_after_on_503` in `src/errors.rs`. |
| `src/controllers/{auth,me,notification_preferences,registrations,speaker_submissions,feedback,admin_check_ins}.rs` | Wire `http_rate_limit` guards across `API-01..06`, `API-09..10`, `API-12..13`, `API-17`, `API-20..21`, `API-24..25`, `API-58..59`, `API-65`, `API-71` (scan + invalid-credential penalty), `API-74`, and `API-79..80`. |
| `src/tasks/purge_history.rs` & `src/services/ops.rs` | Prune expired `http_rate_limits` batches in `PurgeHistory::run`; add `http_rate_limited_1h` and `http_rate_limit_active_buckets` to `OpsSnapshot`. |
| `deploy/postgres/harden.sql`, `deploy/docker-compose.prod.yml`, `deploy/nginx/Dockerfile`, `deploy/nginx/nginx.conf.template` & `deploy/.env.prod.example` | Document `http_rate_limits` runtime purge in `harden.sql` comment (keeping `DELETE` granted to `app_runtime`); raise `PROXY_AUTH_RATE` (`10r/m → 60r/m`) and `PROXY_AUTH_BURST` (`5 → 20`). |
| `tests/requests/http_rate_limits.rs` (registered in `tests/requests/mod.rs`) & `tests/queue/db_roles.rs` | End-to-end tests for token-bucket math, HMAC PII non-storage, Campus-NAT fairness (50 users on 1 IP), multi-IP botnet blocking per target email, Argon2 zero-call on `429`, `API-71` pre-lock zero-contention while `events` is `FOR UPDATE` locked by another tx, `Retry-After` + `Cache-Control: no-store`, `purge_history`, `ops_report`, and `app_owner`/`app_runtime` PG17 role verification. |
| `frontend/src/lib/errors.ts` & `frontend/src/lib/errors.test.ts` | Format `Retry-After` countdown on `429` in `getFriendlyErrorMessage` without duplicating the suffix in `getCheckInErrorMessage`, plus unit tests. |

---

## 6. Implementation tasks

### Task 1: `UNLOGGED TABLE http_rate_limits` migration, SeaORM model, PG17 role check & settings

**Files:**
- Create: `migration/src/m20261903_000001_add_http_rate_limits.rs`, `src/models/_entities/http_rate_limits.rs`, `src/models/http_rate_limits.rs`
- Modify: `migration/src/lib.rs`, `src/models/_entities/{mod,prelude}.rs`, `src/models/mod.rs`, `src/settings.rs`, `config/{development,test,production}.yaml`, `src/app.rs`, `deploy/postgres/harden.sql`, `tests/queue/db_roles.rs`

- [ ] **Step 1: Generate migration (`cargo loco generate migration add_http_rate_limits`), write `UNLOGGED TABLE` `up`/`down` SQL (no `BEGIN`/`COMMIT`, `SET LOCAL lock_timeout = '5s';`), apply migration, and regenerate entities (`cargo loco db entities`).**
- [ ] **Step 2: Write failing unit, model concurrency, and PG17 role tests:**
  - In `src/settings.rs`: test `HttpRateLimitSettings::validate` (`per_minute == 0`, `burst == 0`, short `key_secret`) and `enforce_production` (`enabled == false`, `enforce_unresolved_ip == false`, `key_secret` `< 32` chars).
  - In `src/models/http_rate_limits.rs` (or `tests/models/`): test `Model::check_and_consume` single-round-trip burst depletion, refill recovery, expired-row reset, concurrent multi-task barrier contention on the same `bucket_key` (asserting exact `burst` permits granted and accurate `retry_after_secs >= 1`), `Model::peek_bucket` zero-write behavior, and `Model::purge_expired` batch deletion (`FOR UPDATE SKIP LOCKED`).
  - In `tests/queue/db_roles.rs`: verify `NOSUPERUSER` `app_owner` creates `UNLOGGED TABLE http_rate_limits` (`pg_class.relpersistence = 'u'`), and `app_runtime` CAN `INSERT ... ON CONFLICT DO UPDATE`, `SELECT`, and `DELETE` expired rows on `public.http_rate_limits`.
- [ ] **Step 3: Implement `HttpRateLimitSettings`, `http_rate_limits::Model` methods, `App::truncate` wiring, and `harden.sql` comment update.**
- [ ] **Step 4: Run `cargo test --lib settings`, `cargo test --lib http_rate_limits`, and `cargo test --test mod queue::db_roles`** and verify green.

### Task 2: `HttpRateLimiter` HMAC blinding, `429 Retry-After` response wiring & `API-71` pre-lock guard

**Files:**
- Create: `src/services/http_rate_limit.rs`
- Modify: `src/services/mod.rs`, `src/app.rs`, `src/client_ip.rs`, `src/errors.rs`, `src/models/event_check_ins.rs`, `src/tasks/purge_history.rs`, `src/services/ops.rs`

- [ ] **Step 1: Write failing unit & DB lock-contention tests:**
  - In `src/services/http_rate_limit.rs`: verify domain-separated HMAC subkey derivation, IPv4 & IPv4-mapped-IPv6 equivalence (`::ffff:203.0.113.7 == 203.0.113.7`), IPv6 `/64` prefix normalization (`2001:db8:abcd:1234::1` and `2001:db8:abcd:1234:9999::2` map to the same `ip_hmac`, while `2001:db8:abcd:1235::1` maps to a distinct `ip_hmac`), email normalization, and `RateLimitExceeded::into_response` headers (`429`, `Retry-After`, `Cache-Control: no-store`).
  - In `tests/requests/admin_check_ins.rs` (or `tests/requests/http_rate_limits.rs`): open an explicit transaction holding `SELECT * FROM events WHERE pid = $1 FOR UPDATE`, and concurrently call `CheckInModel::admit` with (a) a nonexistent `event_pid` (`Err(AppError::NotFound)`) and (b) a bogus/other-event 20-char `ticket_code` (`Err(AppError::TicketNotFound)`) — asserting **both return in `< 100ms` without waiting on the `3s` `lock_timeout` (`55P03`)**!
- [ ] **Step 2: Implement `HttpRateLimiter`, `Hooks::after_context` registration, `after_routes` `429` header fallback, `CheckInModel::precheck_credential_exists_unlocked`, `PurgeHistory::run` cleanup, and `OpsSnapshot` metrics.**
- [ ] **Step 3: Run `cargo test --lib http_rate_limit`, `cargo test --test mod requests::admin_check_ins`, and `cargo test --test mod requests::ops_report`** and verify green.

### Task 3: Controller endpoint integration, Nginx NAT rate alignment & comprehensive HTTP suite

**Files:**
- Modify: `src/controllers/{auth,me,notification_preferences,registrations,speaker_submissions,feedback,admin_check_ins}.rs`, `deploy/docker-compose.prod.yml`, `deploy/nginx/Dockerfile`, `deploy/nginx/nginx.conf.template`, `deploy/.env.prod.example`, `tests/requests/mod.rs`
- Create: `tests/requests/http_rate_limits.rs`

- [ ] **Step 1: Write failing integration tests in `tests/requests/http_rate_limits.rs`** (using `overwrite_http_rate_limit_settings(&ctx, ...)` with production-equivalent budgets):
  1. **Campus-NAT fairness (`auth_ip: 60/min, burst: 20` + `auth_email: 5/min, burst: 3`):** 15 distinct students logging in / registering from the **same** `X-Forwarded-For: 203.0.113.50` all succeed (`200`/`202`), whereas a 4th rapid attempt against the **same** target email across 4 **different** `X-Forwarded-For` IPs returns `429` `{"error": "rate_limited", ...}` with `Retry-After` (`>= 1`) and `Cache-Control: no-store`.
  2. **Zero Argon2 CPU amplification & zero PII at rest/logs:** Reset `identity::reset_argon2_call_counts()`, trigger `429` on `register` and `login`, assert `identity::argon2_call_counts() == (0, 0)` on the `429` requests, query `SELECT bucket_key FROM http_rate_limits` to assert zero plaintext email or IP substrings exist in PostgreSQL, and assert `log_capture` contains zero email or IP strings at `INFO`/`WARN`/`ERROR`.
  3. **Sensitive account & authenticated mutation scopes (`SEC-02` `/me/password`, `API-58/59`, `API-17/65/20`, `API-21/24/25/74`, `API-79/80`, `API-13`):** Verify User A exhausting `registration_write` / `submission_write` / `feedback_write` / `sensitive_account` receives `429` + `Retry-After` while User B on the same IP remains completely unaffected (`200`/`201`/`202`).
  4. **`API-71` check-in valid vs invalid penalty bucket:** Verify an Admin scanning 15 valid tickets with `checkin_invalid = { per_minute: 20, burst: 3 }` succeeds on all 15 (`0` penalty tokens consumed), then submitting 3 bogus ticket codes returns `404 ticket_not_found` (attempts 1–3) and the 4th attempt immediately returns `429 rate_limited` + `Retry-After`.
  5. **`ops_report` & `purge_history` integration:** Assert `ops::collect_snapshot(&ctx)` reports exact `http_rate_limited_1h` count and `http_rate_limit_active_buckets > 0`, and backdating `expires_at` + running `purge_history` cleans expired rows cleanly.
  6. **Static proxy config check:** Assert `deploy/docker-compose.prod.yml`, `deploy/nginx/Dockerfile`, and `deploy/.env.prod.example` all align on `60r/m` and burst `20`.
- [ ] **Step 2: Wire controller guards and update `deploy/` proxy rate defaults.**
- [ ] **Step 3: Run `cargo test --test mod requests::http_rate_limits`, `cargo test --test mod requests::auth`, `cargo test --test mod requests::me`, and `cargo test --test mod requests::security_fixes`** and verify green.

### Task 4: Frontend `429 Retry-After` message polish & full workspace verification

**Files:**
- Modify: `frontend/src/lib/errors.ts`
- Create: `frontend/src/lib/errors.test.ts`

- [ ] **Step 1: Write failing Vitest unit tests in `frontend/src/lib/errors.test.ts`** verifying `getFriendlyErrorMessage` and `getCheckInErrorMessage` append `"Vui lòng thử lại sau X giây."` exactly once when `status === 429` and `retryAfterSeconds > 0`, fall back cleanly when `retryAfterSeconds` is `null`, and preserve `too_many_requests` (`API-54`) formatting.
- [ ] **Step 2: Update `getFriendlyErrorMessage` and `getCheckInErrorMessage` in `frontend/src/lib/errors.ts`.**
- [ ] **Step 3: Run all repository verification gates:**
  - `cargo fmt --all -- --check`
  - `cargo clippy --all-targets -- -D warnings`
  - `cargo test`
  - `npm.cmd --prefix frontend run lint`
  - `npm.cmd --prefix frontend test`
  - `npm.cmd --prefix frontend run build`

---

## 7. Completion criteria & review questions for user

Before authorizing implementation, please confirm if these details look right:

1. **Campus-NAT outer budget (`60r/m`, burst `20`) + per-email inner budget (`5/min`, burst `3`):** Raises Nginx `PROXY_AUTH_RATE` from `10r/m` (`burst=5`) to `60r/m` (`burst=20`) paired with `ip_hmac` (`60/min`, burst `20`), `email_hmac` (`5/min`, burst `3` across all IPs on `/auth/*`), and `user:<actor.id>:sensitive_account` (`5/min`, burst `3` on `/me/password` & `/me/email-ownership/*`). Confirm these default thresholds?
2. **`API-71` check-in dual-bucket (`120/min` scan + `20/min` burst `10` invalid-credential penalty) & unlocked pre-check:** Valid QR/manual ticket admissions never touch the invalid-credential bucket, while bogus/wrong-event ticket codes return `404` before `events FOR UPDATE` and trigger `429` after 10 rapid misses (`20/min` sustained). Confirm?
3. **Domain-separated HMAC subkey fallback (`RATE_LIMIT_KEY_SECRET` optional):** Derives `HMAC-SHA256(UNSUBSCRIBE_TOKEN_SECRET, "fcaj-http-rl-v1:subkey")` when `RATE_LIMIT_KEY_SECRET` is unset so existing deployments require zero new mandatory secrets while storing zero plaintext emails or IPs in `http_rate_limits`. Keep this default?
