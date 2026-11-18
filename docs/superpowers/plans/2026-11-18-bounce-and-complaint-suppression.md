# Email Hard-Bounce and Spam-Complaint Suppression Pipeline Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.
>
> **Execution boundary:** This document is a plan only. Do not implement code, run migrations, install dependencies, commit, or deploy until the user reviews this plan and explicitly authorizes execution. Resolve available equivalents of the template's skill names when implementation is requested. Do not modify `docs/SYSTEM_DESIGN.md`, `install.ps1`, `docs/superpowers/2026-11-17-feature-recommendations.md`, or any other plan file during planning.

**Goal:** Protect outbound sender reputation (Amazon SES `5%` hard-bounce and `0.1%` spam-complaint enforcement limits) by capturing synchronous `SMTP 5xx` recipient rejections and asynchronous provider bounce/complaint webhooks into a `REVOKE DELETE`-hardened suppression list (`email_suppressions`) and append-only PII-free telemetry log (`email_delivery_events`), enforcing pre-SMTP suppression across outbox fan-outs, per-recipient notifications, auth emails, and manual dispatches while giving Admins searchable visibility, safe lift controls, and 24-hour `ops_report` alerting.

**Architecture:**
1. **`REVOKE DELETE`-Safe Schema & FK Indexing:** One forward-only PostgreSQL migration creates `email_suppressions` (keyed by `email_normalized VARCHAR(320) UNIQUE`, lifted in place via `active = false` + `lifted_at` + `lifted_by` + `lift_reason`) and append-only `email_delivery_events` (deduplicated by `provider_event_id`, storing `email_sha256 CHAR(64)` instead of duplicate plaintext PII, with a partial index on `email_notification_id` so `purge_history` `DELETE FROM email_notifications` never sequentially scans delivery events), plus partial index `ix_email_notifications_message_id` correlating provider `Message-ID` values with or without `<...>` angle brackets.
2. **Zero-SSRF HMAC-SHA256 Webhook (`API-117`) & Edge Isolation:** Authenticate `POST /api/v1/webhooks/email/delivery-events` over raw request bytes (`<= 256 KiB`) using constant-time `Hmac<Sha256>` (`t=<unix_ts>,v1=<hex_mac>` over `<unix_ts>.<raw_body>`, `|now - unix_ts| <= 300s`) keyed by boot-validated `settings.mail.webhook_secret` (`>= 32` bytes when enabled in `production.yaml`), making **zero** outbound HTTP requests (`SubscribeURL` never fetched). Isolate `/api/v1/webhooks/email/delivery-events` in `deploy/nginx/nginx.conf.template` under a dedicated `zone=webhook` rate limit and `256k` body cap.
3. **Synchronous `SMTP 5xx` Capture, Pre-SMTP Gates & Admin/Ops Controls (`API-118..119`):** Record `hard_bounce` (`source = 'smtp_5xx'`) strictly on true recipient rejections (`"smtp_permanent"` and `"invalid_address"`, **never** on `"render_error"`, `"message_build_error"`, or `"mailer_not_configured"`). Enforce active `email_suppressions` checks in `outbox::{fan_out_batch_in_tx, fan_out_participants_batch_in_tx}`, `email_notifications::recheck_and_render` (`SKIP_EMAIL_SUPPRESSED = "email_suppressed"`), `auth_email::{issue_token, sweep_unsent}` (`StaleReason::EmailSuppressed`, preserving identical `202 Accepted` `/auth/*` responses for anti-enumeration), `API-48` retry, and Finding 14's `API-100`/`101` (`409 recipient_email_suppressed`). Surface `email_bounces_24h` and `email_complaints_24h` gauges and threshold breaches in `ops::collect_snapshot`, and add a `"Danh sách chặn gửi (Bounces)"` tab on `AdminNotificationsPage.tsx`.

**Tech Stack:** Existing Rust 1.95.0, Loco 1.3.1, Axum 0.8, `tower-http` 0.6 (`RequestBodyLimitLayer`), SeaORM 2.0, PostgreSQL 17, `hmac` 0.12, `sha2` 0.10, `hex` 0.4, Nginx 1.28, React 19, TypeScript, Vite, Vitest and Testing Library. Zero new Rust crates, zero new npm packages.

**Spec:** Wave 4 Finding 24 (`API-117..119`), `docs/security-review.md` (lines 79, 263, 286–289), `AGENTS.md`, `.claude/skills/loco/{SKILL,doctrine}.md`, and sections 1–7 below. Baseline references: `src/workers/{auth_email,send_email_notification}.rs`, `src/services/{auth_email,email_notifications,outbox,ops,admin_notifications}.rs`, `migration/src/m20261230_000001_notifications.rs`, `src/settings.rs`, `src/transport.rs`, `deploy/postgres/{roles,harden}.sql`, `deploy/nginx/nginx.conf.template`, `src/app.rs`, and `frontend/src/pages/admin/AdminNotificationsPage.tsx`. All new contracts in this document are **Proposed / Pending review**.

---

## Global constraints

- Follow `AGENTS.md`, `.claude/skills/loco/SKILL.md`, and `.claude/skills/loco/doctrine.md`.
- **“Generate, then edit.”** Generate scaffolding via:
  - `cargo loco generate migration add_email_suppressions_and_delivery_events`
  - `cargo loco generate controller webhooks --api`
  Replace the generated migration SQL with §2.1, register the migration at `// inject-above` in `migration/src/lib.rs`, run `cargo loco db migrate` and `cargo loco db entities`, wire routes in `src/app.rs`, and never hand-edit `src/models/_entities/` or already-applied migrations (`m2022*`..`m20261902*` or `m20261117_150421_add_event_tickets_and_check_ins`).
