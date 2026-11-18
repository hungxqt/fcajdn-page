# OpenMetrics `/_metrics` Exporter, Tamper-Proof Backup Heartbeats, Keyset Cursors, and PostgreSQL `harden.sql` / FK-Index Remediation Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.
>
> **Execution boundary:** This document is a plan only. Do not implement code, run migrations, install dependencies, commit, or deploy until the user reviews this plan and explicitly authorizes execution. Resolve available equivalents of the template's skill names when implementation is requested. Do not modify `docs/SYSTEM_DESIGN.md`, `install.ps1`, or `docs/superpowers/plans/2026-11-17-ticket-check-in.md` during planning.

**Goal:** Close the live `deploy/postgres/harden.sql` append-only privilege gap on `event_tickets` and `event_check_ins`, eliminate sequential scans during `purge_history` and FK checks by adding 8 missing PostgreSQL B-tree indexes, make `pg_dump` RPO freshness observable and tamper-proof via an `app_owner`-only `backup_runs` table, expose a zero-crate OpenMetrics / Prometheus `GET /_metrics` endpoint with 5-second snapshot coalescing and lock-free runtime telemetry, and bound deep `OFFSET` / `COUNT(*)` cost via `MAX_PUBLIC_PAGE = 1_000` and additive keyset cursor pagination (`cursor` / `next_cursor`) on high-volume Admin feeds (`API-47`, `API-72`, and Wave 2 `API-97`).

