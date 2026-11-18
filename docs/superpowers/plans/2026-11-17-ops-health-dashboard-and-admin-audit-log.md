# In-App System Health Dashboard and Unified Admin Audit Log Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.
>
> **Execution boundary:** This document is a plan only. Do not implement code, run migrations, install dependencies, commit, or deploy until the user reviews this plan and explicitly authorizes execution. Resolve available equivalents of the template's skill names when implementation is requested. Do not modify `docs/SYSTEM_DESIGN.md`, `install.ps1`, or `docs/superpowers/plans/2026-11-17-ticket-check-in.md` during planning.

**Goal:** Give Admins real-time in-app visibility into operational health, queue/outbox backlogs, storage cleanup gauges, and zero-drift data-integrity invariants at `/admin/health` (`API-96`), and close `V53` / `Q51` with a tamper-evident, append-only `admin_audit_logs` table and filterable `/admin/audit-logs` viewer (`API-97`) covering high-impact Admin mutations.

**Architecture:**
1. **In-App System Health Dashboard (`API-96` + `/admin/health`):** Extend `src/services/ops.rs` (`OpsSnapshot`, `collect_snapshot`, `OpsSnapshot::breaches`) additively with `v1.7` waiting-list/fallback invariants (`waitlisted_with_active_conflict`, `waitlisted_without_application`, `orphan_requested_fallbacks`, `activated_fallback_mismatch`, plus advisory `waitlist_promotion_stall`) and storage cleanup gauges (`speaker_submission_files` and `user_avatars`). Preserve PostgreSQL 17 role isolation (`app_runtime` vs `loco_queue` owned by `app_queue` in `deploy/postgres/roles.sql` and `tests/queue/db_roles.rs`) by replacing `collect_queue_metrics`'s per-call transient connection with a bounded 1-connection `QueueMonitorPool` (`app_queue`) cached in `ctx.shared_store` when `QUEUE_URL != DATABASE_URL`. Expose `GET /api/v1/admin/ops/health` (`RequireAdmin`, `Cache-Control: no-store`, always `200 OK` JSON even when `healthy == false`) and render `/admin/health` (`AdminHealthPage.tsx`).
2. **Unified Append-Only Admin Audit Log (`API-97` + `admin_audit_logs`, closing `V53` / `Q51`):** Add `admin_audit_logs` with strict `CHECK` allowlists on `action`, `target_type`, and `jsonb_typeof(metadata) = 'object'`, plus `REVOKE UPDATE, DELETE ON admin_audit_logs FROM app_runtime;` in `deploy/postgres/harden.sql`. Record strongly typed, zero-PII/zero-secret audit rows **inside the same `DatabaseTransaction`** as the state mutation across `admin_users` (`change_role`, `suspend`, `reactivate`, `verify_account`), `events` (`publish`, `cancel`, `delete`), `waitlist` (`promote`, `promote_next`), and `email_ownership_policies` (`update_admin_settings`). Resolve `actor` and `target` display names at read time in `GET /api/v1/admin/audit-logs` (`REPEATABLE READ READ ONLY` snapshot) and render `/admin/audit-logs` (`AdminAuditLogsPage.tsx`).

**Tech Stack:** Existing Rust 1.95.0, Loco 1.3.1, Axum 0.8, SeaORM 2.0, PostgreSQL 17, React 19, TypeScript, Vite, Vitest and Testing Library. Zero new Rust crates, zero new npm packages.

**Spec:** Finding 11 in `docs/superpowers/2026-11-17-feature-recommendations.md` and sections 1–6 below. Baseline references: `src/services/ops.rs`, `src/tasks/{ops_report,check_registration_counters}.rs`, `src/models/{speaker_submission_fallbacks,account_verification_audits,email_ownership_policy_audits}.rs`, `deploy/monitoring/queries.sql`, `deploy/postgres/{roles,harden}.sql`, `tests/queue/db_roles.rs`, `docs/IMPLEMENTATION_BACKLOG_v1.3.md` (`BL-09` / `V53`), `AGENTS.md`, and `.claude/skills/loco/SKILL.md`. All new contracts in this document are **Proposed / Pending review**.

---

## Global constraints

- Follow `AGENTS.md`, `.claude/skills/loco/SKILL.md`, and `.claude/skills/loco/doctrine.md`.
- **“Generate, then edit.”** Generate scaffolding via:
  - `cargo loco generate migration add_admin_audit_logs`
  - `cargo loco generate controller admin_ops --api`
  - `cargo loco generate controller admin_audit_logs --api`
  Register the migration at `// inject-above` in `migration/src/lib.rs`, wire routes in `src/app.rs`, run `cargo loco db migrate` and `cargo loco db entities`, and never hand-edit `src/models/_entities/`. Never modify already-applied migrations.
- **“Use the batteries.”** Reuse `RequireAdmin`, `ValidQuery`, `OptionalValidJson`, `PageParams`, `services::fetch_page`, `services::begin_locking_tx`, `ctx.shared_store`, and `views::common::{rfc3339, ListResponse}`. Add zero Rust crates and zero npm packages.
- **“Fat model, slim controller.”** Keep `AuditAction`, `AuditTargetType`, `AuditPayload`, append-only `before_save` guards, and `Model::record_in_tx` on `src/models/admin_audit_logs.rs`; keep read-time snapshot pagination/batch resolution in `src/services/admin_audit_logs.rs` and health snapshot aggregation in `src/services/ops.rs`; keep `src/controllers/admin_ops.rs` and `src/controllers/admin_audit_logs.rs` to thin request parsing and DTO rendering.
- **PostgreSQL 17 `app_runtime` vs `loco_queue` role boundary (CRITICAL — `V42`):**
  1. In `deploy/postgres/roles.sql` (verified by `tests/queue/db_roles.rs:503-508`), `ctx.db` (`DATABASE_URL` = `app_runtime`) holds privileges in `SCHEMA public` **only** and is explicitly denied `SELECT` on `loco_queue.pg_loco_queue` (`app_owner` gets monitoring `SELECT` on `loco_queue`, while `app_queue` via `QUEUE_URL` owns `loco_queue` with `search_path = loco_queue` and has zero rights in `public`).
  2. **Never grant `app_runtime` `USAGE` or `SELECT` on `loco_queue`.** Instead, preserve `src/services/ops.rs::collect_queue_metrics`'s split-connection boundary (`QueueConfig::Postgres(q)` using `q.uri`), and eliminate per-request TCP/TLS/SCRAM connection churn on `API-96` by registering a bounded single-connection `QueueMonitorPool` (`max_connections = 1`, `min_connections = 0`, `connect_timeout = 2s`, `acquire_timeout = 3s`, `idle_timeout = 300s`, `sqlx_logging = false`) in `ctx.shared_store` inside `Hooks::after_context` (`src/app.rs`) whenever `q.uri != ctx.config.database.uri` (falling back cleanly to a one-shot connection if `QueueMonitorPool` is absent in standalone task/test contexts).