- **“Use the batteries.”** Add zero Cargo crates and zero npm packages. Reuse `hmac = "0.12"`, `sha2 = "0.10"`, `hex = "0.4"`, `tower_http::limit::RequestBodyLimitLayer`, `RequireAdmin`, `ValidJson`, `ValidQuery`, `PageParams`, `fetch_page`, `begin_locking_tx`, and `AppSettings` (`ctx.config` — never `std::env::var` in application handlers/services).
- **“Fat model, slim controller.”** Place `SuppressionReason`, `SuppressionSource`, `DeliveryEventType`, `is_suppressed`, `upsert_active_in_tx`, `lift_in_tx`, `insert_event_if_new_in_tx`, and paginated/filtered queries on `src/models/{email_suppressions,email_delivery_events}.rs`; keep HMAC verification, SES/canonical payload normalization, and multi-table transaction orchestration in `src/services/email_deliverability.rs`; and keep HTTP handlers thin in `src/controllers/{webhooks,admin_notifications}.rs`.
- **Hard security, privacy & database invariants (CRITICAL):**
  1. **Zero SSRF on webhook ingestion (`docs/security-review.md:263`):** `API-117` never parses or fetches external URLs (such as SNS `SubscribeURL` or `SigningCertURL`); `reqwest` stays `[dev-dependencies]`-only. Authenticity relies strictly on pre-shared HMAC-SHA256 (`settings.mail.webhook_secret`).
  2. **Raw-bytes constant-time HMAC + replay guard:** `API-117` buffers at most `256 KiB` (`262,144` bytes) and verifies `Hmac<Sha256>::verify_slice` in constant time over `<unix_ts>.<raw_body>` **before** JSON parsing, rejecting `|now_unix - unix_ts| > settings.mail.webhook_replay_window_seconds` (`300s` default) or any signature/header mismatch with `401 invalid_webhook_signature`.
  3. **Idempotent duplicate-webhook lift safety:** `email_delivery_events` inserts with `ON CONFLICT (provider_event_id) DO NOTHING RETURNING id`. Only when a **new** `email_delivery_events` row is inserted may `API-117` upsert `email_suppressions`—guaranteeing a delayed duplicate delivery of an old `provider_event_id` can **never** re-suppress a mailbox that an Admin already lifted via `API-119`.
  4. **Strict `SMTP 5xx` classification boundary:** Auto-record `hard_bounce` (`source = 'smtp_5xx'`) **only** on `SendOutcome::Permanent("smtp_permanent" | "invalid_address")` (and `SendResult::Permanent("smtp_permanent" | "invalid_address")`)—**never** on `"render_error"`, `"message_build_error"`, `"mailer_not_configured"`, or `4xx`/timeout transient errors, so local misconfiguration or template bugs never poison `email_suppressions`.
  5. **Zero enumeration on public `/auth/*` & zero PII in logs/`email_delivery_events`:** `POST /api/v1/auth/{register,resend-verification,forgot-password}` continue returning identical `202 Accepted` responses and Argon2 timing regardless of `email_suppressions`; suppression is enforced silently inside `auth_email::{issue_token, sweep_unsent}` (`StaleReason::EmailSuppressed`). `email_delivery_events` stores only `email_sha256` (`CHAR(64)`), and `sanitize_diagnostic_code` redacts embedded email tokens (`<redacted>`) and control characters before persisting `diagnostic_code`.
  6. **Key by `email_normalized`, not `user_id`:** Suppressing `lower(btrim(email))` blocks bounces even before account verification completes **and** ensures Wave 2 Finding 8 (`API-88` verified email change) automatically restores delivery when a user switches to a new working mailbox while keeping the dead address suppressed.
  7. **Least-privilege DB hardening & child-first `App::truncate`:** Raw SQL migration omits manual `BEGIN`/`COMMIT` and starts with `SET LOCAL lock_timeout = '5s';`. `deploy/postgres/harden.sql` enforces `REVOKE DELETE ON email_suppressions FROM app_runtime;` and `REVOKE UPDATE, DELETE ON email_delivery_events FROM app_runtime;`. `App::truncate` (`src/app.rs`) truncates `email_delivery_events` before `email_notifications` and `email_suppressions` before `users`.
  8. **Strict CSP compliance (`config/production.yaml`):** Keep `Content-Security-Policy` (`style-src 'self'; script-src 'self'`) unchanged; write **zero** inline `style={{}}` attributes and zero `dangerouslySetInnerHTML` in React components.