**Architecture:**
1. **PostgreSQL Least-Privilege Remediation & Tamper-Proof `backup_runs` (`V42`):** Add `REVOKE UPDATE, DELETE ON event_tickets, event_check_ins FROM app_runtime;` to `deploy/postgres/harden.sql` (while keeping `event_feedbacks` and `speaker_session_feedbacks` at `REVOKE DELETE` only so in-window `PUT` upserts on `API-79..80` keep working). Create `backup_runs` written exclusively by `deploy/backup.sh` and `deploy/release.sh --maintenance` as `app_owner`, with `REVOKE INSERT, UPDATE, DELETE ON backup_runs FROM app_runtime;` so `app_runtime` holds `SELECT` only and a compromised API/worker process can never forge or erase backup heartbeats. Assert every static and live PostgreSQL 17 grant/revocation in `tests/queue/db_roles.rs`.
2. **8-Index FK, Retention-Purge & Sort Remediation:** Add `ix_email_notifications_outbox_event` (eliminating the 180-day sequential scan on `email_notifications` during `purge_history`'s `DELETE FROM outbox_events` `ON DELETE SET NULL`), `ix_outbox_events_processed_purge`, `ix_email_notifications_created_id`, plus the 5 unindexed FK columns (`event_check_ins.checked_in_by`, `attendee_applications.promoted_by`, `event_feedbacks.user_id`, `speaker_session_feedbacks.user_id`, `speaker_session_feedbacks.attendee_participation_id`) under `SET LOCAL lock_timeout = '5s';`, and align `src/tasks/purge_history.rs` batch `ORDER BY` clauses to walk the B-tree indexes directly.
3. **Zero-Crate Prometheus / OpenMetrics `GET /_metrics`:** Gate `/_metrics` at Nginx (`deploy/nginx/nginx.conf.template` alongside `/_(ping|health|readiness)` restricted to `127.0.0.0/8`, `::1`, and `${PROXY_HEALTH_ALLOW_CIDR}`) plus optional constant-time `Authorization: Bearer <METRICS_SCRAPE_TOKEN>` in Axum. Coalesce `ops::collect_snapshot` behind a 5-second singleflight cache (`MetricsSnapshotCache` in `ctx.shared_store`, sharing Wave 2 Plan 11's 1-connection `QueueMonitorPool` for `loco_queue.pg_loco_queue`) and export Prometheus `0.0.4` text gauges/counters for all `OpsSnapshot` metrics, `last_backup_age_seconds`, `backup_healthy`, Argon2 login semaphore permits, avatar decode semaphore permits, and lock-free `[AtomicU64]` HTTP request counters & duration buckets—with zero PII and zero high-cardinality labels.
4. **Bounded Public `OFFSET` & Keyset Cursor Pagination:** Introduce `PublicPageParams` (`MAX_PUBLIC_PAGE = 1_000`) on unauthenticated public listings (`API-14`, `API-16`) while preserving `PageParams` on authenticated endpoints, and add optional `cursor` (`URL_SAFE_NO_PAD` base64 of versioned `(scope, timestamp_micros, id)`) + `next_cursor` on `API-47` (`GET /api/v1/admin/email-notifications`), `API-72` (`GET /api/v1/admin/events/{event_id}/check-ins`), and Wave 2 `API-97` (`GET /api/v1/admin/audit-logs`), using PostgreSQL row-value comparison `(sort_ts, id) < ($1, $2)` with `LIMIT (page_size + 1)` and skipping `SELECT COUNT(*)` when `cursor` is supplied.

**Tech Stack:** Existing Rust 1.95.0, Loco 1.3.1, Axum 0.8, SeaORM 2.0, PostgreSQL 17, Nginx 1.28, Bash (`deploy/*.sh`), React 19, TypeScript, Vite, Vitest and Testing Library. Zero new Rust crates, zero new npm packages.

**Spec:** Finding 26 (Wave 4 Verified Findings Report) and sections 1–6 below. Baseline references: `deploy/postgres/{roles,harden}.sql`, `tests/queue/db_roles.rs`, `deploy/{backup,release,restore,smoke}.sh`, `deploy/nginx/nginx.conf.template`, `src/services/{ops,admin_notifications,identity,avatar_codec}.rs`, `src/models/{event_tickets,event_check_ins}.rs`, `src/tasks/{purge_history,ops_report}.rs`, `src/extractors/{listing,valid_json}.rs`, `docs/superpowers/plans/2026-11-17-ops-health-dashboard-and-admin-audit-log.md` (Wave 2 Plan 11), `AGENTS.md`, and `.claude/skills/loco/{SKILL,doctrine}.md`. All new contracts in this document are **Proposed / Pending review**.

---

## Global constraints

- Follow `AGENTS.md`, `.claude/skills/loco/SKILL.md`, and `.claude/skills/loco/doctrine.md`.
- **“Generate, then edit.”** Generate scaffolding via:
  - `cargo loco generate migration add_backup_runs_and_missing_indexes`
  - `cargo loco generate controller metrics`
  Register the migration at `// inject-above` in `migration/src/lib.rs`, run `cargo loco db migrate` and `cargo loco db entities` so `src/models/_entities/backup_runs.rs` is generated cleanly, and wire `src/models/backup_runs.rs` in `src/models/mod.rs` and `controllers::metrics::routes()` in `src/app.rs`. Never hand-edit `src/models/_entities/` and never modify already-applied migrations.
- **“Use the batteries.”** Add zero crates (`Cargo.toml` already provides `hmac 0.12`, `sha2 0.10`, `base64 0.22`, `tokio::sync::{Mutex, Semaphore}`, and `std::sync::atomic::AtomicU64`) and zero npm packages. Read all settings via `config/<env>.yaml` → `AppSettings` (`ctx.shared_store`); never call `std::env::var` in application code (`doctrine.md` P4).
- **“Fat model, slim controller.”** Keep `backup_runs` read-only queries and model guards on `src/models/backup_runs.rs`, `event_check_ins` keyset query logic on `src/models/event_check_ins.rs`, snapshot caching and Prometheus `0.0.4` formatting in `src/services/{ops,metrics}.rs`, and thin HTTP extraction/response headers in `src/controllers/{metrics,admin_notifications,admin_check_ins}.rs`.
- **Hard security, role-isolation, and PostgreSQL invariants (CRITICAL):**
  1. **Exact `harden.sql` table-mutation audit (`event_tickets` & `event_check_ins` vs `event_feedbacks` & `speaker_session_feedbacks`):**
     - `src/models/event_tickets.rs:298-303` (`issue_with_generator_in_tx`) and `src/models/event_check_ins.rs:503-507` (`admit_with_receipt_at`) are strictly insert-only at runtime (live ticket validity on withdrawal/cancellation/suspension is computed dynamically by `TicketModel::evaluate_live_eligibility` at lines 210–246, never by mutating `event_tickets`). Both tables must get **`REVOKE UPDATE, DELETE ... FROM app_runtime;`**.
     - Conversely, `event_feedbacks` and `speaker_session_feedbacks` (`m20261805_000001_add_post_event_feedback.rs`) support in-window attendee edits via `PUT` upserts (`API-79`, `API-80` in `src/controllers/feedback.rs:53-95`), and `deploy/postgres/harden.sql:18` already applies `REVOKE DELETE ON event_feedbacks, speaker_session_feedbacks FROM app_runtime;`. **Never revoke `UPDATE` on `event_feedbacks` or `speaker_session_feedbacks`**, and explicitly assert in `tests/queue/db_roles.rs` that `app_runtime` retains `UPDATE` while being denied `DELETE` on both feedback tables.
  2. **Owner-only `backup_runs` integrity & `purge_history` role boundary:**
     - `deploy/postgres/harden.sql` must enforce `REVOKE INSERT, UPDATE, DELETE ON backup_runs FROM app_runtime;` and `REVOKE USAGE, SELECT, UPDATE ON SEQUENCE backup_runs_id_seq FROM app_runtime;` (`app_runtime` holds `SELECT` only).
     - Because `purge_history` (`src/tasks/purge_history.rs`) runs inside the `worker` container as `app_runtime`, **`purge_history` must never execute `DELETE FROM backup_runs`** (doing so would fail with `permission denied` in production). Retention pruning of ancient `backup_runs` rows (`> 365 days`) runs inside `deploy/backup.sh` as `app_owner`.
     - In `App::truncate` (`src/app.rs`), `cargo test` connects via `config/test.yaml`'s table-owner role (`loco`); place `truncate_table(&ctx.db, backup_runs::Entity).await?;` at the top of `App::truncate` (standalone table with zero FKs).
  3. **PostgreSQL 17 `loco_queue` isolation (`V42`) & Wave 2 Plan 11 `QueueMonitorPool` alignment:**
     - Never grant `app_runtime` `USAGE` or `SELECT` on `loco_queue`. Reuse Wave 2 Plan 11's bounded 1-connection `QueueMonitorPool` (`app_queue` via `QUEUE_URL` when `q.uri != ctx.config.database.uri`, `max_connections = 1`, `min_connections = 0`, `connect_lazy(true)`) in `src/services/ops.rs` + `Hooks::after_context` (implementing it here if Plan 26 executes before Wave 2 Plan 11, or sharing it directly if Plan 11 has already landed).
  4. **`psql` variable interpolation safety in `deploy/{backup,release}.sh`:**
     - PostgreSQL `psql` **does not expand `:'var'` inside dollar-quoted `DO $$ ... $$` blocks**. Always guard table existence first via `psql ... -tAc "SELECT to_regclass('public.backup_runs') IS NOT NULL"` and execute top-level parameterized `INSERT INTO public.backup_runs (...) VALUES (:'kind', ..., (:'sz')::bigint, :'sha', true);` so `psql` `PQescapeLiteral` escaping works cleanly and pre-migration databases never fail relation resolution.
  5. **Zero PII & bounded metric cardinality on `GET /_metrics`:**
     - Metric labels may contain **only** closed compile-time enums (`method` in `GET|POST|PUT|PATCH|DELETE|OTHER`, `status_class` in `1xx|2xx|3xx|4xx|5xx`, `breach` in known static breach codes). Never emit user IDs, event UUIDs, paths with dynamic segments, IP addresses, or email addresses.
- **Concurrent workspace file note:** Re-read `src/app.rs`, `migration/src/lib.rs`, `deploy/postgres/harden.sql`, `src/services/ops.rs`, `src/tasks/purge_history.rs`, and `tests/queue/db_roles.rs` right before editing so concurrent Wave 2–4 additions remain intact.
- Future verification commands before completion: `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `npm.cmd --prefix frontend run lint`, `npm.cmd --prefix frontend test`, and `npm.cmd --prefix frontend run build`.

---

## 1. Verified baseline and scope

Inspected on 2026-11-18. Recheck before implementation.

| Existing file | Verified current behavior & gap |
|---|---|
| `deploy/postgres/{roles,harden}.sql` & `tests/queue/db_roles.rs` | `roles.sql:30-31` grants default `SELECT, INSERT, UPDATE, DELETE` on new `public` tables to `app_runtime`. `harden.sql:18` revokes `DELETE` on `event_feedbacks, speaker_session_feedbacks` (preserving `UPDATE`), and lines 21–25 harden `v1.10` capacity/extra-slot tables, **but completely omits `event_tickets` and `event_check_ins`**, leaving `app_runtime` with `UPDATE` and `DELETE` on issued tickets and attendance audit rows. |
| `src/models/{event_tickets,event_check_ins}.rs` | `event_tickets.rs:298-303` and `event_check_ins.rs:503-507` perform `INSERT ... ON CONFLICT DO NOTHING` and `SELECT` only; zero runtime paths execute `UPDATE` or `DELETE` on either table. |
| `migration/src/m20261230_000001_notifications.rs` & `src/tasks/purge_history.rs` | `email_notifications.outbox_event_id` (`m20261230:71`, `ON DELETE SET NULL`) has **zero index**. Because `outbox_retention_days: 30` < `email_retention_days: 180` (`config/production.yaml:201-202`), every batch `DELETE FROM outbox_events` (`purge_history.rs:44-49`) sequentially scans 180 days of `email_notifications`. `outbox_events` also lacks a `(processed_at, id) WHERE status = 'processed'` purge index, and `email_notifications` lacks a `(created_at DESC, id DESC)` index for `API-47`'s default sort (`admin_notifications.rs:250-252`). |
| `migration/src/{m20261117_150421_*,m20261701_*,m20261805_*}.rs` | Missing leading B-tree indexes on 5 FK columns (`ON DELETE RESTRICT`): `event_check_ins.checked_in_by` (`m20261117:37`), `attendee_applications.promoted_by` (`m20261701:48`), `event_feedbacks.user_id` (`m20261805:24`), `speaker_session_feedbacks.attendee_participation_id` (`m20261805:46`), and `speaker_session_feedbacks.user_id` (`m20261805:47`). |
| `deploy/{backup,release}.sh` & `src/services/ops.rs` | `backup.sh:56-83` dumps as `app_owner` and verifies `pg_restore -l` TOC, and `release.sh:213-225` creates verified pre-migration dumps under `--maintenance`, but neither writes a database heartbeat—leaving `ops::collect_snapshot` (`ops.rs:197-290`) blind to silent backup cron failures. |
| `deploy/nginx/nginx.conf.template` & `src/app.rs` | `nginx.conf.template:82-89` restricts `^/_(ping|health|readiness)$` to `127.0.0.0/8` and `${PROXY_HEALTH_ALLOW_CIDR}`, with no `/_metrics` route (any `/_metrics` path currently falls through to public `location /` at line 131). |
| `src/services/{identity,avatar_codec}.rs` & `src/client_ip.rs` | `identity.rs:116-140` bounds Argon2 concurrency via `OnceLock<Arc<Semaphore>>` + `HASH_CALLS`/`VERIFY_CALLS` atomics; `avatar_codec.rs:47-63` bounds image decode concurrency via `decode_semaphore`; `client_ip.rs:54-63` configures the middleware stack. Neither exposes saturation/permit gauges or HTTP status/latency counters. |
| `src/extractors/listing.rs`, `src/errors.rs`, & `tests/requests/security_fixes.rs` | `PageParams` (`listing.rs:13, 58-69`) sets `MAX_PAGE = 1_000_000` (`OFFSET 99,999,900`) even on unauthenticated `GET /api/v1/events` (`API-14`) and `GET /api/v1/events/{id}/program` (`API-16`). `AppError::ValidationFailed` (`errors.rs:173-176`, `security_fixes.rs:297-310`) uniformly maps validation range errors to HTTP **`400 Bad Request`** (`error: "validation_failed"`, `errors.page[0].code = "range"`). `API-47` (`admin_notifications.rs:261`) and `API-72` (`event_check_ins.rs:618`) unconditionally run `COUNT(*)` on every page. |

### Proposed product defaults (for user review)

1. **Zero new `/api/v1/*` API IDs:** Adds internal operational scrape endpoint `GET /_metrics` outside `/api/v1/*`, extends `OpsSnapshot` (and Wave 2 `API-96` when present) with backup freshness fields, bounds unauthenticated `API-14` / `API-16` pagination to `MAX_PUBLIC_PAGE = 1_000`, and adds optional `cursor` / `next_cursor` on `API-47`, `API-72`, and Wave 2 `API-97`.
2. **Backup staleness threshold (`backup_max_age_hours: 36`, `backup_freshness_required: false` by default):**
   - Daily `deploy/backup.sh` cron runs every 24h; a **36-hour** threshold provides a 12-hour retry/maintenance buffer before raising `backup_stale`.
   - Whenever **at least one** `toc_verified = true` row exists in `backup_runs`, `age > 36h` automatically triggers breach `"backup_stale"` (`backup_healthy = 0`).
   - When `backup_runs` is empty (`0` rows), `backup_freshness_required` defaults to `false` so fresh initial deploys, `cargo test` (`tests/requests/ops_report.rs:60`), and managed RDS/Cloud SQL PITR deployments (`DB_HOST != postgres`) report healthy, while self-hosted VM operators set `BACKUP_FRESHNESS_REQUIRED=true` in `deploy/.env.prod.local` so a never-executed backup cron also breaches with `"backup_missing"`.
3. **Validation HTTP status (`400 validation_failed` vs `422`):** Across the entire application (`src/errors.rs:173-176`, `src/extractors/valid_json.rs:31-35`, `tests/requests/security_fixes.rs:301`), `validator` range failures return **`400 Bad Request`** (`error: "validation_failed"`, `errors.page[0].code = "range"`). `PublicPageParams` (`page > 1_000`) and malformed `cursor` parameters return `400 validation_failed` to stay 100% consistent with all existing endpoints.
4. **Backward-compatible `next_cursor` serialization:** On `API-47`, `API-72`, and `API-97`, `next_cursor` uses `#[serde(skip_serializing_if = "Option::is_none")]` so terminal/single-page offset responses keep their exact existing top-level JSON keys (`["data", "meta"]` and `["data", "meta", "summary"]` asserted in `src/views/common.rs:45` and `tests/requests/admin_check_ins.rs:355`), while emitting `"next_cursor": "<token>"` whenever more rows follow.

---

## 2. Database, role-isolation, and backup-heartbeat contracts

### 2.1. Schema migration (`add_backup_runs_and_missing_indexes`)

Create `migration/src/m20261118_*_add_backup_runs_and_missing_indexes.rs` (no manual `BEGIN`/`COMMIT`; `NOSUPERUSER` `app_owner` DDL):

```sql
SET LOCAL lock_timeout = '5s';

-- 1. Owner-written logical backup heartbeat log (read-only for app_runtime via harden.sql)
CREATE TABLE backup_runs (
  id            BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
  backup_kind   VARCHAR(24) NOT NULL,
  completed_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
  size_bytes    BIGINT NOT NULL,
  sha256        CHAR(64) NOT NULL,
  toc_verified  BOOLEAN NOT NULL,
  CONSTRAINT ck_backup_runs_kind CHECK (backup_kind IN ('scheduled', 'pre_release', 'manual')),
  CONSTRAINT ck_backup_runs_size_positive CHECK (size_bytes > 0),
  CONSTRAINT ck_backup_runs_sha256_hex CHECK (sha256 ~ '^[0-9a-f]{64}$')
);

CREATE INDEX ix_backup_runs_completed_at
  ON backup_runs (completed_at DESC, id DESC);

-- 2. Missing FK, retention-purge, and default-sort B-tree indexes (8 total)
CREATE INDEX ix_email_notifications_outbox_event
  ON email_notifications (outbox_event_id)
  WHERE outbox_event_id IS NOT NULL;

CREATE INDEX ix_outbox_events_processed_purge
  ON outbox_events (processed_at, id)
  WHERE status = 'processed';

CREATE INDEX ix_email_notifications_created_id
  ON email_notifications (created_at DESC, id DESC);

CREATE INDEX ix_event_check_ins_checked_in_by
  ON event_check_ins (checked_in_by);

CREATE INDEX ix_attendee_applications_promoted_by
  ON attendee_applications (promoted_by)
  WHERE promoted_by IS NOT NULL;

CREATE INDEX ix_event_feedbacks_user_id
  ON event_feedbacks (user_id);

CREATE INDEX ix_speaker_session_feedbacks_user_id
  ON speaker_session_feedbacks (user_id);

CREATE INDEX ix_speaker_session_feedbacks_participation_id
  ON speaker_session_feedbacks (attendee_participation_id);
```

Dev-only `down` migration:
```sql
SET LOCAL lock_timeout = '5s';

DROP INDEX IF EXISTS ix_speaker_session_feedbacks_participation_id;
DROP INDEX IF EXISTS ix_speaker_session_feedbacks_user_id;
DROP INDEX IF EXISTS ix_event_feedbacks_user_id;
DROP INDEX IF EXISTS ix_attendee_applications_promoted_by;
DROP INDEX IF EXISTS ix_event_check_ins_checked_in_by;
DROP INDEX IF EXISTS ix_email_notifications_created_id;
DROP INDEX IF EXISTS ix_outbox_events_processed_purge;
DROP INDEX IF EXISTS ix_email_notifications_outbox_event;
DROP TABLE IF EXISTS backup_runs;
```

### 2.2. Live `deploy/postgres/harden.sql` remediation & `tests/queue/db_roles.rs` matrix

Append to `deploy/postgres/harden.sql` (preserving line 18 `REVOKE DELETE ON event_feedbacks, speaker_session_feedbacks FROM app_runtime;` untouched):

```sql
-- v1.8: issued admission tickets and door check-in receipts are strictly append-only (plan §2).
GRANT SELECT, INSERT ON event_tickets, event_check_ins TO app_runtime;
REVOKE UPDATE, DELETE ON event_tickets, event_check_ins FROM app_runtime;
GRANT USAGE, SELECT ON SEQUENCE event_tickets_id_seq, event_check_ins_id_seq TO app_runtime;

-- Wave 4 Finding 26: logical backup heartbeats are written exclusively by deploy/backup.sh and
-- deploy/release.sh as app_owner; app_runtime holds SELECT only and cannot forge or delete runs.
GRANT SELECT ON backup_runs TO app_runtime;
REVOKE INSERT, UPDATE, DELETE ON backup_runs FROM app_runtime;
REVOKE USAGE, SELECT, UPDATE ON SEQUENCE backup_runs_id_seq FROM app_runtime;
```

Extend `tests/queue/db_roles.rs`:
1. Static `compose_and_roles_sql_enforce_least_privilege_wiring`: assert `harden.sql` contains `event_tickets`, `event_check_ins`, and `backup_runs`.
2. Live `postgres17_role_boundaries_and_loco_queue_isolation_hold`:
   - `owner_db` (`app_owner`) succeeds on `INSERT INTO public.backup_runs (backup_kind, size_bytes, sha256, toc_verified) VALUES ('scheduled', 4096, repeat('a', 64), true)`.
   - `runtime_db` (`app_runtime`) succeeds on `SELECT count(*) FROM public.backup_runs`.
   - `runtime_db` (`app_runtime`) gets permission denied on:
     - `INSERT INTO public.backup_runs (backup_kind, size_bytes, sha256, toc_verified) VALUES ('manual', 1024, repeat('b', 64), true)`
     - `UPDATE public.backup_runs SET toc_verified = false WHERE id = 1`
     - `DELETE FROM public.backup_runs WHERE id = 1`
     - `UPDATE public.event_tickets SET ticket_code = '00000000000000000000' WHERE id = -1`
     - `DELETE FROM public.event_tickets WHERE id = -1`
     - `UPDATE public.event_check_ins SET method = 'manual' WHERE id = -1`
     - `DELETE FROM public.event_check_ins WHERE id = -1`
   - `runtime_db` (`app_runtime`) **succeeds** on `UPDATE public.event_feedbacks SET comment = NULL WHERE id = -1` and `UPDATE public.speaker_session_feedbacks SET comment = NULL WHERE id = -1` (proving `PUT` feedback edits in `API-79..80` remain permitted while `DELETE` remains denied).

### 2.3. Owner-only backup heartbeat recording (`deploy/backup.sh` & `deploy/release.sh`) & `purge_history` index alignment

1. **`deploy/backup.sh`:**
   - Add `--kind scheduled|manual` CLI option (defaulting to `${BACKUP_KIND:-scheduled}`; reject any value outside `scheduled|manual` with exit code `2`).
   - After `mv "$tmp_file" "$dump_file"` (TOC already verified via `pg_restore -l`), compute lowercase SHA-256 hex (`sha256sum` / `shasum -a 256`), write `"$dump_file.sha256"` (`umask 077`), prune expired `.dump` + `.dump.sha256` files older than `$retention_days`, and record the heartbeat as `app_owner` when `public.backup_runs` exists:
     ```bash
     has_backup_runs="$(PGPASSWORD="$owner_pw" PGSSLMODE="$sslmode" compose exec -T -e PGPASSWORD -e PGSSLMODE \
       postgres psql -X -tAc "SELECT to_regclass('public.backup_runs') IS NOT NULL" -U app_owner -d "$pg_db" | tr -d '[:space:]')"
     if [ "$has_backup_runs" = "t" ]; then
       PGPASSWORD="$owner_pw" PGSSLMODE="$sslmode" compose exec -T -e PGPASSWORD -e PGSSLMODE \
         postgres psql -X -v ON_ERROR_STOP=1 -U app_owner -d "$pg_db" \
         -v kind="$backup_kind" -v sz="$size_bytes" -v sha="$dump_sha" <<'SQL'
     INSERT INTO public.backup_runs (backup_kind, completed_at, size_bytes, sha256, toc_verified)
     VALUES (:'kind', now(), (:'sz')::bigint, :'sha', true);
     DELETE FROM public.backup_runs WHERE completed_at < now() - interval '365 days';
     SQL
     fi
     ```
2. **`deploy/release.sh` (`--maintenance` pre-migration dump):**
   - In Step `2c/6` (`lines 213-225`), capture `pre_release_backup_size="$(wc -c < "$backup_file" | tr -d ' ')"`, `pre_release_backup_sha="$backup_sha"`, and `pre_release_backup_completed_at="$(date -u +%Y-%m-%dT%H:%M:%SZ)"`.
   - Right **after** `compose run --rm --no-deps migrate` and `db-grants` (`line 257` — so `public.backup_runs` exists even on the initial deploy introducing this migration!), if `[ -n "${pre_release_backup_sha:-}" ]` and `to_regclass('public.backup_runs') IS NOT NULL`, insert `backup_kind = 'pre_release'` with `completed_at = (:'ts')::timestamptz`, `size_bytes = (:'sz')::bigint`, `sha256 = :'sha'`, and `toc_verified = true` via `psql_owner`.
3. **`src/tasks/purge_history.rs` (`purge` batch SQL):**
   - Update `email_notifications` batch subquery `ORDER BY id` → `ORDER BY created_at ASC, id ASC` (walks `ix_email_notifications_created_id` backward without sorting all expired rows).
   - Update `outbox_events` batch subquery `ORDER BY id` → `ORDER BY processed_at ASC, id ASC` (walks partial index `ix_outbox_events_processed_purge` directly in index order; each deleted `outbox_events` row now updates `email_notifications.outbox_event_id = NULL` via an O(log N) index lookup on `ix_email_notifications_outbox_event`).

---

## 3. OpenMetrics `/_metrics` and `OpsSnapshot` backup freshness contracts

### 3.1. Settings & production secret validation (`src/settings.rs` & `config/*.yaml`)

Add `MetricsSettings` (`#[serde(default)] pub metrics: MetricsSettings` on `AppSettings`):

```yaml
metrics:
  enabled: true
  scrape_token: <%= get_env(name="METRICS_SCRAPE_TOKEN", default="") %>
  cache_ttl_seconds: 5              # 0..=60
  backup_max_age_hours: 36          # 1..=720
  backup_freshness_required: <%= get_env(name="BACKUP_FRESHNESS_REQUIRED", default="false") %>
```

- `MetricsSettings::validate(&self)`: requires `cache_ttl_seconds <= 60` and `1 <= backup_max_age_hours <= 720` (naming `settings.metrics.<key>` on failure).
- `enforce_production`: when `!settings.metrics.scrape_token.expose().trim().is_empty()`, require `settings.metrics.scrape_token.expose().len() >= 32` (`"METRICS_SCRAPE_TOKEN is shorter than 32 bytes"`, never echoing the secret). Expose optional `METRICS_SCRAPE_TOKEN` and `BACKUP_FRESHNESS_REQUIRED` in `deploy/docker-compose.prod.yml` (`x-app-env`) and `deploy/.env.prod.example`.

### 3.2. `OpsSnapshot` backup RPO fields, `QueueMonitorPool`, and 5s singleflight `MetricsSnapshotCache`

1. **`OpsSnapshot` (`src/services/ops.rs`):**
   Add `to_regclass('backup_runs')`-guarded fields (keeping `OpsSnapshot::default().breaches().is_empty() == true`):
   - `pub last_backup_age_secs: Option<i64>` (`None` when no `toc_verified = true` row exists; `Some(age.max(0))` otherwise)
   - `pub last_backup_completed_at_unix: Option<i64>`
   - `pub last_backup_size_bytes: Option<i64>`
   - `pub backup_stale: bool` (`true` when `last_backup_age_secs.is_some_and(|age| age > backup_max_age_hours * 3600)`)
   - `pub backup_missing: bool` (`true` when `last_backup_age_secs.is_none() && settings.metrics.backup_freshness_required`)
   - In `OpsSnapshot::breaches(&self)`: push `"backup_stale"` when `self.backup_stale` and `"backup_missing"` when `self.backup_missing`.
   - **Wave 2 Plan 11 alignment:** Ensure `QueueMonitorPool` (`max_connections = 1`, `min_connections = 0`, `connect_lazy(true)`, `sqlx_logging(false)`) is registered in `ctx.shared_store` when `q.uri != ctx.config.database.uri` so neither `GET /_metrics` nor `API-96` opens transient queue connections. When `API-96` (`AdminOpsHealthView`) is present, include `backup: { last_backup_age_secs, last_backup_size_bytes, healthy: !snap.backup_stale && !snap.backup_missing }`.
2. **5-second singleflight `MetricsSnapshotCache` (`src/services/metrics.rs`):**
   - Struct `pub struct MetricsSnapshotCache { inner: tokio::sync::Mutex<Option<(Instant, Arc<OpsSnapshot>)>> }` inserted into `ctx.shared_store` in `Hooks::after_context`.
   - `get_or_collect(&self, ctx: &AppContext, ttl: Duration) -> Result<Arc<OpsSnapshot>>`: holds the async `Mutex` across `ops::collect_snapshot(ctx).await?` when empty or `fetched_at.elapsed() >= ttl`, coalescing concurrent scrapes into at most **1** PostgreSQL snapshot every `5s` without caching transient `Err` states. Includes `#[doc(hidden)] pub async fn invalidate(&self)` for deterministic tests.

### 3.3. `GET /_metrics` endpoint, Nginx CIDR gate, Bearer auth, and Prometheus `0.0.4` metric catalogue

1. **Edge proxy & smoke test (`deploy/nginx/nginx.conf.template` & `deploy/smoke.sh`):**
   - Update `deploy/nginx/nginx.conf.template:82`:
     ```nginx
     location ~ ^/_(ping|health|readiness|metrics)$ {
         allow 127.0.0.0/8;
         allow ::1;
         allow ${PROXY_HEALTH_ALLOW_CIDR};
         deny all;
         limit_req zone=api burst=${PROXY_API_BURST} nodelay;
         error_page 429 = @rate_limited;
         proxy_pass http://api_upstream;
     }
     ```
   - Add `GET /_metrics (not public)` expecting `403` (or `${SMOKE_HEALTH_EXPECT:-403}`) in `deploy/smoke.sh` right after `GET /_readiness`.
2. **Axum handler (`src/controllers/metrics.rs`):**
   - Route: `GET /_metrics`.
   - Returns `404` when `!settings.metrics.enabled`.
   - When `settings.metrics.scrape_token` is non-empty, extracts `Authorization: Bearer <token>` (`<= 512` bytes) and verifies it in constant time via `Hmac::<Sha256>::new_from_slice(b"event-platform-metrics-scrape-v1")` + `verify_slice`, returning `401 Unauthorized` with `WWW-Authenticate: Bearer realm="metrics"` and `Cache-Control: no-store` on mismatch.
   - Returns `200 OK` with `Content-Type: text/plain; version=0.0.4; charset=utf-8`, `Cache-Control: no-store`, and `X-Content-Type-Options: nosniff`.
3. **In-process runtime telemetry & exported metric families (zero new crates):**
   - `src/services/identity.rs`: add `ARGON2_SATURATED_TOTAL: AtomicU64` (incremented on semaphore timeout `503`) and `pub fn argon2_metrics_snapshot() -> Argon2MetricsSnapshot` (`capacity`, `available_permits`, `in_flight`, `hash_total`, `verify_total`, `saturated_total`).
   - `src/services/avatar_codec.rs`: add `AVATAR_DECODE_SATURATED_TOTAL: AtomicU64` and `pub fn avatar_decode_metrics_snapshot(concurrency: usize) -> AvatarDecodeMetricsSnapshot` (`capacity`, `available_permits`, `in_flight`, `saturated_total`).
   - `src/http_metrics.rs` (`HttpMetricsLayer`, appended at the **end** of `middleware_stack(ctx)` in `src/client_ip.rs` via `stack.push(Box::new(HttpMetricsLayer))` — Loco applies middleware layers **LIFO** per `doctrine.md` §4, so the last pushed layer is outermost on the wire and accurately records `catch_panic` `500`s and `limit_payload` `413`s): lock-free static `[AtomicU64; 30]` (`6` methods `GET|POST|PUT|PATCH|DELETE|OTHER` × `5` status classes `1xx|2xx|3xx|4xx|5xx`), `IN_FLIGHT: AtomicU64` with panic-safe RAII drop guard, and 12-bucket latency histogram `[0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0, +Inf]` (`AtomicU64` counts + microsecond sum), excluding internal `/_(ping|health|readiness|metrics)` probe hits.
   - **Exported metric families (`event_platform_*`):**
     - Overall & breaches: `event_platform_healthy` (`0|1`), `event_platform_breaches_active` (count), `event_platform_snapshot_age_seconds` (gauge).
     - Outbox & Email: `event_platform_outbox_events{status="pending|processing|failed"}`, `event_platform_outbox_oldest_unfinished_age_seconds`, `event_platform_outbox_expired_leases_5m`, `event_platform_email_notifications{status="pending|sending"}`, `event_platform_email_sent_1h`, `event_platform_email_failed_1h`, `event_platform_email_pending_stale_1h`, `event_platform_email_expired_leases_5m`.
     - Queue: `event_platform_queue_jobs_queued`, `event_platform_queue_backlog_5m`, `event_platform_queue_failed_1h`, `event_platform_queue_failed_total`, `event_platform_queue_table_missing` (`0|1`).
     - Invariants & review queue: `event_platform_invariant_violations{invariant="registration_counter_drift|approved_speaker_count_drift|published_without_outbox|attendee_without_application|attendee_decision_mismatch|attendee_self_review|active_participation_duplicates"}` (+ Wave 2 `v1.7`/storage gauges when present), `event_platform_pending_applications`, `event_platform_pending_oldest_age_seconds`.
     - Backup RPO: `event_platform_backup_healthy` (`0|1`), `event_platform_backup_has_verified_run` (`0|1`), `event_platform_last_backup_age_seconds` (`-1` when none recorded), `event_platform_last_backup_completed_timestamp_seconds` (`0` when none), `event_platform_last_backup_size_bytes` (`0` when none).
     - Semaphores & HTTP: `event_platform_argon2_permits_capacity`, `event_platform_argon2_permits_available`, `event_platform_argon2_in_flight`, `event_platform_argon2_operations_total{op="hash|verify"}`, `event_platform_argon2_saturated_total`, `event_platform_avatar_decode_permits_capacity`, `event_platform_avatar_decode_permits_available`, `event_platform_avatar_decode_in_flight`, `event_platform_avatar_decode_saturated_total`, `event_platform_http_requests_in_flight`, `event_platform_http_requests_total{method,status_class}`, `event_platform_http_request_duration_seconds_{bucket,sum,count}`.

---

## 4. Pagination and frontend UX contracts

### 4.1. Bounded unauthenticated `OFFSET` (`MAX_PUBLIC_PAGE = 1_000`)

- Define `pub const MAX_PUBLIC_PAGE: u64 = 1_000;` and `PublicPageParams { page: 1..=1_000, page_size: 1..=100 }` in `src/extractors/listing.rs` with `pub const fn to_page_params(self) -> PageParams`.
- Use `PublicPageParams` in `PublicEventListQuery` (`GET /api/v1/events`, `API-14`) and `ProgramQuery` (`GET /api/v1/events/{event_id}/program`, `API-16`) in `src/controllers/events.rs`, keeping `EventListQuery` (`PageParams`, `1..=1_000_000`) intact for `src/controllers/admin_events.rs` (`API-30`).
- Requests with `?page=1001` on `API-14` or `API-16` fail immediately with `400 validation_failed` (`errors.page[0].code = "range"`). Update `tests/requests/security_fixes.rs:297-310` to assert `page=1000` → `200`, `page=1001` → `400` on `/api/v1/events`, and `page=1000000` → `200` on authenticated `/api/v1/me/registrations`.

### 4.2. Versioned, scope-bound `TimeIdCursor` & keyset SQL (`API-47`, `API-72`, Wave 2 `API-97`)

1. **Cursor token format (`src/extractors/listing.rs`):**
   - Binary wire format (18 bytes → 24 `URL_SAFE_NO_PAD` base64 chars): `[version = 1u8, scope: u8, timestamp_micros_be: [u8; 8], id_be: [u8; 8]]`.
   - `pub enum CursorScope { EmailCreatedAt = 1, EmailFailedAt = 2, CheckInTime = 3, AuditCreatedAt = 4 }`.
   - Decoding rejects wrong length, non-canonical base64, unknown version, mismatched `CursorScope` (preventing cross-endpoint or `-created_at` vs `-failed_at` cursor replay!), or out-of-range `DateTime::from_timestamp_micros` with `400 validation_failed` on field `"cursor"` (`code: "invalid_cursor"`).
   - Passing both `cursor` and an explicit `page > 1` fails with `400 validation_failed` on field `"cursor"` (`code: "cursor_conflicts_with_page"`). On `API-47`, passing `cursor` with `sort=-failed_at` when `status != failed` (nullable `failed_at`) fails with `400 validation_failed` (`code: "cursor_unsupported_for_sort"`).
2. **Keyset SQL & `COUNT(*)` skip:**
   - **When `cursor` is omitted (offset mode):** Existing `OFFSET` + `COUNT(*)` (`meta: { page, page_size, total_pages, total_items }`) runs unchanged; if `(page - 1) * page_size + rows.len() < total_items`, `next_cursor` is populated from the last row on the page (`None` and omitted via `skip_serializing_if = "Option::is_none"` otherwise).
   - **When `cursor` is provided (keyset mode):**
     - Applies PostgreSQL B-tree-sargable row-value predicate via `Expr::cust_with_values`:
       - `API-47` (`-created_at`): `("email_notifications"."created_at", "email_notifications"."id") < ($1, $2)` (uses `ix_email_notifications_created_id`).
       - `API-47` (`-failed_at` + `status=failed`): `("email_notifications"."failed_at", "email_notifications"."id") < ($1, $2)` (uses `ix_email_notifications_failed`).
       - `API-72`: `("event_check_ins"."checked_in_at", "event_check_ins"."id") < ($1, $2)` (uses `ix_event_check_ins_event_time`; whole-event `CheckInSummary` still executes in 1 index scan on `event_id`).
       - Wave 2 `API-97`: `("admin_audit_logs"."created_at", "admin_audit_logs"."id") < ($1, $2)` inside its `REPEATABLE READ READ ONLY` transaction (uses `ix_admin_audit_logs_*_created`).
     - Fetches `.limit(page_size + 1).all(db).await?` (**zero `SELECT COUNT(*)` query**).
     - Sets `has_more = rows.len() > page_size as usize`, truncates `rows` to `page_size`, sets `meta` to `ListMeta::Cursor { page_size, has_more }`, and sets `next_cursor` to `Some(encode(last_row))` when `has_more` is `true` (`None` on the final page).

### 4.3. Frontend TypeScript & Admin feed UX contract (`config/production.yaml` CSP-clean)

- Extend `ListResponse<T>` / `CheckInHistoryResponse` in `frontend/src/types/api.ts` with optional `next_cursor?: string | null` and discriminated/union `PageMeta | CursorPageMeta` (`{ page_size: number; has_more: boolean }`).
- On `AdminNotificationsPage.tsx` (and `AdminHealthPage.tsx` backup freshness card when Wave 2 Plan 11 is present), support `?cursor=...` URL search parameter navigation with `"Trang tiếp →"` (enabled when `Boolean(result.next_cursor)`) and `"← Về đầu danh sách"` (clearing `cursor` back to page `1`), preserving standard numbered `<Pagination>` when browsing in offset mode.
- **Strict CSP compliance (`style-src 'self'`):** Use project CSS utility classes (`flex`, `items-center`, `gap-2`, `tabular-nums`, etc.) exclusively—**zero inline `style={{}}` attributes**.

---

## 5. File and interface map

| File | Planned change |
|---|---|
| `migration/src/m20261118_*_add_backup_runs_and_missing_indexes.rs` & `migration/src/lib.rs` | Create `backup_runs` + `ix_backup_runs_completed_at` and all 8 missing FK / `purge_history` / sort B-tree indexes under `SET LOCAL lock_timeout = '5s';`. |
| `src/models/_entities/backup_runs.rs` (generated) & `src/models/{backup_runs,mod}.rs` & `src/app.rs` | Generate SeaORM entity, add read-only latest-verified finder on `backup_runs::Model`, and truncate `backup_runs::Entity` in `App::truncate`. |
| `deploy/postgres/harden.sql` & `tests/queue/db_roles.rs` | Add `REVOKE UPDATE, DELETE ON event_tickets, event_check_ins FROM app_runtime;` and `REVOKE INSERT, UPDATE, DELETE ON backup_runs FROM app_runtime;`; extend static + live Postgres 17 role tests (including positive `UPDATE` assertions on `event_feedbacks` & `speaker_session_feedbacks`). |
| `deploy/{backup,release,smoke}.sh`, `deploy/nginx/nginx.conf.template`, `deploy/{docker-compose.prod.yml,.env.prod.example}` | Write `backup_runs` heartbeats (`scheduled`, `manual`, `pre_release`) + `.sha256` sidecars as `app_owner`; gate `/_metrics` in Nginx CIDR location block; assert `/_metrics` is `403` externally in `smoke.sh`. |
| `src/tasks/purge_history.rs` | Align batch `DELETE` subqueries to `ORDER BY created_at ASC, id ASC` (`email_notifications`) and `ORDER BY processed_at ASC, id ASC` (`outbox_events`). |
| `src/settings.rs` & `config/{development,test,production}.yaml` | Add `MetricsSettings` (`enabled`, `scrape_token`, `cache_ttl_seconds`, `backup_max_age_hours`, `backup_freshness_required`) and `>= 32`-byte production token check. |
| `src/services/{ops,metrics,identity,avatar_codec}.rs` & `src/http_metrics.rs` & `src/client_ip.rs` | Add `backup_runs` freshness fields/breaches + `QueueMonitorPool` in `ops.rs`, 5s `MetricsSnapshotCache` + Prometheus `0.0.4` formatter in `metrics.rs`, Argon2 & avatar decode semaphore snapshots, and LIFO-outermost `HttpMetricsLayer` via `stack.push(Box::new(HttpMetricsLayer))`. |
| `src/controllers/{metrics,mod}.rs` | Expose `GET /_metrics` with constant-time Bearer token check and `text/plain; version=0.0.4; charset=utf-8` + `Cache-Control: no-store`. |
| `src/extractors/listing.rs`, `src/services/{mod,admin_notifications}.rs`, `src/models/event_check_ins.rs`, `src/views/{common,check_ins}.rs`, `src/controllers/{events,admin_notifications,admin_check_ins}.rs` | Add `PublicPageParams` (`MAX_PUBLIC_PAGE = 1_000`), `TimeIdCursor` (`CursorScope`), `fetch_cursor_page`, and keyset `cursor`/`next_cursor` pagination on `API-47`, `API-72` (+ `CursorScope::AuditCreatedAt` wired for Wave 2 `API-97`). |
| `tests/requests/{metrics,ops_report,security_fixes,admin_notifications,admin_check_ins}.rs` & `frontend/src/{types/api.ts,pages/admin/AdminNotificationsPage.tsx}` | End-to-end tests for `/_metrics`, 5s cache coalescing, Bearer auth, backup staleness, index presence, `MAX_PUBLIC_PAGE`, and cursor pagination + TypeScript/UI cursor support. |

---

## 6. Implementation tasks

### Task 1: `backup_runs` + 8-index migration, `harden.sql` remediation, and `db_roles.rs` verification

**Files:**
- Create: `migration/src/m20261118_*_add_backup_runs_and_missing_indexes.rs`, `src/models/backup_runs.rs`
- Modify: `migration/src/lib.rs`, `src/models/_entities/*`, `src/models/mod.rs`, `src/app.rs`, `deploy/postgres/harden.sql`, `tests/queue/db_roles.rs`

- [ ] **Step 1: Write failing role-isolation and index-catalog tests** in `tests/queue/db_roles.rs` asserting:
  1. `harden.sql` restricts `event_tickets`, `event_check_ins`, and `backup_runs`.
  2. Live Postgres 17 `app_runtime` is denied `UPDATE`/`DELETE` on `event_tickets` and `event_check_ins`, denied `INSERT`/`UPDATE`/`DELETE` on `backup_runs` while `SELECT` succeeds, and permitted `UPDATE` while denied `DELETE` on `event_feedbacks` and `speaker_session_feedbacks`.
  3. All 9 new indexes (`ix_backup_runs_completed_at` + the 8 FK/purge/sort indexes) exist in `pg_indexes`.
- [ ] **Step 2: Generate migration, apply DDL (§2.1), run `cargo loco db migrate` & `cargo loco db entities`, wire `backup_runs` in `src/models/` + `App::truncate`, and update `deploy/postgres/harden.sql` (§2.2).**
- [ ] **Step 3: Run `cargo test --test mod queue::db_roles`** and verify green.

### Task 2: Backup scripts (`backup.sh` / `release.sh`), `purge_history` index walk, and `OpsSnapshot` RPO freshness

**Files:**
- Modify: `deploy/backup.sh`, `deploy/release.sh`, `deploy/docker-compose.prod.yml`, `deploy/.env.prod.example`, `src/settings.rs`, `config/{development,test,production}.yaml`, `src/tasks/{purge_history,ops_report}.rs`, `src/services/ops.rs`, `tests/requests/ops_report.rs`

- [ ] **Step 1: Write failing unit & DB tests** in `src/settings.rs` (`MetricsSettings` validation + `enforce_production` rejecting `< 32`-byte non-empty `METRICS_SCRAPE_TOKEN`) and `tests/requests/ops_report.rs`:
  1. Empty `backup_runs` stays healthy when `backup_freshness_required = false`, and breaches with `"backup_missing"` when `backup_freshness_required = true`.
  2. Verified `backup_runs` row aged `2 hours` sets `last_backup_age_secs` and stays healthy; row aged `37 hours` triggers `"backup_stale"`; row with `toc_verified = false` is ignored.
  3. `purge_history::purge` deletes expired `outbox_events` and nulls `email_notifications.outbox_event_id` cleanly using the new index order.
- [ ] **Step 2: Implement `MetricsSettings`, `QueueMonitorPool` (if Wave 2 Plan 11 not yet applied), `OpsSnapshot` backup fields, `purge_history` `ORDER BY` updates, and `deploy/{backup,release}.sh` `app_owner` heartbeat inserts.**
- [ ] **Step 3: Run `cargo test settings`, `cargo test purge_history`, and `cargo test --test mod requests::ops_report`** and verify green.

### Task 3: In-process semaphore/HTTP telemetry, 5s `MetricsSnapshotCache`, `GET /_metrics`, and Nginx gate

**Files:**
- Create: `src/http_metrics.rs`, `src/services/metrics.rs`, `src/controllers/metrics.rs`, `tests/requests/metrics.rs`
- Modify: `src/lib.rs`, `src/client_ip.rs`, `src/services/{mod,identity,avatar_codec}.rs`, `src/controllers/mod.rs`, `src/app.rs`, `deploy/nginx/nginx.conf.template`, `deploy/smoke.sh`, `tests/requests/mod.rs`

- [ ] **Step 1: Write failing integration tests** in `tests/requests/metrics.rs`:
  1. `GET /_metrics` returns `200 OK` with `Content-Type: text/plain; version=0.0.4; charset=utf-8` and `Cache-Control: no-store`, containing valid `# HELP`/`# TYPE` headers for all outbox, email, queue, invariant, backup (`event_platform_last_backup_age_seconds`, `event_platform_backup_healthy`), Argon2 semaphore, avatar decode semaphore, and HTTP counter/histogram families, with **zero** email addresses or UUIDs even when users/events/emails exist in DB.
  2. When `scrape_token` is configured, missing/wrong Bearer tokens return `401` (`WWW-Authenticate: Bearer realm="metrics"`), and exact token returns `200`.
  3. Making `/api/v1/events` (`2xx`) and `/api/v1/does-not-exist` (`4xx`) requests increments `event_platform_http_requests_total{method="GET",status_class="2xx"}` and `{method="GET",status_class="4xx"}` while `/_metrics` scrapes themselves do not inflate `http_requests_total`.
  4. Mutating DB state within the 5s TTL serves the cached `OpsSnapshot` until `MetricsSnapshotCache::invalidate()` or TTL expiry, proving singleflight DB protection.
  5. Static check on `deploy/nginx/nginx.conf.template` verifying `/_metrics` is inside `^/_(ping|health|readiness|metrics)$` with `deny all;`.
- [ ] **Step 2: Implement semaphore snapshots, LIFO-outermost `HttpMetricsLayer` (`stack.push(Box::new(HttpMetricsLayer))`), `MetricsSnapshotCache`, `GET /_metrics` controller, Nginx rule, and `smoke.sh` check.**
- [ ] **Step 3: Run `cargo test --test mod requests::metrics`** and verify green.

### Task 4: `MAX_PUBLIC_PAGE = 1_000` & keyset cursor pagination (`API-47`, `API-72`, Wave 2 `API-97`)

**Files:**
- Modify: `src/extractors/listing.rs`, `src/services/{mod,admin_notifications}.rs`, `src/models/event_check_ins.rs`, `src/views/{common,check_ins}.rs`, `src/controllers/{events,admin_notifications,admin_check_ins}.rs` (+ `admin_audit_logs` if Wave 2 Plan 11 is present), `tests/requests/{security_fixes,admin_notifications,admin_check_ins}.rs`

- [ ] **Step 1: Write failing unit & request tests** covering:
  1. `GET /api/v1/events?page=1000` → `200`, `?page=1001` → `400 validation_failed` (`errors.page[0].code == "range"`), and `GET /api/v1/events/{id}/program?page=1001` → `400`, while authenticated `PageParams` (`API-18`, `API-30`) keeps `MAX_PAGE = 1_000_000`.
  2. `API-47` (`GET /api/v1/admin/email-notifications`) and `API-72` (`GET /api/v1/admin/events/{id}/check-ins`): walking multiple pages with identical timestamps (tie-broken deterministically by `id DESC`) via `next_cursor` visits every row exactly once with zero duplicates/omissions, preserves `CheckInSummary` on `API-72`, omits `next_cursor` on the final page (keeping `sorted_keys(&hist) == ["data", "meta", "summary"]`), and skips `COUNT(*)` (`meta.has_more` returned instead of `total_items`).
  3. Malformed `cursor`, cross-endpoint/cross-sort replayed `cursor` (e.g. `CheckInTime` cursor passed to `API-47`), and simultaneous `cursor` + `page=2` return `400 validation_failed` on field `"cursor"`.
- [ ] **Step 2: Implement `PublicPageParams`, `TimeIdCursor`, `ListMeta`, and keyset queries across `API-47` and `API-72` (+ `API-97` hook).**
- [ ] **Step 3: Run `cargo test listing`, `cargo test --test mod requests::security_fixes`, `cargo test --test mod requests::admin_notifications`, and `cargo test --test mod requests::admin_check_ins`** and verify green.

### Task 5: Frontend cursor pagination support & full verification gates

**Files:**
- Modify: `frontend/src/types/api.ts`, `frontend/src/pages/admin/AdminNotificationsPage.tsx` (+ `AdminHealthPage.tsx` backup freshness card if Wave 2 Plan 11 is present)

- [ ] **Step 1: Write Vitest tests** for `AdminNotificationsPage` verifying standard numbered pagination works unchanged on initial load, `"Trang tiếp →"` / `"← Về đầu danh sách"` cursor navigation passes `cursor` cleanly when `next_cursor` is present, and rendered DOM contains **zero inline `style={{}}` attributes** (`config/production.yaml` `style-src 'self'`).
- [ ] **Step 2: Update TypeScript pagination types and `AdminNotificationsPage.tsx` cursor controls.**
- [ ] **Step 3: Run full verification gates:**
  - `cargo fmt --all -- --check`
  - `cargo clippy --all-targets -- -D warnings`
  - `cargo test`
  - `npm.cmd --prefix frontend run lint`
  - `npm.cmd --prefix frontend test`
  - `npm.cmd --prefix frontend run build`

---

## 7. Completion criteria & review questions for user

Before authorizing implementation, please confirm if these defaults look right:

1. **Backup RPO staleness policy (`backup_max_age_hours: 36`, `backup_freshness_required: false` default):** Alerts automatically (`"backup_stale"`, `event_platform_backup_healthy = 0`) whenever a verified backup exists and ages past 36 hours, while allowing fresh/RDS deployments without local `pg_dump` heartbeats to stay healthy unless `BACKUP_FRESHNESS_REQUIRED=true` is set. Keep 36 hours as the default?
2. **`GET /_metrics` defense-in-depth:** Restricted at Nginx to `127.0.0.0/8`, `::1`, and `${PROXY_HEALTH_ALLOW_CIDR}` (identical to `/_readiness`), plus optional constant-time `Authorization: Bearer <METRICS_SCRAPE_TOKEN>` (`>= 32` bytes in production when set) and a 5-second singleflight `OpsSnapshot` cache. Confirm?
3. **Public pagination cap & keyset cursor behavior:** Unauthenticated `GET /api/v1/events` (`API-14`) and `GET /api/v1/events/{id}/program` (`API-16`) reject `page > 1,000` with `400 validation_failed` (`code: "range"`), while `API-47`, `API-72`, and Wave 2 `API-97` gain additive `cursor` / `next_cursor` pagination that skips `COUNT(*)` when `cursor` is supplied. Confirm?