- **Append-only `admin_audit_logs`, `NOSUPERUSER` migration safety, and `App::truncate`:**
  1. Raw SQL in `add_admin_audit_logs` omits manual `BEGIN`/`COMMIT` (SeaORM wraps migrations in a transaction) and starts with `SET LOCAL lock_timeout = '5s';`, using only standard DDL executable by `NOSUPERUSER` `app_owner`.
  2. Add `REVOKE UPDATE, DELETE ON admin_audit_logs FROM app_runtime;` to `deploy/postgres/harden.sql` and verify both static presence and live `UPDATE` + `DELETE` permission denial in `tests/queue/db_roles.rs`.
  3. Add `truncate_table(&ctx.db, admin_audit_logs::Entity).await?;` before `users::Entity` in `App::truncate` (`src/app.rs`) so test truncation respects `actor_user_id REFERENCES users(id) ON DELETE RESTRICT`.
- **Transactional atomicity, lock order (`docs/SYSTEM_DESIGN.md` §5.6), and zero-PII metadata:**
  1. Every audited Admin mutation writes its `admin_audit_logs` row inside the **same `DatabaseTransaction`** before `tx.commit().await?`, and **only when a real state change occurs** (idempotent no-ops never emit duplicate audit rows).
  2. `admin_audit_logs` has only one FK: `actor_user_id REFERENCES users(id) ON DELETE RESTRICT` (`target_pid` is an un-referenced `UUID` so hard-deleting a `draft` event via `API-33` commits `event.draft_deleted` cleanly). Every audited transaction already holds `FOR UPDATE` (`admin_users`, `identity`, `email_ownership_policies`) or `FOR SHARE` (`events`, `waitlist`) on `users(id = actor_user_id)` before appending the leaf `admin_audit_logs` row, so PostgreSQL's FK `FOR KEY SHARE` check introduces zero new lock edges and zero `40P01` deadlock risk.
  3. `metadata` must **never** contain email addresses, password hashes, tokens, API keys, IP addresses, or `online_url`. Enforce this via both a closed Rust enum (`AuditPayload`) and a recursive `before_save` key denylist check.
- **Concurrent workspace file note:** Re-read `src/app.rs`, `migration/src/lib.rs`, `frontend/src/App.tsx`, and `frontend/src/components/layout/AppShell.tsx` right before editing so concurrent check-in (`API-70..72`, `/admin/check-in`) additions remain untouched.
- Future verification commands before completion: `cargo fmt --all --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `npm.cmd --prefix frontend run lint`, `npm.cmd --prefix frontend test`, and `npm.cmd --prefix frontend run build`.

---

## 1. Verified baseline and scope

Inspected on 2026-11-17. Recheck before implementation.

| Existing file | Relevant current behavior |
|---|---|
| `src/services/ops.rs` (lines 14–290) | Defines `OpsSnapshot` (21 fields across outbox, email, `pg_loco_queue`, §19.3 event/outbox drift, and §19.3.6 attendee invariants), `OpsSnapshot::breaches()`, and `collect_snapshot(&ctx)`. `collect_queue_metrics` (lines 177–191) queries `&ctx.db` when `q.uri == ctx.config.database.uri`, or opens/closes a transient 1-connection `DatabaseConnection` to `q.uri` (`app_queue`) on each call. Missing `v1.7` waitlist/fallback invariants and storage cleanup gauges. |
| `src/tasks/{ops_report,check_registration_counters}.rs` | `OpsReport` prints `OpsSummary` JSON to stdout and exits non-zero on breach (unless `allow_degraded:true`). `CheckRegistrationCounters` (lines 68–92) already calls `speaker_submission_fallbacks::Model::reconcile_waitlist(&ctx.db)`. |
| `src/models/speaker_submission_fallbacks.rs` (lines 196–282) | Defines `WaitlistReconciliationReport` (`promotion_stall`, `fallback_stuck`, `fallback_link_mismatch`, `waitlisted_without_application`) and `Model::reconcile_waitlist` (`to_regclass`-guarded). |
| `deploy/postgres/{roles,harden}.sql` & `tests/queue/db_roles.rs` | Enforces 3-role topology (`app_owner`, `app_runtime`, `app_queue`); `app_runtime` is denied `SELECT` on `loco_queue.pg_loco_queue` and `UPDATE`/`DELETE` on existing audit tables (`account_verification_audits`, `email_ownership_policy_audits`). |
| `src/services/admin_users.rs` & `src/controllers/admin_users.rs` | `suspend_with_avatar` (`API-45`), `reactivate_with_avatar` (`API-46`, currently takes no body), `change_role_with_avatar` (`API-49`), and `verify_account` → `identity::verify_account_manual` (`API-57`). Only `API-57` writes a DB audit (`account_verification_audits`); `API-45/46/49` only emit `tracing::info!`. |
| `src/services/events.rs` & `src/controllers/admin_events.rs` | `delete` (`API-33`, hard-deletes `draft` row), `publish` / `publish_tx` (`API-34`), and `cancel` (`API-35`, takes `reason: String`). None write to a unified Admin audit table. |
| `src/services/waitlist.rs` & `src/controllers/{admin_waitlist,admin_events}.rs` | `waitlist::promote` / `promote_in_tx` (`API-67`, single promotion with `override_fifo` + `override_reason`) and `waitlist::promote_next` (`API-68`, batch FIFO promotion). |
| `src/services/email_ownership_policies.rs` & `migration/src/m20261601_000001_email_ownership_policies.rs` | `update_admin_settings` / `update_admin_settings_in_tx` (`API-63`) updates singleton `email_ownership_policies (id = 1)` (which has a `SMALLINT` PK `id = 1` and **no `pid` column**) and appends per-key rows to `email_ownership_policy_audits` when `old_value != new_value`. |
| `src/app.rs` (lines 59–187) | Populates `ctx.shared_store`, registers controller routes, and truncates tables child-before-parent in `App::truncate`. |
| `frontend/src/components/layout/AppShell.tsx` & `frontend/src/App.tsx` | Renders Admin sidebar links (`/admin/events`, `/admin/check-in`, `/admin/registrations`, `/admin/waitlist`, `/admin/review`, `/admin/users`, `/admin/notifications`, `/admin/settings`) and `<RequireAdmin>` routes; no `/admin/health` or `/admin/audit-logs` screens yet. |

### Proposed product defaults (for user review)

1. **API numbering (`API-96..97`):** Following `API-01..69` (`main`), `API-70..72` (`ticket-check-in`), `API-73..83` (Wave 1 Plans 2–5), and `API-84..95` (Wave 2 Plans 7–10), this plan assigns **`API-96`** (`GET /api/v1/admin/ops/health`) and **`API-97`** (`GET /api/v1/admin/audit-logs`).
2. **`200 OK` HTTP semantics on degraded health (`API-96`):** When one or more thresholds breach (`healthy == false`), `API-96` still returns **`200 OK`** (`Cache-Control: no-store`) so the Admin SPA renders the red degraded banner and breached-threshold diagnostic cards cleanly (only database/queue connectivity failures return `503`). `cargo loco task ops_report` keeps its existing non-zero CLI exit on breach unless `allow_degraded:true` is passed.
3. **Backwards-compatible optional `reason` on `API-46` (`POST /api/v1/admin/users/{id}/reactivate`):** Because existing clients (`AdminUsersPage.tsx:212` and request/concurrency tests) send `POST .../reactivate` with an empty body, `API-46` will accept `OptionalValidJson<ReactivateParams>` (`{ reason?: string }`, `1..=1000` single-line chars when provided) so empty-body callers keep working unchanged while optional reactivation reasons are persisted in `admin_audit_logs.metadata`.
4. **Deterministic target UUID for singleton policy (`EMAIL_OWNERSHIP_POLICY_TARGET_PID`):** Because `email_ownership_policies` is a `SMALLINT` singleton (`id = 1`) with no `pid` column, `policy.email_ownership_updated` uses the constant UUID `00000000-0000-0000-0000-000000000001` (`EMAIL_OWNERSHIP_POLICY_TARGET_PID`), enabling exact index-backed filtering on `(target_type = 'policy', target_pid)` in `API-97`.
5. **Coexistence with specialized audit tables:** `account_verification_audits` (`v1.5`) and `email_ownership_policy_audits` (`v1.6`) remain intact for `API-44`, `API-57`, and `API-62/63`, while `admin_audit_logs` records `user.verified_by_admin` (referencing `verification_audit_id`) and `policy.email_ownership_updated` alongside user, event, and waitlist Admin mutations for a single unified chronological Admin audit trail (`V53` / `Q51`).

---

## 2. Database, role-isolation, and reconciliation contracts

### 2.1. Schema migration (`add_admin_audit_logs`)

```sql
SET LOCAL lock_timeout = '5s';