- Future verification commands before completion: `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `npm.cmd --prefix frontend run lint`, `npm.cmd --prefix frontend test`, and `npm.cmd --prefix frontend run build`.

---

## 1. Verified baseline and scope

Inspected on 2026-11-18. Recheck before implementation.

| Existing file | Verified current behavior | Gap addressed by Finding 24 |
|---|---|---|
| `src/workers/auth_email.rs` (lines 116–225) | `classify_send` maps `Error::Smtp(e) if e.is_permanent()` to `SendOutcome::Permanent("smtp_permanent")` and `Error::ParseAddress(_)` to `SendOutcome::Permanent("invalid_address")`, logs a warning, and returns `Ok(())`; line 157 explicitly notes `"auth email accepted by SMTP (not proof of mailbox delivery)"`. | Extract recipient address before `drop(issued)`, capture sanitized 5xx diagnostic on `"smtp_permanent" \| "invalid_address"` only, and persist `hard_bounce` (`source = 'smtp_5xx'`). |
| `src/workers/send_email_notification.rs` (lines 274–348) & `src/services/email_notifications.rs` (lines 1043–1076, 1174–1192, 1317–1348) | `to_send_result` maps `"message_build_error" \| "mailer_not_configured"` to `SendResult::Permanent("render_error")` while keeping `"smtp_permanent"` and `"invalid_address"`. `fail_permanent` marks only that single `email_notifications` row `failed`; `admin_retry` (`API-48`) re-queues `failed` rows without checking suppression. | On fenced `SendResult::Permanent("smtp_permanent" \| "invalid_address")`, record `hard_bounce` (`source = 'smtp_5xx'`) + `email_delivery_events` row; reject `API-48` retry with `409 recipient_email_suppressed` while active. |
| `src/services/email_notifications.rs` (lines 230–241, 510–595) & `migration/src/m20261230_000001_notifications.rs` (lines 65–106) | `recheck_and_render` checks event status, `user_status == "active" && user_verified`, and `v1.6` ownership, with no suppression check. `email_notifications.skipped_reason` is unconstrained `varchar(64)` (`ck_email_notifications_fields` only checks `IS NOT NULL` when `skipped`), and `message_id varchar(255)` has **zero index**. | Add `ix_email_notifications_message_id` partial index and `SKIP_EMAIL_SUPPRESSED = "email_suppressed"` check in `recheck_and_render`. |
| `src/services/outbox.rs` (lines 239–252, 1043–1056) | `fan_out_batch_in_tx` (`event.published`) and `fan_out_participants_batch_in_tx` (`event.cancelled`, `event.schedule_changed`, `event.reminder_24h`) select recipients without filtering suppressed addresses. | Add `NOT EXISTS (SELECT 1 FROM email_suppressions es WHERE es.email_normalized = u.email AND es.active = true)` using `ix_email_suppressions_active`. |
| `src/services/auth_email.rs` (lines 48–77, 94–199, 225–280) & `src/controllers/auth.rs` (lines 72–118) | `issue_token` checks generation, account status, verification/ownership state, and `max_age`; `sweep_unsent` re-enqueues `*_sent_at IS NULL` requests every minute. Public `/auth/*` endpoints always return `202 Accepted`. | Add `StaleReason::EmailSuppressed` in `issue_token` and `NOT EXISTS` filter in `sweep_unsent` while keeping `/auth/*` HTTP responses untouched. |
| `src/services/ops.rs` (lines 14–125, 197–290) | `OpsSnapshot` tracks synchronous `email_failed_1h` and `email_sent_1h`, with zero visibility into `SMTP 5xx` or post-`250 OK` async bounces and spam complaints. | Add `email_bounces_24h` and `email_complaints_24h` gauges and threshold breaches (`email_bounces_24h_gt_5`, `email_complaints_24h_gt_0`). |
| `src/settings.rs` (lines 45–50, 774–920) & `src/transport.rs` (lines 313–415) | `MailSettings` has `{ from, domain }` only; `enforce_production` checks `JWT_SECRET` (`>= 64B`), `UNSUBSCRIBE_TOKEN_SECRET` (`>= 32B`), `https://` URLs, and S3 storage. | Extend `MailSettings` with `webhook_enabled`, `webhook_secret: Secret`, and `webhook_replay_window_seconds`, enforcing `>= 32` bytes in `enforce_production` when `webhook_enabled = true`. |
| `deploy/nginx/nginx.conf.template` (lines 13–15, 93–125) & `deploy/nginx/Dockerfile` (lines 6–18) | `NGINX_ENVSUBST_FILTER=^PROXY_` substitutes `PROXY_*` variables; defines `zone=auth` and `zone=api` (`client_max_body_size 1m`). | Add `zone=webhook` (`PROXY_WEBHOOK_RATE`, `PROXY_WEBHOOK_BURST`) and `location = /api/v1/webhooks/email/delivery-events` (`client_max_body_size 256k`). |
| `deploy/postgres/harden.sql` (lines 7–30), `tests/queue/db_roles.rs` & `src/app.rs` (lines 157–194) | Revokes `DELETE` on state-transition tables and `UPDATE, DELETE` on append-only audit logs for `app_runtime`; `App::truncate` truncates child tables before `email_notifications` and `users`. | Revoke `DELETE` on `email_suppressions` and `UPDATE, DELETE` on `email_delivery_events`; add both tables to `db_roles.rs` assertions and child-first `App::truncate`. |
| `src/views/notifications.rs` (lines 120–152) & `frontend/src/pages/admin/AdminNotificationsPage.tsx` | Renders a single `email_notifications` table (`API-47`/`48`) without `skipped_reason` or a suppression management tab. | Add `skipped_reason` display + a URL-synced `"Danh sách chặn gửi (Bounces)"` tab (`API-118`/`119`) with search, filters, and `LiftSuppressionModal`. |

### Proposed product defaults (for user review)

1. **Assigned API numbering (`API-117..119`):** Following `API-01..112` (Waves 1–3) and `API-113..116` (Wave 4 Plan 23 `Scoped Event Staff Roles`), this plan allocates **`API-117..119`**:
   - **`API-117`**: `POST /api/v1/webhooks/email/delivery-events`
   - **`API-118`**: `GET /api/v1/admin/email-suppressions`
   - **`API-119`**: `POST /api/v1/admin/email-suppressions/{suppression_id}/lift`
2. **Webhook disabled by default (`MAIL_WEBHOOK_ENABLED=false`) until secret is provisioned:** Local Mailpit and pure-SMTP deployments boot without requiring a webhook secret, while setting `MAIL_WEBHOOK_ENABLED=true` refuses production boot unless `MAIL_WEBHOOK_SECRET` is at least `32` bytes (`256`-bit HMAC key) and enforces a `+/- 300s` replay window.
3. **`soft_bounce` vs `hard_bounce` vs `complaint` behavior:**
   - `soft_bounce` (`Bounce` / `Transient`, e.g. temporary mailbox full): appended to `email_delivery_events` for telemetry only—does **not** permanently suppress the mailbox.
   - `hard_bounce` (`SMTP 5xx` recipient rejection or `Bounce` / `Permanent` | `Undetermined`): upserts `email_suppressions (active = true, reason = 'hard_bounce')`.
   - `complaint` (ISP spam report): upserts `email_suppressions (active = true, reason = 'complaint')` **and** sets `notification_preferences.email_enabled = false` for `event_published` on any matching `users` row (preserving `consented_at`). Even if an Admin later lifts `email_suppressions`, marketing `event_published` stays opted-out until the user explicitly re-enables it in `/me`.
4. **24-hour `ops_report` breach thresholds:** `EMAIL_COMPLAINTS_24H_THRESHOLD = 0` (`> 0` complaints in 24h triggers `"email_complaints_24h_gt_0"`) and `EMAIL_BOUNCES_24H_THRESHOLD = 5` (`> 5` hard bounces in 24h triggers `"email_bounces_24h_gt_5"`, tolerating occasional registration typos while alerting well before SES enforcement).

---

## 2. Database, webhook, SMTP capture, and pre-SMTP suppression contracts

### 2.1. Schema migration (`add_email_suppressions_and_delivery_events`)

Forward-only raw SQL migration (`migration/src/m20261118_000024_add_email_suppressions_and_delivery_events.rs`, omitting manual `BEGIN`/`COMMIT`, runnable by `NOSUPERUSER` `app_owner`):

```sql
SET LOCAL lock_timeout = '5s';

CREATE TABLE email_suppressions (
  id                BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
  pid               UUID NOT NULL,
  email_normalized  VARCHAR(320) NOT NULL,
  reason            VARCHAR(32) NOT NULL,
  source            VARCHAR(32) NOT NULL,
  diagnostic_code   VARCHAR(128) NULL,
  active            BOOLEAN NOT NULL DEFAULT true,
  suppressed_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
  lifted_at         TIMESTAMPTZ NULL,
  lifted_by         BIGINT NULL REFERENCES users(id) ON DELETE RESTRICT,
  lift_reason       VARCHAR(500) NULL,
  created_at        TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_at        TIMESTAMPTZ NOT NULL DEFAULT now(),
  CONSTRAINT uq_email_suppressions_pid UNIQUE (pid),
  CONSTRAINT uq_email_suppressions_email UNIQUE (email_normalized),
  CONSTRAINT ck_email_suppressions_email_normalized CHECK (
    char_length(email_normalized) BETWEEN 3 AND 320
    AND email_normalized = lower(btrim(email_normalized))
    AND position('@' in email_normalized) > 1
  ),
  CONSTRAINT ck_email_suppressions_reason CHECK (
    reason IN ('hard_bounce', 'complaint', 'manual_admin')
  ),
  CONSTRAINT ck_email_suppressions_source CHECK (
    source IN ('smtp_5xx', 'webhook', 'admin')
  ),
  CONSTRAINT ck_email_suppressions_diagnostic CHECK (
    diagnostic_code IS NULL OR (
      char_length(btrim(diagnostic_code)) BETWEEN 1 AND 128
      AND position(chr(10) in diagnostic_code) = 0
      AND position(chr(13) in diagnostic_code) = 0
    )
  ),
  CONSTRAINT ck_email_suppressions_lifted_state CHECK (
    (NOT active) = (lifted_at IS NOT NULL)
  ),
  CONSTRAINT ck_email_suppressions_lift_fields CHECK (
    (NOT active) = (
      lifted_by IS NOT NULL
      AND lift_reason IS NOT NULL
      AND char_length(btrim(lift_reason)) BETWEEN 3 AND 500
    )
  )
);

CREATE INDEX ix_email_suppressions_active
  ON email_suppressions (email_normalized)
  WHERE active = true;

CREATE INDEX ix_email_suppressions_suppressed_at
  ON email_suppressions (suppressed_at DESC, id DESC);

CREATE INDEX ix_email_suppressions_lifted_by
  ON email_suppressions (lifted_by)
  WHERE lifted_by IS NOT NULL;

CREATE TABLE email_delivery_events (
  id                     BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
  pid                    UUID NOT NULL,
  provider_event_id      VARCHAR(128) NOT NULL,
  event_type             VARCHAR(32) NOT NULL,
  email_sha256           CHAR(64) NOT NULL,
  email_notification_id  BIGINT NULL REFERENCES email_notifications(id) ON DELETE SET NULL,
  diagnostic_code        VARCHAR(128) NULL,
  occurred_at            TIMESTAMPTZ NOT NULL,
  created_at             TIMESTAMPTZ NOT NULL DEFAULT now(),
  CONSTRAINT uq_email_delivery_events_pid UNIQUE (pid),
  CONSTRAINT uq_email_delivery_events_provider_id UNIQUE (provider_event_id),
  CONSTRAINT ck_email_delivery_events_provider_id CHECK (
    char_length(btrim(provider_event_id)) BETWEEN 1 AND 128
  ),
  CONSTRAINT ck_email_delivery_events_type CHECK (
    event_type IN ('hard_bounce', 'soft_bounce', 'complaint')
  ),
  CONSTRAINT ck_email_delivery_events_sha256 CHECK (
    email_sha256 ~ '^[0-9a-f]{64}$'
  ),
  CONSTRAINT ck_email_delivery_events_diagnostic CHECK (
    diagnostic_code IS NULL OR (
      char_length(btrim(diagnostic_code)) BETWEEN 1 AND 128
      AND position(chr(10) in diagnostic_code) = 0
      AND position(chr(13) in diagnostic_code) = 0
    )
  )
);

-- Prevents sequential scans on email_delivery_events when purge_history batch-deletes email_notifications.
CREATE INDEX ix_email_delivery_events_notif_id
  ON email_delivery_events (email_notification_id)
  WHERE email_notification_id IS NOT NULL;

CREATE INDEX ix_email_delivery_events_created_type
  ON email_delivery_events (created_at DESC, event_type);

-- Correlates provider mail.messageId / Message-ID headers (with or without <...> brackets).
CREATE INDEX ix_email_notifications_message_id
  ON email_notifications (message_id)
  WHERE message_id IS NOT NULL;
```

`down()` (disposable dev/test DBs only, under `SET LOCAL lock_timeout = '5s';`):
```sql
DROP INDEX IF EXISTS ix_email_notifications_message_id;
DROP TABLE IF EXISTS email_delivery_events;
DROP TABLE IF EXISTS email_suppressions;
```

Hardening in `deploy/postgres/harden.sql`:
```sql
-- Wave 4 Plan 24: email_suppressions are lifted in place (never physically deleted);
-- email_delivery_events is an append-only bounce/complaint telemetry log.
REVOKE DELETE ON email_suppressions FROM app_runtime;
REVOKE UPDATE, DELETE ON email_delivery_events FROM app_runtime;
```
*(Note: When `src/tasks/purge_history.rs:31` executes `DELETE FROM email_notifications` as `app_runtime`, PostgreSQL runs the `ON DELETE SET NULL` referential action on `email_delivery_events.email_notification_id` under table owner `app_owner`'s security context using `ix_email_delivery_events_notif_id`, succeeding without granting `UPDATE` on `email_delivery_events` to `app_runtime`.)*

Child-first truncation in `src/app.rs` (`App::truncate`):
- Place `truncate_table(&ctx.db, email_delivery_events::Entity).await?;` immediately **before** `truncate_table(&ctx.db, email_notifications::Entity).await?;`.
- Place `truncate_table(&ctx.db, email_suppressions::Entity).await?;` **before** `truncate_table(&ctx.db, users::Entity).await?;`.

### 2.2. Settings & production boot enforcement (`src/settings.rs` & `config/*.yaml`)

Extend `MailSettings` in `src/settings.rs`:
```rust
pub const MIN_WEBHOOK_SECRET_LEN: usize = 16;
pub const MIN_PRODUCTION_WEBHOOK_SECRET_LEN: usize = 32;
pub const DEFAULT_WEBHOOK_REPLAY_WINDOW_SECONDS: i64 = 300;

#[derive(Debug, Clone, Deserialize)]
pub struct MailSettings {
    pub from: String,
    pub domain: String,
    #[serde(default)]
    pub webhook_enabled: bool,
    #[serde(default)]
    pub webhook_secret: Secret,
    #[serde(default = "default_webhook_replay_window_seconds")]
    pub webhook_replay_window_seconds: i64,
}
```
Validation rules:
- `MailSettings::validate(&self)` (called in `AppSettings::from_config`):
  - `(30..=900).contains(&self.webhook_replay_window_seconds)` (`"settings.mail.webhook_replay_window_seconds must be between 30 and 900"`).
  - When `self.webhook_enabled` is `true`, `self.webhook_secret.expose().len() >= MIN_WEBHOOK_SECRET_LEN` (`"settings.mail.webhook_secret must be at least 16 characters when webhook_enabled is true"`).
- `enforce_production` (`src/settings.rs:863`):
  - When `settings.mail.webhook_enabled && settings.mail.webhook_secret.expose().len() < MIN_PRODUCTION_WEBHOOK_SECRET_LEN`, append `"MAIL_WEBHOOK_SECRET is shorter than 32 bytes when MAIL_WEBHOOK_ENABLED is true"` to `findings` (never echoing secret contents).
- Config files:
  - `config/production.yaml` (`settings.mail`):
    ```yaml
    webhook_enabled: <%= get_env(name="MAIL_WEBHOOK_ENABLED", default="false") %>
    webhook_secret: "<%= get_env(name="MAIL_WEBHOOK_SECRET", default="") %>"
    webhook_replay_window_seconds: 300
    ```
  - `config/development.yaml` & `config/test.yaml`: `webhook_enabled: false`, `webhook_secret: "dev-only-fake-mail-webhook-secret-0123456789"`, `webhook_replay_window_seconds: 300`.
  - `deploy/docker-compose.prod.yml` (`x-app-env`) & `deploy/.env.prod.example`: pass `MAIL_WEBHOOK_ENABLED: ${MAIL_WEBHOOK_ENABLED:-false}` and `MAIL_WEBHOOK_SECRET: ${MAIL_WEBHOOK_SECRET:-}`.

### 2.3. Constant-time HMAC verification, PII sanitization & upsert SQL

1. **Signature & timestamp replay check (`src/services/email_deliverability.rs::verify_webhook_signature`):**
   - Accepts either:
     - Combined `X-Webhook-Signature: t=<unix_ts>,v1=<64_hex>` (with optional matching `X-Webhook-Timestamp: <unix_ts>`), **or**
     - Separate `X-Webhook-Timestamp: <unix_ts>` + `X-Webhook-Signature: v1=<64_hex>` (or bare `<64_hex>`).
     If both `t=` and `X-Webhook-Timestamp` are supplied and differ, reject immediately (`401 invalid_webhook_signature`).
   - Parse `unix_ts: i64` (strictly ASCII digits `1..=20` chars) and decode `v1` hex via `hex::decode` (`32` bytes).
   - Compute `Hmac<Sha256>` keyed with `settings.mail.webhook_secret.expose().as_bytes()` over `ts_str.as_bytes()`, `b"."`, and `&raw_body`, and verify via constant-time `mac.verify_slice(&tag_bytes)`.
   - Verify `(now_unix - unix_ts).abs() <= settings.mail.webhook_replay_window_seconds` (`300s`). Return `AppError::InvalidWebhookSignature` (`401`) on any failure.
2. **PII-safe diagnostic sanitizer (`sanitize_diagnostic_code`):**
   - Strips control characters (`clean_single_line`), case-insensitively replaces `email_normalized` and any `<local>@<domain>` token with `<redacted>`, trims, truncates to `128` Unicode scalars, and maps empty strings to `None`.
3. **`Message-ID` angle-bracket correlation (`message_id_candidates`):**
   - Given a raw provider `message_id` (from canonical `message_id`, SES `mail.commonHeaders.messageId`, `mail.headers["Message-ID"]`, or `mail.messageId`), trims whitespace/control chars and builds `[format!("<{inner}>"), inner.to_string()]` where `inner = raw.trim_start_matches('<').trim_end_matches('>')`.
   - Resolves `SELECT id FROM email_notifications WHERE message_id IN ($1::varchar, $2::varchar) ORDER BY id DESC LIMIT 1` via `ix_email_notifications_message_id`.
4. **Atomic `email_suppressions` upsert (`src/models/email_suppressions.rs::upsert_active_in_tx`):**
   ```sql
   INSERT INTO email_suppressions
     (pid, email_normalized, reason, source, diagnostic_code, active, suppressed_at,
      lifted_at, lifted_by, lift_reason, created_at, updated_at)
   VALUES ($1::uuid, $2::varchar, $3::varchar, $4::varchar, $5::varchar, true, now(),
           NULL, NULL, NULL, now(), now())
   ON CONFLICT (email_normalized) DO UPDATE
      SET reason = CASE
            WHEN email_suppressions.active AND email_suppressions.reason = 'complaint'
            THEN 'complaint'
            ELSE EXCLUDED.reason
          END,
          source = CASE
            WHEN email_suppressions.active AND email_suppressions.reason = 'complaint'
                 AND EXCLUDED.reason <> 'complaint'
            THEN email_suppressions.source
            ELSE EXCLUDED.source
          END,
          diagnostic_code = COALESCE(EXCLUDED.diagnostic_code, email_suppressions.diagnostic_code),
          active = true,
          suppressed_at = now(),
          lifted_at = NULL,
          lifted_by = NULL,
          lift_reason = NULL,
          updated_at = now()
   RETURNING *
   ```
   *(Preserves `'complaint'` severity if an already-active complaint address later receives a bounce, while cleanly re-activating any previously lifted row and satisfying `ck_email_suppressions_lifted_state` and `ck_email_suppressions_lift_fields`. Multi-recipient webhook batches sort candidate upserts by `email_normalized ASC` inside the transaction so concurrent webhooks never deadlock.)*

### 2.4. Synchronous `SMTP 5xx` capture & pre-SMTP suppression checks

1. **`AuthEmailWorker` (`src/workers/auth_email.rs`) & `SendEmailNotificationWorker` (`src/workers/send_email_notification.rs`):**
   - Add `classify_send_detailed` returning `(SendOutcome, Option<String>)` (keeping `classify_send` unchanged for existing callers/tests).
   - In `AuthEmailWorker::perform`: clone `recipient_email = issued.email.clone()` before `drop(issued)`. When `SendOutcome::Permanent(reason)` matches `"smtp_permanent" | "invalid_address"`, call `email_deliverability::record_smtp_permanent_rejection(&self.ctx.db, &recipient_email, diagnostic.as_deref(), &format!("smtp5xx:auth:{}:{}:{}", kind, user_pid, args.generation), None).await` (inserting `email_delivery_events` + upserting `email_suppressions` with `reason = 'hard_bounce'`, `source = 'smtp_5xx'`; best-effort warn without recipient PII if DB write fails). Never trigger on `"message_build_error"`, `"mailer_not_configured"`, or Tera render errors.
   - In `SendEmailNotificationWorker` (`run`): clone `recipient_email = email.to.clone()` before `drop(email)`, extend `svc::send_detailed` to carry the raw SMTP permanent text, and after fenced `svc::fail_permanent` returns `Ok(true)` for `code @ ("smtp_permanent" | "invalid_address")`, call `record_smtp_permanent_rejection(db, &recipient_email, diagnostic.as_deref(), &format!("smtp5xx:en:{}:{}", claimed.pid, attempt), Some(id)).await`. Never trigger on `Prepared::Permanent("render_error")` or `SendResult::Permanent("render_error")`.
2. **Pre-SMTP suppression enforcement across all outbound email paths:**
   - **`outbox::fan_out_batch_in_tx` (`src/services/outbox.rs:239`) & `fan_out_participants_batch_in_tx` (`src/services/outbox.rs:1043`):** Append `AND NOT EXISTS (SELECT 1 FROM email_suppressions es WHERE es.email_normalized = u.email AND es.active = true)` to the `WITH batch AS (...)` `WHERE` clause (index-only anti-join via `ix_email_suppressions_active`).
   - **`email_notifications::recheck_and_render` (`src/services/email_notifications.rs:230, 518`):** Define `pub const SKIP_EMAIL_SUPPRESSED: &str = "email_suppressed";`, project `EXISTS (SELECT 1 FROM email_suppressions es WHERE es.email_normalized = u.email AND es.active = true) AS email_suppressed` in the recipient `SELECT`, and return `Ok(Prepared::Skip(SKIP_EMAIL_SUPPRESSED))` immediately after the `user_status == "active" && verified` check.
   - **`auth_email::{issue_token, sweep_unsent}` (`src/services/auth_email.rs:48, 94, 225`):** Add `StaleReason::EmailSuppressed` (`"email_suppressed"`). In `issue_token` (under `users FOR UPDATE`), check `email_suppressions::Model::is_suppressed(&tx, &user.email).await?` and return `IssueOutcome::Stale { user_pid: Some(user.pid), reason: StaleReason::EmailSuppressed }` without minting a token or setting `*_sent_at`. In `sweep_unsent`, append `.filter(Expr::cust("NOT EXISTS (SELECT 1 FROM email_suppressions es WHERE es.email_normalized = users.email AND es.active = true)"))` to all three candidate queries (`verification`, `ownership`, `reset`) so suppressed requests never spin every minute, yet automatically recover if lifted within `auth_request_max_age_minutes`.
   - **Admin retry (`API-48`) & Finding 14 Manual Dispatch (`API-100` / `API-101`):** Add `AppError::RecipientEmailSuppressed` (`409 Conflict`, `code = "recipient_email_suppressed"`). Check active suppression on the user's current `users.email` in `email_notifications::admin_retry` (`API-48`)—and in Finding 14's `admin_manual_emails::{dispatch_operational, resend_notification}` (`API-100` single-user & `API-101`) when Finding 14 is implemented—returning `409 recipient_email_suppressed` synchronously.
3. **Operational health gauges & breaches (`src/services/ops.rs`):**
   - Add `pub email_bounces_24h: i64` and `pub email_complaints_24h: i64` to `OpsSnapshot`, queried from `email_delivery_events` (`created_at > now() - interval '24 hours'` via `ix_email_delivery_events_created_type`).
   - Add `EMAIL_BOUNCES_24H_THRESHOLD: i64 = 5` (`"email_bounces_24h_gt_5"`) and `EMAIL_COMPLAINTS_24H_THRESHOLD: i64 = 0` (`"email_complaints_24h_gt_0"`) to `OpsSnapshot::breaches()`.

---

## 3. HTTP API & Nginx contracts (`API-117..119`)

### 3.1. `API-117` — `POST /api/v1/webhooks/email/delivery-events`

- **Auth & Headers:** Unauthenticated-JWT; requires `X-Webhook-Signature: t=<unix_ts>,v1=<hex_mac>` (or `X-Webhook-Timestamp` + `X-Webhook-Signature`) and `Content-Type: application/json`; max body `256 KiB` (`RequestBodyLimitLayer::new(262_144)` + Nginx `client_max_body_size 256k`). Emits `Cache-Control: no-store`. When `settings.mail.webhook_enabled == false`, returns `404 not_found`.
- **Accepted JSON payloads (auto-detected after HMAC verification):**
  1. **Canonical batch/single payload (`1..=100` events):**
     ```json
     {
       "events": [
         {
           "provider_event_id": "ses:feedback-001:user@example.com",
           "event_type": "hard_bounce",
           "email": "user@example.com",
           "message_id": "<en-3f2e0000-0000-4000-8000-000000000001@example.com>",
           "diagnostic_code": "smtp; 550 5.1.1 User unknown",
           "occurred_at": "2026-11-18T01:15:00Z"
         }
       ]
     }
     ```
  2. **Native Amazon SES EventBridge / SES Notification JSON** (top-level or `detail` wrapper with `eventType` / `notificationType` = `"Bounce"` | `"Complaint"`, mapping `bounceType == "Transient"` -> `"soft_bounce"`, `"Permanent" | "Undetermined"` -> `"hard_bounce"`, and `"Complaint"` -> `"complaint"`, deriving deterministic per-recipient `provider_event_id = "ses:<feedbackId>:<recipient_idx>"`). Unknown/informational SES event types (e.g. `"Delivery"`, `"Send"`) are acknowledged with `200 OK` (`ignored: 1`) without error so EventBridge rules never retry needlessly.
- **Response `200 OK`:**
  ```json
  {
    "processed": 1,
    "duplicates": 0,
    "suppressed": 1,
    "ignored": 0
  }
  ```
- **Errors:** `404 not_found` (webhook disabled), `401 invalid_webhook_signature` (missing/bad HMAC or timestamp outside `+/- 300s`), `413 payload_too_large` (`> 256 KiB`), `400 invalid_request` / `400 validation_failed` (malformed JSON, empty >100 batch, invalid email).

### 3.2. Nginx edge routing (`deploy/nginx/nginx.conf.template`, `Dockerfile`, `docker-compose.prod.yml`)

- Add `PROXY_WEBHOOK_RATE=60r/m` and `PROXY_WEBHOOK_BURST=30` to `deploy/nginx/Dockerfile` (`NGINX_ENVSUBST_FILTER=^PROXY_`), `deploy/docker-compose.prod.yml` (`proxy.environment`), and `deploy/.env.prod.example`.
- In `deploy/nginx/nginx.conf.template`:
  ```nginx
  limit_req_zone $binary_remote_addr zone=webhook:5m rate=${PROXY_WEBHOOK_RATE};
  ```
  and inside `server { listen 443 ssl ... }` before `location /api/`:
  ```nginx
    # Email delivery-event webhook (API-117): isolated rate bucket + 256 KiB payload cap.
    location = /api/v1/webhooks/email/delivery-events {
        client_max_body_size 256k;
        proxy_request_buffering on;
        limit_req zone=webhook burst=${PROXY_WEBHOOK_BURST} nodelay;
        error_page 429 = @rate_limited;
        include /etc/nginx/snippets/api-headers.conf;
        proxy_pass http://api_upstream;
    }
  ```

### 3.3. `API-118` — `GET /api/v1/admin/email-suppressions` (`RequireAdmin`)

- **Query params:** `active` (`"all"` default | `"true"` | `"false"`), `reason` (`"hard_bounce"` | `"complaint"` | `"manual_admin"`), `source` (`"smtp_5xx"` | `"webhook"` | `"admin"`), `q` (`1..=254` chars substring match on `email_normalized`), `sort` (`"-suppressed_at"` default | `"suppressed_at"`), `page`, `page_size`. Emits `Cache-Control: no-store`.
- **Response `200 OK` (`ListResponse<AdminEmailSuppressionView>`):**
  ```json
  {
    "data": [
      {
        "id": "9b400000-0000-4000-8000-000000000010",
        "email": "dead.mailbox@example.com",
        "email_masked": "d***@example.com",
        "user": { "id": "8a100000-0000-4000-8000-000000000012", "name": "Nguyễn Văn An" },
        "reason": "hard_bounce",
        "source": "smtp_5xx",
        "diagnostic_code": "smtp; 550 5.1.1 <redacted> User unknown",
        "active": true,
        "suppressed_at": "2026-11-18T01:15:00Z",
        "lifted_at": null,
        "lifted_by": null,
        "lift_reason": null,
        "created_at": "2026-11-18T01:15:00Z",
        "updated_at": "2026-11-18T01:15:00Z"
      }
    ],
    "meta": { "page": 1, "page_size": 20, "total_pages": 1, "total_items": 1 }
  }
  ```
  *(Under `RequireAdmin` + `Cache-Control: no-store`, both `email` and `email_masked` are returned—matching `API-43` `AdminUserView`—so Admins can distinguish colliding masks like `lan@domain` vs `linh@domain` before lifting.)*

### 3.4. `API-119` — `POST /api/v1/admin/email-suppressions/{suppression_id}/lift` (`RequireAdmin`)

- **Request body:** `{ "lift_reason": "Người dùng đã khôi phục hộp thư trường đại học và xác nhận qua kênh hỗ trợ." }` (`single_line`, `3..=500` Unicode scalar chars).
- **Behavior:** Under `begin_locking_tx` (`email_suppressions FOR UPDATE` -> `users FOR SHARE` for `actor.id`), rejects malformed/missing `suppression_id` with `404 not_found`, rejects already-inactive rows with `409 suppression_already_lifted`, and updates in place: `active = false`, `lifted_at = now()`, `lifted_by = actor.id`, `lift_reason = params.lift_reason`, `updated_at = now()`.
- **Response `200 OK`:** Updated `AdminEmailSuppressionView` (`Cache-Control: no-store`).

---

## 4. Frontend UX contract (`AdminNotificationsPage.tsx`)

1. **URL-synced tabs (`?tab=deliveries | suppressions`) using `.tabs` / `.tab-btn` (`role="tablist"`, zero inline `style={{}}`):**
   - **Tab 1 — `Nhật ký gửi email` (`deliveries`):** Preserves existing `API-47`/`48` table and surfaces `row.skipped_reason` (added to `AdminEmailView` in `src/views/notifications.rs` and `frontend/src/types/api.ts`) in the reason/error column so `skipped` rows with `"email_suppressed"` render `"Bị bỏ qua: Hộp thư nằm trong danh sách chặn gửi"`.
   - **Tab 2 — `Danh sách chặn gửi (Bounces)` (`suppressions`):**
     - `<Card compact>` filter bar: 300ms-debounced search input (`q`, `aria-label="Tìm địa chỉ email bị chặn"`), `active` select (default `"true"` `"Đang chặn"`, `"false"` `"Đã gỡ chặn"`, `"all"` `"Tất cả"`), `reason` select, and `source` select.
     - Responsive `.table-wrap` > `.table` listing `email` (+ `<Link to="/admin/users/:id">` when `row.user` is present), `reason` `<Badge>` (`destructive` for `complaint` / `hard_bounce`, `neutral` for `manual_admin`), `source` label, sanitized `diagnostic_code`, `active` / lifted metadata (`lifted_by.name`, `lift_reason`, `lifted_at`), `suppressed_at`, and `"Gỡ chặn"` `<Button variant="outline" size="sm">` on `active` rows.
2. **`LiftSuppressionModal` (reusing `<Modal>` and `<TextareaField>`):**
   - Displays target `email`, `reason`, `source`, and `diagnostic_code`. When `reason === 'complaint'`, renders an `<Alert tone="destructive">` warning that lifting an ISP spam-complaint suppression without explicit recipient confirmation risks SES sender suspension and noting that marketing `event_published` stays disabled until the user re-consents.
   - Validates `Array.from(liftReason.trim()).length` in `3..=500` client-side, calls `POST /api/v1/admin/email-suppressions/${encodeURIComponent(id)}/lift`, displays `<Alert tone="success">`, and refreshes the table.

---

## 5. File and interface map

| File | Planned change |
|---|---|
| `migration/src/m20261118_000024_add_email_suppressions_and_delivery_events.rs` & `migration/src/lib.rs` | Raw SQL migration creating `email_suppressions`, `email_delivery_events`, and `ix_email_notifications_message_id` under `SET LOCAL lock_timeout = '5s';`. |
| `deploy/postgres/harden.sql` & `tests/queue/db_roles.rs` | `REVOKE DELETE ON email_suppressions FROM app_runtime;` + `REVOKE UPDATE, DELETE ON email_delivery_events FROM app_runtime;`; live PG17 role + `purge_history` `ON DELETE SET NULL` verification. |
| `src/models/_entities/{email_suppressions,email_delivery_events,mod,prelude}.rs` | Regenerated via `cargo loco db entities` (never hand-edited). |
| `src/models/{email_suppressions,email_delivery_events,mod}.rs` & `src/app.rs` | Domain enums, `Validatable`, `is_suppressed`, `upsert_active_in_tx`, `lift_in_tx`, `insert_event_if_new_in_tx`, filtered/paginated queries; child-first `App::truncate` + webhook route registration. |
| `src/settings.rs`, `src/transport.rs`, `src/mailers/auth.rs` (test helper), `config/{development,test,production}.yaml`, `deploy/{docker-compose.prod.yml,.env.prod.example}` | `MailSettings` webhook fields (`webhook_enabled`, `webhook_secret`, `webhook_replay_window_seconds`) + `enforce_production` `>= 32B` check. |
| `deploy/nginx/{Dockerfile,nginx.conf.template}` | `PROXY_WEBHOOK_RATE` / `PROXY_WEBHOOK_BURST` envsubst defaults + `zone=webhook` + `location = /api/v1/webhooks/email/delivery-events` (`256k` cap). |
| `src/errors.rs` | Add `InvalidWebhookSignature` (`401`), `SuppressionAlreadyLifted` (`409`), and `RecipientEmailSuppressed` (`409`). |
| `src/services/email_deliverability.rs` (new, exported in `src/services/mod.rs`) | Constant-time HMAC + timestamp verifier, canonical & SES v2 payload parser, `sanitize_diagnostic_code`, `message_id_candidates`, webhook ingestion, `record_smtp_permanent_rejection`, and Admin list/lift services. |
| `src/workers/{auth_email,send_email_notification}.rs`, `src/services/{auth_email,email_notifications,outbox,ops,admin_notifications}.rs` | Synchronous `SMTP 5xx` capture (excluding `render_error` / `mailer_not_configured`), pre-SMTP suppression checks across outbox, `recheck_and_render`, `auth_email`, and `API-48`, plus `OpsSnapshot` 24h bounce/complaint gauges & breaches. |
| `src/controllers/{webhooks,admin_notifications,mod}.rs` & `src/views/notifications.rs` | Wire `API-117` (`256 KiB` body limit), `API-118`, `API-119`, `AdminEmailSuppressionView`, and `AdminEmailView.skipped_reason`. |
| `tests/requests/email_suppressions.rs` (registered in `tests/requests/mod.rs`) & `tests/requests/ops_report.rs` | End-to-end integration tests for `API-117..119`, HMAC/replay guards, SES `<...>` correlation, `SMTP 5xx` vs `render_error`, outbox/recheck/auth pre-SMTP gates, and `ops_report` breaches. |
| `frontend/src/types/api.ts`, `frontend/src/pages/admin/AdminNotificationsPage.tsx` & `frontend/src/pages/admin/AdminNotificationsPage.test.tsx` | Add `AdminEmailSuppressionView` types, `skipped_reason` display, `"Danh sách chặn gửi (Bounces)"` tab, and `LiftSuppressionModal` + Vitest suite. |

---

## 6. Implementation tasks

### Task 1: Schema migration, SeaORM entities, `harden.sql`, and `App::truncate`

**Files:**
- Create: `migration/src/m20261118_000024_add_email_suppressions_and_delivery_events.rs`, `src/models/{email_suppressions,email_delivery_events}.rs`
- Modify: `migration/src/lib.rs`, `src/models/_entities/*` (via `cargo loco db entities`), `src/models/mod.rs`, `deploy/postgres/harden.sql`, `src/app.rs`, `tests/queue/db_roles.rs`

- [ ] **Step 1: Write failing DB/role tests** in `tests/queue/db_roles.rs` and model unit/DB tests verifying `ck_email_suppressions_lifted_state`, `ck_email_suppressions_lift_fields`, `uq_email_delivery_events_provider_id`, `app_runtime` `DELETE`/`UPDATE` revocations on `email_suppressions` and `email_delivery_events`, and `purge_history` `DELETE FROM email_notifications` setting `email_delivery_events.email_notification_id = NULL` cleanly under `app_runtime`.
- [ ] **Step 2: Generate & implement the migration, regenerate `_entities`, implement model helpers (`is_suppressed`, `upsert_active_in_tx`, `lift_in_tx`, `insert_event_if_new_in_tx`), update `harden.sql`, and wire child-first `App::truncate`.**
- [ ] **Step 3: Run `cargo test --test mod db_roles` and `cargo test --lib email_suppressions`** and verify green.

### Task 2: Webhook settings, Nginx edge wiring, and HMAC-authenticated `API-117`

**Files:**
- Create: `src/services/email_deliverability.rs`, `src/controllers/webhooks.rs`, `tests/requests/email_suppressions.rs`
- Modify: `src/settings.rs`, `src/transport.rs`, `src/mailers/auth.rs`, `src/errors.rs`, `src/services/mod.rs`, `src/controllers/mod.rs`, `src/app.rs`, `config/{development,test,production}.yaml`, `deploy/nginx/{Dockerfile,nginx.conf.template}`, `deploy/{docker-compose.prod.yml,.env.prod.example}`, `tests/requests/mod.rs`

- [ ] **Step 1: Write failing unit & integration tests** covering:
  - `MailSettings::validate` & `enforce_production` (`webhook_enabled = false` passes without secret; `webhook_enabled = true` rejects `< 32`-byte secret in production without echoing it).
  - `API-117` constant-time HMAC verification over raw bytes (`401` on wrong secret, mutated JSON whitespace after signing, `|now - ts| > 300s`, or mismatched `t=` vs `X-Webhook-Timestamp`; `413` over `256 KiB`; `404` when `webhook_enabled = false`).
  - Canonical & native SES `Bounce` / `Complaint` ingestion: correlates `email_notifications.message_id` both with and without `<...>`, sanitizes `diagnostic_code` (zero plaintext email in `email_delivery_events`), auto-disables `notification_preferences.email_enabled` on `complaint`, records `soft_bounce` without suppressing, and guarantees duplicate `provider_event_id` delivery is a no-op that never re-activates a lifted suppression.
- [ ] **Step 2: Implement `MailSettings`, Nginx `zone=webhook` + `256k` location, `email_deliverability` webhook service, and `controllers::webhooks` (`API-117`).**
- [ ] **Step 3: Run `cargo test --lib settings`, `cargo test --lib transport`, and `cargo test --test mod email_suppressions`** and verify green.

### Task 3: Synchronous `SMTP 5xx` capture, pre-SMTP suppression gates, `ops_report`, and Admin `API-118..119`

**Files:**
- Modify: `src/workers/{auth_email,send_email_notification}.rs`, `src/services/{auth_email,email_notifications,outbox,ops,admin_notifications,email_deliverability}.rs`, `src/controllers/admin_notifications.rs`, `src/views/notifications.rs`, `tests/requests/{email_suppressions,ops_report}.rs`

- [ ] **Step 1: Write failing integration tests** covering:
  - Fake SMTP `550 5.1.1` permanent rejection in both `AuthEmailWorker` and `SendEmailNotificationWorker` records `email_suppressions (reason = 'hard_bounce', source = 'smtp_5xx', active = true)` and `email_delivery_events`, whereas `"render_error"`, `"mailer_not_configured"`, and `421` transient errors write **zero** suppressions.
  - Pre-SMTP suppression enforcement: `outbox` fan-outs (`event.published`, `event.cancelled`, `event.schedule_changed`, `event.reminder_24h`) exclude suppressed emails; `recheck_and_render` skips in-flight/single-recipient rows with `skipped_reason = "email_suppressed"`; `auth_email::issue_token` returns `StaleReason::EmailSuppressed` and `sweep_unsent` skips suppressed users while `/auth/{register,resend-verification,forgot-password}` still return identical `202 Accepted`; `API-48` retry rejects suppressed targets with `409 recipient_email_suppressed`.
  - `API-118` filtering/search/pagination + `API-119` lift (`active = false`, `lifted_at`, `lifted_by`, `lift_reason` `3..=500` chars, `409 suppression_already_lifted` on double lift) restoring delivery, plus `ops::collect_snapshot` `email_bounces_24h` and `email_complaints_24h` breaches.
- [ ] **Step 2: Implement synchronous `SMTP 5xx` capture, outbox/recheck/auth/retry suppression checks, `ops::collect_snapshot` metrics, and `API-118..119`.**
- [ ] **Step 3: Run `cargo test --test mod email_suppressions`, `cargo test --test mod ops_report`, and `cargo test --test mod admin_notifications`** and verify green.

### Task 4: Frontend `"Danh sách chặn gửi (Bounces)"` tab & `LiftSuppressionModal`

**Files:**
- Create: `frontend/src/pages/admin/AdminNotificationsPage.test.tsx`
- Modify: `frontend/src/types/api.ts`, `frontend/src/pages/admin/AdminNotificationsPage.tsx`

- [ ] **Step 1: Write failing Vitest tests** in `AdminNotificationsPage.test.tsx` covering URL-synced tab switching (`deliveries` vs `suppressions`), `skipped_reason` (`"email_suppressed"`) display on the deliveries tab, debounced email search & `active`/`reason`/`source` filters on `API-118`, `LiftSuppressionModal` validation (`3..=500` chars + spam-complaint warning callout) calling `API-119`, and asserting zero inline `style` attributes.
- [ ] **Step 2: Implement `AdminEmailSuppressionView` types, `AdminNotificationsPage.tsx` tabs, and `LiftSuppressionModal`.**
- [ ] **Step 3: Run full verification gates:**
  - `cargo fmt --all -- --check`
  - `cargo clippy --all-targets -- -D warnings`
  - `cargo test`
  - `npm.cmd --prefix frontend run lint`
  - `npm.cmd --prefix frontend test`
  - `npm.cmd --prefix frontend run build`

---

## 7. Completion criteria & review questions for user

Before authorizing implementation, please confirm if these details look right:

1. **Zero-SSRF HMAC-SHA256 webhook (`API-117`, opt-in via `MAIL_WEBHOOK_ENABLED`):** Keeps `MAIL_WEBHOOK_ENABLED=false` by default for local Mailpit / pure-SMTP setups while enforcing a `>= 32`-byte `MAIL_WEBHOOK_SECRET` and `+/- 300s` replay guard in production when enabled, accepting both canonical JSON events and native Amazon SES `Bounce`/`Complaint` payloads without outbound `SubscribeURL` fetches. Confirm?
2. **Admin email visibility on `API-118` (`RequireAdmin`):** Returns both `email` and `email_masked` (under `RequireAdmin` + `Cache-Control: no-store`, matching `API-43`) so Admins can distinguish colliding masks (e.g., `lan@domain` vs `linh@domain`) before lifting a suppression, while keeping `email_delivery_events` strictly hashed (`email_sha256`). Keep this contract?
3. **24-hour `ops_report` breach thresholds:** Alerts immediately on any spam complaint (`email_complaints_24h > 0`) and on `email_bounces_24h > 5` hard bounces in 24 hours. Adjust either threshold?
