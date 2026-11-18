# In-App Notification Center Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.
>
> **Execution boundary:** This document is a plan only. Do not implement code, run migrations, install dependencies, commit, or deploy until the user reviews this plan and explicitly authorizes execution. Resolve available equivalents of the template's skill names when implementation is requested. Do not modify `docs/SYSTEM_DESIGN.md`, `install.ps1`, or `docs/superpowers/plans/2026-11-17-ticket-check-in.md` during planning.

**Goal:** Give every authenticated user a persistent, privacy-safe in-app notification inbox and header unread bell (`NotificationBell.tsx` + `/me/notifications` `NotificationsPage.tsx` backed by `API-120..122`), materializing lifecycle notifications directly inside `OutboxDispatchWorker` so active verified accounts whose external emails are skipped under `v1.6` (`email_ownership_verified_at IS NULL`)—or delayed by `.edu.vn`/corporate mail filters—never miss waitlist promotions, registration/proposal review outcomes, reminders, or schedule/cancellation updates.

**Architecture:**
1. **Decoupled Persistent Inbox (`user_notifications`):** Add a dedicated `user_notifications` table (`ON DELETE RESTRICT` to `users`, `ON DELETE SET NULL` to `events` and `outbox_events`) with `UNIQUE (dedupe_key)`, strict POSIX `target_path` validation (`^/[a-zA-Z0-9/_?=&-]+$` and `!~ '^//'`), composite/partial B-tree indexes for owner inbox listing, O(log N) unread badge counts, `ON DELETE SET NULL` FK maintenance, and bounded `FOR UPDATE SKIP LOCKED` retention cleanup in `purge_history` (`90` days for read rows, `180` days fallback for abandoned unread rows).
2. **Outbox-Driven Materialization & `v1.6` Ownership-Skip Bridge (`services::outbox`):** Inside `fan_out_batch_in_tx` (`event.published`), `fan_out_participants_batch_in_tx` (`event.cancelled`, `event.schedule_changed`, `event.reminder_24h`), and `create_single_recipient_in_tx` (all single-recipient participation/speaker/fallback types, plus Wave 2/3 types), idempotently insert `user_notifications` (`ON CONFLICT (dedupe_key) DO NOTHING`) for active `email_verified_at IS NOT NULL` recipients **even when `email_ownership_verified_at IS NULL`**. For `event.published`, `batch` selects active verified users who opted in (`notification_preferences.email_enabled = true`), materializing `user_notifications` for the entire opted-in `batch` while inserting `email_notifications` **only** `WHERE NOT $6::boolean OR b.ownership_verified`—preserving 100% identical `v1.6` SMTP behavior, `inserted_ids`, and `outbox_events.recipients_created` invariants.
3. **Owner-Isolated `/me/notifications` API (`API-120..122`) & Zero-WebSocket SPA (`ADR-009`):** Expose `GET /api/v1/me/notifications` (`API-120`, paginated inbox + envelope `unread_count: i64` + `unread_only` filter), `POST /api/v1/me/notifications/{notification_id}/read` (`API-121`, `BL-06` owner-only returning `404` even to Admins on foreign rows, idempotent `COALESCE(read_at, now())`), and `POST /api/v1/me/notifications/read-all` (`API-122`, optional `up_to_id` cursor preventing unseen mid-flight arrivals from being marked read), all emitting `Cache-Control: no-store`. Mount an accessible `<button aria-expanded aria-haspopup="dialog">` bell popover in `AppShell.tsx` and `/me/notifications` in `App.tsx`, refreshing on login/mount and on `>= 30s`-throttled route navigation and `document.visibilitychange` (`visible`) with zero WebSockets, zero Redis, and zero inline `style={{}}`.

**Tech Stack:** Existing Rust 1.95.0, Loco 1.3.1, Axum 0.8, SeaORM 2.0, PostgreSQL 17, React 19, TypeScript, Vite, Vitest and Testing Library. Zero new Rust crates, zero new npm packages, zero new background workers or cron schedules (extends existing `OutboxDispatchWorker` and `purge_history`).

**Spec:** Wave 4 Finding 25 (`API-120..122`) and sections 1–7 below. Baseline references: `src/services/{outbox,email_notifications}.rs`, `src/models/{outbox_events,email_notifications}.rs`, `src/tasks/purge_history.rs`, `src/authz/policies.rs` (`BL-06`), `deploy/postgres/{roles,harden}.sql`, `src/app.rs`, `frontend/src/{App,components/layout/AppShell,pages/me/MyTicketPage}.tsx`, `config/production.yaml` (`style-src 'self'`), `AGENTS.md`, `.claude/skills/loco/{SKILL,doctrine}.md`, and `.agents/skills/modern-web-guidance/SKILL.md`. All new contracts in this document are **Proposed / Pending review**.

---

## Global constraints

- Follow `AGENTS.md`, `.claude/skills/loco/SKILL.md`, and `.claude/skills/loco/doctrine.md`. When implementing the frontend task (Task 5), consult `.agents/skills/modern-web-guidance/SKILL.md` first for accessible popover/dialog keyboard and focus management patterns.
- **“Generate, then edit.”** Generate scaffolding via:
  - `cargo loco generate migration add_user_notifications`
  - `cargo loco generate controller user_notifications --api`
  Replace the generated migration with §2.1 before running `cargo loco db migrate` and `cargo loco db entities`, register the migration at `// inject-above` in `migration/src/lib.rs`, wire `controllers::user_notifications::routes()` in `src/app.rs` before `api_fallback_routes()`, and never hand-edit `src/models/_entities/` or already-applied migrations (`m2022*`..`m20261902*` or `m20261117_150421_add_event_tickets_and_check_ins`).
- **“Use the batteries.”** Add zero Rust crates and zero npm packages. Reuse `OutboxDispatchWorker`, `PurgeHistory`, `CurrentUser`, `ValidQuery`, `OptionalValidJson`, `PageParams`, `with_no_store`, `rfc3339`, and `AppSettings`. Do not introduce Redis, SSE, or WebSockets (`ADR-009`).
- **“Fat model, slim controller.”** Place `UserNotificationCopy` builders, Unicode-scalar-safe length clamping (`title <= 200`, `body <= 1000`), `target_path` validation, paginated owner queries, index-only `count_unread_for_user`, `mark_own_read`, and `mark_all_read_up_to` on `src/models/user_notifications.rs`. Keep outbox materialization in `src/services/outbox.rs`, thin service coordination in `src/services/user_notifications.rs`, and thin HTTP parameter parsing/rendering in `src/controllers/user_notifications.rs`.
- **Hard security, privacy & database role invariants (CRITICAL):**
  1. **Strict content safety (zero secret or private note leakage):** `title`, `body`, and `target_path` in `user_notifications` **never** include `events.online_url` (`ADR-022`), raw auth/unsubscribe/ticket tokens (`SEC-01`), `attendee_applications.reason`, `review_note`, `promotion_override_reason`, waitlist rank, `speaker_submissions.notes_to_admin`, or `events.cancellation_reason`. `target_path` points strictly to safe internal SPA routes (`/events/<event_pid>`, `/me/participations`, `/me/submissions/<submission_pid>`).
  2. **Strict `BL-06` owner-only isolation (`404` even for `Role::Admin`):** Every `/api/v1/me/notifications*` endpoint scopes reads and mutations to `current.actor.id` and calls `policies::can_access_own_notification(actor.id, owner_id)`. Calling `API-121` (`/read`) or `API-122` (`/read-all` with `up_to_id`) with another user's notification UUID returns `404 not_found`—even when the caller is an active global `Admin`—preventing cross-user existence enumeration (`V43`).
  3. **Zero numeric IDs on the wire (`docs/SYSTEM_DESIGN.md` §8.1):** `UserNotificationView` exposes `id: Uuid` (`user_notifications.pid`) and `event_id: Option<Uuid>` (`events.pid`), and **never** serializes `user_notifications.id`, `user_id`, `outbox_event_id`, or `dedupe_key` (which embeds internal `BIGINT` aggregate/user IDs).
  4. **Open-redirect & XSS defense-in-depth on `target_path`:** Enforce `CHECK (target_path ~ '^/[a-zA-Z0-9/_?=&-]+$' AND target_path !~ '^//')` in PostgreSQL (blocking `javascript:`, `data:`, external origins, and scheme-relative `//host/path` URLs) **and** validate `safeTargetPath(path)` in the SPA before passing to React Router `navigate()` / `<Link to={...}>`.
  5. **Preserve `event.published` marketing opt-in & `outbox_events.recipients_created` invariants:** On `event.published` (`fan_out_batch_in_tx`), **only** users with `notification_preferences.email_enabled = true` receive `user_notifications` (opt-out is strictly respected), while `outbox_events.recipients_created` continues to count **email** rows inserted (`ins_email`) so `API-46` (`NotificationSummaryView`) and existing `v1.6`/`q63` worker tests remain 100% invariant-preserving.
  6. **PostgreSQL `app_runtime` `DELETE` privilege & child-first `App::truncate`:** Because `cargo loco task purge_history` runs as `app_runtime` (`deploy/docker-compose.prod.yml`) and batch-deletes aged rows, `deploy/postgres/harden.sql` explicitly grants `SELECT, INSERT, UPDATE, DELETE ON user_notifications TO app_runtime` (matching `outbox_events` and `email_notifications` in `harden.sql:3-5`, verified in `tests/queue/db_roles.rs`), and `App::truncate` (`src/app.rs`) truncates `user_notifications::Entity` **before** `outbox_events::Entity`, `events::Entity`, and `users::Entity`.
  7. **CSP compliance (`style-src 'self'`):** Use external CSS classes in `frontend/src/components/notifications/notifications.css` backed by `tokens.css` custom properties—**zero** inline `style={{}}` props and **zero** `dangerouslySetInnerHTML`.