CREATE TABLE admin_audit_logs (
  id            BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
  pid           UUID NOT NULL,
  actor_user_id BIGINT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  action        VARCHAR(64) NOT NULL,
  target_type   VARCHAR(32) NOT NULL,
  target_pid    UUID NOT NULL,
  metadata      JSONB NOT NULL DEFAULT '{}'::jsonb,
  created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
  CONSTRAINT uq_admin_audit_logs_pid UNIQUE (pid),
  CONSTRAINT ck_admin_audit_logs_action CHECK (
    action IN (
      'user.role_changed',
      'user.suspended',
      'user.reactivated',
      'user.verified_by_admin',
      'event.published',
      'event.cancelled',
      'event.draft_deleted',
      'waitlist.promoted',
      'policy.email_ownership_updated'
    )
  ),
  CONSTRAINT ck_admin_audit_logs_target_type CHECK (
    target_type IN ('user', 'event', 'registration', 'policy')
  ),
  CONSTRAINT ck_admin_audit_logs_action_target_pair CHECK (
    (action IN ('user.role_changed', 'user.suspended', 'user.reactivated', 'user.verified_by_admin') AND target_type = 'user')
    OR (action IN ('event.published', 'event.cancelled', 'event.draft_deleted') AND target_type = 'event')
    OR (action = 'waitlist.promoted' AND target_type = 'registration')
    OR (action = 'policy.email_ownership_updated' AND target_type = 'policy')
  ),
  CONSTRAINT ck_admin_audit_logs_metadata_object CHECK (
    jsonb_typeof(metadata) = 'object'
  )
);

CREATE INDEX ix_admin_audit_logs_created
  ON admin_audit_logs (created_at DESC, id DESC);

CREATE INDEX ix_admin_audit_logs_actor_created
  ON admin_audit_logs (actor_user_id, created_at DESC, id DESC);

CREATE INDEX ix_admin_audit_logs_target_created
  ON admin_audit_logs (target_type, target_pid, created_at DESC, id DESC);
