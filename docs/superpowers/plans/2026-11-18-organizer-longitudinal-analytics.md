# Organizer Longitudinal Analytics, Funnel Conversion & Community Retention Dashboard Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.
>
> **Execution boundary:** This document is a plan only. Do not implement code, run migrations, install dependencies, commit, or deploy until the user reviews this plan and explicitly authorizes execution. Resolve available equivalents of the template's skill names (and execute `modern-web-guidance` first before writing frontend HTML/CSS/TSX) when implementation is requested. Do not modify `docs/SYSTEM_DESIGN.md`, `docs/superpowers/2026-11-17-feature-recommendations.md`, `install.ps1`, or any other plan during planning.

**Goal:** Provide global Admins with a cross-event longitudinal analytics dashboard (`/admin/analytics`) surfacing funnel conversion rates, v1.10-aware capacity utilization, cutover-safe turnout/no-show trends, cohort retention, speaker CFP pipeline health, and cross-event rating distributions—with a companion UTF-8 BOM OWASP formula-sanitized KPI CSV export for university/sponsor reporting—using **zero schema migrations**, **zero new crates**, and **zero new npm packages**.

**Architecture:**
1. **Zero-migration read-only analytics queries:** Every analytics query runs inside a single `REPEATABLE READ READ ONLY` transaction with `SET LOCAL statement_timeout = '5s'` ([src/services/ops.rs#L19-L52](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/ops.rs#L19-L52) uses a comparable pattern for `OpsSnapshot`). No data is written; every column already exists across `events`, `event_participations`, `attendee_applications`, `event_check_ins`, `event_tickets`, `event_feedbacks`, `speaker_session_feedbacks`, and `speaker_submissions`.
2. **30-second `ctx.shared_store` TTL cache (`ADR-009`):** Results are keyed by `(from, to, location_type, series_id)` and cached in-process for 30 seconds so repeated Admin dashboard loads within that window read the cached snapshot, not the database. No Redis, no background workers, no WebSocket.
3. **CSP-clean `<svg>` charts and CSS classes:** The frontend `AdminAnalyticsPage.tsx` uses zero-dependency accessible inline `<svg>` elements styled exclusively via CSS classes (`0` inline `style` attributes per `config/production.yaml:53` `style-src 'self'` — [production.yaml#L53](file:///C:/cmd-folder/fcaj-sharing/web-source/config/production.yaml#L53-L56))). No `<canvas>`, no charting library.
4. **Strict zero-PII response contract:** All API responses aggregate counts and ratios only. Zero participant names, emails, PIDs, or internal IDs are ever returned or cached. The CSV export applies OWASP formula injection sanitization (`=`, `+`, `-`, `@`, `\t`, `\r` prefix → `'` escape) on every cell.

**Tech Stack:** Existing Rust 1.95.0, Loco 1.3.1, Axum 0.8, SeaORM 2.0, PostgreSQL 17, React 19, TypeScript, Vite, Vitest, and Testing Library. Zero new Rust crates, zero new npm packages, zero new background workers.

**Spec:** Wave 5 Finding 33 (board `#107` Rank #3, addressing cross-event organizer intelligence gaps in `frontend/src/App.tsx:130-241` / `frontend/src/components/layout/AppShell.tsx:120-178` / `src/services/ops.rs:19-52`). Assigned API IDs: **`API-140..141`** (contiguous, zero overlap with existing `API-01..139`). Baseline references: [src/services/ops.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/ops.rs) (ops_report structure), [src/models/event_check_ins.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/models/event_check_ins.rs) (tracked-event rules at lines 727-746, 868-875, API-72 stats at 562-596), [src/controllers/admin_events.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/controllers/admin_events.rs) (admin event endpoints at 228-245, 430-468), [src/controllers/admin_feedback.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/controllers/admin_feedback.rs) (API-82..83 at 49-98), [migration/src/m20261805_000001_add_post_event_feedback.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/migration/src/m20261805_000001_add_post_event_feedback.rs) (feedback schema at 19-65), [migration/src/m20261901_000001_unified_capacity_priority_and_extra_slots.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/migration/src/m20261901_000001_unified_capacity_priority_and_extra_slots.rs) (capacity + promotion_mode at 22-26, 96-119), [deploy/postgres/harden.sql](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/postgres/harden.sql), and [src/app.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/app.rs) (line 173 area for `App::truncate`). All new contracts in this document are **Proposed / Pending review**.

---

## Global constraints

- Follow `AGENTS.md`, `.claude/skills/loco/SKILL.md`, and `.claude/skills/loco/doctrine.md`.
- **"Generate, then edit."** Generate scaffolding via:
  - `cargo loco generate controller admin_analytics --api`
  Register routes in `src/app.rs`, and never hand-edit `src/models/_entities/`.
- **"Use the batteries."** Add zero Rust crates and zero npm packages. Reuse `RequireAdmin`, `ValidQuery`, `PageParams`, `AppSettings`, `Modal`, `Card`, `Badge`, `Alert`, and `Pagination`.
- **"Fat model, slim controller."** Place all analytics SQL queries and cache-keyed retrieval on `src/services/analytics.rs`; keep HTTP controllers (`src/controllers/admin_analytics.rs`) thin (parse query, call service, render view).
- **Hard security, performance & domain invariants (CRITICAL):**
  1. **Global Admin only (`RequireAdmin`):** Both `API-140` and `API-141` are gated by `RequireAdmin` ([src/controllers/admin_feedback.rs#L53](file:///C:/cmd-folder/fcaj-sharing/web-source/src/controllers/admin_feedback.rs#L53) uses the identical pattern). No `co_organizer` or `check_in_staff` access—this is a platform-wide cross-event dashboard.
  2. **`REPEATABLE READ READ ONLY` + `statement_timeout`:** Every analytics query executes inside `SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY; SET LOCAL statement_timeout = '5s';` via `ctx.db.execute_unprepared(...)`. This ensures consistent cross-table snapshots with zero write-side lock contention and hard-bounded query time.
  3. **30s `ctx.shared_store` cache:** The in-process shared store (`Arc<RwLock<HashMap>>` on `AppContext`) caches serialized `AnalyticsOverview` keyed by `analytics:overview:{from}:{to}:{location_type}:{series_id}` with a 30-second TTL, eliminating duplicate expensive aggregations on rapid dashboard reloads.
  4. **Cutover-safe tracked-event rule:** Turnout/no-show metrics reuse the exact tracked-event predicate from [src/models/event_check_ins.rs#L727-L746](file:///C:/cmd-folder/fcaj-sharing/web-source/src/models/event_check_ins.rs#L727-L746) and [lines 868-875](file:///C:/cmd-folder/fcaj-sharing/web-source/src/models/event_check_ins.rs#L868-L875): `e.status = 'completed' AND EXISTS (event_tickets) AND EXISTS (event_check_ins ci_any WHERE ci_any.event_id = e.id)`. Events where check-in scanning was never activated are excluded from no-show calculations to avoid false 100% no-show rates.
  5. **Zero PII:** All response shapes contain only aggregate counts, ratios, and event titles/PIDs. Zero user names, emails, or internal IDs are returned or cached. The CSV export strips all PII columns.
  6. **OWASP formula injection sanitization on CSV:** Every CSV cell value that starts with `=`, `+`, `-`, `@`, `\t`, or `\r` is prefixed with `'` (single quote) per OWASP CSV injection prevention guidelines.
  7. **UTF-8 BOM CSV for Excel compatibility:** The CSV export prepends `\u{FEFF}` (UTF-8 BOM) so Excel correctly interprets Vietnamese text as UTF-8 without manual encoding selection.
  8. **Strict CSP compliance (`style-src 'self'`):** Zero inline `style={{ ... }}` attributes in any new or modified `.tsx` file; all chart/layout rules live in CSS files (`frontend/src/styles/admin-analytics.css`).
- Future verification commands before completion: `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `npm.cmd --prefix frontend run lint`, `npm.cmd --prefix frontend test`, and `npm.cmd --prefix frontend run build`.

---

## 1. Verified baseline and scope

Inspected on 2026-11-18. Recheck before implementation.

| Existing file | Verified current behavior |
|---|---|
| [src/services/ops.rs#L19-L52](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/ops.rs#L19-L52) | `OpsSnapshot` tracks queue/outbox/counter health (`outbox_pending`, `registration_counter_drift`, `approved_speaker_count_drift`, `v110_capacity_invariant_drift`, etc.) — **zero** organizer intelligence on conversion, retention, or ratings. |
| [src/services/ops.rs#L113-L115](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/ops.rs#L113-L115) | `approved_speaker_count_drift > 0` flagged for ops alerts — purely technical drift detection. |
| [src/models/event_check_ins.rs#L562-L596](file:///C:/cmd-folder/fcaj-sharing/web-source/src/models/event_check_ins.rs#L562-L596) | `list_for_event` (`API-72`) queries check-in counts per single event: `COUNT(*) FILTER (WHERE ep.participation_type = 'attendee')`, `COUNT(*) FILTER (WHERE ep.participation_type = 'speaker')`. Strictly single-event scope. |
| [src/models/event_check_ins.rs#L727-L746](file:///C:/cmd-folder/fcaj-sharing/web-source/src/models/event_check_ins.rs#L727-L746) | `tracked_events` CTE: `SELECT DISTINCT ci.event_id FROM event_check_ins ci JOIN events e ON e.id = ci.event_id WHERE e.status = 'completed'`. `reg_outcomes` CTE joins `event_participations`, `event_tickets`, and `LEFT JOIN event_check_ins` to compute `tracked_completed_registered_count` and `no_show_count` per user. |
| [src/models/event_check_ins.rs#L868-L875](file:///C:/cmd-folder/fcaj-sharing/web-source/src/models/event_check_ins.rs#L868-L875) | No-show predicate: `ci.id IS NULL AND ep.participation_type = 'attendee' AND ep.status = 'registered' AND e.status = 'completed' AND EXISTS (SELECT 1 FROM event_tickets t WHERE t.participation_id = ep.id) AND EXISTS (SELECT 1 FROM event_check_ins ci_any WHERE ci_any.event_id = e.id)`. |
| [src/controllers/admin_events.rs#L228-L245](file:///C:/cmd-folder/fcaj-sharing/web-source/src/controllers/admin_events.rs#L228-L245) | `AdjustEventCapacityParams` (`API-84`): `capacity: i64`, `venue_capacity_limit: Option<Option<i64>>`, `reason: String`. Single-event capacity management. |
| [src/controllers/admin_events.rs#L436-L468](file:///C:/cmd-folder/fcaj-sharing/web-source/src/controllers/admin_events.rs#L436-L468) | `update` (`API-32`): validates `max_speakers` range `1..=1000`, parses `capacity` and `venue_capacity_limit`. Single-event scope. |
| [src/controllers/admin_feedback.rs#L49-L98](file:///C:/cmd-folder/fcaj-sharing/web-source/src/controllers/admin_feedback.rs#L49-L98) | `API-82` (`summary`) and `API-83` (`index`) require `RequireAdmin`, scoped to single `{event_id}`. Both emit `Cache-Control: no-store`. |
| [m20261805 feedback schema#L19-L65](file:///C:/cmd-folder/fcaj-sharing/web-source/migration/src/m20261805_000001_add_post_event_feedback.rs#L19-L65) | `event_feedbacks`: `overall_rating SMALLINT CHECK (BETWEEN 1 AND 5)`, `UNIQUE (event_id, user_id)`. `speaker_session_feedbacks`: `rating SMALLINT CHECK (BETWEEN 1 AND 5)`, `UNIQUE (submission_id, user_id)`. Both indexed by `(event_id, ...)`. |
| [m20261901 capacity#L22-L26](file:///C:/cmd-folder/fcaj-sharing/web-source/migration/src/m20261901_000001_unified_capacity_priority_and_extra_slots.rs#L22-L26) | `events` gains `venue_capacity_limit INTEGER NULL`, `general_registered_count INTEGER NOT NULL DEFAULT 0`, `extra_registered_count INTEGER NOT NULL DEFAULT 0`, `allocated_extra_count INTEGER NOT NULL DEFAULT 0`. |
| [m20261901 promotion_mode#L96-L119](file:///C:/cmd-folder/fcaj-sharing/web-source/migration/src/m20261901_000001_unified_capacity_priority_and_extra_slots.rs#L96-L119) | `attendee_applications` gains `promotion_mode VARCHAR(32) NULL` with `CHECK (... promotion_mode IN ('auto_fifo', 'admin_fifo', 'admin_override', 'admin_batch', 'targeted_extra') ...)`. |
| [frontend/src/App.tsx#L130-L241](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/App.tsx#L130-L241) | 8 Admin routes (`/admin/check-in`, `/admin/events`, `/admin/events/new`, `/admin/events/:eventId`, `/admin/events/:eventId/edit`, `/admin/registrations`, `/admin/waitlist`, `/admin/registrations/:registrationId`) plus review, users, notifications, settings. **Zero** `/admin/analytics` route. |
| [frontend/src/components/layout/AppShell.tsx#L120-L178](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/components/layout/AppShell.tsx#L120-L178) | Admin sidebar: 8 `<NavLink>` entries (`Sự kiện`, `Check-in`, `Duyệt tham dự`, `Danh sách chờ`, `Duyệt diễn giả`, `Người dùng`, `Thông báo email`, `Cài đặt hệ thống`). **Zero** analytics nav entry. |
| [src/app.rs#L165-L185](file:///C:/cmd-folder/fcaj-sharing/web-source/src/app.rs#L165-L185) | `App::truncate` deletes child tables in dependency order. Zero changes needed (analytics is read-only). |
| [deploy/postgres/harden.sql](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/postgres/harden.sql) | `REVOKE DELETE` on append-only/soft-retired tables. Zero changes needed (analytics creates no tables). |
| [config/production.yaml#L120-L123](file:///C:/cmd-folder/fcaj-sharing/web-source/config/production.yaml#L120-L123) | JWT: `secret: <%= get_env(name="JWT_SECRET") %>`, `expiration: 86400`. Unchanged. |

### Zero-Migration Proof

Every column required by `API-140` and `API-141` already exists:
- **Funnel counts:** `event_participations.participation_type`, `event_participations.status`, `attendee_applications.promotion_mode` ([m20261901#L96-L119](file:///C:/cmd-folder/fcaj-sharing/web-source/migration/src/m20261901_000001_unified_capacity_priority_and_extra_slots.rs#L96-L119)).
- **Capacity utilization:** `events.capacity`, `events.venue_capacity_limit`, `events.general_registered_count`, `events.extra_registered_count` ([m20261901#L22-L26](file:///C:/cmd-folder/fcaj-sharing/web-source/migration/src/m20261901_000001_unified_capacity_priority_and_extra_slots.rs#L22-L26)).
- **Turnout/no-show:** `event_check_ins`, `event_tickets`, `events.status` ([event_check_ins.rs#L727-L746, L868-L875](file:///C:/cmd-folder/fcaj-sharing/web-source/src/models/event_check_ins.rs#L727-L746)).
- **Retention cohorts:** `event_participations.user_id` + `event_check_ins` + `events.starts_at` (first-time verified attendee on a completed event = newcomer; prior verified check-in at an earlier completed event = returning).
- **Speaker CFP funnel:** `event_participations.status` (`pending` → `approved` → scheduled via `speaker_submissions.session_starts_at IS NOT NULL` → slides shared via `speaker_submissions.speaker_share_slides = true AND speaker_submissions.admin_share_slides_approved = true` — [speaker_submissions.rs#L32-L38](file:///C:/cmd-folder/fcaj-sharing/web-source/src/models/_entities/speaker_submissions.rs#L32-L38)).
- **Ratings:** `event_feedbacks.overall_rating`, `speaker_session_feedbacks.rating`, and `speaker_submissions.topic_title` ([m20261805#L19-L65](file:///C:/cmd-folder/fcaj-sharing/web-source/migration/src/m20261805_000001_add_post_event_feedback.rs#L19-L65), [speaker_submissions.rs#L16](file:///C:/cmd-folder/fcaj-sharing/web-source/src/models/_entities/speaker_submissions.rs#L16)).

### Proposed product defaults (for user review)

1. **Default date range:** 365 days (trailing year). Filterable by `from`/`to` (ISO 8601 dates), `location_type` (`in_person` | `online` | `hybrid`), and optional future `series_id` (Finding 34 integration hook, ignored until `event_series` table exists via `to_regclass` guard).
2. **Cache TTL (30 seconds):** Dashboard reloads within 30s hit the in-process cache; fresh data appears after 30s. Adequate for a non-real-time organizer dashboard.
3. **CSV filename:** `analytics-{from}-to-{to}.csv` (e.g., `analytics-2025-11-18-to-2026-11-18.csv`).
4. **Chart type:** Accessible inline `<svg>` bar charts with CSS classes (`aria-label`, `role="img"`, `<title>` elements). No `<canvas>` or third-party charting library.

---

## 2. Analytics queries and caching contract

### 2.1. `REPEATABLE READ READ ONLY` transaction wrapper & `AnalyticsCache` in `ctx.shared_store`

Register `Arc<AnalyticsCache>` in `App::after_context` ([src/app.rs#L68-L73](file:///C:/cmd-folder/fcaj-sharing/web-source/src/app.rs#L68-L73)) and clear it in `App::truncate` ([src/app.rs#L160-L185](file:///C:/cmd-folder/fcaj-sharing/web-source/src/app.rs#L160-L185)) so integration tests never observe stale cached snapshots across test runs. All analytics queries execute within a single `IsolationLevel::RepeatableRead` + `AccessMode::ReadOnly` transaction opened on `ctx.db`:

```rust
// src/services/analytics.rs
use sea_orm::{AccessMode, ConnectionTrait, DbBackend, IsolationLevel, Statement, TransactionTrait};
use std::{
    collections::HashMap,
    sync::{Arc, RwLock},
    time::{Duration, Instant},
};

pub struct AnalyticsCache {
    ttl: Duration,
    entries: RwLock<HashMap<String, (Instant, AnalyticsOverview)>>,
}

pub async fn fetch_overview(ctx: &AppContext, params: &AnalyticsParams) -> Result<AnalyticsOverview, AppError> {
    let cache_key = format!(
        "analytics:overview:{}:{}:{}:{}",
        params.from,
        params.to,
        params.location_type.as_deref().unwrap_or("all"),
        params.series_id.map(|u| u.to_string()).as_deref().unwrap_or("none"),
    );

    // Check 30s TTL type-map cache in ctx.shared_store
    if let Some(cache) = ctx.shared_store.get::<Arc<AnalyticsCache>>() {
        if let Some(cached) = cache.get(&cache_key) {
            return Ok(cached);
        }
    }

    let txn = ctx
        .db
        .begin_with_config(
            Some(IsolationLevel::RepeatableRead),
            Some(AccessMode::ReadOnly),
        )
        .await?;
    txn.execute_unprepared("SET LOCAL statement_timeout = '5s'")
        .await?;

    // ... execute all analytics CTEs inside `txn` ...
    txn.commit().await?;

    if let Some(cache) = ctx.shared_store.get::<Arc<AnalyticsCache>>() {
        cache.insert(cache_key, overview.clone());
    }
    Ok(overview)
}
```

### 2.2. Analytics SQL CTEs

All queries run inside the single `REPEATABLE READ READ ONLY` `txn` for consistent cross-table snapshot reads. When `params.series_id` is `Some(series_pid)`, `fetch_overview` first checks `SELECT to_regclass('public.event_series') IS NOT NULL AND EXISTS (SELECT 1 FROM information_schema.columns WHERE table_schema = 'public' AND table_name = 'events' AND column_name = 'series_id')` inside `txn`, appending the `AND EXISTS (SELECT 1 FROM event_series es WHERE es.id = e.series_id AND es.pid = $4)` predicate only when Finding 34's schema is present (so PostgreSQL never parses a non-existent `e.series_id` column before Finding 34 runs):

```sql
-- Parameters: $1 = from (timestamptz), $2 = to (timestamptz),
--             $3 = location_type (varchar, nullable)
--             (plus optional $4 = series_pid uuid when Finding 34 event_series is present)

WITH date_filtered_events AS (
  SELECT e.id, e.pid, e.title, e.status, e.starts_at, e.location_type,
         e.capacity, e.venue_capacity_limit,
         e.general_registered_count, e.extra_registered_count
    FROM events e
   WHERE e.status IN ('published', 'completed', 'cancelled')
     AND e.starts_at >= $1 AND e.starts_at < $2
     AND ($3::varchar IS NULL OR e.location_type = $3)
),

-- 1. Event-level funnel (application → waitlisted → confirmed → checked-in)
event_funnel AS (
  SELECT
    de.id AS event_id,
    de.pid AS event_pid,
    de.title,
    de.status,
    de.starts_at,
    de.location_type,
    de.capacity,
    de.venue_capacity_limit,
    de.general_registered_count,
    de.extra_registered_count,
    -- Applied (all attendee participations ever created)
    COUNT(ep.id) FILTER (
      WHERE ep.participation_type = 'attendee'
    )::bigint AS applied_count,
    -- Waitlisted (waitlisted_at IS NOT NULL or promoted_at IS NOT NULL)
    COUNT(ep.id) FILTER (
      WHERE ep.participation_type = 'attendee'
        AND (aa.waitlisted_at IS NOT NULL OR aa.promoted_at IS NOT NULL)
    )::bigint AS waitlisted_count,
    COUNT(ep.id) FILTER (
      WHERE ep.participation_type = 'attendee'
        AND aa.promoted_at IS NOT NULL
    )::bigint AS waitlisted_then_promoted_count,
    -- Waitlisted promotions by promotion_mode (migration m20261901:96-119)
    COUNT(ep.id) FILTER (
      WHERE ep.participation_type = 'attendee'
        AND aa.promotion_mode = 'auto_fifo'
    )::bigint AS promoted_auto_fifo,
    COUNT(ep.id) FILTER (
      WHERE ep.participation_type = 'attendee'
        AND aa.promotion_mode = 'admin_fifo'
    )::bigint AS promoted_admin_fifo,
    COUNT(ep.id) FILTER (
      WHERE ep.participation_type = 'attendee'
        AND aa.promotion_mode = 'admin_override'
    )::bigint AS promoted_admin_override,
    COUNT(ep.id) FILTER (
      WHERE ep.participation_type = 'attendee'
        AND aa.promotion_mode = 'admin_batch'
    )::bigint AS promoted_admin_batch,
    COUNT(ep.id) FILTER (
      WHERE ep.participation_type = 'attendee'
        AND aa.promotion_mode = 'targeted_extra'
    )::bigint AS promoted_targeted_extra,
    -- Confirmed (registered)
    COUNT(ep.id) FILTER (
      WHERE ep.participation_type = 'attendee'
        AND ep.status = 'registered'
    )::bigint AS confirmed_count,
    -- Checked-in (only on tracked completed events)
    COUNT(ci.id) FILTER (
      WHERE ep.participation_type = 'attendee'
        AND ep.status = 'registered'
        AND de.status = 'completed'
    )::bigint AS checked_in_count,
    -- Overall event rating
    AVG(ef.overall_rating)::double precision AS avg_event_rating,
    COUNT(ef.id)::bigint AS event_feedback_count
  FROM date_filtered_events de
  LEFT JOIN event_participations ep ON ep.event_id = de.id
  LEFT JOIN attendee_applications aa ON aa.participation_id = ep.id
  LEFT JOIN event_check_ins ci
    ON ci.event_id = de.id AND ci.user_id = ep.user_id
    AND ep.participation_type = 'attendee' AND ep.status = 'registered'
    AND EXISTS (SELECT 1 FROM event_tickets t WHERE t.participation_id = ep.id)
  LEFT JOIN event_feedbacks ef ON ef.event_id = de.id AND ef.user_id = ep.user_id
  GROUP BY de.id, de.pid, de.title, de.status, de.starts_at, de.location_type,
           de.capacity, de.venue_capacity_limit,
           de.general_registered_count, de.extra_registered_count
),

-- 2. Tracked events for no-show (reuses exact predicate from event_check_ins.rs:727-746, 868-875)
tracked_events AS (
  SELECT DISTINCT ci.event_id
    FROM event_check_ins ci
    JOIN date_filtered_events de ON de.id = ci.event_id
   WHERE de.status = 'completed'
),

-- 3. Turnout summary across tracked events
turnout_summary AS (
  SELECT
    COUNT(DISTINCT te.event_id)::bigint AS tracked_event_count,
    COUNT(ep.id) FILTER (
      WHERE ep.participation_type = 'attendee' AND ep.status = 'registered'
        AND EXISTS (SELECT 1 FROM event_tickets t WHERE t.participation_id = ep.id)
    )::bigint AS total_registered_tracked,
    COUNT(ci.id) FILTER (
      WHERE ep.participation_type = 'attendee' AND ep.status = 'registered'
        AND EXISTS (SELECT 1 FROM event_tickets t WHERE t.participation_id = ep.id)
    )::bigint AS total_checked_in_tracked,
    COUNT(ep.id) FILTER (
      WHERE ep.participation_type = 'attendee' AND ep.status = 'registered'
        AND ci.id IS NULL
        AND EXISTS (SELECT 1 FROM event_tickets t WHERE t.participation_id = ep.id)
    )::bigint AS total_no_show_tracked
  FROM tracked_events te
  JOIN event_participations ep ON ep.event_id = te.event_id
  LEFT JOIN event_check_ins ci ON ci.event_id = te.event_id AND ci.user_id = ep.user_id
),

-- 4. Cohort retention (newcomer vs returning verified attendee per completed event)
cohort_retention AS (
  SELECT
    de.id AS event_id,
    COUNT(DISTINCT ep.user_id) FILTER (
      WHERE NOT EXISTS (
        SELECT 1 FROM event_participations prev
          JOIN event_check_ins prev_ci
            ON prev_ci.event_id = prev.event_id AND prev_ci.user_id = prev.user_id
          JOIN events prev_e ON prev_e.id = prev.event_id
         WHERE prev.user_id = ep.user_id
           AND prev.participation_type = 'attendee'
           AND prev.status = 'registered'
           AND prev_e.status = 'completed'
           AND prev.event_id <> de.id
           AND (prev_e.starts_at < de.starts_at OR (prev_e.starts_at = de.starts_at AND prev_e.id < de.id))
      )
    )::bigint AS newcomer_count,
    COUNT(DISTINCT ep.user_id) FILTER (
      WHERE EXISTS (
        SELECT 1 FROM event_participations prev
          JOIN event_check_ins prev_ci
            ON prev_ci.event_id = prev.event_id AND prev_ci.user_id = prev.user_id
          JOIN events prev_e ON prev_e.id = prev.event_id
         WHERE prev.user_id = ep.user_id
           AND prev.participation_type = 'attendee'
           AND prev.status = 'registered'
           AND prev_e.status = 'completed'
           AND prev.event_id <> de.id
           AND (prev_e.starts_at < de.starts_at OR (prev_e.starts_at = de.starts_at AND prev_e.id < de.id))
      )
    )::bigint AS returning_count
  FROM date_filtered_events de
  JOIN event_participations ep
    ON ep.event_id = de.id
   AND ep.participation_type = 'attendee'
   AND ep.status = 'registered'
  JOIN event_check_ins ci
    ON ci.event_id = de.id AND ci.user_id = ep.user_id
  WHERE de.status = 'completed'
  GROUP BY de.id
),

-- 5. Speaker CFP funnel (status lives on event_participations; schedule/slide fields on speaker_submissions)
speaker_funnel AS (
  SELECT
    COUNT(ss.id)::bigint AS total_submissions,
    COUNT(ss.id) FILTER (WHERE ep.status = 'pending')::bigint AS pending_count,
    COUNT(ss.id) FILTER (WHERE ep.status = 'approved')::bigint AS approved_count,
    COUNT(ss.id) FILTER (
      WHERE ep.status = 'approved' AND ss.session_starts_at IS NOT NULL
    )::bigint AS scheduled_count,
    COUNT(ss.id) FILTER (
      WHERE ep.status = 'approved'
        AND ss.speaker_share_slides = true
        AND ss.admin_share_slides_approved = true
    )::bigint AS slides_shared_count,
    COUNT(ss.id) FILTER (WHERE ep.status = 'rejected')::bigint AS rejected_count,
    COUNT(ss.id) FILTER (WHERE ep.status = 'withdrawn')::bigint AS withdrawn_count
  FROM speaker_submissions ss
  JOIN event_participations ep
    ON ep.id = ss.participation_id AND ep.participation_type = 'speaker'
  JOIN date_filtered_events de ON de.id = ep.event_id
),

-- 6. Cross-event rating distributions
rating_distribution AS (
  SELECT
    ef.overall_rating AS rating,
    COUNT(*)::bigint AS event_feedback_count
  FROM event_feedbacks ef
  JOIN date_filtered_events de ON de.id = ef.event_id
  GROUP BY ef.overall_rating
),

session_rating_distribution AS (
  SELECT
    ssf.rating,
    COUNT(*)::bigint AS session_feedback_count
  FROM speaker_session_feedbacks ssf
  JOIN date_filtered_events de ON de.id = ssf.event_id
  GROUP BY ssf.rating
),

-- 7. Top-rated sessions (by average session rating, min 3 ratings)
top_sessions AS (
  SELECT
    de.pid AS event_pid,
    de.title AS event_title,
    ss.topic_title AS session_title,
    AVG(ssf.rating)::double precision AS avg_rating,
    COUNT(ssf.id)::bigint AS rating_count
  FROM speaker_session_feedbacks ssf
  JOIN speaker_submissions ss ON ss.id = ssf.submission_id
  JOIN event_participations ep ON ep.id = ss.participation_id
  JOIN date_filtered_events de ON de.id = ep.event_id
  GROUP BY de.pid, de.title, ss.id, ss.topic_title
  HAVING COUNT(ssf.id) >= 3
  ORDER BY AVG(ssf.rating) DESC, COUNT(ssf.id) DESC, ss.id ASC
  LIMIT 10
)

SELECT ... FROM event_funnel, turnout_summary, speaker_funnel, ...
```

### 2.3. Response shape (`API-140`)

```json
{
  "period": { "from": "2025-11-18", "to": "2026-11-18" },
  "filters": { "location_type": null, "series_id": null },
  "summary": {
    "total_events": 24,
    "published_events": 3,
    "completed_events": 18,
    "cancelled_events": 3,
    "total_applied": 1842,
    "total_confirmed": 1560,
    "total_checked_in": 1290,
    "overall_conversion_rate": 0.70,
    "overall_turnout_rate": 0.827,
    "overall_no_show_rate": 0.173,
    "tracked_event_count": 16,
    "avg_event_rating": 4.2
  },
  "funnel_by_event": [
    {
      "event_pid": "3f2e0000-...",
      "title": "FCAJ Meetup #12 — Cloud-Native Workshop",
      "status": "completed",
      "starts_at": "2026-09-15T09:00:00Z",
      "location_type": "in_person",
      "capacity": 80,
      "venue_capacity_limit": 100,
      "general_registered_count": 72,
      "extra_registered_count": 5,
      "capacity_utilization": 0.9625,
      "applied_count": 95,
      "waitlisted_then_promoted_count": 15,
      "promotion_breakdown": {
        "auto_fifo": 10,
        "admin_fifo": 2,
        "admin_override": 1,
        "admin_batch": 2,
        "targeted_extra": 0
      },
      "confirmed_count": 77,
      "checked_in_count": 65,
      "turnout_rate": 0.844,
      "no_show_rate": 0.156,
      "newcomer_count": 22,
      "returning_count": 55,
      "retention_rate": 0.714,
      "avg_event_rating": 4.3,
      "event_feedback_count": 48
    }
  ],
  "speaker_funnel": {
    "total_submissions": 45,
    "pending": 3,
    "approved": 32,
    "scheduled": 28,
    "slides_shared": 25,
    "rejected": 7,
    "withdrawn": 3,
    "approval_rate": 0.711
  },
  "rating_distribution": {
    "event_ratings": { "1": 5, "2": 12, "3": 45, "4": 180, "5": 320 },
    "session_ratings": { "1": 2, "2": 8, "3": 30, "4": 120, "5": 200 }
  },
  "top_rated_sessions": [
    {
      "event_pid": "3f2e0000-...",
      "event_title": "FCAJ Meetup #12",
      "session_title": "Rust + SeaORM: Building Production APIs",
      "avg_rating": 4.8,
      "rating_count": 42
    }
  ],
  "cached_at": "2026-11-18T03:25:00Z"
}
```

### 2.4. CSV export shape (`API-141`)

UTF-8 BOM `\u{FEFF}` prepended. Columns (OWASP formula-sanitized):

```
Sự kiện,Trạng thái,Ngày bắt đầu,Loại hình,Sức chứa,Giới hạn địa điểm,Đã đăng ký (chung),Đã đăng ký (thêm),Đã nộp đơn,Đã xác nhận,Đã check-in,Tỷ lệ turnout,Tỷ lệ no-show,Người mới,Người quay lại,Tỷ lệ giữ chân,Đánh giá TB,Số lượt đánh giá
```

One row per event in the date range, sorted by `starts_at DESC`. Response headers:
- `Content-Type: text/csv; charset=utf-8`
- `Content-Disposition: attachment; filename="analytics-{from}-to-{to}.csv"`
- `Cache-Control: no-store`
- `X-Content-Type-Options: nosniff`

---

## 3. HTTP API contracts (`API-140..141`)

Both endpoints emit `Cache-Control: no-store`.

### 3.1. `API-140` — `GET /api/v1/admin/analytics/overview`

- **Auth:** `RequireAdmin` (global Admin only).
- **Query (`ValidQuery<AnalyticsOverviewQuery>`):**
  - `from: Option<NaiveDate>` (default: `today - 365 days`; `400 validation_failed` if `from >= to`).
  - `to: Option<NaiveDate>` (default: `today + 1 day`, exclusive upper bound).
  - `location_type: Option<String>` (`in_person` | `online` | `hybrid`; `400 invalid_location_type` otherwise).
  - `series_id: Option<String>` (UUID pid of a future `event_series` row; silently ignored via `to_regclass` guard until Finding 34 migration exists).
- **Response `200 OK` (`AnalyticsOverviewView`):** As specified in §2.3 above.
- **Error responses:**
  - `401 unauthorized` — missing/invalid JWT.
  - `403 forbidden` — non-Admin caller.
  - `400 validation_failed` — invalid `from`/`to`/`location_type`.
  - `500 internal_server_error` — query exceeds 5-second statement timeout (should not occur on typical data volumes; `ops_report` monitors overall DB health).

### 3.2. `API-141` — `GET /api/v1/admin/analytics/events.csv`

- **Auth:** `RequireAdmin` (global Admin only).
- **Query (`ValidQuery<AnalyticsCsvQuery>`):** Same `from`, `to`, `location_type`, `series_id` as `API-140`.
- **Response `200 OK`:** UTF-8 BOM CSV binary stream with headers per §2.4.
- **Error responses:** Same as `API-140`.

---

## 4. Frontend UX contract

1. **Route (`frontend/src/App.tsx`):**
   - Add `<Route path="/admin/analytics" element={<RequireAdmin><AdminAnalyticsPage /></RequireAdmin>} />` between `/admin/settings` and the closing `</Routes>` — strictly `<RequireAdmin>` gated.

2. **Admin Sidebar Navigation (`frontend/src/components/layout/AppShell.tsx`):**
   - Add a `<NavLink to="/admin/analytics">` entry with `BarChart3` icon (`lucide-react`, already bundled) and label **`"Phân tích & Báo cáo"`** between `"Thông báo email"` and `"Cài đặt hệ thống"` in the sidebar — visible only to global Admins (the sidebar itself is already gated on `isAdmin`).

3. **`AdminAnalyticsPage.tsx` layout:**
   - **Date range picker:** `from` and `to` `<input type="date">` with Vietnamese labels, defaulting to trailing 365 days.
   - **Location type filter:** `<select>` with options `Tất cả`, `Trực tiếp`, `Trực tuyến`, `Kết hợp`.
   - **Summary KPI cards** (zero inline styles, CSS grid via `admin-analytics.css`):
     - `Tổng sự kiện`, `Đã hoàn thành`, `Tổng đăng ký`, `Tỷ lệ chuyển đổi`, `Tỷ lệ tham dự`, `Tỷ lệ vắng mặt`, `Đánh giá TB`.
   - **Funnel bar chart:** Accessible `<svg>` bar chart showing Applied → Confirmed → Checked-In aggregated totals with `aria-label`, `role="img"`, and `<title>`.
   - **Per-event table:** Sortable table with columns matching the CSV export. Pagination via `Pagination` component.
   - **Speaker CFP funnel:** Horizontal bar chart showing Submitted → Approved → Scheduled → Slides Shared.
   - **Rating distribution:** Stacked bar chart for event and session ratings (1-5 stars).
   - **Top-rated sessions:** Ranked list (top 10) with event name, session title, avg rating, and count.
   - **CSV export button:** `"Tải xuống CSV"` button that fetches `API-141` via Bearer `fetch` → `Blob` → `URL.createObjectURL` → programmatic `<a>` click → `URL.revokeObjectURL`. Zero `window.open` or form submission.

4. **Styling (`frontend/src/styles/admin-analytics.css`):**
   - All chart bars, card layouts, table rows, and responsive breakpoints use CSS classes. Zero inline `style={{}}` attributes.
   - SVG bar colors use CSS custom properties (`--chart-bar-primary`, `--chart-bar-secondary`, etc.) inheriting from existing CSS variables.

---

## 5. File and interface map

| File | Planned change |
|---|---|
| `src/services/analytics.rs` (new, exported in `src/services/mod.rs`) | Implement `fetch_overview` (`API-140`): `REPEATABLE READ READ ONLY` + `statement_timeout = '5s'` + 30s `ctx.shared_store` cache + all analytics CTEs. Implement `export_csv` (`API-141`): reuses `fetch_overview` data, formats as UTF-8 BOM OWASP-sanitized CSV. |
| `src/views/analytics.rs` (new, exported in `src/views/mod.rs`) | Define `AnalyticsOverviewView`, `EventFunnelView`, `SpeakerFunnelView`, `RatingDistributionView`, `TopRatedSessionView`, and `AnalyticsSummaryView`. All contain zero PII fields. |
| `src/controllers/admin_analytics.rs` (new, exported in `src/controllers/mod.rs`) | Mount `GET /api/v1/admin/analytics/overview` (`API-140`) and `GET /api/v1/admin/analytics/events.csv` (`API-141`). Both gated by `RequireAdmin` with `Cache-Control: no-store`. |
| `src/app.rs` | Wire `controllers::admin_analytics::routes()` into `App::routes`. Zero changes to `App::truncate` (no new tables). |
| `tests/requests/admin_analytics.rs` (new, exported in `tests/requests/mod.rs`) | End-to-end `API-140..141` integration tests: Admin-only auth, date filtering, correct funnel counts, tracked-event no-show accuracy, speaker CFP counts, rating distributions, CSV format validation (UTF-8 BOM, OWASP sanitization, correct column count), and `Cache-Control: no-store` header assertion. |
| `frontend/src/pages/admin/AdminAnalyticsPage.tsx` (new) | Analytics dashboard page with date range picker, filters, KPI cards, SVG charts, per-event table, CSV download button. |
| `frontend/src/pages/admin/AdminAnalyticsPage.test.tsx` (new) | Vitest + Testing Library tests: renders KPI cards from mocked `API-140` response, triggers CSV download on button click, filters update query params, and asserts zero inline `style` attributes in rendered output. |
| `frontend/src/styles/admin-analytics.css` (new) | CSS classes for analytics page layout, chart bars, KPI cards, responsive grid. Zero inline styles. |
| `frontend/src/App.tsx` | Add `/admin/analytics` route with `<RequireAdmin>` guard. |
| `frontend/src/components/layout/AppShell.tsx` | Add `"Phân tích & Báo cáo"` `<NavLink>` with `BarChart3` icon in Admin sidebar. |
| `frontend/src/types/api.ts` | Add TypeScript interfaces for `AnalyticsOverview`, `EventFunnel`, `SpeakerFunnel`, `RatingDistribution`, `TopRatedSession`. |

---

## 6. Implementation tasks

### Task 1: Analytics service, views, and controller (`API-140..141`)

**Files:**
- Create: `src/services/analytics.rs`, `src/views/analytics.rs`, `src/controllers/admin_analytics.rs`, `tests/requests/admin_analytics.rs`
- Modify: `src/services/mod.rs`, `src/views/mod.rs`, `src/controllers/mod.rs`, `src/app.rs`, `tests/requests/mod.rs`

- [ ] **Step 1: Write failing integration tests (`tests/requests/admin_analytics.rs`)** verifying:
  - `API-140` returns `401` for unauthenticated, `403` for non-Admin `Role::User`, `200` for `Role::Admin`.
  - `API-140` returns correct aggregate counts for a known test dataset: create 3 events (1 completed with check-ins, 1 published, 1 cancelled), seed attendee participations through the full funnel (applied → waitlisted → confirmed → checked-in), seed speaker submissions, seed event/session feedbacks, and assert exact `summary` counts, `funnel_by_event` per-event breakdown, `speaker_funnel` totals, `rating_distribution` histograms, and `top_rated_sessions` list.
  - `API-140` correctly applies the tracked-event rule: completed event **without** any `event_check_ins` rows is excluded from no-show/turnout calculations (turnout_rate and no_show_rate are `null` for untracked events).
  - `API-140` `from`/`to` date filtering: events outside the range are excluded; `from >= to` returns `400`.
  - `API-140` `location_type` filtering: only matching events appear.
  - `API-140` `series_id` filtering: silently ignored when `event_series` table does not exist (returns all events, no error).
  - `API-140` returns `Cache-Control: no-store` header.
  - `API-141` returns `200` with `Content-Type: text/csv; charset=utf-8`, `Content-Disposition: attachment; filename="analytics-..."`, UTF-8 BOM prefix (`\u{FEFF}`), correct column headers in Vietnamese, and one data row per event.
  - `API-141` OWASP formula sanitization: seed an event with title `=CMD("calc")` and assert the CSV cell starts with `'=CMD("calc")`.
  - `API-141` returns `Cache-Control: no-store` and `X-Content-Type-Options: nosniff`.
  - `API-140` cohort retention: for a completed event, correctly identifies newcomer (first-ever registered attendance) vs returning (prior registered attendance at any other event) counts.
  - `API-140` v1.10 capacity utilization: `capacity_utilization = (general_registered_count + extra_registered_count) / capacity` for each event (null when capacity is 0).
- [ ] **Step 2: Implement `services::analytics` (SQL CTEs + cache), `views::analytics` (response shapes), `controllers::admin_analytics` (route handlers), and wire routes in `src/app.rs`.**
- [ ] **Step 3: Run `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`, and `cargo test --test mod requests::admin_analytics`** and verify green.

### Task 2: Frontend analytics dashboard (`AdminAnalyticsPage.tsx`) and navigation

**Files:**
- Create: `frontend/src/pages/admin/AdminAnalyticsPage.tsx`, `frontend/src/pages/admin/AdminAnalyticsPage.test.tsx`, `frontend/src/styles/admin-analytics.css`
- Modify: `frontend/src/App.tsx`, `frontend/src/components/layout/AppShell.tsx`, `frontend/src/types/api.ts`

- [ ] **Step 1: Consult `modern-web-guidance` skill first, then write failing Vitest tests** covering:
  - `AdminAnalyticsPage` renders KPI summary cards from mocked `API-140` response (checks text content of `Tổng sự kiện`, `Tỷ lệ chuyển đổi`, `Tỷ lệ tham dự`).
  - Date range inputs update API query params on change.
  - Location type `<select>` filters trigger re-fetch.
  - CSV download button triggers `fetch` to `API-141` and creates a `Blob` download link.
  - Per-event funnel table renders with correct Vietnamese column headers and sorted by `starts_at DESC`.
  - SVG chart elements have `aria-label` and `role="img"` attributes.
  - Zero inline `style` attributes in rendered output (`expect(container.querySelectorAll('[style]')).toHaveLength(0)`).
  - `AppShell` renders `"Phân tích & Báo cáo"` nav link when `isAdmin === true`.
  - `/admin/analytics` route is wrapped in `<RequireAdmin>`.
- [ ] **Step 2: Implement `AdminAnalyticsPage.tsx` (date pickers, KPI cards, SVG charts, per-event table, CSV download), `admin-analytics.css`, TypeScript types, `App.tsx` route, and `AppShell.tsx` nav entry.**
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

1. **Global Admin only (`RequireAdmin`):** The analytics dashboard is accessible exclusively to global Admins. Should `co_organizer`s (Wave 4 Finding 23) eventually see a scoped single-event analytics view, or is the cross-event longitudinal dashboard strictly Admin-only?
2. **Default 365-day trailing window:** The default date range covers the past year. Is this appropriate, or should it default to a shorter/longer period?
3. **30-second cache TTL:** Dashboard reloads within 30 seconds use cached data. Too short? Too long?
4. **Top 10 rated sessions with ≥3 ratings minimum:** Sessions with fewer than 3 ratings are excluded from the top-rated list to avoid noise. Adjust the minimum threshold?
5. **CSV column language:** Column headers are in Vietnamese (`Sự kiện`, `Tỷ lệ turnout`, etc.) matching the UI language. Should there also be an English option, or is Vietnamese-only correct for university/sponsor reporting?