- **Verification commands:** Use `cargo test --test mod <module>` for targeted integration test modules (because `tests/mod.rs` is the integration test crate), followed before completion by `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `npm.cmd --prefix frontend run lint`, `npm.cmd --prefix frontend test`, and `npm.cmd --prefix frontend run build`.

---

## 1. Verified baseline and scope

Inspected on 2026-11-18. Recheck before implementation.

| Existing file | Relevant current behavior |
|---|---|
| `src/services/email_notifications.rs` (lines 586–589) & `migration/src/m20261601_000001_email_ownership_policies.rs` | Under default `require_email_ownership_for_event_emails = true`, `recheck_and_render` skips every event/transactional email with `SKIP_EMAIL_OWNERSHIP_UNPROVEN` when `user.email_ownership_verified_at IS NULL` (affecting all `API-57` `admin_manual`-verified and legacy pre-`v1.5` accounts). |
| `src/services/outbox.rs` (lines 210–315, 976–1125, 1278–1400) | `fan_out_batch_in_tx` (line 247), `fan_out_participants_batch_in_tx` (line 1051), and `create_single_recipient_in_tx` (lines 1283, 1294, 1305) filter `AND (NOT $6::boolean OR u.email_ownership_verified_at IS NOT NULL)` directly in the recipient selection query, writing only to `email_notifications`. |
| `tests/workers/outbox.rs` (lines 1877–1958, 2121–2167) | `q63_fanout_and_single_recipient_dispatch_skip_users_without_proven_email_ownership` asserts `email_count == 2` and `recipients_created == 0` when `email_ownership_verified_at IS NULL`, and `v16_outbox_db_error_on_policy_fails_closed` asserts `fan_out_batch_in_tx` propagates `DbErr` if `email_ownership_policies` is unreadable. |
| `src/tasks/purge_history.rs` (lines 11–57) | `PurgeHistory` batch-deletes terminal `email_notifications` (`> 180d`) and `processed` `outbox_events` (`> 30d`) with `FOR UPDATE SKIP LOCKED` (`PURGE_BATCH_SIZE = 1000`). |
| `deploy/postgres/harden.sql` (lines 3–5, 7–30) & `tests/queue/db_roles.rs` | Documents that `app_runtime` deletes only `events` (drafts), `outbox_events`, and `email_notifications` (purge); `db_roles.rs` verifies `harden.sql` on ephemeral PostgreSQL 17 roles (`app_owner`, `app_runtime`, `app_queue`). |
| `src/app.rs` (lines 80–104, 157–194) | Registers `/api/v1` controllers before `api_fallback_routes()` and truncates child tables in strict FK order before `outbox_events`, `events`, and `users`. |
| `src/authz/policies.rs` (lines 70–75) & `src/views/tickets.rs` (lines 24–29) | `can_view_own_participation` enforces `BL-06` (`actor_id == owner_id`, never bypassed by `Role::Admin`); `with_no_store` attaches `Cache-Control: no-store` to responses including errors. |
| `src/extractors/listing.rs` (lines 23–69) | `#[serde(flatten)] pub page: PageParams` buffers URL query values as strings under `serde_urlencoded`, requiring sibling query filters (such as `unread_only`) to deserialize from `Option<String>` rather than bare `Option<bool>`. |
| `frontend/src/components/layout/AppShell.tsx` (lines 80–113) & `frontend/src/App.tsx` | Authenticated header right-side renders only `<NavLink to="/me">` and the logout button—no unread bell, popover, or `/me/notifications` route. |
| `frontend/src/pages/me/MyTicketPage.tsx` (lines 126–146) & `frontend/src/lib/format.ts` (lines 42–47, 601–631) | Establishes the `AbortController` + `visibilitychange`/`focus` revalidation pattern without WebSockets, plus `formatEventDateTime` (`Asia/Ho_Chi_Minh`) and `emailNotificationTypeLabel`. |

### Proposed product defaults (for user review)

1. **Assigned API numbering (`API-120..122`):** Contiguous Wave 4 allocation following `API-113..119` (Findings 23–24):
   - **`API-120`**: `GET /api/v1/me/notifications`
   - **`API-121`**: `POST /api/v1/me/notifications/{notification_id}/read`
   - **`API-122`**: `POST /api/v1/me/notifications/read-all`
2. **Two-tier retention in `purge_history` (`90d` read / `180d` abandoned unread):**
   - Read notifications (`read_at IS NOT NULL`) are purged after `settings.notifications.in_app_retention_days = 90`.
   - Abandoned unread notifications (`read_at IS NULL`) are purged after `settings.notifications.in_app_unread_retention_days = 180` (matching `email_retention_days = 180`), preventing unbounded table growth for dormant accounts while keeping active users' recent unread alerts intact.
3. **Race-free `up_to_id` cursor on `API-122` (`/read-all`):**
   - When the SPA sends `{ "up_to_id": "<newest_visible_pid>" }`, `API-122` resolves that row's `(created_at, id)` for `current.actor.id` (`404` if missing or owned by another user) and updates `WHERE user_id = $1 AND read_at IS NULL AND (created_at, id) <= ($anchor_created_at, $anchor_id)`. Because the inbox is ordered `(created_at DESC, id DESC)`, this marks all unread notifications across pages `1..N` up to that snapshot while leaving any notification that arrived mid-flight unread.
4. **Throttled zero-WebSocket badge refresh (`>= 30s`):**
   - `NotificationCenterProvider` fetches immediately on login/session mount, clears state immediately on logout/401/account switch, and throttles passive revalidations (`location.pathname` navigation and `document.visibilityState === 'visible'` / window `focus`) to at most once every `30` seconds (`THROTTLE_MS = 30_000`).

---

## 2. Database schema, `harden.sql`, retention, and outbox materialization contracts

### 2.1. Schema migration (`add_user_notifications`)

Forward-only raw SQL migration (no manual `BEGIN`/`COMMIT`; `lock_timeout` bounded to `5s`):