```

Dev-only `down` migration:
```sql
DROP TABLE IF EXISTS admin_audit_logs;
```

Hardening addition in `deploy/postgres/harden.sql`:
```sql
-- Post-v1.7 (V53 / Q51): unified admin audit log is strictly append-only.
REVOKE UPDATE, DELETE ON admin_audit_logs FROM app_runtime;
```

### 2.2. PostgreSQL 17 queue-monitoring pool (`QueueMonitorPool`) & role isolation

1. In `src/services/ops.rs`, introduce `pub struct QueueMonitorPool(DatabaseConnection);` with `pub async fn connect_from_config(config: &loco_rs::config::Config) -> Result<Option<Self>>`:
   - Returns `Ok(None)` when `config.queue` is not `Some(QueueConfig::Postgres(q))` or when `q.uri == config.database.uri` (single-URL dev/test mode where `&ctx.db` is used directly).
   - When `q.uri != config.database.uri` (production and 3-role `V42` environments where `DATABASE_URL` is `app_runtime` and `QUEUE_URL` is `app_queue`), configures `let mut opt = ConnectOptions::new(q.uri.clone());` with `opt.max_connections(1).min_connections(0).connect_timeout(Duration::from_secs(2)).acquire_timeout(Duration::from_secs(3)).idle_timeout(Duration::from_secs(300)).connect_lazy(true).sqlx_logging(false);` and opens the lazy SeaORM 2.0 pool via `Database::connect(opt).await?` (so boot never opens an unnecessary idle socket until `ops_report` or `API-96` runs).
2. Wire `if let Some(pool) = QueueMonitorPool::connect_from_config(&ctx.config).await? { ctx.shared_store.insert(Arc::new(pool)); }` in `Hooks::after_context` (`src/app.rs`).
3. In `collect_queue_metrics(ctx: &AppContext)`:
   - If `q.uri == ctx.config.database.uri`, query `&ctx.db`.
   - Else if `let Some(pool) = ctx.shared_store.get::<Arc<QueueMonitorPool>>()`, query `&pool.0` (`app_queue`, whose `search_path = loco_queue` reads `loco_queue.pg_loco_queue` without touching `public`).
   - Else fall back to the existing 1-connection `Database::connect` + `close()` path so ad-hoc CLI/test contexts without `after_context` continue to work.
4. In `tests/queue/db_roles.rs`, assert:
   - `harden.sql` contains `admin_audit_logs`.
   - `runtime_db` (`app_runtime`) can `INSERT` and `SELECT` on `public.admin_audit_logs`, is denied `UPDATE public.admin_audit_logs` and `DELETE FROM public.admin_audit_logs`, and remains denied `SELECT count(*) FROM loco_queue.pg_loco_queue`.
   - `queue_db` (`app_queue`) can run `ops`'s read-only `pg_loco_queue` metrics query while remaining denied `SELECT count(*) FROM public.admin_audit_logs`.

### 2.3. Additive `OpsSnapshot` fields & threshold breaches (`src/services/ops.rs`)

Extend `OpsSnapshot` additively (all `to_regclass`-guarded where tables postdate early migrations so `tc_mig_*` intermediate checks stay green):

1. **`v1.7` waiting-list & speaker-fallback invariants** (reusing/extending `speaker_submission_fallbacks::Model::reconcile_waitlist` + `event_participations`, forward-compatible with Wave 2 Plan 10 `revision_requested`):
   - `waitlisted_with_active_conflict: i64` — count of `event_participations` rows `p` in `status = 'waitlisted'` where another row `p2` (`p2.id <> p.id`) on `(event_id, user_id)` exists in `p2.status IN ('registered', 'pending', 'waitlisted', 'approved', 'revision_requested')` (matching `ACTIVE_STATUSES` / `uq_event_participations_active`; `breaches`: `"waitlisted_with_active_conflict_gt_0"`).
   - `waitlisted_without_application: i64` — `waitlisted` attendee rows missing `attendee_applications` or `waitlisted_at` (`breaches`: `"waitlisted_without_application_gt_0"`).
   - `orphan_requested_fallbacks: i64` — `speaker_submission_fallbacks` rows still in `intent_status = 'requested'` while the parent speaker participation `p.status NOT IN ('pending', 'revision_requested')` (equivalent to `<> 'pending'` on `main` today, generalizing §19.3.7 `fallback_stuck` while preserving `requested` fallbacks across `pending -> revision_requested -> pending` once Wave 2 Plan 10 `API-94` lands; `breaches`: `"orphan_requested_fallbacks_gt_0"`).
   - `activated_fallback_mismatch: i64` — `speaker_submission_fallbacks` rows in `intent_status = 'activated'` whose `activated_participation_id` lacks a matching `attendee_applications` row with `source_speaker_submission_id = f.submission_id` and `source_type = 'speaker_fallback'` (`breaches`: `"activated_fallback_mismatch_gt_0"`).
   - `waitlist_promotion_stall: i64` — published future events with open review slots while active waitlisted users wait (advisory gauge per §19.3.7 & `check_registration_counters.rs:68`; surfaced in `invariants` without flipping `healthy` to `false`).
2. **Storage cleanup gauges** (matching `deploy/monitoring/queries.sql` Queries 8 & 12, parameterized by `settings.submission_files.pending_upload_grace_seconds`):
   - `submission_files_stale_pending: i64` (`status = 'pending' AND upload_expires_at + grace < now() - interval '15 minutes'`; `breaches`: `"submission_files_stale_pending_gt_0"`).
   - `submission_files_unpurged_1h: i64` (informational).
   - `submission_files_unpurged_24h: i64` (`status IN ('superseded', 'rejected', 'expired', 'deleted') AND object_deleted_at IS NULL AND greatest(ended_at, upload_expires_at + grace) < now() - interval '24 hours'`; `breaches`: `"submission_files_unpurged_24h_gt_0"`).
   - `avatars_stale_pending: i64` (`status = 'pending' AND upload_expires_at < now() - interval '15 minutes'`; `breaches`: `"avatars_stale_pending_gt_0"`).
   - `avatars_retired_unpurged_1h: i64` (informational).
   - `avatars_retired_unpurged_24h: i64` (`status = 'retired' AND object_key IS NOT NULL AND object_deleted_at IS NULL AND purge_after < now() - interval '24 hours'`; `breaches`: `"avatars_retired_unpurged_24h_gt_0"`).

---

## 3. API and transactional audit contracts (`API-96..97`)

### 3.1. `API-96` — `GET /api/v1/admin/ops/health`

- **Auth:** `RequireAdmin` (`401 unauthorized`, `403 forbidden` / `account_suspended`).
- **Headers:** `Cache-Control: no-store`.
- **Response (`200 OK`, `AdminOpsHealthView`):**
```json
{
  "healthy": true,
  "generated_at": "2026-11-17T16:45:00Z",
  "breaches": [],
  "outbox": {
    "pending": 0,
    "processing": 0,
    "failed": 0,
    "oldest_unfinished_age_secs": 0,
    "expired_leases_5m": 0
  },
  "email_notifications": {
    "pending": 0,
    "sending": 0,
    "sent_1h": 12,
    "failed_1h": 0,
    "pending_stale_1h": 0,
    "expired_leases_5m": 0
  },
  "queue": {
    "queued": 0,
    "backlog_5m": 0,
    "failed_1h": 0,
    "failed_total": 0,
    "table_missing": false
  },
  "invariants": {
    "registration_counter_drift": 0,
    "approved_speaker_count_drift": 0,
    "published_without_outbox": 0,
    "attendee_without_application": 0,
    "attendee_decision_mismatch": 0,
    "attendee_self_review": 0,
    "active_participation_duplicates": 0,
    "waitlisted_with_active_conflict": 0,
    "waitlisted_without_application": 0,
    "orphan_requested_fallbacks": 0,
    "activated_fallback_mismatch": 0,
    "waitlist_promotion_stall": 0,
    "pending_application_count": 2,
    "pending_oldest_age_secs": 180
  },
  "storage_cleanup": {
    "submission_files_stale_pending": 0,
    "submission_files_unpurged_1h": 0,
    "submission_files_unpurged_24h": 0,
    "avatars_stale_pending": 0,
    "avatars_retired_unpurged_1h": 0,
    "avatars_retired_unpurged_24h": 0
  }
}
```

### 3.2. Transactional Admin audit hooks (`admin_audit_logs::Model::record_in_tx`)

Every hook runs inside the **existing `DatabaseTransaction`** of the mutation, using `fresh_actor.id` / `admin_row.id` verified on the locked `users` row, and skips insertion on idempotent no-op replays:

| Service function & Endpoint | `action` | `target_type` | `target_pid` | `metadata` JSON (zero PII/secrets) | No-op skip condition |
|---|---|---|---|---|---|
| `admin_users::change_role_with_avatar` (`API-49`, `PATCH /api/v1/admin/users/{id}/role`) | `user.role_changed` | `user` | `updated.pid` | `{ "from_role": "user", "to_role": "admin" }` | `previous_role == new_role` |
| `admin_users::suspend_with_avatar` (`API-45`, `POST /api/v1/admin/users/{id}/suspend`) | `user.suspended` | `user` | `updated.pid` | `{ "reason": "<reason>" }` | Already `suspended` |
| `admin_users::reactivate_with_reason_and_avatar` (`API-46`, `POST /api/v1/admin/users/{id}/reactivate`) | `user.reactivated` | `user` | `updated.pid` | `{}` or `{ "reason": "<reason>" }` when provided | Already `active` |
| `identity::verify_account_manual_in_tx` via `admin_users::verify_account` (`API-57`, `POST /api/v1/admin/users/{id}/verify-account`) | `user.verified_by_admin` | `user` | `updated.pid` | `{ "verification_audit_id": "<audit_pid>", "reason"?: "<reason>" }` | Already verified (`changed == false`) |
| `events::publish_tx` (`API-34`, `POST /api/v1/admin/events/{event_id}/publish`) | `event.published` | `event` | `event.pid` | `{ "title": "<event.title>" }` | Already `published` |
| `events::cancel` (`API-35`, `POST /api/v1/admin/events/{event_id}/cancel`) | `event.cancelled` | `event` | `event.pid` | `{ "title": "<event.title>", "reason": "<reason>" }` | Already `cancelled` |
| `events::delete` (`API-33`, `DELETE /api/v1/admin/events/{event_id}`) | `event.draft_deleted` | `event` | `g.event.pid` | `{ "title": "<g.event.title>" }` (recorded right before `Entity::delete_by_id`) | Non-draft rejected (`409`) |
| `waitlist::promote_in_tx` (`API-67`) & `waitlist::promote_next` (`API-68`) | `waitlist.promoted` | `registration` | `participation.pid` | `{ "event_pid": "<uuid>", "applicant_user_id": "<uuid>", "override_fifo": true, "promoted_mode": "admin_override", "reason"?: "<override_reason>" }` | Already `pending` with `promoted_at` (or 0 candidates in `API-68`); auto-FIFO system promotions (`promoted_by = NULL`) do not write Admin audit rows |
| `email_ownership_policies::update_admin_settings_in_tx` (`API-63`, `PATCH /api/v1/admin/settings/email-ownership`) | `policy.email_ownership_updated` | `policy` | `00000000-0000-0000-0000-000000000001` | `{ "changes": { "require_email_ownership_for_password_reset"?: { "from": true, "to": false }, "require_email_ownership_for_event_emails"?: { "from": true, "to": false } } }` | `!reset_changed && !event_changed` |

### 3.3. `API-97` — `GET /api/v1/admin/audit-logs`

- **Auth:** `RequireAdmin`, `Cache-Control: no-store`.
- **Query parameters (`ValidQuery<AdminAuditLogQuery>`):**
  - `action: Option<String>` — must match one of the 9 allowlisted actions (`400 validation_failed` with code `invalid_action` otherwise).
  - `target_type: Option<String>` — `user | event | registration | policy` (`400 validation_failed` with code `invalid_target_type` otherwise).
  - `actor_id: Option<String>` — UUID of acting Admin (`400 validation_failed` with code `invalid_uuid` if malformed; unknown UUID returns empty `data: []`).
  - `target_id: Option<String>` — UUID of target entity (`400 validation_failed` with code `invalid_uuid` if malformed; when `target_type` is omitted, query supplies `target_type IN ('user', 'event', 'registration', 'policy')` alongside `target_pid = $1` so PostgreSQL can utilize `ix_admin_audit_logs_target_created`).
  - `from: Option<DateTime<FixedOffset>>`, `to: Option<DateTime<FixedOffset>>` — inclusive `[from, to]` bounds on `created_at` (`400 validation_failed` on `to` with code `after_from` when `from > to`).
  - `#[serde(flatten)] #[validate(nested)] page: PageParams` (`page` `1..=1_000_000`, `page_size` `1..=100`, default `25`).
