# Event Series, Regional Chapters & Granular Series/Topic Email Subscriptions Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.
>
> **Execution boundary:** This document is a plan only. Do not implement code, run migrations, install dependencies, commit, or deploy until the user reviews this plan and explicitly authorizes execution. Resolve available equivalents of the template's skill names (and execute `modern-web-guidance` first before writing frontend HTML/CSS/TSX) when implementation is requested. Do not modify `docs/SYSTEM_DESIGN.md`, `docs/superpowers/2026-11-17-feature-recommendations.md`, `install.ps1`, or any other plan during planning.

**Goal:** Enable organizers to group recurring meetups, workshops, and regional chapters into discoverable **Event Series**, tag events with **topic labels**, and let community members subscribe to granular email notifications at the series or topic level—so a Đà Nẵng chapter member receives only Đà Nẵng announcements, and a Rust enthusiast receives only Rust-tagged events, without turning off relevant events or receiving blasts for every city.

**Architecture:**
1. **`REVOKE DELETE`-safe `event_series` + `events.{series_id, topic_tags}`:** Create `event_series` (`slug VARCHAR(80) UNIQUE`, `title`, `kind IN ('chapter', 'series', 'workshop_track')`, `region_label`, `description`, `status IN ('active', 'archived')`, `REVOKE DELETE` in [`deploy/postgres/harden.sql`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/postgres/harden.sql), child-first `App::truncate` after `events::Entity` and before `users::Entity`) plus nullable `events.series_id REFERENCES event_series(id) ON DELETE RESTRICT` and `events.topic_tags TEXT[] NOT NULL DEFAULT '{}' CHECK (cardinality(topic_tags) <= 8)` with `GIN` index `ix_events_topic_tags`, cloned by `API-91` and filterable via `?series=<slug>&tag=<tag>` on `API-14`/`API-30`.
2. **Colon-free scoped notification preferences & RFC 8058 parity:** Widen `notification_preferences.notification_type` from `VARCHAR(64)` to `VARCHAR(96)` (instant PG metadata-only DDL over [`m20261230_000001_notifications.rs:19`](file:///C:/cmd-folder/fcaj-sharing/web-source/migration/src/m20261230_000001_notifications.rs#L19)) and expand `ck_notification_preferences_type` ([`lines 24-26`](file:///C:/cmd-folder/fcaj-sharing/web-source/migration/src/m20261230_000001_notifications.rs#L24-L26)) via `NOT VALID` + `VALIDATE CONSTRAINT` to accept `'event_published'`, `'series_published.<series_pid>'` (53 chars), and `'tag_published.<slug_tag>'` (≤ 54 chars with 40-char tag max, capped at ≤ 25 active scoped subscriptions/user). Because `.` (never `:`) is used as the scope delimiter, [`unsubscribe_tokens::{issue, verify}`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/unsubscribe_tokens.rs#L27-L69)—which splits `"{user_pid}:{notification_type}"` on `:` at [`line 65`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/unsubscribe_tokens.rs#L65) and rejects `notification_type.contains(':')` at [`line 67`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/unsubscribe_tokens.rs#L67)—works **unchanged**, preserving `API-13` and Wave 3's RFC 8058 One-Click `List-Unsubscribe` (`API-112`). `email_notifications.notification_type` stays `'event_published'` (keeping `m20261902`'s 13-type `ck_email_notifications_type` and `EmailNotificationType` unchanged).
3. **Scoped outbox fan-out & `recheck_and_render` preference resolution:** Update [`outbox.rs:241-265`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/outbox.rs#L241-L265) fan-out to select distinct users holding **any** active matching preference (`'event_published'`, `'series_published.<series_pid>'` matching the event's `series_id`, or `'tag_published.<tag>'` matching any of the event's `topic_tags`), deduplicated per user via `dedupe_key = 'event_published:' || event_id || ':' || user_id`. Update [`recheck_and_render`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/email_notifications.rs#L544-L625) to resolve the active matched subscription key via `LEFT JOIN event_series` + `LEFT JOIN LATERAL` in priority order (`'event_published'` > `'series_published.<pid>'` > `'tag_published.<tag>'`) so `List-Unsubscribe` tokens unsubscribe the exact matched scope.
4. **Public `/series` & `/series/:slug` pages, discovery filters, & `AccountPage.tsx` granular subscriptions:** Add `/series` and `/series/:slug` to [`App.tsx`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/App.tsx#L39-L42), extend [`EventsDiscoveryPage.tsx`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/pages/public/EventsDiscoveryPage.tsx#L296-L347) with `series` and `tag` filter controls, add series/tags fields to [`AdminEventFormPage.tsx`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/pages/admin/AdminEventFormPage.tsx), and upgrade [`AccountPage.tsx`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/pages/me/AccountPage.tsx#L338-L365) notification preferences to a grouped subscription manager.

**Tech Stack:** Existing Rust 1.95.0, Loco 1.3.1, Axum 0.8, SeaORM 2.0, PostgreSQL 17, React 19, TypeScript, Vite, Vitest, and Testing Library. Zero new Rust crates, zero new npm packages, zero new background workers.

**Spec:** Wave 5 Finding 34 (board `#107` Rank #4, addressing flat ungrouped `events`, all-or-nothing global marketing opt-in, `notification_preferences.notification_type VARCHAR(64)` / `ck_notification_preferences_type`, and `recheck_and_render` scope resolution). Assigned API IDs: **`API-142..145`**, plus additive scoped subscription extensions on `API-11..13`/`API-112` and `series`/`topic_tags` on `API-14/15/30..32/91`. Baseline references: [`migration/src/m20261220_000001_events.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/migration/src/m20261220_000001_events.rs), [`migration/src/m20261230_000001_notifications.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/migration/src/m20261230_000001_notifications.rs), [`migration/src/m20261902_000001_extra_slot_and_stalled_alert_notifications.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/migration/src/m20261902_000001_extra_slot_and_stalled_alert_notifications.rs), [`src/services/outbox.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/outbox.rs), [`src/services/email_notifications.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/email_notifications.rs), [`src/services/unsubscribe_tokens.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/unsubscribe_tokens.rs), [`src/models/notification_preferences.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/models/notification_preferences.rs), [`src/controllers/notification_preferences.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/controllers/notification_preferences.rs), [`deploy/postgres/harden.sql`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/postgres/harden.sql), [`src/app.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/app.rs), `AGENTS.md`, and `.claude/skills/loco/{SKILL,doctrine}.md`. All new contracts in this document are **Proposed / Pending review**.

---

## Global constraints

- Follow `AGENTS.md`, `.claude/skills/loco/SKILL.md`, and `.claude/skills/loco/doctrine.md`.
- **"Generate, then edit."** Generate scaffolding via:
  - `cargo loco generate migration add_event_series_and_scoped_subscriptions`
  - `cargo loco generate controller series --api`
  Register the migration at `// inject-above` in [`migration/src/lib.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/migration/src/lib.rs#L66), wire routes in [`src/app.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/app.rs#L80-L106), run `cargo loco db migrate` and `cargo loco db entities`, and never hand-edit `src/models/_entities/` or already-applied migrations.
- **"Use the batteries."** Add zero Rust crates and zero npm packages. Reuse `RequireAdmin`, `CurrentUser`, `OptionalUser`, `ValidJson`, `ValidQuery`, `PageParams`, `begin_locking_tx` (`SET LOCAL lock_timeout = '3s'`), `fetch_page`, `AppSettings`, `Modal`, `Card`, `Badge`, `Alert`, and `Pagination`.
- **"Fat model, slim controller."** Place `SeriesKind` / `SeriesStatus` parsing, `Validatable` / `before_save` invariants, slug/tag normalization, `NotificationType` scoped parsing, and scoped preference queries on models; keep multi-aggregate subscription orchestration, fan-out, and `admin_audit_logs` integration in services; keep HTTP controllers thin.
- **Hard security, concurrency & domain invariants (CRITICAL):**
  1. **Colon-free subscription keys:** Every scoped `notification_type` value uses `.` as the sub-key delimiter (`'series_published.<series_pid>'` or `'tag_published.<slug_tag>'`), **never** `:`. This preserves [`unsubscribe_tokens::{issue, verify}`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/unsubscribe_tokens.rs#L27-L69) unchanged (`"{user_pid}:{notification_type}"` split on `:` and rejecting `notification_type.contains(':')`).
  2. **Instant PG metadata-only DDL for `VARCHAR(96)`:** Widening `notification_preferences.notification_type` from `VARCHAR(64)` to `VARCHAR(96)` in PostgreSQL 17 is a metadata-only catalog update with zero table rewrite.
  3. **`NOT VALID` + `VALIDATE CONSTRAINT` two-phase CHECK additions/expansions:** Adding `ck_events_topic_tags_cardinality` on existing `events` and expanding `ck_notification_preferences_type` without holding an `ACCESS EXCLUSIVE` full-table scan lock both use `ADD CONSTRAINT ... NOT VALID` + `VALIDATE CONSTRAINT` (preceded by `DROP CONSTRAINT` for `ck_notification_preferences_type`).
  4. **Keep `email_notifications.notification_type` unchanged (`'event_published'`):** Do **not** alter `email_notifications` or `m20261902`'s 13-type `ck_email_notifications_type` / `EmailNotificationType` `Copy` enum. Outbox fan-out continues inserting `notification_type = 'event_published'` with `dedupe_key = 'event_published:' || event_id || ':' || user_id`, and `recheck_and_render` dynamically resolves the active matched scope key from `notification_preferences` when minting the `List-Unsubscribe` token.
  5. **Per-user scoped subscription cap (≤ 25 active scoped preferences):** Enforced inside the `PUT /api/v1/me/notification-preferences` transaction (`409 subscription_limit_reached` with `errors.limit = 25`), preventing unbounded row growth while leaving `'event_published'` exempt from the scoped count.
  6. **Fan-out dedupe prevents duplicate emails on overlapping matches:** When a user holds `'event_published'`, `'series_published.<pid>'`, and/or `'tag_published.<tag>'` for the same event, `SELECT DISTINCT p.user_id, u.email ... ORDER BY p.user_id ASC LIMIT $3::bigint` plus `ON CONFLICT (dedupe_key) DO NOTHING` on `dedupe_key = 'event_published:' || $4::bigint::text || ':' || b.user_id::text` guarantees at most one `email_notifications` row per `(event_id, user_id)` and preserves monotonic keyset cursor progression.
  7. **`REVOKE DELETE` & `API-33` draft-delete safety:** `event_series` rows are soft-archived via `status = 'archived'`, never physically deleted (`REVOKE DELETE ON event_series FROM app_runtime;` in [`deploy/postgres/harden.sql`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/postgres/harden.sql)). `events.series_id ON DELETE RESTRICT` never blocks `API-33` draft deletion because `DELETE FROM events` removes only the child `events` row. `App::truncate` truncates `events::Entity` before `event_series::Entity`, and `event_series::Entity` before `users::Entity`.
  8. **Do NOT add `#[serde(deny_unknown_fields)]` to `CreateEventParams` or `UpdateEventParams`:** Preserves the documented contract at [`src/controllers/admin_events.rs:126-127`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/controllers/admin_events.rs#L126-L127).
  9. **Strict CSP compliance (`style-src 'self'`):** Zero inline `style={{ ... }}` attributes in any new or modified `.tsx` code per [`config/production.yaml:53`](file:///C:/cmd-folder/fcaj-sharing/web-source/config/production.yaml#L53).
  10. **Topic tag normalization & validation:** Tags are trimmed, lowercased ASCII slug-safe tokens (`^[a-z0-9]+(-[a-z0-9]+)*$`, `1..=40` chars), deduplicated, and capped at `<= 8` tags per event (`ck_events_topic_tags_cardinality` + Rust validation).
- Future verification commands before completion: `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `npm.cmd --prefix frontend run lint`, `npm.cmd --prefix frontend test`, and `npm.cmd --prefix frontend run build`.

---

## 1. Verified baseline and scope

Inspected on 2026-11-18. Recheck before implementation.

| Existing file | Verified current behavior |
|---|---|
| [`migration/src/m20261220_000001_events.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/migration/src/m20261220_000001_events.rs#L15-L58) | `events` table has no `series_id` or `topic_tags` columns. |
| [`migration/src/m20261230_000001_notifications.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/migration/src/m20261230_000001_notifications.rs#L19-L28) | `notification_preferences.notification_type` is `VARCHAR(64)` with `ck_notification_preferences_type CHECK (notification_type IN ('event_published'))` and recipient index `ix_notification_preferences_recipients (notification_type, user_id) WHERE email_enabled = true`. |
| [`migration/src/m20261902_000001_extra_slot_and_stalled_alert_notifications.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/migration/src/m20261902_000001_extra_slot_and_stalled_alert_notifications.rs#L56-L75) | `email_notifications.ck_email_notifications_type` allows all 13 existing notification types; leaving `email_notifications.notification_type = 'event_published'` keeps `m20261902` and `EmailNotificationType` untouched. |
| [`src/models/notification_preferences.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/models/notification_preferences.rs#L15-L44) | `NotificationType` derives `Copy`, defines `ALL: [Self; 1]`, and `FromStr` matches only `"event_published"`. |
| [`src/controllers/notification_preferences.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/controllers/notification_preferences.rs#L36-L74) | `API-11` (`GET /api/v1/me/notification-preferences`), `API-12` (`PUT /api/v1/me/notification-preferences` taking `{ preferences: [{ type, email_enabled }] }`), and `API-13` (`POST /api/v1/notification-preferences/unsubscribe`). |
| [`src/services/unsubscribe_tokens.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/unsubscribe_tokens.rs#L27-L70) | `issue` encodes `"{user_pid}:{notification_type}"`; `verify` splits on `':'` (`split_once(':')`) and rejects `notification_type.contains(':')`. |
| [`src/services/outbox.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/outbox.rs#L241-L265) | `fan_out_batch_in_tx` joins `WHERE p.notification_type = 'event_published'` and inserts with `dedupe_key = 'event_published:' || $4::bigint::text || ':' || b.user_id::text` (`ON CONFLICT (dedupe_key) DO NOTHING`). |
| [`src/services/email_notifications.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/email_notifications.rs#L544-L639) | `recheck_and_render` joins `LEFT JOIN notification_preferences p ON p.user_id = n.user_id AND p.notification_type = n.notification_type` (`'event_published'`), skips via `SKIP_OPTED_OUT` if `!pref_enabled`, and passes `t.as_str()` into `EventPublishedMail.notification_type`. |
| [`src/views/events.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/views/events.rs#L93-L251) & [`tests/requests/events_read.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/tests/requests/events_read.rs#L98-L123) | `EventView` and `EventSummaryView` omit series/tags; `tests/requests/events_read.rs` asserts exact keys via `VIEW_KEYS` (`24` keys). |
| [`frontend/src/pages/me/AccountPage.tsx`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/pages/me/AccountPage.tsx#L338-L365) | Notification card maps `prefs` and hardcodes label only for `pref.type === 'event_published'`. |
| [`frontend/src/pages/public/EventsDiscoveryPage.tsx`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/pages/public/EventsDiscoveryPage.tsx#L296-L347) | Filter bar offers search `q`, `status`, `location_type`, and calendar `period`; no series or tag filters. |
| [`frontend/src/App.tsx`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/App.tsx#L39-L42) | Public routes list only `/`, `/events`, `/events/:eventId` (plus auth/unsubscribe routes). |
| [`src/app.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/app.rs#L80-L106), [`src/app.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/app.rs#L160-L198) & [`deploy/postgres/harden.sql`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/postgres/harden.sql#L1-L51) | `App::routes` wires controllers, `App::truncate` deletes child-before-parent (`events::Entity` before `users::Entity`), and `harden.sql` revokes `DELETE` on non-deletable tables. |
| [`config/production.yaml`](file:///C:/cmd-folder/fcaj-sharing/web-source/config/production.yaml#L53-L56) | Enforces `style-src 'self'` CSP and `X-Frame-Options: "DENY"`. |

### Proposed product defaults (for user review)

1. **API numbering (`API-142..145`):** Following `API-01..130` (live workspace + Waves 2–4) and `API-131..141` (Wave 5 Findings 31–33), this plan allocates **`API-142..145`** with zero overlap.
2. **Series `kind` taxonomy (`chapter`, `series`, `workshop_track`):** Covers regional chapters (*FCAJ Đà Nẵng*), recurring meetup series (*Cloud Native Monthly*), and multi-part workshop tracks (*Hands-on Rust Lab*).
3. **Active `List-Unsubscribe` resolution priority (`'event_published' > 'series_published.<pid>' > 'tag_published.<tag>'`):** If a user is subscribed to global `'event_published'`, `List-Unsubscribe` targets `'event_published'` so one-click unsubscribe genuinely stops future announcements (instead of disabling a single series while global announcements keep arriving). If global `'event_published'` is disabled/absent, `recheck_and_render` resolves `'series_published.<pid>'` first, then `'tag_published.<tag>'` (deterministic alphabetical tie-break on multiple matched tags).
4. **Per-user scoped subscription cap (`max_scoped_per_user = 25`):** Caps active (`email_enabled = true`) `series_published.*` + `tag_published.*` preferences at 25 per user (`409 subscription_limit_reached`), preventing preference row abuse while generously supporting active community members.
5. **Slug and tag character discipline (`^[a-z0-9]+(-[a-z0-9]+)*$`):** Series slugs (`2..=80` chars) and topic tags (`1..=40` chars, normalized lowercase, max 8 per event) are URL-safe, colon-free, and index-friendly.

---

## 2. Database, lock-ordering, and subscription contracts

### 2.1. Schema migration (`add_event_series_and_scoped_subscriptions`)

Forward-only raw SQL migration (no manual `BEGIN`/`COMMIT`; `NOSUPERUSER` `app_owner` compatible):

```sql
SET LOCAL lock_timeout = '5s';

-- 1. Regional chapters, recurring series, and workshop tracks
CREATE TABLE event_series (
  id           BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
  pid          UUID NOT NULL,
  slug         VARCHAR(80) NOT NULL,
  title        VARCHAR(200) NOT NULL,
  kind         VARCHAR(24) NOT NULL,
  region_label VARCHAR(100),
  description  TEXT NOT NULL DEFAULT '',
  status       VARCHAR(16) NOT NULL DEFAULT 'active',
  created_by   BIGINT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
  CONSTRAINT uq_event_series_pid UNIQUE (pid),
  CONSTRAINT uq_event_series_slug UNIQUE (slug),
  CONSTRAINT ck_event_series_kind CHECK (
    kind IN ('chapter', 'series', 'workshop_track')
  ),
  CONSTRAINT ck_event_series_status CHECK (
    status IN ('active', 'archived')
  ),
  CONSTRAINT ck_event_series_slug_format CHECK (
    slug ~ '^[a-z0-9]+(-[a-z0-9]+)*$' AND char_length(slug) BETWEEN 2 AND 80
  )
);

CREATE INDEX ix_event_series_status ON event_series (status, created_at DESC, id DESC);
CREATE INDEX ix_event_series_kind ON event_series (kind, title) WHERE status = 'active';
CREATE INDEX ix_event_series_created_by ON event_series (created_by);

-- 2. Link events to optional series + topic_tags array with GIN index
ALTER TABLE events
  ADD COLUMN series_id BIGINT NULL REFERENCES event_series(id) ON DELETE RESTRICT,
  ADD COLUMN topic_tags TEXT[] NOT NULL DEFAULT '{}';

ALTER TABLE events
  ADD CONSTRAINT ck_events_topic_tags_cardinality CHECK (cardinality(topic_tags) <= 8) NOT VALID;

ALTER TABLE events
  VALIDATE CONSTRAINT ck_events_topic_tags_cardinality;

CREATE INDEX ix_events_series_id
  ON events (series_id, starts_at)
  WHERE series_id IS NOT NULL;

CREATE INDEX ix_events_topic_tags
  ON events USING GIN (topic_tags);

-- 3. Widen notification_preferences.notification_type VARCHAR(64) -> VARCHAR(96)
-- Instant metadata-only catalog change in PostgreSQL (no table rewrite).
ALTER TABLE notification_preferences
  ALTER COLUMN notification_type TYPE VARCHAR(96);

-- 4. Expand ck_notification_preferences_type for colon-free scoped keys (NOT VALID + VALIDATE)
ALTER TABLE notification_preferences
  DROP CONSTRAINT ck_notification_preferences_type;

ALTER TABLE notification_preferences
  ADD CONSTRAINT ck_notification_preferences_type CHECK (
    notification_type = 'event_published'
    OR notification_type ~ '^series_published\.[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$'
    OR (
      notification_type ~ '^tag_published\.[a-z0-9]+(-[a-z0-9]+)*$'
      AND char_length(notification_type) <= 54
    )
  ) NOT VALID;

ALTER TABLE notification_preferences
  VALIDATE CONSTRAINT ck_notification_preferences_type;

-- Accelerates API-11, scoped cap checks, and recheck_and_render per-user preference resolution
CREATE INDEX ix_notification_preferences_user_enabled
  ON notification_preferences (user_id, notification_type)
  WHERE email_enabled = true;

-- 5. Cross-plan integration: if Wave 2 admin_audit_logs already exists, add series actions
DO $$
BEGIN
  IF to_regclass('public.admin_audit_logs') IS NOT NULL THEN
    ALTER TABLE admin_audit_logs DROP CONSTRAINT IF EXISTS ck_admin_audit_logs_action;
    ALTER TABLE admin_audit_logs ADD CONSTRAINT ck_admin_audit_logs_action CHECK (
      action IN (
        'user.role_changed',
        'user.suspended',
        'user.reactivated',
        'user.verified_by_admin',
        'event.published',
        'event.cancelled',
        'event.draft_deleted',
        'event.staff_assigned',
        'event.staff_revoked',
        'series.created',
        'series.updated',
        'waitlist.promoted',
        'policy.email_ownership_updated'
      )
    ) NOT VALID;
    ALTER TABLE admin_audit_logs VALIDATE CONSTRAINT ck_admin_audit_logs_action;

    ALTER TABLE admin_audit_logs DROP CONSTRAINT IF EXISTS ck_admin_audit_logs_action_target_pair;
    ALTER TABLE admin_audit_logs ADD CONSTRAINT ck_admin_audit_logs_action_target_pair CHECK (
      (action IN ('user.role_changed', 'user.suspended', 'user.reactivated', 'user.verified_by_admin') AND target_type = 'user')
      OR (action IN ('event.published', 'event.cancelled', 'event.draft_deleted', 'event.staff_assigned', 'event.staff_revoked') AND target_type = 'event')
      OR (action IN ('series.created', 'series.updated') AND target_type = 'series')
      OR (action = 'waitlist.promoted' AND target_type = 'registration')
      OR (action = 'policy.email_ownership_updated' AND target_type = 'policy')
    ) NOT VALID;
    ALTER TABLE admin_audit_logs VALIDATE CONSTRAINT ck_admin_audit_logs_action_target_pair;
  END IF;
END
$$;
```

*(If Wave 2 Finding 6 `f_vn_fold` + `pg_trgm` is already present, also add `CREATE INDEX ix_event_series_title_trgm ON event_series USING GIN (public.f_vn_fold(title) gin_trgm_ops);` guarded by `to_regprocedure('public.f_vn_fold(text)') IS NOT NULL`.)*

Dev-only `down` migration:
```sql
SET LOCAL lock_timeout = '5s';

DO $$
BEGIN
  IF to_regclass('public.admin_audit_logs') IS NOT NULL
     AND NOT EXISTS (
       SELECT 1 FROM admin_audit_logs
        WHERE action IN ('series.created', 'series.updated')
     ) THEN
    ALTER TABLE admin_audit_logs DROP CONSTRAINT IF EXISTS ck_admin_audit_logs_action;
    ALTER TABLE admin_audit_logs ADD CONSTRAINT ck_admin_audit_logs_action CHECK (
      action IN (
        'user.role_changed',
        'user.suspended',
        'user.reactivated',
        'user.verified_by_admin',
        'event.published',
        'event.cancelled',
        'event.draft_deleted',
        'event.staff_assigned',
        'event.staff_revoked',
        'waitlist.promoted',
        'policy.email_ownership_updated'
      )
    ) NOT VALID;
    ALTER TABLE admin_audit_logs VALIDATE CONSTRAINT ck_admin_audit_logs_action;

    ALTER TABLE admin_audit_logs DROP CONSTRAINT IF EXISTS ck_admin_audit_logs_action_target_pair;
    ALTER TABLE admin_audit_logs ADD CONSTRAINT ck_admin_audit_logs_action_target_pair CHECK (
      (action IN ('user.role_changed', 'user.suspended', 'user.reactivated', 'user.verified_by_admin') AND target_type = 'user')
      OR (action IN ('event.published', 'event.cancelled', 'event.draft_deleted', 'event.staff_assigned', 'event.staff_revoked') AND target_type = 'event')
      OR (action = 'waitlist.promoted' AND target_type = 'registration')
      OR (action = 'policy.email_ownership_updated' AND target_type = 'policy')
    ) NOT VALID;
    ALTER TABLE admin_audit_logs VALIDATE CONSTRAINT ck_admin_audit_logs_action_target_pair;
  END IF;
END
$$;

DROP INDEX IF EXISTS ix_notification_preferences_user_enabled;
ALTER TABLE notification_preferences DROP CONSTRAINT IF EXISTS ck_notification_preferences_type;
ALTER TABLE notification_preferences ADD CONSTRAINT ck_notification_preferences_type CHECK (
  notification_type IN ('event_published')
) NOT VALID;
ALTER TABLE notification_preferences VALIDATE CONSTRAINT ck_notification_preferences_type;

ALTER TABLE notification_preferences ALTER COLUMN notification_type TYPE VARCHAR(64);

DROP INDEX IF EXISTS ix_events_topic_tags;
DROP INDEX IF EXISTS ix_events_series_id;
ALTER TABLE events DROP CONSTRAINT IF EXISTS ck_events_topic_tags_cardinality;
ALTER TABLE events DROP COLUMN IF EXISTS topic_tags;
ALTER TABLE events DROP COLUMN IF EXISTS series_id;

DROP TABLE IF EXISTS event_series;
```

Required companion updates:
1. **[`deploy/postgres/harden.sql`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/postgres/harden.sql):**
   ```sql
   -- Wave 5 (Finding 34): event series are soft-archived (status = 'archived'), never physically deleted.
   REVOKE DELETE ON event_series FROM app_runtime;
   ```
2. **[`src/app.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/app.rs#L190-L198) (`App::truncate`):**
   Truncate `event_series::Entity` **after** `events::Entity` (since `events.series_id` references `event_series(id) ON DELETE RESTRICT`) and **before** `users::Entity` (since `event_series.created_by` references `users(id) ON DELETE RESTRICT`).

### 2.2. Lock-order & concurrency contracts

- **Series CRUD (`API-144..145`):** Acquires `event_series FOR UPDATE` (on update) → `users FOR SHARE` (`actor.id`), never touching `events` or `event_participations`. Zero deadlock risk.
- **Event create/update/clone (`API-31/32/91`):** Resolves `series_pid` from `event_series` (`FOR SHARE` when attaching to an event, ordered **before** `events FOR UPDATE` or after validating unlocked and catching FK violations cleanly) — specifically: lock `event_series FOR SHARE` -> `events FOR UPDATE` -> `users FOR SHARE` (note `API-144..145` never locks `events`, so `event_series -> events -> users` forms a strict DAG with zero cycles).
- **Preference updates (`API-12` `PUT /api/v1/me/notification-preferences`):** Opens `begin_locking_tx(&ctx.db)`, acquires `users FOR SHARE` (`user_id`), counts currently enabled scoped rows (`notification_type <> 'event_published' AND email_enabled = true`) after applying requested disables/enables, rejects with `409 subscription_limit_reached` if the post-update enabled scoped count exceeds `settings.subscriptions.max_scoped_per_user` (25), and executes `Preference::upsert` for each item in sorted key order.

### 2.3. Scoped `NotificationType` & `unsubscribe_tokens` preservation

Expand `NotificationType` in [`src/models/notification_preferences.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/models/notification_preferences.rs#L14-L44):

```rust
pub const MAX_TOPIC_TAG_LEN: usize = 40;
pub const SERIES_PUBLISHED_PREFIX: &str = "series_published.";
pub const TAG_PUBLISHED_PREFIX: &str = "tag_published.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotificationType {
    EventPublished,
    SeriesPublished(Uuid),
    TagPublished(String),
}
```

- Remove `Copy` from `NotificationType` (keep `Debug, Clone, PartialEq, Eq`); update the few `.into()`/`*kind` sites in [`src/services/notification_preferences.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/notification_preferences.rs) and [`src/views/notifications.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/views/notifications.rs) to pass `&NotificationType` / `Cow<'_, str>` (`as_str(&self) -> Cow<'_, str>`).
- Keep `NotificationType::GLOBAL_CATALOGUE: [Self; 1] = [Self::EventPublished]` so `API-11` always returns `event_published` even when absent from `notification_preferences`, plus all stored scoped rows (`series_published.*` and `tag_published.*`) from `Preference::find_for_user`.
- `FromStr` rejects any string containing `:` (guaranteeing zero collision with [`unsubscribe_tokens::{issue, verify}`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/unsubscribe_tokens.rs#L27-L69)), enforces canonical lowercase hyphenated UUID on `series_published.<uuid>` (`pid.as_hyphenated().to_string()`), and enforces `is_valid_topic_tag(tag)` (`1..=40`, `^[a-z0-9]+(-[a-z0-9]+)*$`) on `tag_published.<tag>`.
- Both `API-13` (`POST /api/v1/notification-preferences/unsubscribe`) and Wave 3 `API-112` (`POST /api/v1/notification-preferences/unsubscribe-one-click`) already delegate to `unsubscribe_tokens::verify` → `NotificationType::from_str` → `Preference::upsert(&ctx.db, user.id, &kind, false)`. They therefore handle scoped series and tag unsubscribes **with zero controller or token-format changes**.

### 2.4. Outbox fan-out CTE (`src/services/outbox.rs:241-265`)

Replace the single-type filter in [`fan_out_batch_in_tx`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/outbox.rs#L241-L265) while keeping `email_notifications.notification_type = 'event_published'` and `dedupe_key = 'event_published:' || $4::bigint::text || ':' || b.user_id::text`:

```sql
WITH event_meta AS (
    SELECT e.id, es.pid AS series_pid, e.topic_tags
      FROM events e
      LEFT JOIN event_series es ON es.id = e.series_id
     WHERE e.id = $4::bigint
),
batch AS (
    SELECT DISTINCT p.user_id, u.email
      FROM notification_preferences p
      JOIN users u ON u.id = p.user_id
      CROSS JOIN event_meta em
     WHERE p.email_enabled
       AND u.status = 'active'
       AND u.email_verified_at IS NOT NULL
       AND (NOT $6::boolean OR u.email_ownership_verified_at IS NOT NULL)
       AND p.user_id >  $1::bigint
       AND p.user_id <= $2::bigint
       AND (
         p.notification_type = 'event_published'
         OR (em.series_pid IS NOT NULL AND p.notification_type = 'series_published.' || em.series_pid::text)
         OR (cardinality(em.topic_tags) > 0 AND p.notification_type = ANY (
           SELECT 'tag_published.' || t FROM unnest(em.topic_tags) AS t
         ))
       )
     ORDER BY p.user_id ASC
     LIMIT $3::bigint
),
ins AS (
    INSERT INTO email_notifications
           (pid, notification_type, user_id, event_id, outbox_event_id,
            recipient_email, dedupe_key, status, available_at, queued_at)
    SELECT gen_random_uuid(), 'event_published', b.user_id, $4::bigint, $5::bigint,
           b.email, 'event_published:' || $4::bigint::text || ':' || b.user_id::text,
           'pending', now(), now()
      FROM batch b
    ON CONFLICT (dedupe_key) DO NOTHING
    RETURNING id
)
SELECT (SELECT count(*)     FROM batch) AS selected_count,
       (SELECT max(user_id) FROM batch) AS batch_last_user_id,
       (SELECT coalesce(array_agg(id), '{}') FROM ins) AS inserted_ids
```

Note that `SELECT DISTINCT p.user_id, u.email ... ORDER BY p.user_id ASC LIMIT $3` emits unique `user_id`s in strictly ascending cursor order, so `fanout_cursor = batch_last_user_id` advances cleanly with zero skipped or duplicated users across batches.

### 2.5. `recheck_and_render` scope resolution (`src/services/email_notifications.rs:544-546, 605-638`)

Replace the fixed `LEFT JOIN notification_preferences p ON p.user_id = n.user_id AND p.notification_type = n.notification_type` at [`email_notifications.rs:544-546`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/email_notifications.rs#L544-L546) with a `LEFT JOIN event_series` + `LEFT JOIN LATERAL` matching the user's currently enabled subscription for that event in deterministic priority order (`'event_published'` > `'series_published.<pid>'` > `'tag_published.<tag>'`):

```sql
  LEFT JOIN event_series es ON es.id = e.series_id
  LEFT JOIN LATERAL (
    SELECT p.notification_type AS matched_notification_type,
           p.email_enabled     AS pref_enabled
      FROM notification_preferences p
     WHERE p.user_id = n.user_id
       AND p.email_enabled = true
       AND (
         p.notification_type = 'event_published'
         OR (es.pid IS NOT NULL AND p.notification_type = 'series_published.' || es.pid::text)
         OR (cardinality(e.topic_tags) > 0 AND p.notification_type = ANY (
           SELECT 'tag_published.' || t FROM unnest(e.topic_tags) AS t
         ))
       )
     ORDER BY CASE
                WHEN p.notification_type = 'event_published' THEN 1
                WHEN p.notification_type LIKE 'series_published.%' THEN 2
                ELSE 3
              END ASC,
              p.notification_type ASC
     LIMIT 1
  ) matched_pref ON n.notification_type = 'event_published'
```

And select `COALESCE(matched_pref.pref_enabled, false) AS pref_enabled, matched_pref.matched_notification_type`.

In the `EmailNotificationType::EventPublished` arm ([`email_notifications.rs:605-639`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/email_notifications.rs#L605-L639)):
1. If `!r.try_get::<bool>("", "pref_enabled")?` or `matched_notification_type` is `None`, return `Ok(Prepared::Skip(SKIP_OPTED_OUT))`.
2. Parse `matched_notification_type.parse::<NotificationType>()`, then pass `t.as_str().as_ref()` into `EventPublishedMail.notification_type` (instead of `n.notification_type`), ensuring `EventNotificationMailer::build_event_published` mints the `unsubscribe_tokens::issue` token—and RFC 8058 `List-Unsubscribe` header—for the exact matched scope (`'event_published'`, `'series_published.<pid>'`, or `'tag_published.<tag>'`).

---

## 3. HTTP API contracts (`API-142..145` + extensions on `API-11..15/30..32/91/112`)

### 3.1. `API-142` — `GET /api/v1/series`

- **Auth:** `OptionalUser` (emits `Vary: Authorization` and `Cache-Control: no-store` so authenticated `?status=archived|all` admin responses and public series listings are never mixed or cached across callers under Nginx `location /api/`).
- **Query (`ValidQuery<PublicSeriesQuery>`):**
  - `status: Option<String>` (`active` default; `archived` or `all` allowed **only** for active `Role::Admin`, `400 invalid_status` / `403 forbidden` otherwise)
  - `kind: Option<String>` (`chapter` | `series` | `workshop_track`)
  - `q: Option<String>` (`2..=100` chars, searches `title` and `region_label`; uses `f_vn_fold` when present, `ILIKE` otherwise)
  - `sort: Option<String>` (`title` default | `-created_at`)
  - `page: PageParams` (`default page_size = 20`, `max = 50`)
- **Response `200 OK` (`ListResponse<PublicSeriesView>`):**
  ```json
  {
    "data": [
      {
        "id": "018f0000-0000-7000-8000-000000000201",
        "slug": "fcaj-da-nang",
        "title": "FCAJ Đà Nẵng",
        "kind": "chapter",
        "region_label": "Đà Nẵng",
        "description": "Cộng đồng FCAJ tại khu vực Đà Nẵng.",
        "status": "active",
        "event_count": 12,
        "upcoming_event_count": 2,
        "created_at": "2026-11-18T02:00:00Z",
        "updated_at": "2026-11-18T02:00:00Z"
      }
    ],
    "meta": { "page": 1, "page_size": 20, "total_pages": 1, "total_items": 1 }
  }
  ```
  `event_count` counts `events` with `status IN ('published', 'completed')`; `upcoming_event_count` counts `events` with `status = 'published' AND starts_at > now()`.

### 3.2. `API-143` — `GET /api/v1/series/{slug}`

- **Auth:** `OptionalUser` (emits `Vary: Authorization` and `Cache-Control: no-store` so `viewer.subscribed` state and Admin `archived` visibility never leak across callers).
- **Path:** `slug` (normalized lowercase slug; `404 not_found` if not found or `status == 'archived'` for non-Admin).
- **Response `200 OK` (`PublicSeriesDetailView`):**
  ```json
  {
    "id": "018f0000-0000-7000-8000-000000000201",
    "slug": "fcaj-da-nang",
    "title": "FCAJ Đà Nẵng",
    "kind": "chapter",
    "region_label": "Đà Nẵng",
    "description": "Cộng đồng FCAJ tại khu vực Đà Nẵng.",
    "status": "active",
    "event_count": 12,
    "upcoming_event_count": 2,
    "created_at": "2026-11-18T02:00:00Z",
    "updated_at": "2026-11-18T02:00:00Z",
    "viewer": {
      "subscribed": true,
      "subscription_key": "series_published.018f0000-0000-7000-8000-000000000201"
    }
  }
  ```
  `viewer` is `null` when unauthenticated.

### 3.3. `API-144` — `POST /api/v1/admin/series`

- **Auth:** `RequireAdmin` (`Cache-Control: no-store`).
- **Request body (`ValidJson<CreateSeriesParams>`, `#[serde(deny_unknown_fields)]`):**
  ```json
  {
    "slug": "fcaj-da-nang",
    "title": "FCAJ Đà Nẵng",
    "kind": "chapter",
    "region_label": "Đà Nẵng",
    "description": "Cộng đồng FCAJ tại khu vực Đà Nẵng."
  }
  ```
  Validation: `slug` normalized lowercase `^[a-z0-9]+(-[a-z0-9]+)*$` (`2..=80`), `title` (`3..=200`), `kind` (`chapter` | `series` | `workshop_track`), `region_label` optional (`1..=100`), `description` optional (`0..=5000`, defaults `""`).
- **Responses:** `201 Created` (`PublicSeriesView` + `Location: /api/v1/series/{slug}`), `409 slug_conflict`, `400 validation_failed`.
- **Wave 2 `admin_audit_logs` hook (`to_regclass`-safe):** Records `action = "series.created"`, `target_type = "series"`, `target_pid = series.pid`.

### 3.4. `API-145` — `PATCH /api/v1/admin/series/{series_id}`

- **Auth:** `RequireAdmin` (`Cache-Control: no-store`).
- **Path:** `series_id` (`event_series.pid` UUID; `404 not_found` if invalid UUID or missing).
- **Request body (`ValidJson<UpdateSeriesParams>`, `#[serde(deny_unknown_fields)]`):**
  ```json
  {
    "title": "FCAJ Đà Nẵng",
    "region_label": "Đà Nẵng, Việt Nam",
    "description": "...",
    "status": "archived"
  }
  ```
  All fields optional (`double_option` on `region_label` for explicit `null` clearing). `slug` and `kind` are immutable after creation (unknown/immutable fields rejected). `status` transitions between `'active'` and `'archived'`.
- **Responses:** `200 OK` (`PublicSeriesView`), `404 not_found`, `400 validation_failed`.
- **Wave 2 `admin_audit_logs` hook:** Records `action = "series.updated"`, `target_type = "series"`, `target_pid = series.pid`.

### 3.5. Additive extensions on existing APIs

| Endpoint | Additive change |
|---|---|
| **`API-11` `GET /api/v1/me/notification-preferences`** | Keeps existing `data: [PreferenceView]` array (always includes `'event_published'` plus user's scoped `'series_published.*'` / `'tag_published.*'` rows) and adds optional metadata fields on `PreferenceView`: `scope_kind` (`"global" \| "series" \| "tag"`), `label: Option<String>` (e.g., series title or tag), `series_slug: Option<String>`, plus top-level `scoped_count` and `scoped_limit: 25` on `PreferencesResponse`. |
| **`API-12` `PUT /api/v1/me/notification-preferences`** | Accepts scoped keys in `preferences: [{ type, email_enabled }]`. Validates `series_published.<pid>` references an existing `active` series (`404 not_found` / `409 series_archived` when enabling; disabling any existing row always allowed) and `tag_published.<tag>` matches tag syntax. Enforces `<= 25` enabled scoped rows (`409 subscription_limit_reached`). |
| **`API-13` `POST /api/v1/notification-preferences/unsubscribe` & `API-112` `POST /api/v1/notification-preferences/unsubscribe-one-click`** | Zero endpoint changes required: both decode `{user_pid}:{type}` via `unsubscribe_tokens::verify` and parse via `NotificationType::from_str`, disabling the exact matched global, series, or tag preference idempotently. |
| **`API-14` `GET /api/v1/events` & `API-30` `GET /api/v1/admin/events`** | Accept optional `?series=<slug>` and `?tag=<tag>`. In `ListScope::Public`, an unknown/archived `series` slug returns an empty page (`data: []`) while malformed slug/tag returns `400 validation_failed`. `EventSummaryView` (and `AdminEventSummaryView`) add `series: Option<PublicSeriesRefView>` (`{ id, slug, title, kind }`) and `topic_tags: Vec<String>`. |
| **`API-15` `GET /api/v1/events/{event_id}`** | `EventView` adds `series: Option<PublicSeriesRefView>` and `topic_tags: Vec<String>` (updating `VIEW_KEYS` in [`tests/requests/events_read.rs:98-123`](file:///C:/cmd-folder/fcaj-sharing/web-source/tests/requests/events_read.rs#L98-L123)). |
| **`API-31` `POST /api/v1/admin/events` & `API-32` `PATCH /api/v1/admin/events/{event_id}`** | Accept optional `series_id: Option<Uuid>` (`Option<Option<Uuid>>` via `double_option` on `UpdateEventParams` so `null` detaches) and `topic_tags: Option<Vec<String>>` (normalized, deduplicated, ≤ 8). Reject attaching an `archived` series (`409 series_archived`) or missing series (`404 series_not_found`). Preserve absence of `#[serde(deny_unknown_fields)]`. |
| **`API-91` `POST /api/v1/admin/events/{event_id}/clone`** | Clones `series_id` (if still `active`, else `None` or copied per admin clone) and `topic_tags` onto the cloned draft event. |

### 3.6. New `AppError` variants (`src/errors.rs`)

- `SubscriptionLimitReached { limit: usize }` → `409 subscription_limit_reached` (`errors: { "limit": limit }`, *"Bạn đã đạt giới hạn tối đa số lượng đăng ký thông báo theo chuỗi hoặc chủ đề."*)
- `SlugConflict` → `409 slug_conflict` (*"Slug chuỗi sự kiện đã tồn tại."*)
- `SeriesArchived` → `409 series_archived` (*"Chuỗi sự kiện này đã được lưu trữ và không thể gán hoặc đăng ký mới."*)

---

## 4. Frontend UX contract

1. **Public Routes ([`frontend/src/App.tsx:39-42`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/App.tsx#L39-L42)) & Navigation (`AppShell.tsx`):**
   - Add `<Route path="/series" element={<SeriesListPage />} />` and `<Route path="/series/:slug" element={<SeriesDetailPage />} />`.
   - Add `"Chuỗi & Chi hội"` (`Layers` icon) link in the public header navigation in `AppShell.tsx`.
2. **Series Pages (`SeriesListPage.tsx`, `SeriesDetailPage.tsx`):**
   - `SeriesListPage.tsx`: Filterable by `kind` (`Tất cả` / `Chi hội khu vực` / `Chuỗi sự kiện` / `Workshop`) and search `q`, displaying series cards with `region_label`, `event_count`, `upcoming_event_count`, and links to `/series/:slug`.
   - `SeriesDetailPage.tsx`: Shows series metadata, authenticated `"Theo dõi thông báo chuỗi này"` toggle button (calling `API-12` with `series_published.<series.id>`), and paginated events belonging to the series via `API-14` (`?series=<slug>`).
3. **Discovery Page Filters ([`EventsDiscoveryPage.tsx:296-347`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/pages/public/EventsDiscoveryPage.tsx#L296-L347)):**
   - Add a `series` `<select>` (populated from `API-142` active series) and a `tag` filter control synced to `?series=<slug>&tag=<tag>` URL params (`readCalendarUrl`/`writeCalendarUrl` in `frontend/src/lib/eventCalendar.ts`).
   - Display clickable `series` badge (`/series/:slug`) and `topic_tags` chips on `EventCard.tsx` and `EventDetailPage.tsx` (clicking a tag chip navigates to `/events?tag=<tag>`).
4. **Account Page Granular Subscriptions ([`AccountPage.tsx:338-365`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/pages/me/AccountPage.tsx#L338-L365)):**
   - Group `#notifications` into:
     - **Thông báo chung:** Toggle for `'event_published'` (*"Nhận email cho mọi sự kiện mới được công bố"*).
     - **Chuỗi & Chi hội đã đăng ký:** Active `'series_published.*'` entries with series title, link to `/series/:slug`, and toggle/remove button, plus `"Thêm chuỗi sự kiện"` dropdown selector (from `API-142`).
     - **Chủ đề quan tâm:** Active `'tag_published.*'` chips with toggle/remove button, plus `"Theo dõi chủ đề"` input (validated lowercase slug `^[a-z0-9]+(-[a-z0-9]+)*$`).
     - Quota counter (`{scoped_count}/{scoped_limit} đăng ký chuỗi & chủ đề`), 100% CSS classes in `global.css`, zero inline `style={{}}`.
5. **Admin Series & Event Forms (`AdminSeriesPage.tsx`, [`AdminEventFormPage.tsx`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/pages/admin/AdminEventFormPage.tsx)):**
   - Add `/admin/series` (`AdminSeriesPage.tsx` behind `<RequireAdmin>`) for creating/editing/archiving series (`API-142/144/145`).
   - Add optional `series_id` `<SelectField>` and `topic_tags` tag-input (up to 8 normalized tags) to `AdminEventFormPage.tsx`.

---

## 5. File and interface map

| File | Planned change |
|---|---|
| `migration/src/m20261118_*_add_event_series_and_scoped_subscriptions.rs` & [`migration/src/lib.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/migration/src/lib.rs) | Create `event_series`, add `events.{series_id, topic_tags}` + GIN index, widen `notification_preferences.notification_type` to `VARCHAR(96)`, expand `ck_notification_preferences_type` via `NOT VALID` + `VALIDATE CONSTRAINT`, add `ix_notification_preferences_user_enabled`, and `to_regclass`-guarded `admin_audit_logs` constraint update; register in `Migrator`. |
| [`deploy/postgres/harden.sql`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/postgres/harden.sql) & `tests/queue/db_roles.rs` | Add `REVOKE DELETE ON event_series FROM app_runtime;`; assert `DELETE` denial and `SELECT`/`INSERT`/`UPDATE` allowance. |
| `src/models/_entities/{event_series,events,notification_preferences,prelude,mod}.rs` & [`src/app.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/app.rs) | Regenerate SeaORM entities; add `event_series::Entity` after `events::Entity` and before `users::Entity` in `App::truncate`; mount `controllers::series::routes()`. |
| `src/models/event_series.rs` (new, exported in `src/models/mod.rs`) | Define `SeriesKind`, `SeriesStatus`, `before_save`, `validate_slug`, `normalize_topic_tags`, `find_by_slug`, `find_by_pid[_for_share|_for_update]`, and public/admin listing queries with event counts. |
| [`src/models/notification_preferences.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/models/notification_preferences.rs) | Expand `NotificationType` (`EventPublished`, `SeriesPublished(Uuid)`, `TagPublished(String)`), colon-free validation, `count_enabled_scoped_for_user`, and `upsert` taking `&NotificationType`. |
| `src/services/event_series.rs` (new, exported in `src/services/mod.rs`) | Implement `list_series` (`API-142`), `get_series_by_slug` (`API-143`), `create_series` (`API-144` + `admin_audit_logs` hook), and `update_series` (`API-145`). |
| `src/views/event_series.rs` (new, exported in `src/views/mod.rs`) & [`src/views/events.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/views/events.rs) | Define `PublicSeriesView`, `PublicSeriesDetailView`, `PublicSeriesRefView`, and add `series` + `topic_tags` to `EventView` & `EventSummaryView`. |
| `src/controllers/series.rs` (new, exported in `src/controllers/mod.rs`) | Mount `GET /api/v1/series`, `GET /api/v1/series/{slug}`, `POST /api/v1/admin/series`, `PATCH /api/v1/admin/series/{series_id}`. |
| [`src/services/notification_preferences.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/notification_preferences.rs) & [`src/views/notifications.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/views/notifications.rs) | Support global + scoped rows on `API-11`, series/tag validation + 25-item cap inside `begin_locking_tx` on `API-12`, and `scope_kind`/`label`/`series_slug` metadata on `PreferenceView`. |
| [`src/services/outbox.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/outbox.rs) & [`src/services/email_notifications.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/email_notifications.rs) | Expand `fan_out_batch_in_tx` recipient CTE to match global + series + tag preferences deduplicated per user; update `recheck_and_render` to resolve active matched scope (`'event_published' > 'series_published.<pid>' > 'tag_published.<tag>'`) and mint scope-specific `List-Unsubscribe` tokens. |
| [`src/models/events.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/models/events.rs), [`src/services/events.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/events.rs), [`src/controllers/events.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/controllers/events.rs), & [`src/controllers/admin_events.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/controllers/admin_events.rs) | Add `?series=` and `?tag=` filtering on `API-14`/`API-30`, batch-load `PublicSeriesRefView` on lists/details (`0` N+1), persist `series_id` + `topic_tags` on `API-31/32`, and preserve them in `API-91`. |
| [`src/settings.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/settings.rs), `config/{development,test,production}.yaml`, & [`src/errors.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/errors.rs) | Add `SubscriptionSettings { max_scoped_per_user: 25 }` (`1..=100` validated) and `SubscriptionLimitReached`, `SlugConflict`, `SeriesArchived`. |
| `tests/migration/tc_mig_event_series.rs`, `tests/requests/event_series.rs`, & [`tests/requests/events_read.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/tests/requests/events_read.rs) | Migration CHECK/GIN/VARCHAR(96) tests, `db_roles` hardening test, `API-142..145` CRUD/archival tests, scoped outbox fan-out + `recheck_and_render` + RFC 8058 unsubscribe round-trip tests, and `VIEW_KEYS` update in `events_read.rs`. |
| `frontend/src/{types/api.ts,lib/errors.ts,lib/eventCalendar.ts,App.tsx,components/layout/AppShell.tsx}` & new/updated pages | Add `/series`, `/series/:slug`, `/admin/series`, discovery `series`/`tag` filters, `AdminEventFormPage` series/tag inputs, grouped `AccountPage` subscription manager, CSS classes, and Vitest specs with zero inline `style={{}}`. |

---

## 6. Implementation tasks

### Task 1: Schema migration, `harden.sql`, `App::truncate`, `event_series` model, and `NotificationType` expansion

**Files:**
- Create: `migration/src/m20261118_*_add_event_series_and_scoped_subscriptions.rs`, `src/models/event_series.rs`, `tests/migration/tc_mig_event_series.rs`
- Modify: [`migration/src/lib.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/migration/src/lib.rs), [`deploy/postgres/harden.sql`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/postgres/harden.sql), `tests/queue/db_roles.rs`, `tests/migration/mod.rs`, `src/models/_entities/*`, `src/models/mod.rs`, [`src/app.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/app.rs), [`src/settings.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/settings.rs), `config/{development,test,production}.yaml`, [`src/models/notification_preferences.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/models/notification_preferences.rs), [`src/errors.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/errors.rs)

- [ ] **Step 1: Write failing unit, migration, and DB-role tests** covering:
  - `NotificationType` unit tests: round-trips `'event_published'`, `'series_published.<uuid>'`, `'tag_published.rust-lang'`; rejects colon-containing types (`'series_published:abc'`, `'tag_published.a:b'`), invalid UUIDs, uppercase/invalid tags, and `> 40`-char tags; `unsubscribe_tokens::{issue, verify}` round-trips both scoped variants unchanged.
  - `tc_mig_event_series`: verifies `uq_event_series_slug`, `ck_event_series_kind`, `ck_event_series_status`, `ck_event_series_slug_format`, `events.series_id ON DELETE RESTRICT`, `ck_events_topic_tags_cardinality` (accepts 8 tags, rejects 9), `notification_preferences.notification_type` `VARCHAR(96)` length and expanded `ck_notification_preferences_type` (rejecting colons and oversized keys), while verifying existing 13-type `ck_email_notifications_type` remains intact.
  - `db_roles`: verifies `app_runtime` is denied `DELETE FROM public.event_series` while permitted `SELECT`, `INSERT`, and `UPDATE`.
- [ ] **Step 2: Generate migration & entities, update `harden.sql`, `App::truncate`, `SubscriptionSettings`, `AppError`, `event_series` model, and `NotificationType`.**
- [ ] **Step 3: Run `cargo test --lib models::notification_preferences`, `cargo test --lib services::unsubscribe_tokens`, `cargo test --test mod migration::tc_mig_event_series`, and `cargo test --test mod queue::db_roles`** and verify green.

### Task 2: Series CRUD (`API-142..145`) and `events` series/tags integration (`API-14/15/30..32/91`)

**Files:**
- Create: `src/services/event_series.rs`, `src/views/event_series.rs`, `src/controllers/series.rs`, `tests/requests/event_series.rs`
- Modify: `src/services/{mod,events}.rs`, `src/views/{mod,events}.rs`, `src/models/events.rs`, `src/controllers/{mod,events,admin_events}.rs`, [`src/app.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/app.rs), `tests/requests/{mod,events_read,events_write}.rs`

- [ ] **Step 1: Write failing request integration tests** covering:
  - `API-144` (`POST /api/v1/admin/series`) creates chapter/series/workshop_track (`201`), rejects duplicate slug (`409 slug_conflict`), rejects invalid slug/kind (`400`), rejects non-Admin (`403`), and records `admin_audit_logs` when present.
  - `API-145` (`PATCH /api/v1/admin/series/{id}`) updates title/region/description, toggles `active <-> archived`, rejects unknown fields (`slug`/`kind`), returns `404` for non-existent series.
  - `API-142` (`GET /api/v1/series`) & `API-143` (`GET /api/v1/series/{slug}`) filter by `kind`/`q`, hide `archived` series from public/plain users (`404` on `API-143`), compute accurate `event_count`/`upcoming_event_count`, and return `viewer.subscribed` accurately when authenticated.
  - `API-31/32` attach/detach `series_id` and validate/deduplicate `topic_tags`, rejecting `archived` series (`409 series_archived`) and preserving `VIEW_KEYS` in [`tests/requests/events_read.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/tests/requests/events_read.rs) (`series`, `topic_tags`).
  - `API-14/30` stack `?series=<slug>&tag=<tag>` with `q`, `location_type`, and `status`; `API-91` clones `series_id` and `topic_tags`.
- [ ] **Step 2: Implement `services::event_series`, `views::event_series`, `controllers::series`, and `events` extensions.**
- [ ] **Step 3: Run `cargo test --test mod requests::event_series`, `cargo test --test mod requests::events_read`, and `cargo test --test mod requests::events_write`** and verify green.

### Task 3: Scoped preferences (`API-11..13`, `API-112`), outbox fan-out, and `recheck_and_render` scope resolution

**Files:**
- Modify: [`src/controllers/notification_preferences.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/controllers/notification_preferences.rs), [`src/services/notification_preferences.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/notification_preferences.rs), [`src/views/notifications.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/views/notifications.rs), [`src/services/outbox.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/outbox.rs), [`src/services/email_notifications.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/email_notifications.rs), `tests/requests/event_series.rs` (plus existing notification/outbox tests)

- [ ] **Step 1: Write failing integration & worker tests** verifying:
  - `API-12` upserts `'series_published.<pid>'` and `'tag_published.<tag>'`, validates active series existence (`404` / `409 series_archived`), enforces `max_scoped_per_user = 25` (`409 subscription_limit_reached`), and `API-11` returns enriched `scope_kind`, `label`, `series_slug`, `scoped_count`, `scoped_limit`.
  - `outbox::fan_out_batch_in_tx`: publishing an event with `series_id` and `topic_tags` creates exactly **1** `email_notifications` (`notification_type = 'event_published'`) row for a user matched by multiple scopes (`'event_published'` + `'series_published.<pid>'` + `'tag_published.<tag>'`), delivers to series-only and tag-only subscribers even when `'event_published'` is disabled/absent, and excludes unrelated-series/unrelated-tag subscribers.
  - `email_notifications::recheck_and_render`:
    - Resolves active matched scope in priority `'event_published'` > `'series_published.<pid>'` > `'tag_published.<tag>'`.
    - Mints `List-Unsubscribe` / body unsubscribe token carrying the resolved scoped key (e.g., `'series_published.<pid>'`), and calling `API-13` (or `API-112`) with that token disables **only** that scoped preference—leaving other series/tag preferences enabled.
    - Returns `Prepared::Skip(SKIP_OPTED_OUT)` when the user unsubscribes before delivery and holds no other matching preference for that event.
- [ ] **Step 2: Implement `services::notification_preferences` cap/validation, `outbox.rs` scoped CTE, and `recheck_and_render` `LEFT JOIN LATERAL` resolution.**
- [ ] **Step 3: Run `cargo test --test mod requests::event_series` and notification/outbox worker integration tests** and verify green.

### Task 4: Frontend series pages, discovery filters, admin forms, and `AccountPage` subscription manager

**Files:**
- Create: `frontend/src/pages/public/{SeriesListPage,SeriesDetailPage}.tsx`, `frontend/src/pages/admin/AdminSeriesPage.tsx` (+ `.test.tsx` suites)
- Modify: `frontend/src/{types/api.ts,lib/errors.ts,lib/eventCalendar.ts,App.tsx,components/layout/AppShell.tsx,components/events/EventCard.tsx}`, [`frontend/src/pages/public/EventsDiscoveryPage.tsx`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/pages/public/EventsDiscoveryPage.tsx), `frontend/src/pages/public/EventDetailPage.tsx`, [`frontend/src/pages/me/AccountPage.tsx`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/pages/me/AccountPage.tsx), [`frontend/src/pages/admin/AdminEventFormPage.tsx`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/pages/admin/AdminEventFormPage.tsx), `frontend/src/styles/global.css` (+ corresponding `.test.tsx` suites)

- [ ] **Step 1: Consult `modern-web-guidance` skill first, then write failing Vitest tests** covering:
  - `SeriesListPage` & `SeriesDetailPage`: render active series, kind/search filtering, series event list, and authenticated `"Theo dõi thông báo chuỗi này"` toggle (`API-12`).
  - `EventsDiscoveryPage`: renders series `<select>` and tag filter synced to `?series=&tag=` URL params across cards and calendar views.
  - `AccountPage`: renders grouped global, series, and tag subscriptions with remaining `scoped_count / 25` indicator, adds/toggles series & tag subscriptions via `API-12`, and surfaces Vietnamese error copy on `409 subscription_limit_reached`.
  - `AdminSeriesPage` & `AdminEventFormPage`: creates/archives series (`API-144..145`), selects `series_id`, and edits validated `topic_tags` chips (`<= 8`), with **zero** inline `style={{}}` attributes in all new/modified JSX.
- [ ] **Step 2: Implement TS contracts, error messages, public series pages, discovery filters, `AccountPage` subscription manager, admin series/event UI, and CSS classes.**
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

1. **Colon-free scoped keys (`'series_published.<pid>'`, `'tag_published.<tag>'`) with `notification_preferences.notification_type` widened to `VARCHAR(96)`:** Keeps [`unsubscribe_tokens::{issue, verify}`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/unsubscribe_tokens.rs#L27-L69), `API-13`, Wave 3 `API-112` RFC 8058 One-Click unsubscribe, and `m20261902`'s 13-type `ck_email_notifications_type` working without schema churn on `email_notifications`. Confirm?
2. **`List-Unsubscribe` priority (`'event_published' > 'series_published.<pid>' > 'tag_published.<tag>'`):** When a member holds both the global opt-in and a series/tag opt-in, `List-Unsubscribe` targets `'event_published'` so one-click unsubscribe reliably stops future mail, while members subscribed only to a series or tag unsubscribe solely from that scope. Keep this order?
3. **Per-user scoped subscription cap (`25` active scoped rows) & max `8` topic tags per event:** Generous for chapter + topic following while bounding outbox join fan-out and preference growth. Adjust either cap?