```sql
SET LOCAL lock_timeout = '5s';

CREATE TABLE user_notifications (
  id                 BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
  pid                UUID NOT NULL,
  user_id            BIGINT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  event_id           BIGINT NULL REFERENCES events(id) ON DELETE SET NULL,
  outbox_event_id    BIGINT NULL REFERENCES outbox_events(id) ON DELETE SET NULL,
  notification_type  VARCHAR(64) NOT NULL,
  dedupe_key         VARCHAR(255) NOT NULL,
  title              VARCHAR(200) NOT NULL,
  body               VARCHAR(1000) NOT NULL,
  target_path        VARCHAR(255) NOT NULL,
  read_at            TIMESTAMPTZ NULL,
  created_at         TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_at         TIMESTAMPTZ NOT NULL DEFAULT now(),
  CONSTRAINT uq_user_notifications_pid UNIQUE (pid),
  CONSTRAINT uq_user_notifications_dedupe_key UNIQUE (dedupe_key),
  CONSTRAINT ck_user_notifications_type_format CHECK (
    notification_type ~ '^[a-z0-9_]{3,64}$'
  ),
  CONSTRAINT ck_user_notifications_title CHECK (
    char_length(btrim(title)) BETWEEN 1 AND 200
    AND position(chr(10) in title) = 0
    AND position(chr(13) in title) = 0
  ),
  CONSTRAINT ck_user_notifications_body CHECK (
    char_length(btrim(body)) BETWEEN 1 AND 1000
  ),
  CONSTRAINT ck_user_notifications_target_path CHECK (
    target_path ~ '^/[a-zA-Z0-9/_?=&-]+$'
    AND target_path !~ '^//'
  )
);

-- 1. Full owner inbox pagination (`unread_only = false`)
CREATE INDEX ix_user_notifications_user_created
  ON user_notifications (user_id, created_at DESC, id DESC);

-- 2. Partial unread index: index-only `unread_count`, `unread_only = true` feed, and `read-all`
CREATE INDEX ix_user_notifications_user_unread
  ON user_notifications (user_id, created_at DESC, id DESC)
  WHERE read_at IS NULL;

-- 3. Partial FK index so `purge_history` deleting `outbox_events` (`ON DELETE SET NULL`) never seq-scans
CREATE INDEX ix_user_notifications_outbox_event
  ON user_notifications (outbox_event_id)
  WHERE outbox_event_id IS NOT NULL;

-- 4. Partial FK index for `events` (`ON DELETE SET NULL`) and event-UUID joins
CREATE INDEX ix_user_notifications_event
  ON user_notifications (event_id)
  WHERE event_id IS NOT NULL;

-- 5. Partial retention purge indexes for `purge_history` (90d read + 180d abandoned unread)
CREATE INDEX ix_user_notifications_read_purge
  ON user_notifications (created_at, id)
  WHERE read_at IS NOT NULL;

CREATE INDEX ix_user_notifications_unread_purge
  ON user_notifications (created_at, id)
  WHERE read_at IS NULL;
```

*(Why `ck_user_notifications_type_format` uses `^[a-z0-9_]{3,64}$` instead of a rigid `IN (...)` list: `outbox_events` already gates known event types via `ck_outbox_events_type` and `services::outbox::is_known_event_type`, while a regex format check avoids cross-migration `DROP CONSTRAINT` collisions with `m20261902`, Wave 2 Plan 10 `speaker_submission_revoked`/`revision_requested`, and Wave 3 Plan 15 `event_announcement` regardless of deployment order.)*

`MigrationTrait::down` (disposable dev/test DBs only):
```sql
SET LOCAL lock_timeout = '5s';
DROP TABLE IF EXISTS user_notifications;
```

### 2.2. PostgreSQL least-privilege hardening (`deploy/postgres/harden.sql`), `App::truncate`, and settings

1. **`deploy/postgres/harden.sql` & `tests/queue/db_roles.rs`:**
   - `cargo loco task purge_history` executes under `app_runtime` (`deploy/docker-compose.prod.yml` shared `*app-env`). Just like `outbox_events` and `email_notifications` (`harden.sql:3-5`), `app_runtime` **must** hold `DELETE` on `user_notifications` (and **must not** have `DELETE` revoked).
   - Update the top comment in `deploy/postgres/harden.sql` to:
     `-- The app deletes only events (drafts), outbox_events, email_notifications, and user_notifications (purge);`
   - Add explicit idempotent grants to `deploy/postgres/harden.sql` (matching the `v1.10` explicit grant style on lines 21–25):
     ```sql
     -- Wave 4 (Finding 25): user_notifications is an ephemeral inbox purged in batches by purge_history.
     GRANT SELECT, INSERT, UPDATE, DELETE ON user_notifications TO app_runtime;
     GRANT USAGE, SELECT ON SEQUENCE user_notifications_id_seq TO app_runtime;
     ```
   - Extend `tests/queue/db_roles.rs` (`postgres17_role_boundaries_and_loco_queue_isolation_hold`) to assert `app_runtime` succeeds on `SELECT count(*) FROM public.user_notifications` and `DELETE FROM public.user_notifications WHERE id = -1`, while `app_queue` fails with `permission denied` on `SELECT count(*) FROM public.user_notifications`.
2. **Child-first `App::truncate` (`src/app.rs`):**
   - Import `user_notifications` from `crate::models::_entities` and place `truncate_table(&ctx.db, user_notifications::Entity).await?;` immediately alongside `email_notifications::Entity`—**before** `outbox_events::Entity`, `events::Entity`, and `users::Entity`—so `TRUNCATE TABLE` without `CASCADE` succeeds cleanly.
3. **Settings (`src/settings.rs` & `config/{development,test,production}.yaml`):**
   - Extend `NotificationSettings` (`#[serde(default)]`):
     ```yaml
     notifications:
       in_app_retention_days: 90
       in_app_unread_retention_days: 180
     ```
   - Validate in `NotificationSettings::validate()`:
     - `in_app_retention_days > 0`
     - `in_app_unread_retention_days >= in_app_retention_days`

### 2.3. Scheduled retention purge (`src/tasks/purge_history.rs`)

Extend `PurgeReport` with `pub user_notifications: u64` (logged in `PurgeHistory::run`) and run two index-backed `PURGE_BATCH_SIZE` (`1000`) loops **before** `outbox_events` cleanup:

```sql
-- Pass 1: Read notifications older than `in_app_retention_days` (default 90d), backed by `ix_user_notifications_read_purge`
DELETE FROM user_notifications
 WHERE id IN (
     SELECT id FROM user_notifications
      WHERE read_at IS NOT NULL
        AND created_at < now() - make_interval(days => $1::integer)
      ORDER BY created_at ASC, id ASC
      LIMIT $2::bigint
      FOR UPDATE SKIP LOCKED
 )

-- Pass 2: Abandoned unread notifications older than `in_app_unread_retention_days` (default 180d), backed by `ix_user_notifications_unread_purge`
DELETE FROM user_notifications
 WHERE id IN (
     SELECT id FROM user_notifications
      WHERE read_at IS NULL
        AND created_at < now() - make_interval(days => $1::integer)
      ORDER BY created_at ASC, id ASC
      LIMIT $2::bigint
      FOR UPDATE SKIP LOCKED
 )
```

### 2.4. Outbox-driven materialization & `v1.6` skip bridge (`src/services/outbox.rs`)

#### A. `fan_out_batch_in_tx` (`event.published` — opt-in respected, `v1.6` ownership skip bridged)

1. Expand the step-2 event check query (`src/services/outbox.rs:221-229`) to read safe public event display columns (never `online_url`):
   ```sql
   SELECT status, pid, title, starts_at, timezone, location_type, venue_name
     FROM events
    WHERE id = $1::bigint
   ```
   If `status != "published"`, return `Ok(BatchStep::Done)`. Otherwise, build `copy = user_notifications::Model::copy_for_event_published(...)` once per batch in Rust (`title`, `body`, `target_path = format!("/events/{event_pid}")`).