- **Read-time resolution (`REPEATABLE READ READ ONLY` snapshot in `src/services/admin_audit_logs.rs`):**
  - Order by `created_at DESC, id DESC`.
  - Batch-load actors (`users` by `actor_user_id IN (...)`) and live targets (`users` by `pid`, `events` by `pid`, `event_participations` + `users` + `events` by `pid`; `policy` resolved deterministically in memory) with zero N+1 queries.
  - When an `event` row no longer exists (`event.draft_deleted`), resolve `display_name` from `metadata["title"]` and set `target.exists = false` so the SPA renders plain text instead of a dead `/admin/events/:id` link.
- **Response (`200 OK`, `ListResponse<AdminAuditLogView>`):**
```json
{
  "data": [
    {
      "id": "018f0000-0000-7000-8000-000000000099",
      "action": "waitlist.promoted",
      "actor": {
        "id": "11111111-1111-4111-8111-111111111111",
        "name": "Quản trị viên A"
      },
      "target": {
        "type": "registration",
        "id": "22222222-2222-4222-8222-222222222222",
        "display_name": "Nguyễn Văn B — Rust Meetup",
        "exists": true
      },
      "metadata": {
        "event_pid": "33333333-3333-4333-8333-333333333333",
        "applicant_user_id": "44444444-4444-4444-8444-444444444444",
        "override_fifo": true,
        "promoted_mode": "admin_override",
        "reason": "Diễn giả khách mời bổ sung"
      },
      "created_at": "2026-11-17T16:40:12Z"
    }
  ],
  "meta": {
    "page": 1,
    "page_size": 25,
    "total_pages": 1,
    "total_items": 1
  }
}
```