2. Keep `let policy = email_ownership_policies::load_effective_policy(tx).await?;` so DB errors on `email_ownership_policies` continue to fail closed (`v16_outbox_db_error_on_policy_fails_closed`).
3. Split the data-modifying CTE (`src/services/outbox.rs:239-266`) so `batch` selects **all** active `email_verified_at IS NOT NULL` users with `p.email_enabled = true`, `ins_in_app` writes `user_notifications` for **all** of `batch`, and `ins_email` writes `email_notifications` **only** `WHERE NOT $6::boolean OR b.ownership_verified`:

```sql
WITH batch AS (
    SELECT p.user_id,
           u.email,
           (u.email_ownership_verified_at IS NOT NULL) AS ownership_verified
      FROM notification_preferences p
      JOIN users u ON u.id = p.user_id
     WHERE p.notification_type = 'event_published'
       AND p.email_enabled
       AND u.status = 'active'
       AND u.email_verified_at IS NOT NULL
       AND p.user_id >  $1::bigint
       AND p.user_id <= $2::bigint
     ORDER BY p.user_id ASC
     LIMIT $3::bigint
),
ins_in_app AS (
    INSERT INTO user_notifications
           (pid, user_id, event_id, outbox_event_id, notification_type,
            dedupe_key, title, body, target_path)
    SELECT gen_random_uuid(), b.user_id, $4::bigint, $5::bigint, 'event_published',
           'event_published:' || $4::bigint::text || ':' || b.user_id::text,
           $7::varchar, $8::varchar, $9::varchar
      FROM batch b
    ON CONFLICT (dedupe_key) DO NOTHING
    RETURNING id
),
ins_email AS (
    INSERT INTO email_notifications
           (pid, notification_type, user_id, event_id, outbox_event_id,
            recipient_email, dedupe_key, status, available_at, queued_at)
    SELECT gen_random_uuid(), 'event_published', b.user_id, $4::bigint, $5::bigint,
           b.email, 'event_published:' || $4::bigint::text || ':' || b.user_id::text,
           'pending', now(), now()
      FROM batch b
     WHERE NOT $6::boolean OR b.ownership_verified
    ON CONFLICT (dedupe_key) DO NOTHING
    RETURNING id
)
SELECT (SELECT count(*)     FROM batch) AS selected_count,
       (SELECT max(user_id) FROM batch) AS batch_last_user_id,
       (SELECT coalesce(array_agg(id), '{}') FROM ins_email) AS inserted_ids
```

- **Why every existing invariant holds:**
  - Opted-out users (`p.email_enabled = false` or no preference row), unverified users (`email_verified_at IS NULL`), and `suspended` users are excluded from `batch` → **0** `user_notifications` and **0** `email_notifications`.
  - Opted-in `admin_manual` / legacy unproven-mailbox users (`email_ownership_verified_at IS NULL`) are included in `batch` → receive **1** `user_notifications` row via `ins_in_app`, and **0** `email_notifications` rows when `$6 = true` (`require_email_ownership_for_event_emails = true`).
  - `inserted_ids` and `outbox_events.recipients_created` continue to reflect `ins_email` (`email_notifications` created), keeping `API-46` (`NotificationSummaryView`) and `tests/workers/outbox.rs::q63_*` green without semantic drift.

#### B. `fan_out_participants_batch_in_tx` (`event.cancelled`, `event.schedule_changed`, `event.reminder_24h`)

1. Expand the `events` lookup (`src/services/outbox.rs:986-993`) to read `pid, title, starts_at, timezone, location_type, venue_name` alongside `status, schedule_revision, (starts_at <= now()) AS already_started` (never `online_url` or `cancellation_reason`), and format `(title, body, target_path)` once in Rust for the batch.
2. Apply the exact same dual-insert CTE split: `batch` removes `AND (NOT $6::boolean OR u.email_ownership_verified_at IS NOT NULL)` and projects `(u.email_ownership_verified_at IS NOT NULL) AS ownership_verified`; `ins_in_app` inserts into `user_notifications` (`ON CONFLICT (dedupe_key) DO NOTHING`) for all of `batch`; `ins_email` filters `WHERE NOT $6::boolean OR b.ownership_verified` and drives `inserted_ids` / `recipients_created`.

#### C. `create_single_recipient_in_tx` (all single-recipient transactional types)

1. Join `events e ON e.id = p.event_id` in the single-recipient target lookup (`TARGET_FROM_APPLICATION`, `TARGET_FROM_FALLBACK`, `TARGET_FROM_SUBMISSION`) inside `tx` to fetch:
   - Common: `p.user_id`, `p.event_id`, `u.email`, `(u.status = 'active' AND u.email_verified_at IS NOT NULL) AS in_app_eligible`, `(u.status = 'active' AND u.email_verified_at IS NOT NULL AND (NOT $policy_req OR u.email_ownership_verified_at IS NOT NULL)) AS email_eligible`, `e.pid AS event_pid`, `e.title AS event_title`, `e.timezone AS event_timezone`, `e.speaker_materials_closes_at`.
   - Aggregate-specific safe display fields: `a.source_type` (applications), `f.outcome_reason` + `s.pid AS submission_pid` (fallbacks), `s.topic_title` + `s.pid AS submission_pid` (speaker submissions).
2. If no target aggregate row exists, return `Err(DbErr::Custom("outbox:application_not_found" | "outbox:submission_not_found"))` as today.
3. Under the active lease already locked by `renew_single_recipient_lease(tx, ...)`:
   - If `in_app_eligible`: build `UserNotificationCopy` in Rust (`truncate_single_line(title, 200)`, `truncate_multi_line(body, 1000)`, validated `target_path`) and execute `INSERT INTO user_notifications (...) VALUES (...) ON CONFLICT (dedupe_key) DO NOTHING`.
   - If `email_eligible`: execute `INSERT INTO email_notifications (...) VALUES (...) ON CONFLICT (dedupe_key) DO NOTHING RETURNING id`; if `Some(email_id)` is returned, increment `outbox_events.recipients_created + 1` under `WHERE id = $1 AND lease_token = $2` and enqueue `SendEmailNotificationWorker` post-commit.

#### D. Complete Catalogue of In-App Notification Copy, `target_path`, and Content-Safety Exclusions

All `title` values pass through single-line control-char stripping + Unicode-scalar clamping (`<= 200` chars with `'…'`); all `body` values pass through control-char stripping + Unicode-scalar clamping (`<= 1000` chars with `'…'`).

| `notification_type` | Canonical `dedupe_key` | `target_path` | Vietnamese `title` & `body` summary | Explicitly Excluded Sensitive Data |
|---|---|---|---|---|
| `event_published` | `event_published:<event_id>:<user_id>` | `/events/<event_pid>` | **Title:** `Sự kiện mới: <event_title>`<br>**Body:** `Sự kiện "<event_title>" sẽ diễn ra lúc <starts_at_local> (<location_label>[ · <venue_name>]). Xem chi tiết và đăng ký tham gia.` | `online_url`, unsubscribe token |
| `event_cancelled` | `event_cancelled:<event_id>:<user_id>` | `/events/<event_pid>` | **Title:** `Sự kiện đã hủy: <event_title>`<br>**Body:** `Sự kiện "<event_title>" (dự kiến lúc <starts_at_local>) đã bị hủy bởi Ban tổ chức.` | `online_url`, `cancellation_reason` |
| `event_schedule_changed` | `event_schedule_changed:<event_id>:<rev>:<user_id>` | `/events/<event_pid>` | **Title:** `Cập nhật lịch/địa điểm: <event_title>`<br>**Body:** `Sự kiện "<event_title>" có cập nhật mới: <starts_at_local> (<location_label>[ · <venue_name>]). Kiểm tra lịch trình mới.` | `online_url` |
| `event_reminder_24h` | `event_reminder_24h:<event_id>:<user_id>` | `/me/participations` | **Title:** `Nhắc lịch sự kiện sắp diễn ra: <event_title>`<br>**Body:** `Sự kiện "<event_title>" bắt đầu lúc <starts_at_local> (<location_label>[ · <venue_name>]). Mở trang tham gia để xem vé QR hoặc tài liệu.` | `online_url`, raw `ticket_code` |
| `attendee_application_received` | `attendee_application_received:<app_id>` | `/me/participations` | **Title:** `Đã ghi nhận đơn đăng ký tham dự`<br>**Body:** `Đơn đăng ký tham dự [dự phòng của bạn cho ]sự kiện "<event_title>" đã được ghi nhận và đang chờ Ban tổ chức xét duyệt.` | `reason`, `online_url` |
| `attendee_application_reviewed` | `attendee_application_reviewed:<app_id>:<approved\|rejected>` | `/me/participations` | **Approved:** `Đơn đăng ký tham dự đã được duyệt` — `Chúc mừng! Đơn đăng ký tham dự sự kiện "<event_title>" đã được phê duyệt. Mở trang tham gia để xem vé QR.`<br>**Rejected:** `Kết quả xét duyệt đơn đăng ký tham dự` — `Đơn đăng ký tham dự sự kiện "<event_title>" chưa được phê duyệt trong đợt này.` | `review_note`, `reason`, `online_url`, raw `ticket_code` |
| `waitlist_joined` | `waitlist_joined:<app_id>` | `/me/participations` | **Title:** `Đã ghi nhận vào danh sách chờ`<br>**Body:** `Bạn đã vào danh sách chờ của sự kiện "<event_title>". Khi có chỗ trống, đơn sẽ chuyển sang chờ Ban tổ chức xét duyệt.` | `reason`, waitlist rank, `online_url` |
| `waitlist_promoted` | `waitlist_promoted:<app_id>` | `/me/participations` | **Title:** `Đơn của bạn đã chuyển sang chờ duyệt`<br>**Body:** `Đơn đăng ký cho sự kiện "<event_title>" đã chuyển từ danh sách chờ sang chờ Ban tổ chức xét duyệt (chưa phải xác nhận giữ chỗ).` | `promotion_override_reason`, `review_note`, `online_url` |
| `speaker_fallback_unavailable` | `speaker_fallback_unavailable:<fallback_id>` | `/me/submissions/<submission_pid>` | **Title:** `Dự phòng tham dự không khả dụng`<br>**Body:** `Đăng ký tham dự dự phòng cho sự kiện "<event_title>" không thể kích hoạt vì <fallback_outcome_label>.` | `attendee_reason`, `online_url` |
| `speaker_submission_received` | `speaker_submission_received:<submission_id>` | `/me/submissions/<submission_pid>` | **Title:** `Đã nhận đề xuất trình bày`<br>**Body:** `Đề xuất "<topic_title>" cho sự kiện "<event_title>" đã được ghi nhận và đang chờ Ban tổ chức xét duyệt.` | `notes_to_admin`, `online_url` |
| `speaker_submission_reviewed` | `speaker_submission_reviewed:<submission_id>:<approved\|rejected>` | `/me/submissions/<submission_pid>` | **Approved:** `Đề xuất trình bày đã được duyệt` — `Đề xuất "<topic_title>" tại "<event_title>" đã được duyệt.[ Hạn nộp slide: <materials_closes_at_local>.]`<br>**Rejected:** `Kết quả xét duyệt đề xuất trình bày` — `Đề xuất "<topic_title>" tại "<event_title>" chưa được chọn trong đợt này.` | `review_note`, `notes_to_admin`, `online_url` |
| *(Wave 2 Plan 10 / `v1.10` / Wave 3 Plan 15 plug-in hooks)* | `speaker_submission_revoked:<sub_id>`, `speaker_submission_revision_requested:<sub_id>:<rev>`, `extra_slot_allocated:<alloc_id>`, `event_announcement:<ann_id>:<user_id>` | `/me/submissions/<submission_pid>`, `/me/participations`, `/events/<event_pid>` | Plug into `UserNotificationCopy` via dedicated constructors when those plans are executed; `event_announcement` summarizes `<announcement_subject>` and links to `/events/<event_pid>` so `API-104` enforces live audience auth. | `review_note`, `online_url`, raw announcement Markdown body |

---

## 3. HTTP API contracts (`API-120..122`)

### 3.1. Authorization & response header invariants