---

## 4. Frontend UX contract (`/admin/health` & `/admin/audit-logs`)

1. **Admin Navigation & Routes (`AppShell.tsx` & `App.tsx`):**
   - Add two `<NavLink>` items at the bottom of the `aside.admin-sidebar` in `frontend/src/components/layout/AppShell.tsx`:
     - `/admin/health` (`Activity` icon from `lucide-react`, label `Sức khỏe hệ thống`)
     - `/admin/audit-logs` (`ScrollText` icon from `lucide-react`, label `Nhật ký quản trị`)
   - Register `<RequireAdmin>` routes `/admin/health` (`AdminHealthPage`) and `/admin/audit-logs` (`AdminAuditLogsPage`) in `frontend/src/App.tsx`.
2. **System Health Dashboard (`frontend/src/pages/admin/AdminHealthPage.tsx`):**
   - **Header & Verdict Banner:** Page title `Sức khỏe hệ thống`, last-checked timestamp formatted via `formatEventDateTime(data.generated_at)` (`Asia/Ho_Chi_Minh`), manual `Làm mới` (`RotateCw`) button with `AbortController` + request sequence guard (matching `AdminSettingsPage.tsx`), and prominent `<Alert tone={data.healthy ? 'success' : 'destructive'}>` overall verdict banner.
   - **Breached Threshold Cards:** When `data.breaches.length > 0`, render actionable Vietnamese alert cards mapping each breach code (e.g., `outbox_failed_gt_0`, `email_failed_1h_gt_5pct`, `queue_backlog_5m_gt_0`, `registration_counter_drift_gt_0`) to its operational meaning and direct Admin link (e.g., `/admin/notifications?status=failed`).
   - **Metric Stat Cards:** Grouped `Card` sections with `tabular-nums` gauges for Outbox (`pending`, `processing`, `failed`, `oldest_unfinished_age_secs`, `expired_leases_5m`), Email Notifications (`pending`, `sending`, `sent_1h`, `failed_1h`, `pending_stale_1h`, `expired_leases_5m`), Background Queue (`queued`, `backlog_5m`, `failed_1h`, `failed_total`, `table_missing`), Pending Review Queue (`pending_application_count`, `pending_oldest_age_secs`), and Storage Cleanup (`submission_files_*`, `avatars_*`).
   - **Invariant Checkmarks:** Table/grid of all 11 hard integrity invariants (`0` → green `CheckCircle2` badge `Đạt`, `> 0` → red `AlertTriangle` badge `Lệch: N`) plus advisory `waitlist_promotion_stall` (`> 0` → amber warning with link to `/admin/waitlist`).
3. **Unified Admin Audit Log Viewer (`frontend/src/pages/admin/AdminAuditLogsPage.tsx`):**
   - **URL-Synced Filter Bar (`useSearchParams`):** Dropdowns for `action` (all 9 actions with Vietnamese labels) and `target_type` (`Người dùng`, `Sự kiện`, `Đăng ký / Waitlist`, `Chính sách hệ thống`), text inputs for `actor_id` and `target_id` (UUID), `datetime-local` inputs for `from` and `to` (converted to RFC 3339 ISO strings), and a `Xóa bộ lọc` button.
   - **Paginated Audit Table:** Columns for `Thời gian` (`formatEventDateTime`), `Quản trị viên` (link to `/admin/users/:id` + short UUID), `Hành động` (`Badge` + `Bỏ qua FIFO` warning badge when `metadata.override_fifo === true`), `Đối tượng` (deep-link to `/admin/users/:id`, `/admin/events/:id`, `/admin/registrations/:id`, or `/admin/settings` when `target.exists` is true; plain text `(Bản nháp đã xóa)` badge when `target.exists` is false), and `Chi tiết` (clean structured key/value JSX rendering — zero `dangerouslySetInnerHTML`).
   - **Contextual Deep-Links:** Add compact `"Xem nhật ký quản trị"` links on `AdminUserDetailPage.tsx` (`/admin/audit-logs?target_type=user&target_id=<pid>`) and `AdminEventDetailPage.tsx` (`/admin/audit-logs?target_type=event&target_id=<pid>`).

---

## 5. File and interface map

| File | Planned change |
|---|---|
| `migration/src/m20261117_*_add_admin_audit_logs.rs` (generated) & `migration/src/lib.rs` | Create `admin_audit_logs` table, strict `CHECK` allowlists, and 3 composite indexes; register at `// inject-above`. |
| `deploy/postgres/harden.sql` & `tests/queue/db_roles.rs` | Add `REVOKE UPDATE, DELETE ON admin_audit_logs FROM app_runtime;`; extend static + live Postgres 17 role-isolation tests for `admin_audit_logs` and `QueueMonitorPool`. |
| `src/models/_entities/{admin_audit_logs,prelude,mod}.rs` | Regenerate via `cargo loco db entities`. |
| `src/models/admin_audit_logs.rs` & `src/models/mod.rs` | Define `AuditAction`, `AuditTargetType`, `AuditPayload`, `EMAIL_OWNERSHIP_POLICY_TARGET_PID`, append-only + forbidden-metadata-key `before_save` guard, and `Model::record_in_tx`. |
| `src/models/speaker_submission_fallbacks.rs` | Extend `reconcile_waitlist` (or add companion helper) so `orphan_requested_fallbacks` (`p.status NOT IN ('pending', 'revision_requested')`), `activated_fallback_mismatch` (`source_type = 'speaker_fallback'`), and `waitlisted_with_active_conflict` (`p2.id <> p.id` in `('registered', 'pending', 'waitlisted', 'approved', 'revision_requested')`) are computed in 1 read-only query. |
| `src/services/ops.rs` & `src/tasks/ops_report.rs` | Add `QueueMonitorPool`, `v1.7` waitlist/fallback fields, storage cleanup gauges, and threshold breach rules on `OpsSnapshot`; log new breach fields in `OpsReport`. |
| `src/services/admin_audit_logs.rs` & `src/services/mod.rs` | Implement `AuditLogFilter`, `AuditLogRow`, and `list` (`REPEATABLE READ READ ONLY` pagination + batch actor/target display-name resolution). |
| `src/services/{admin_users,identity,events,waitlist,email_ownership_policies}.rs` & `src/controllers/admin_users.rs` | Record `admin_audit_logs` rows inside existing transactions; support optional `ReactivateParams { reason }` via `OptionalValidJson` on `API-46` while keeping `admin_users::reactivate` signature intact for existing callers. |
| `src/controllers/{admin_ops,admin_audit_logs,mod}.rs` & `src/views/admin.rs` & `src/app.rs` | Implement `API-96` (`GET /api/v1/admin/ops/health`), `API-97` (`GET /api/v1/admin/audit-logs`), `AdminOpsHealthView`, `AdminAuditLogView`, `QueueMonitorPool` registration in `after_context`, route wiring, and `admin_audit_logs` truncation before `users` in `App::truncate`. |
| `frontend/src/types/api.ts` & `frontend/src/lib/api.ts` | Add `AdminOpsHealthView`, `AdminAuditAction`, `AdminAuditTargetType`, `AdminAuditLogView`, `getAdminOpsHealth`, and `getAdminAuditLogs`. |
| `frontend/src/pages/admin/{AdminHealthPage,AdminAuditLogsPage}.tsx` | Build System Health dashboard and filterable Admin Audit Log viewer. |
| `frontend/src/components/layout/AppShell.tsx`, `frontend/src/App.tsx`, `frontend/src/pages/admin/{AdminUserDetailPage,AdminEventDetailPage}.tsx` | Add Admin sidebar links, `<RequireAdmin>` routes, and contextual deep-links to filtered audit logs. |