- **Extractor:** `CurrentUser` (`401 unauthorized` if unauthenticated or stale `token_version`; `403 account_suspended` if `status == 'suspended'`).
- **Policy (`src/authz/policies.rs`):** `pub const fn can_access_own_notification(actor_id: i64, owner_id: i64) -> bool { actor_id == owner_id }` (`BL-06` / `V43` — global `Role::Admin` never grants access to another user's notifications).
- **Caching:** Every route on `controllers::user_notifications::routes()` wraps responses (including `4xx`/`5xx` errors) with `axum::middleware::map_response(with_no_store)` (`Cache-Control: no-store`).

### 3.2. `API-120` — `GET /api/v1/me/notifications`

- **Query parameters (`MyNotificationsQuery`):**
  - `unread_only: Option<String>` (`#[serde(default, deserialize_with = "trimmed_opt")]`): parsed via `parse_unread_only` where `None | Some("") | Some("false")` → `false`, `Some("true")` → `true`, and any other value returns `400 validation_failed` on field `unread_only` (`code: "invalid_boolean"`). Using `Option<String>` avoids `serde_urlencoded`'s string-buffering error alongside `#[serde(flatten)] pub page: PageParams`.
  - `page` (`1..=1_000_000`, default `1`) and `page_size` (`1..=100`, default `25`; `NotificationBell` requests `page=1&page_size=8`).
- **Ordering:** Deterministic `(n.created_at DESC, n.id DESC)`, joining `LEFT JOIN events e ON e.id = n.event_id` to project `e.pid AS event_pid`.
- **Response `200 OK` (`UserNotificationListResponse`):**
  ```json
  {
    "data": [
      {
        "id": "550e8400-e29b-41d4-a716-446655440000",
        "notification_type": "waitlist_promoted",
        "title": "Đơn của bạn đã chuyển sang chờ duyệt",
        "body": "Đơn đăng ký cho sự kiện \"Workshop Rust Đà Nẵng\" đã chuyển từ danh sách chờ sang chờ Ban tổ chức xét duyệt (chưa phải xác nhận giữ chỗ).",
        "target_path": "/me/participations",
        "event_id": "3f2e0000-0000-4000-8000-000000000001",
        "read_at": null,
        "created_at": "2026-11-18T02:15:00Z"
      }
    ],
    "unread_count": 3,
    "meta": {
      "page": 1,
      "page_size": 8,
      "total_pages": 1,
      "total_items": 5
    }
  }
  ```
  *(`unread_count` always reflects the caller's total unread rows across the entire inbox via `ix_user_notifications_user_unread`, regardless of `page`, `page_size`, or `unread_only`.)*

### 3.3. `API-121` — `POST /api/v1/me/notifications/{notification_id}/read`

- **Path parameter:** `notification_id` (`Uuid`; malformed UUID returns `404 not_found`).
- **Behavior:**
  1. Look up row by `pid` (with `LEFT JOIN events e ON e.id = n.event_id`). If missing **or** `!policies::can_access_own_notification(current.actor.id, row.user_id)`, return `404 not_found` (`AppError::NotFound`) — even if `current.actor.role == Role::Admin`.
  2. Execute idempotent update:
     ```sql
     UPDATE user_notifications
        SET read_at = COALESCE(read_at, now()),
            updated_at = CASE WHEN read_at IS NULL THEN now() ELSE updated_at END
      WHERE id = $1::bigint
        AND user_id = $2::bigint
     RETURNING *
     ```
  3. Re-read `unread_count` (`count_unread_for_user(&ctx.db, current.actor.id)`).
- **Response `200 OK` (`MarkNotificationReadResponse`):**
  ```json
  {
    "notification": {
      "id": "550e8400-e29b-41d4-a716-446655440000",
      "notification_type": "waitlist_promoted",
      "title": "Đơn của bạn đã chuyển sang chờ duyệt",
      "body": "...",
      "target_path": "/me/participations",
      "event_id": "3f2e0000-0000-4000-8000-000000000001",
      "read_at": "2026-11-18T02:20:05Z",
      "created_at": "2026-11-18T02:15:00Z"
    },
    "unread_count": 2
  }
  ```

### 3.4. `API-122` — `POST /api/v1/me/notifications/read-all`

- **Request body (`OptionalValidJson<ReadAllNotificationsParams>` — accepts empty body or JSON `{ "up_to_id"?: "<uuid>" }`):**
  ```json
  {
    "up_to_id": "550e8400-e29b-41d4-a716-446655440000"
  }
  ```
- **Behavior (inside `begin_locking_tx`):**
  1. If `params.up_to_id` is `Some(anchor_pid)`:
     - Query `SELECT id, user_id, created_at FROM user_notifications WHERE pid = $1::uuid`.
     - If missing or `!policies::can_access_own_notification(current.actor.id, anchor.user_id)`, return `404 not_found` (`BL-06`).
     - Update unread rows up to the anchor's `(created_at, id)` position in canonical inbox order:
       ```sql
       UPDATE user_notifications
          SET read_at = now(),
              updated_at = now()
        WHERE user_id = $1::bigint
          AND read_at IS NULL
          AND (created_at, id) <= ($2::timestamptz, $3::bigint)
       ```
       *(Any notification inserted concurrently with `(created_at, id) > (anchor.created_at, anchor.id)` stays `read_at IS NULL` so the user never silently misses a mid-flight alert.)*
  2. If `params.up_to_id` is `None`:
     ```sql
     UPDATE user_notifications
        SET read_at = now(),
            updated_at = now()
      WHERE user_id = $1::bigint
        AND read_at IS NULL
     ```
  3. Query remaining `unread_count` inside the same transaction, commit, and return `200 OK`.
- **Response `200 OK` (`ReadAllNotificationsResponse`):**
  ```json
  {
    "marked_count": 3,
    "unread_count": 0
  }
  ```

---

## 4. Frontend UX & zero-WebSocket architecture

### 4.1. Shared state & throttled revalidation (`frontend/src/context/NotificationCenterContext.tsx`)

Mount `<NotificationCenterProvider>` inside `<AuthProvider>` in `frontend/src/App.tsx` so `<NotificationBell />` (`AppShell.tsx`) and `<NotificationsPage />` (`/me/notifications`) share one consistent `unreadCount` and latest-8 preview cache:
- **Session lifecycle safety:** Key state on `user?.id ?? null`. When `user` logs out, expires (`401`), or switches accounts, immediately abort in-flight requests (`AbortController` + monotonic request epoch, matching `MyTicketPage.tsx:26-48`) and reset `unreadCount = 0`, `recentItems = []`.
- **Zero-WebSocket refresh triggers (`THROTTLE_MS = 30_000`):**
  1. **Login / initial authenticated mount:** Fetch `GET /api/v1/me/notifications?page=1&page_size=8` immediately (`force = true`).
  2. **Route navigation (`location.pathname` change):** Trigger background refresh if `Date.now() - lastFetchedAtRef.current >= 30_000`.
  3. **Tab visibility restoration (`document.visibilitychange` → `document.visibilityState === 'visible'`) & window `focus`:** Trigger background refresh if `Date.now() - lastFetchedAtRef.current >= 30_000`.
- **Mutations (`markOneRead`, `markAllRead`):**
  - `markOneRead(id)`: Optimistically sets `read_at` and decrements `unreadCount`, sends `POST /api/v1/me/notifications/${encodeURIComponent(id)}/read`, and reconciles `unreadCount` from the server response.
  - `markAllRead(upToId?)`: Sends `POST /api/v1/me/notifications/read-all` with `{ up_to_id: upToId ?? recentItems[0]?.id }` (when an item exists), reconciles `unreadCount`, and if `res.unread_count > 0` (a mid-flight notification arrived!), immediately refreshes the preview list so the new unread item surfaces.

### 4.2. Accessible `NotificationBell.tsx` in `AppShell.tsx`

- **Placement:** Rendered in `frontend/src/components/layout/AppShell.tsx` inside the authenticated right-side header cluster (immediately before `<NavLink to="/me">`).
- **Trigger button:**
  - `<button type="button" className="notification-bell-btn" aria-haspopup="dialog" aria-expanded={open} aria-controls={open ? popoverId : undefined} aria-label={unreadCount > 0 ? \`Thông báo (${badgeLabel} chưa đọc)\` : 'Thông báo'}>`
  - Displays `<Bell size={16} aria-hidden="true" />` + monochrome pill badge capped at `99+` (`unreadCount > 99 ? '99+' : String(unreadCount)` with `.tabular-nums`).
- **Keyboard-navigable popover (`role="dialog"`, `aria-label="Thông báo gần đây"`):**
  - Shows header (`"Thông báo"` + `"Đánh dấu tất cả đã đọc"` button when `unreadCount > 0`), up to **8** latest items, empty/error states, and footer link `<Link to="/me/notifications">Xem tất cả thông báo</Link>`.
  - **Keyboard & light-dismiss ergonomics:**
    - `Escape` closes the popover and returns focus to the bell `<button>`.
    - Outside `pointerdown` / `mousedown` and focus leaving the popover container (`onBlur` checking `!containerRef.current?.contains(e.relatedTarget)`) close the popover cleanly.
    - `ArrowDown`, `ArrowUp`, `Home`, and `End` move focus across the 8 notification item buttons inside the list, while `Tab` / `Shift+Tab` traverses header action → items → footer `/me/notifications` link naturally.
  - **Item activation:** Clicking or pressing `Enter`/`Space` on an item closes the popover, triggers `markOneRead(item.id)` if `item.read_at === null`, and navigates via `navigate(safeTargetPath(item.target_path))` (`safeTargetPath` enforces `path.startsWith('/') && !path.startsWith('//') && !/[\u0000-\u001f]/.test(path)`, falling back to `'/events'`). Unread items include `<span className="sr-only">Chưa đọc: </span>` alongside the visual unread dot (`WCAG 1.4.1`).

### 4.3. Full inbox route `NotificationsPage.tsx` (`/me/notifications`)

- **Routing:** Register `<Route path="/me/notifications" element={<RequireAuth><NotificationsPage /></RequireAuth>} />` in `frontend/src/App.tsx`.
- **Controls & layout:**
  - Header with title `"Thông báo của tôi"`, `"Làm mới"` button, and `"Đánh dấu tất cả đã đọc"` button (`disabled={unreadCount === 0}`).
  - Filter tabs: **`Tất cả`** (`unread_only = false`) and **`Chưa đọc (${unreadCount})`** (`unread_only = true`, resetting `page = 1` when switched).
  - If `user.email_ownership?.status === 'unproven'`, render a concise informational callout noting that in-app lifecycle alerts are active even while external event emails are paused under mailbox-ownership policy, with a link to `/me` to verify mailbox ownership if desired.
  - Paginated card list (`page_size = 25` + `<Pagination meta={meta} onPageChange={setPage} />`), displaying `emailNotificationTypeLabel(item.notification_type)`, Vietnam wall-clock `formatEventDateTime(item.created_at)`, `title`, `body`, primary navigation action link (`"Xem sự kiện"` / `"Xem đơn tham gia"` / `"Xem đề xuất trình bày"`), and an in-place `"Đánh dấu đã đọc"` secondary button on unread rows.

### 4.4. Styling & CSP compliance (`frontend/src/components/notifications/notifications.css`)

- Define all bell, badge, popover, unread dot, filter-pill, and responsive `375px` mobile popover rules in `notifications.css` using `tokens.css` variables (`--bg-surface`, `--bg-subtle`, `--bg-hover`, `--text-primary`, `--text-muted`, `--border-hairline`, `--btn-primary-bg`, `--radius-card`, `--shadow-elevated`).
- **Zero inline `style={{}}`** in any new or modified `.tsx` file (100% compliant with `config/production.yaml` `style-src 'self'`).

---

## 5. File and interface map

| File | Planned change |
|---|---|
| `migration/src/m20261118_000001_add_user_notifications.rs` & `migration/src/lib.rs` | Additive `user_notifications` table, constraints (`ck_user_notifications_target_path`), and 6 composite/partial indexes; register at `// inject-above`. |
| `src/models/_entities/user_notifications.rs` & `prelude.rs` / `mod.rs` | Generated via `cargo loco db entities` (never hand-edited). |
| `deploy/postgres/harden.sql` & `tests/queue/db_roles.rs` | Document `user_notifications` alongside `outbox_events`/`email_notifications`, explicitly grant `SELECT, INSERT, UPDATE, DELETE` + sequence `USAGE, SELECT` to `app_runtime`, and verify in `db_roles.rs`. |
| `src/app.rs` | Wire `controllers::user_notifications::routes()` and add child-first `truncate_table(&ctx.db, user_notifications::Entity)` before `outbox_events`, `events`, and `users`. |
| `src/settings.rs` & `config/{development,test,production}.yaml` | Add `in_app_retention_days: 90` and `in_app_unread_retention_days: 180` to `NotificationSettings` + boot validation tests. |
| `src/tasks/purge_history.rs` & `tests/tasks/purge_history.rs` (in `tests/tasks/mod.rs`) | Batch-delete read rows (`> 90d`) and abandoned unread rows (`> 180d`) with `FOR UPDATE SKIP LOCKED`; add `user_notifications` count to `PurgeReport`. |
| `src/authz/policies.rs` | Add `can_access_own_notification(actor_id, owner_id)` (`BL-06`) + unit truth-table test. |
| `src/models/user_notifications.rs` (exported in `src/models/mod.rs`) | `UserNotificationCopy` constructors for all 11 live types (+ Wave 2/3 plug-in constructors), Unicode-safe clamping, `validate_target_path`, `list_for_user`, `count_unread_for_user`, `mark_own_read`, and `mark_all_read_up_to`. |
| `src/services/outbox.rs` & `tests/workers/outbox.rs` | Materialize `user_notifications` in `fan_out_batch_in_tx` (`event.published`), `fan_out_participants_batch_in_tx`, and `create_single_recipient_in_tx` bridging `v1.6` unproven-mailbox skips while preserving `email_enabled` opt-in and `recipients_created`. |
| `src/services/user_notifications.rs` (exported in `src/services/mod.rs`) | Thin transactional orchestration for `list_mine` (`API-120`), `mark_read` (`API-121`), and `mark_all_read` (`API-122`). |
| `src/views/notifications.rs` | Add `UserNotificationView`, `UserNotificationListResponse`, `MarkNotificationReadResponse`, and `ReadAllNotificationsResponse` (zero numeric entity IDs). |
| `src/controllers/user_notifications.rs` (exported in `src/controllers/mod.rs`) | Wire `GET /api/v1/me/notifications` (`API-120`), `POST /api/v1/me/notifications/{notification_id}/read` (`API-121`), and `POST /api/v1/me/notifications/read-all` (`API-122`) with `with_no_store`. |
| `tests/migration/tc_mig_user_notifications.rs` & `tests/requests/user_notifications.rs` | Migration DDL/constraint/index tests + end-to-end HTTP, `BL-06` Admin-vs-owner `404`, `up_to_id` race-cursor, content-safety, and `v1.6` skip-bridge integration tests. |
| `frontend/src/types/api.ts` & `frontend/src/lib/api.ts` | Add `UserNotificationView`, `UserNotificationListResponse`, `MarkNotificationReadResponse`, `ReadAllNotificationsResponse`, `safeTargetPath`, and typed API helpers. |
| `frontend/src/context/NotificationCenterContext.tsx` | Shared unread count + latest-8 cache, login/logout/account-switch lifecycle, and `>= 30s`-throttled route + `visibilitychange` revalidation. |
| `frontend/src/components/notifications/{NotificationBell.tsx,notifications.css}` & `NotificationBell.test.tsx` | Accessible `<button aria-expanded aria-haspopup="dialog">` bell badge (`99+`), keyboard-navigable popover, `"Đánh dấu tất cả đã đọc"`, and `/me/notifications` link. |
| `frontend/src/pages/me/NotificationsPage.tsx` & `NotificationsPage.test.tsx` | Full `/me/notifications` inbox (`Tất cả` / `Chưa đọc` filters, pagination, mark-read/mark-all-read, `v1.6` unproven-mailbox notice). |
| `frontend/src/App.tsx` & `frontend/src/components/layout/AppShell.tsx` | Mount `NotificationCenterProvider`, `/me/notifications` route, and `<NotificationBell />` in header. |

---

## 6. Implementation tasks

### Task 1: Schema migration, entity generation, `harden.sql`, `App::truncate`, and retention settings

**Files:**
- Create: `migration/src/m20261118_000001_add_user_notifications.rs`, `tests/migration/tc_mig_user_notifications.rs`, `tests/tasks/purge_history.rs`
- Modify: `migration/src/lib.rs`, `src/models/_entities/*` (via `cargo loco db entities`), `deploy/postgres/harden.sql`, `src/app.rs`, `src/settings.rs`, `config/{development,test,production}.yaml`, `src/tasks/purge_history.rs`, `tests/migration/mod.rs`, `tests/tasks/mod.rs`, `tests/queue/db_roles.rs`

- [ ] **Step 1: Write failing migration, role, settings, and retention purge tests** verifying:
  1. `user_notifications` columns, `uq_user_notifications_pid`, `uq_user_notifications_dedupe_key`, `ck_user_notifications_target_path` (accepts `/events/550e8400-e29b-41d4-a716-446655440000`, `/me/participations`, `/me/submissions/550e8400-e29b-41d4-a716-446655440000`; rejects `https://evil.example`, `javascript:alert(1)`, `//intranet/path`, and relative `events/123`), `ON DELETE SET NULL` when an `outbox_events` row is purged, `ON DELETE RESTRICT` on `users`, and presence of all 6 indexes.
  2. `tests/queue/db_roles.rs` confirms `app_runtime` can `SELECT` and `DELETE` on `user_notifications` after applying `deploy/postgres/harden.sql`, while `app_queue` is denied.
  3. `NotificationSettings::validate` rejects `in_app_retention_days <= 0` and `in_app_unread_retention_days < in_app_retention_days`.
  4. `purge_history::purge` deletes read rows older than `90` days, preserves unread rows at `120` days, and deletes abandoned unread rows older than `180` days in `FOR UPDATE SKIP LOCKED` batches while leaving recent rows untouched.
- [ ] **Step 2: Generate migration & entities, update `harden.sql`, `App::truncate`, `settings.rs`, and `purge_history.rs`.**
- [ ] **Step 3: Run targeted verification:**
  - `cargo test --lib settings`
  - `cargo test --test mod migration::tc_mig_user_notifications`
  - `cargo test --test mod tasks::purge_history`
  - `cargo test --test mod queue::db_roles`

### Task 2: `user_notifications` model copy builders, Unicode truncation & `BL-06` policy

**Files:**
- Create: `src/models/user_notifications.rs`
- Modify: `src/models/mod.rs`, `src/authz/policies.rs`

- [ ] **Step 1: Write failing unit tests** in `src/authz/policies.rs` (`can_access_own_notification` truth table across `User`/`Admin` and `Active`/`Suspended`) and `src/models/user_notifications.rs` covering:
  - Copy generation for all 11 live notification types (+ Wave 2/3 plug-in constructors), asserting `title` (`1..=200` chars, single-line), `body` (`1..=1000` chars), and `target_path` regex compliance even when `event_title` and `topic_title` are 200-char Vietnamese strings with multi-byte diacritics.
  - Zero occurrence of `online_url`, `review_note`, `reason`, `notes_to_admin`, `cancellation_reason`, or tokens in any generated `UserNotificationCopy`.
- [ ] **Step 2: Implement `can_access_own_notification` and `src/models/user_notifications.rs` copy/query/mutation methods.**
- [ ] **Step 3: Run `cargo test --lib authz::policies` and `cargo test --lib models::user_notifications`** and verify green.

### Task 3: Outbox materialization & `v1.6` unproven-mailbox skip bridge

**Files:**
- Modify: `src/services/outbox.rs`, `tests/workers/outbox.rs`

- [ ] **Step 1: Write failing worker integration tests** in `tests/workers/outbox.rs` verifying:
  1. **`event.published` (`fan_out_batch_in_tx`):** Under default `require_email_ownership_for_event_emails = true`, `ok` (ownership-proven, opted-in) gets **both** `email_notifications` and `user_notifications`; `manual_unproven` and `legacy` (unproven, opted-in) get **0** `email_notifications` (`recipients_created` unchanged!) and **1** `user_notifications` row each; `opted_out` (`email_enabled = false`), `unverified`, and `suspended` users get **0** rows in **both** tables!
  2. **Participant fan-out (`event.cancelled`, `event.schedule_changed`, `event.reminder_24h`):** Confirmed/active `manual_unproven` participants receive `user_notifications` with safe `/events/<pid>` or `/me/participations` links and zero `online_url` while `email_notifications` still skips them under `v1.6`.
  3. **Single-recipient dispatch (`attendee_application.*`, `waitlist.*`, `speaker_fallback.unavailable`, `speaker_submission.*`):** `manual_unproven` and `legacy` applicants/speakers receive `user_notifications` on every transition (`received`, `reviewed` approved/rejected, `waitlist_joined`, `waitlist_promoted`, `fallback_unavailable`), `ON CONFLICT (dedupe_key) DO NOTHING` prevents duplicates on outbox retry/replay, and `outbox_events.recipients_created` remains `0` when no email was queued.
- [ ] **Step 2: Implement `user_notifications` materialization across `fan_out_batch_in_tx`, `fan_out_participants_batch_in_tx`, and `create_single_recipient_in_tx`.**
- [ ] **Step 3: Run outbox & lifecycle worker suites:**
  - `cargo test --test mod workers::outbox`
  - `cargo test --test mod workers::lifecycle_notifications`
  - `cargo test --test mod workers::event_reminder_notifications`
  - `cargo test --test mod workers::waitlist_notifications`

### Task 4: `/me/notifications` service, views, controller (`API-120..122`) & request security tests

**Files:**
- Create: `src/services/user_notifications.rs`, `src/controllers/user_notifications.rs`, `tests/requests/user_notifications.rs`
- Modify: `src/services/mod.rs`, `src/views/notifications.rs`, `src/controllers/mod.rs`, `src/app.rs`, `tests/requests/mod.rs`

- [ ] **Step 1: Write failing request integration tests** in `tests/requests/user_notifications.rs` covering:
  1. Auth guards (`401` anonymous/stale `tv`, `403 account_suspended`) and `Cache-Control: no-store` on all `200`/`400`/`401`/`403`/`404` responses across `API-120..122`.
  2. `API-120` pagination (`page`, `page_size`), `unread_only=true|false` (plus `400 validation_failed` on `unread_only=invalid` alongside `page=1&page_size=8`), accurate total `unread_count` even on page 2 or when `unread_only=false`, exact JSON key allowlist (zero numeric IDs, zero `dedupe_key`, zero `online_url`), and end-to-end `v1.6` `admin_manual`-verified user receiving in-app notifications after applying, joining waitlist, being promoted, and being approved.
  3. `API-121` idempotent mark-read (`read_at` preserved on second `POST`) and strict `BL-06` owner-only isolation (`Role::Admin` calling `POST /api/v1/me/notifications/{other_user_notif_pid}/read` receives `404 not_found`, leaving `other_user`'s row unread!).
  4. `API-122` `read-all` both without `up_to_id` and **with `up_to_id` cursor**: insert notification `N1` & `N2`, user loads inbox (`up_to_id = N2.pid`), notification `N3` arrives mid-flight before `POST /read-all { "up_to_id": N2.pid }` → `N1` and `N2` become read (`marked_count == 2`), `N3` remains unread (`unread_count == 1`), and passing another user's `up_to_id` returns `404 not_found`.
- [ ] **Step 2: Implement `services::user_notifications`, `views::notifications` DTOs, `controllers::user_notifications`, and route registration in `src/app.rs`.**
- [ ] **Step 3: Run `cargo test --test mod requests::user_notifications`** and verify green.

### Task 5: Frontend `NotificationCenterContext`, `NotificationBell.tsx`, and `NotificationsPage.tsx`

**Files:**
- Create: `frontend/src/context/NotificationCenterContext.tsx`, `frontend/src/components/notifications/NotificationBell.tsx`, `frontend/src/components/notifications/notifications.css`, `frontend/src/components/notifications/NotificationBell.test.tsx`, `frontend/src/pages/me/NotificationsPage.tsx`, `frontend/src/pages/me/NotificationsPage.test.tsx`
- Modify: `frontend/src/types/api.ts`, `frontend/src/lib/api.ts`, `frontend/src/App.tsx`, `frontend/src/components/layout/AppShell.tsx`

- [ ] **Step 1: Consult `modern-web-guidance` for accessible popover/dialog focus & keyboard interactions, then write failing Vitest + Testing Library tests** verifying:
  1. `NotificationBell` renders `<button aria-haspopup="dialog" aria-expanded="false">` only when authenticated, caps badge at `99+`, opens popover showing latest 8 items, supports `Escape` (restoring focus to trigger), `ArrowDown`/`ArrowUp`/`Home`/`End`, and outside-click dismissal, marks an unread item read + navigates to `target_path` on click, and sends `{ up_to_id }` on `"Đánh dấu tất cả đã đọc"`.
  2. Throttled refresh (`>= 30s`): fires immediately on login/mount, clears state on logout, skips redundant `GET /api/v1/me/notifications` within `< 30s` on route change or `visibilitychange`, and re-fetches once `>= 30s` have elapsed when `document.visibilityState === 'visible'` or navigating.
  3. `NotificationsPage` (`/me/notifications`) switches between `Tất cả` and `Chưa đọc` filters, paginates, marks individual and all items read in sync with `NotificationBell`'s header badge, displays the `v1.6` unproven-mailbox helper notice when `user.email_ownership?.status === 'unproven'`, and blocks unsafe `//host` paths via `safeTargetPath`.
  4. Zero inline `style={{}}` attributes in `NotificationBell.tsx` and `NotificationsPage.tsx`.
- [ ] **Step 2: Implement types, API client helpers, `NotificationCenterContext`, `notifications.css`, `NotificationBell`, `NotificationsPage`, and `App.tsx`/`AppShell.tsx` wiring.**
- [ ] **Step 3: Run full backend & frontend verification gates:**
  - `cargo fmt --all -- --check`
  - `cargo clippy --all-targets -- -D warnings`
  - `cargo test`
  - `npm.cmd --prefix frontend run lint`
  - `npm.cmd --prefix frontend test`
  - `npm.cmd --prefix frontend run build`

---

## 7. Completion criteria & review questions for user

Before authorizing implementation, please confirm if these product defaults look right:

1. **`v1.6` ownership-skip bridge + `event_published` opt-in preservation:** Active `email_verified_at IS NOT NULL` users receive in-app lifecycle notifications even when `email_ownership_verified_at IS NULL` (closing the `admin_manual` / legacy blind spot without sending unverified external mail), while `event_published` in-app alerts still strictly require `notification_preferences.email_enabled = true`. Confirm?
2. **Retention window (`90` days read / `180` days abandoned unread):** `purge_history` deletes read notifications older than `90` days and abandoned unread notifications older than `180` days in bounded `FOR UPDATE SKIP LOCKED` batches. Keep `90d / 180d`?
3. **Race-safe `up_to_id` cursor on `POST /api/v1/me/notifications/read-all` (`API-122`) & `>= 30s` zero-WebSocket refresh throttle:** Marks unread notifications up to the newest item visible in the client's UI so mid-flight arrivals stay unread, and throttles passive route/`visibilitychange` refreshes to `>= 30s`. Confirm?