---

## 6. Implementation tasks

### Task 1: `admin_audit_logs` migration, entity generation, `harden.sql`, and model invariants

**Files:**
- Create: `migration/src/m20261117_*_add_admin_audit_logs.rs`, `src/models/admin_audit_logs.rs`
- Modify: `migration/src/lib.rs`, `deploy/postgres/harden.sql`, `src/models/_entities/*`, `src/models/mod.rs`, `src/app.rs`, `tests/queue/db_roles.rs`

- [ ] **Step 1: Write failing tests** in `tests/queue/db_roles.rs` (asserting `harden.sql` restricts `admin_audit_logs` and `app_runtime` gets permission denied on `UPDATE` and `DELETE` while `INSERT` and `SELECT` succeed) and model unit/DB tests in `tests/models/` (rejecting unknown `action`/`target_type` pairs, non-object `metadata`, `ActiveModel::update` append-only violations, and forbidden PII/secret keys like `email`/`password`/`token` in `metadata`).
- [ ] **Step 2: Generate `add_admin_audit_logs`, apply SQL per §2.1, run `cargo loco db migrate` & `cargo loco db entities`, update `deploy/postgres/harden.sql` and `App::truncate` (`src/app.rs`), and implement `src/models/admin_audit_logs.rs`.**
- [ ] **Step 3: Run `cargo test --test mod queue::db_roles` and model tests** and verify 100% green.

### Task 2: `QueueMonitorPool`, `OpsSnapshot` `v1.7` + storage gauges, and `API-96` (`GET /api/v1/admin/ops/health`)

**Files:**
- Create: `src/controllers/admin_ops.rs`, `tests/requests/admin_ops.rs`
- Modify: `src/models/speaker_submission_fallbacks.rs`, `src/services/ops.rs`, `src/tasks/ops_report.rs`, `src/views/admin.rs`, `src/controllers/mod.rs`, `src/app.rs`, `tests/requests/mod.rs`, `tests/queue/db_roles.rs`

- [ ] **Step 1: Write failing request & role-boundary tests** in `tests/requests/admin_ops.rs` and `tests/queue/db_roles.rs`:
  1. `GET /api/v1/admin/ops/health` (`API-96`) enforces `RequireAdmin` (`401` guest, `403` plain user & suspended admin) and sets `Cache-Control: no-store`.
  2. Clean database returns `200 OK` with `healthy: true`, `breaches: []`, and all `outbox`, `email_notifications`, `queue`, `invariants` (including `waitlisted_with_active_conflict`, `waitlisted_without_application`, `orphan_requested_fallbacks`, `activated_fallback_mismatch`, `waitlist_promotion_stall`), and `storage_cleanup` gauges at `0`.
  3. Seeded threshold breaches (`outbox_failed > 0`, `orphan_requested_fallbacks > 0`, `submission_files_unpurged_24h > 0`) still return HTTP `200 OK` with `healthy: false` and the exact breach names in `breaches`, while advisory `waitlist_promotion_stall > 0` keeps `healthy: true`.
  4. Under the 3-role PostgreSQL 17 setup (`tests/queue/db_roles.rs`), queue metrics succeed via `app_queue` (`QueueMonitorPool`) while `app_runtime` remains isolated from `loco_queue`.
- [ ] **Step 2: Implement `QueueMonitorPool` in `ops.rs` + `App::after_context`, extend `OpsSnapshot` & `OpsSnapshot::breaches()`, and wire `admin_ops` controller + `AdminOpsHealthView`.**
- [ ] **Step 3: Run `cargo test --test mod requests::admin_ops` and `cargo test --test mod queue::db_roles`** and verify green.

### Task 3: Transactional Admin audit hooks across user, event, waitlist, and policy services

**Files:**
- Modify: `src/services/{admin_users,identity,events,waitlist,email_ownership_policies}.rs`, `src/controllers/admin_users.rs`
- Test: `tests/requests/admin_audit_logs.rs` (registered in `tests/requests/mod.rs`)

- [ ] **Step 1: Write failing transactional integration tests** in `tests/requests/admin_audit_logs.rs`:
  1. `API-49` (`change_role`), `API-45` (`suspend`), `API-46` (`reactivate` both with empty body `{}`/no body and with `{ "reason": "..." }`), and `API-57` (`verify-account`) each write exactly 1 `admin_audit_logs` row with zero email/password/token fields in `metadata`, and write **0** duplicate rows on idempotent replay.
  2. `API-34` (`publish`), `API-35` (`cancel`), and `API-33` (`DELETE` draft event) each write their respective `event.*` audit row inside the mutation transaction (`event.draft_deleted` commits cleanly after the `events` row is deleted, preserving `metadata.title`).
  3. `API-67` (`waitlist/{id}/promote` with `override_fifo = false` and `override_fifo = true`) and `API-68` (`promote-next`) write `waitlist.promoted` audit rows, whereas automatic system FIFO promotion (`API-18` cancel freeing a slot) writes **0** `admin_audit_logs` rows.
  4. `API-63` (`PATCH /admin/settings/email-ownership`) writes `policy.email_ownership_updated` with `target_pid = 00000000-0000-0000-0000-000000000001` when a toggle changes and **0** rows on a no-op save.
  5. Failed mutations (`403` self-role-change, `409 last_admin_protected`, `409 waitlist_fifo_violation`, `409` deleting a `published` event) roll back/abort with **0** `admin_audit_logs` rows.
- [ ] **Step 2: Wire `admin_audit_logs::Model::record_in_tx` into all 8 service paths and `OptionalValidJson<ReactivateParams>` into `API-46` while preserving `admin_users::reactivate` backwards compatibility.**
- [ ] **Step 3: Run `cargo test --test mod requests::admin_audit_logs`, `cargo test --test mod requests::admin_users`, and `cargo test --test mod services::role_concurrency`** and verify green.

### Task 4: `API-97` (`GET /api/v1/admin/audit-logs`) with read-time actor/target resolution

**Files:**
- Create: `src/services/admin_audit_logs.rs`, `src/controllers/admin_audit_logs.rs`
- Modify: `src/services/mod.rs`, `src/controllers/mod.rs`, `src/views/admin.rs`, `src/app.rs`
- Test: `tests/requests/admin_audit_logs.rs`

- [ ] **Step 1: Extend `tests/requests/admin_audit_logs.rs` with failing query/filter/security tests:**
  1. `GET /api/v1/admin/audit-logs` (`API-97`) enforces `RequireAdmin` and `Cache-Control: no-store`.
  2. Filters accurately by `action`, `target_type`, `actor_id`, `target_id` (both with and without `target_type`), and `[from, to]`, ordered deterministically by `(created_at DESC, id DESC)` with `PageParams` pagination.
  3. Resolves live `actor.name` (reflecting a subsequent `PATCH /api/v1/me` display-name update!) and live `target.display_name` (`exists: true`), while falling back to `metadata.title` with `target.exists: false` for `event.draft_deleted`.
  4. Rejects invalid `action`, `target_type`, malformed UUIDs, `from > to`, and out-of-range `page`/`page_size` with `400 validation_failed`, and leaks zero emails/tokens/hashes in response JSON.
- [ ] **Step 2: Implement `src/services/admin_audit_logs.rs`, `AdminAuditLogView`, and `src/controllers/admin_audit_logs.rs`, and register routes in `src/app.rs`.**
- [ ] **Step 3: Run `cargo test --test mod requests::admin_audit_logs`** and verify green.

### Task 5: Frontend `/admin/health` & `/admin/audit-logs` pages, Admin nav, and Vitest suite

**Files:**
- Create: `frontend/src/pages/admin/AdminHealthPage.tsx`, `frontend/src/pages/admin/AdminAuditLogsPage.tsx`, `frontend/src/pages/admin/AdminOpsAndAudit.test.tsx`
- Modify: `frontend/src/types/api.ts`, `frontend/src/lib/api.ts`, `frontend/src/components/layout/AppShell.tsx`, `frontend/src/App.tsx`, `frontend/src/pages/admin/{AdminUserDetailPage,AdminEventDetailPage}.tsx`

- [ ] **Step 1: Write failing Vitest + Testing Library tests in `frontend/src/pages/admin/AdminOpsAndAudit.test.tsx`:**
  1. `AdminHealthPage` renders green healthy state, red degraded state with breached-threshold cards, advisory `waitlist_promotion_stall` warning, invariant checkmarks, and manual `Làm mới` refresh without race conditions.
  2. `AdminAuditLogsPage` renders paginated audit entries, syncs `action`, `target_type`, `actor_id`, `target_id`, and `from`/`to` filters with URL search params, highlights `override_fifo: true`, links live targets, and renders deleted draft targets as non-clickable text (`target.exists === false`).
  3. Non-admin users navigating to `/admin/health` or `/admin/audit-logs` are blocked by `<RequireAdmin>`, while Admins see both sidebar links in `AppShell`.
- [ ] **Step 2: Implement API types/client helpers, `AdminHealthPage.tsx`, `AdminAuditLogsPage.tsx`, `AppShell.tsx` nav items, `App.tsx` routes, and contextual deep-links on `AdminUserDetailPage.tsx` and `AdminEventDetailPage.tsx`.**
- [ ] **Step 3: Run full verification gates:**
  - `cargo fmt --all --check`
  - `cargo clippy --all-targets -- -D warnings`
  - `cargo test`
  - `npm.cmd --prefix frontend run lint`
  - `npm.cmd --prefix frontend test`
  - `npm.cmd --prefix frontend run build`

---

## 7. Completion criteria & review questions for user

Before authorizing implementation (or moving on to **Finding 12**), please confirm if these defaults look right:

1. **HTTP `200 OK` on degraded health (`API-96`) + pooled `app_queue` read (`QueueMonitorPool`):** Returning `200 OK` (`Cache-Control: no-store`) when `healthy == false` lets `/admin/health` render breached-threshold alert cards cleanly (keeping CLI `ops_report` non-zero exit unchanged), while pooling 1 connection to `QUEUE_URL` (`app_queue`) in `ctx.shared_store` preserves strict PostgreSQL 17 isolation between `app_runtime` and `loco_queue`. Confirm?
2. **Audit scope & deterministic singleton policy UUID (`V53` / `Q51`):** Auditing the 9 Admin actions (`user.{role_changed,suspended,reactivated,verified_by_admin}`, `event.{published,cancelled,draft_deleted}`, `waitlist.promoted`, `policy.email_ownership_updated`) in `admin_audit_logs` alongside existing `account_verification_audits` and `email_ownership_policy_audits` — using `00000000-0000-0000-0000-000000000001` for the `email_ownership_policies (id = 1)` singleton and optional `reason` on `API-46` `reactivate` — closes `V53` without breaking any existing API contract. Should we also include attendee/speaker approve/reject (`API-40/41/50/51`) here, or keep `admin_audit_logs` focused on high-privilege governance/override mutations since `attendee_applications` and `speaker_submissions` already carry `reviewed_by` / `reviewed_at` / `review_note`?
3. **Manual refresh vs. auto-polling on `/admin/health`:** Starting with on-load fetch + manual `Làm mới` button avoids background DB/queue query load from idle Admin browser tabs. Confirm manual refresh (or prefer an optional 60-second opt-in auto-refresh toggle)?
