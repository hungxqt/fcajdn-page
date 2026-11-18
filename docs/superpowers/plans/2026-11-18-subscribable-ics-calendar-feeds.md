# Live Subscribable RFC 5545 `.ics` Calendar Feeds: `webcal://` Community & Personal Sync Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.
>
> **Execution boundary:** This document is a plan only. Do not implement code, run migrations, install dependencies, commit, or deploy until the user reviews this plan and explicitly authorizes execution. Resolve available equivalents of the template's skill names (and execute `modern-web-guidance` first before writing frontend HTML/CSS/TSX) when implementation is requested. Do not modify `docs/SYSTEM_DESIGN.md`, `docs/superpowers/2026-11-17-feature-recommendations.md`, `install.ps1`, or any other plan during planning.

**Goal:** Enable calendar clients (Google Calendar, Apple Calendar, Outlook) to auto-sync community events and personal schedules via subscribable `webcal://` / `https://` RFC 5545 `.ics` feeds, so venue/time updates (`API-32` `events.schedule_revision`), cancellations (`API-35`), speaker session slot assignments (`API-73`), and newly published events automatically propagate without re-downloading—complementing the static single-event `.ics` download (`API-76`).

**Architecture:**
1. **Pure-Rust multi-`VEVENT` feed extension of [`icalendar.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/icalendar.rs) (zero new crates):** Extract a shared `push_event_vevent_lines` helper reused by both existing `build_event_ics` (`API-76`) and new `build_calendar_feed`, reusing `escape_ics_text` ([lines 40–55](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/icalendar.rs#L40-L55)), 75-octet UTF-8-safe `fold_ics_line` ([lines 69–114](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/icalendar.rs#L69-L114)), and `format_ics_utc` ([lines 35–37](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/icalendar.rs#L35-L37)). Emits `NAME`, `X-WR-CALNAME`, RFC 7986 `REFRESH-INTERVAL;VALUE=DURATION:PT6H`, `X-PUBLISHED-TTL:PT6H`, stable `UID:event-{pid}@{mail_domain}` (plus `UID:session-{submission_pid}@{mail_domain}` for scheduled approved speaker talks), `SEQUENCE:{schedule_revision}`, and `STATUS:CONFIRMED` / `STATUS:CANCELLED`.
2. **Public Community Feed (`API-156`) & Secret-Token Personal Feed (`API-157`) with Explicit Nginx `location` Blocks:**
   - `GET /api/v1/calendar/events.ics` (`API-156`): anonymous public feed of upcoming `published` + recent 90-day `completed`/`cancelled` events (bounded ≤ 200), optional `?series=&location_type=` filters, **`Cache-Control: public, max-age=300`**, **`X-Content-Type-Options: nosniff`**, and **zero `online_url`** (`include_online_url = false`). Requires a **dedicated Nginx `location = /api/v1/calendar/events.ics` block BEFORE `location /api/`** in [`nginx.conf.template`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/nginx/nginx.conf.template) because [`api-headers.conf`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/nginx/api-headers.conf#L4) forces `Cache-Control: no-store` on all `/api/` routes.
   - `GET /api/v1/calendar/personal.ics?token=<43-char>` (`API-157`): secret-token authenticated personal feed showing events where the active owner holds a confirmed participation (`attendee/registered`, `speaker/approved`, or Wave 5 `co_speaker/approved`). **Strictly enforces `include_online_url = false`** ([`icalendar.rs:161–163`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/icalendar.rs#L161-L163), emitting `"Trực tuyến (xem liên kết trong ứng dụng)"` + `{frontend}/events/{event.pid}`) and **`Cache-Control: private, no-store`** via its own explicit Nginx `location = /api/v1/calendar/personal.ics` block before `location /api/` so external calendar proxies never cache or leak `events.online_url`. (`API-76` single-event Bearer download remains the sole `.ics` route that emits `online_url` for confirmed participants.)
3. **`REVOKE DELETE`-hardened `user_calendar_feeds` & one-time secret lifecycle (`API-158..160`):** Stores `token_hash CHAR(64) UNIQUE` (SHA-256 hex digest of a 32-byte `OsRng` 43-char base64url `RawToken` via [`tokens.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/tokens.rs#L33-L47)), never persisting plaintext tokens in DB (`uq_user_calendar_feeds_user_active` partial unique index allows historical `revoked` rows alongside at most 1 `active` row per user). Passing `?token=<43-char>` in the query string guarantees **zero secret logging** in Nginx (`log_format safe` uses `$uri` at [`nginx.conf.template:7`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/nginx/nginx.conf.template#L7)) and `SafeRequestLog` (`req.uri().path()` at [`request_log.rs:48`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/request_log.rs#L48)). Auto-revokes inside `identity::suspend_in_tx` ([`identity.rs:798–819`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/identity.rs#L798-L819)) and exposes a Wave 2 `API-90` deactivation hook.

**Tech Stack:** Existing Rust 1.95.0, Loco 1.3.1, Axum 0.8, SeaORM 2.0, PostgreSQL 17, React 19, TypeScript, Vite, Vitest, and Testing Library. Zero new Rust crates, zero new npm packages, zero new background workers.

**Spec:** Wave 5 Finding 36 (board `#107` Rank #6, solving static single-event `.ics` non-sync in `API-76` and calendar client `sessionStorage` JWT incompatibility) and sections 1–7 below. Assigned API IDs: **`API-156..160`** (contiguous, zero overlap with `API-01..155`). Baseline references: [`icalendar.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/icalendar.rs), [`events.rs:1685–1742`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/events.rs#L1685-L1742), [`tokens.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/tokens.rs), [`identity.rs:798–819`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/identity.rs#L798-L819), [`request_log.rs:48`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/request_log.rs#L48), [`nginx.conf.template`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/nginx/nginx.conf.template), [`api-headers.conf`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/nginx/api-headers.conf), [`harden.sql`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/postgres/harden.sql), [`production.yaml:53–56`](file:///C:/cmd-folder/fcaj-sharing/web-source/config/production.yaml#L53-L56), [`MyParticipationsPage.tsx:84–117`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/pages/me/MyParticipationsPage.tsx#L84-L117), [`EventsDiscoveryPage.tsx:296–347`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/pages/public/EventsDiscoveryPage.tsx#L296-L347), [`app.rs:160–200`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/app.rs#L160-L200), `AGENTS.md`, and `.claude/skills/loco/{SKILL,doctrine}.md`. All new contracts in this document are **Proposed / Pending review**.

---

## Global constraints

- Follow `AGENTS.md`, `.claude/skills/loco/SKILL.md`, and `.claude/skills/loco/doctrine.md`.
- **"Generate, then edit."** Generate scaffolding via:
  - `cargo loco generate migration add_user_calendar_feeds`
  - `cargo loco generate controller calendar --api`
  Register the migration at `// inject-above` in [`migration/src/lib.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/migration/src/lib.rs#L66), wire routes in [`src/app.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/app.rs#L80-L106), run `cargo loco db migrate` and `cargo loco db entities`, and never hand-edit `src/models/_entities/` or already-applied migrations.
- **"Use the batteries."** Add zero Rust crates and zero npm packages. Reuse `CurrentUser`, `ValidQuery`, `begin_locking_tx` (`SET LOCAL lock_timeout = '3s'`), `AppSettings`, `tokens::generate`, `tokens::hash`, `Modal`, `Card`, `Badge`, and `Alert`.
- **"Fat model, slim controller."** Place `CalendarFeedStatus` parsing, `before_save`, `find_active_by_token_hash`, `find_active_for_user`, `revoke_all_for_user_in_tx`, and `rotate_for_user_in_tx` on `src/models/user_calendar_feeds.rs`; keep feed querying, `include_online_url: false` enforcement, and token lifecycle orchestration in `src/services/calendar_feeds.rs`; keep HTTP controllers thin.
- **Hard security, concurrency & domain invariants (CRITICAL):**
  1. **Zero `online_url` leakage on BOTH subscribable feeds (`API-156` and `API-157`):** Both `build_public_feed` and `build_personal_feed` strictly pass `include_online_url: false` to `build_calendar_feed`. `LOCATION` for `online` events emits `"Trực tuyến (xem liên kết trong ứng dụng)"` ([`icalendar.rs:161–163`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/icalendar.rs#L161-L163)), and `DESCRIPTION` omits `online_url` while keeping `URL:{frontend}/events/{event.pid}` so external calendar pollers/proxies never cache or expose `events.online_url`. (`API-76` authenticated Bearer single-event download remains unchanged.)
  2. **Personal feed membership scope (`API-157`):** Includes only events where the active feed owner holds a confirmed participation (`attendee/registered`, `speaker/approved`, or Wave 5 `co_speaker/approved`), never exposing `draft` events or `pending`/`waitlisted`/`rejected`/`cancelled` user participations. Cancelled events (`events.status = 'cancelled'`) remain in the feed with `STATUS:CANCELLED` and `SEQUENCE:{schedule_revision}` so subscribed calendars update existing events cleanly.
  3. **One-time secret token & zero DB plaintext / zero log exposure:**
     - `user_calendar_feeds` stores **only** `token_hash CHAR(64)` (`tokens::hash(raw)`). Raw tokens are never stored in PostgreSQL and never re-emitted on `GET /api/v1/me/calendar-feed` (`API-158`). Only `POST /api/v1/me/calendar-feed/rotate` (`API-159`) returns the raw `personal_feed_url` / `personal_feed_webcal_url` **once** upon creation/rotation (with `Cache-Control: no-store`).
     - External calendar pollers send `?token=<43-char>` in the query string (`API-157`). Nginx `log_format safe` logs `$uri` without `$args` ([`nginx.conf.template:7`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/nginx/nginx.conf.template#L7)), and `SafeRequestLog` logs `req.uri().path()` only ([`request_log.rs:48`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/request_log.rs#L48)), guaranteeing zero secret logging. `RawToken` ([`tokens.rs:21–25`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/tokens.rs#L21-L25)) redacts `Debug` output.
  4. **Zero-oracle constant `403 forbidden` on `API-157`:** Missing, malformed (not 43 base64url chars), unknown, or `revoked` tokens, as well as feeds whose owner has `users.status != 'active'`, all return uniform `AppError::Forbidden` (`403 forbidden`) with `Cache-Control: private, no-store`—eliminating token-existence and account-suspension probing while avoiding browser Basic-Auth prompts (`401`).
  5. **`REVOKE DELETE` safety & SQL `UPDATE` on HTTP `DELETE` (`API-160`):** [`harden.sql`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/postgres/harden.sql) enforces `REVOKE DELETE ON user_calendar_feeds FROM app_runtime;`. `API-160` (`DELETE /api/v1/me/calendar-feed`), `API-159` (`rotate`), and `identity::suspend_in_tx` **never** run SQL `DELETE`; they transition `status = 'revoked'`, `revoked_at = now()`, `updated_at = now()` in place. [`App::truncate`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/app.rs#L160-L200) truncates `user_calendar_feeds::Entity` before `users::Entity`. Because `user_calendar_feeds` has no FK to `events`, `API-33` draft deletion is completely unaffected.
  6. **Canonical lock order on feed mutations (`API-159`, `API-160`, `suspend_in_tx`):**
     `users FOR SHARE` (or `FOR UPDATE` inside `suspend_in_tx`) → `user_calendar_feeds FOR UPDATE` (`WHERE user_id = $1 AND status = 'active' ORDER BY id ASC`) → insert new `user_calendar_feeds` row. Never locks `events` or `event_participations`, guaranteeing zero deadlock edges with registration/event mutations.
  7. **Explicit Nginx `location` blocks for both `.ics` feeds (`API-156` and `API-157`):** [`api-headers.conf`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/nginx/api-headers.conf) sets `Cache-Control: no-store` and `proxy_hide_header Cache-Control` on all routes under `location /api/`. Dedicated exact-match `location = /api/v1/calendar/events.ics` (`Cache-Control: public, max-age=300`) and `location = /api/v1/calendar/personal.ics` (`Cache-Control: private, no-store`) blocks **MUST** appear **before** `location /api/` in [`nginx.conf.template`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/nginx/nginx.conf.template) without including `api-headers.conf`, setting `X-Content-Type-Options: nosniff` alongside HSTS (`proxy_hide_header` + `add_header`). Both `API-156` and `API-157` stay in `zone=api` (300 r/min) rather than `zone=auth` (10 r/min) because shared calendar fetchers share egress IPs.
  8. **Strict CSP compliance (`style-src 'self'`):** [`production.yaml:53`](file:///C:/cmd-folder/fcaj-sharing/web-source/config/production.yaml#L53) forbids inline styles (`style-src 'self'`). Zero `style={{ ... }}` attributes in any new or modified `.tsx` file; use CSS classes in [`global.css`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/styles/global.css).
- Future verification commands before completion: `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `npm.cmd --prefix frontend run lint`, `npm.cmd --prefix frontend test`, and `npm.cmd --prefix frontend run build`.

---

## 1. Verified baseline and scope

Inspected on 2026-11-18. Recheck before implementation.

| Existing file | Verified current behavior |
|---|---|
| [`src/services/icalendar.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/icalendar.rs) (lines 1–426) | Pure-Rust RFC 5545 single-event serializer (`API-76`). `escape_ics_text` (lines 40–55) escapes `\`, `;`, `,`, `\n` and strips `0x00..=0x08`, `0x0B..=0x1F`, `0x7F`. `fold_ics_line` (lines 69–114) enforces 75-octet UTF-8-boundary-safe CRLF line folding. `build_event_ics` (lines 132–211) rejects `Draft` (`404`), gates `online_url` on `include_online_url && status != Cancelled`, emits `UID:event-{pid}@{domain}`, `SEQUENCE:{schedule_revision}`, and `STATUS:CONFIRMED` / `CANCELLED`. |
| [`src/services/events.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/events.rs#L1685-L1742) (lines 1685–1742) & [`src/controllers/events.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/controllers/events.rs#L207-L234) (lines 207–234) | `events::export_calendar_ics` + controller `calendar_ics` implement `API-76` (`GET /api/v1/events/{event_id}/calendar.ics`), returning single-event attachment with `Cache-Control: private, no-store`, `Vary: Authorization`, and `X-Content-Type-Options: nosniff`. |
| [`src/services/tokens.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/tokens.rs) (lines 1–86) | `tokens::generate()` draws 32 bytes from `OsRng` → 43-char URL-safe base64 (`RawToken`) + 64-char lowercase hex SHA-256 digest (`tokens::hash`). `RawToken` omits `Display`/`Serialize` and masks `Debug` (`RawToken(***)`). |
| [`src/services/identity.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/identity.rs#L798-L819) (lines 798–819) | `suspend_in_tx` locks `users FOR UPDATE`, bumps `token_version` and `password_reset_generation`, clears reset tokens, and sets `status = 'suspended'`. Natural hook for revoking `user_calendar_feeds`. |
| [`src/request_log.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/request_log.rs#L40-L54) (lines 40–54) | `SafeRequestLog` traces `"http.path" = req.uri().path()` (never full URI/query string), ensuring `?token=` never enters server logs. |
| [`src/models/_entities/speaker_submissions.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/models/_entities/speaker_submissions.rs#L8-L38) & [`src/services/events.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/events.rs#L1528-L1570) | Approved speaker submissions store `topic_title`, `session_starts_at`, `session_ends_at`, `session_room`, and `display_order`. `schedule_revision` lives on `events`. |
| [`frontend/src/pages/me/MyParticipationsPage.tsx`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/pages/me/MyParticipationsPage.tsx#L84-L117) (lines 84–117) & [`frontend/src/lib/calendarIcs.ts`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/lib/calendarIcs.ts#L1-L103) | `handleDownloadRowIcs` invokes `downloadEventIcs(eventId, signal)` to download one-off `.ics` attachments via Bearer `fetch` + `Blob`. No subscribable `webcal://` feed management UI exists. |
| [`frontend/src/pages/public/EventsDiscoveryPage.tsx`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/pages/public/EventsDiscoveryPage.tsx#L268-L370) (lines 268–370) | Public discovery view with `view=cards|calendar`, search, `status`, and `location_type` filters. No calendar subscription banner/buttons exist. |
| [`deploy/nginx/nginx.conf.template`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/nginx/nginx.conf.template) (lines 1–144) & [`deploy/nginx/api-headers.conf`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/nginx/api-headers.conf) (lines 1–8) | `log_format safe` logs `$uri` without `$args` (line 7). Specific exact/prefix locations (`/api/v1/auth/`, `/api/v1/me/password`, `/api/v1/me/avatar`) appear before catch-all `location /api/` (line 120), which includes `api-headers.conf` (`Cache-Control: no-store` + `proxy_hide_header Cache-Control`). |
| [`deploy/postgres/harden.sql`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/postgres/harden.sql) (lines 1–51) & [`src/app.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/app.rs#L160-L200) (lines 160–200) | Revokes `DELETE` on non-deletable runtime tables for `app_runtime`; `App::truncate` truncates child tables before `users`. |
| [`config/production.yaml`](file:///C:/cmd-folder/fcaj-sharing/web-source/config/production.yaml#L53-L56) (lines 53–56) | CSP sets `style-src 'self'`, `frame-ancestors 'none'`, `X-Frame-Options: "DENY"`. |
| [`frontend/src/lib/api.ts`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/lib/api.ts#L85-L114) (lines 85–114) | `isNonRetryableMutation` lists non-idempotent POST/PUT/DELETE endpoints so transient 503 retries never double-rotate/mutate. |

### Complete Calendar Feed API & Header Matrix

| Endpoint | Auth | `Content-Type` | Effective `Cache-Control` (Prod Nginx & App) | `online_url` | `X-Content-Type-Options` |
|---|---|---|---|---|---|
| `API-156` `GET /api/v1/calendar/events.ics` | Public (none) | `text/calendar; charset=utf-8` | `public, max-age=300` (Nginx exact `location` + App) | **Never (`include_online_url = false`)** | `nosniff` |
| `API-157` `GET /api/v1/calendar/personal.ics?token=` | Query `?token=<43-char>` | `text/calendar; charset=utf-8` | `private, no-store` (Nginx exact `location` + App) | **Never (`include_online_url = false`)** | `nosniff` |
| `API-158` `GET /api/v1/me/calendar-feed` | `CurrentUser` (Bearer) | `application/json` | `no-store` | N/A (metadata + public URLs only; zero raw token) | N/A |
| `API-159` `POST /api/v1/me/calendar-feed/rotate` | `CurrentUser` (Bearer) | `application/json` | `no-store` | N/A (returns raw personal token **once**) | N/A |
| `API-160` `DELETE /api/v1/me/calendar-feed` | `CurrentUser` (Bearer) | `application/json` | `no-store` | N/A (revokes in place; zero SQL `DELETE`) | N/A |

### Proposed product defaults (for user review)

1. **Public feed window & bound (`MAX_FEED_EVENTS = 200`, `PAST_EVENT_WINDOW_DAYS = 90`):** `API-156` includes all `published` upcoming/ongoing events (`ends_at >= now() - interval '90 days'`) plus `completed`/`cancelled` events from the last 90 days (`starts_at >= now() - interval '90 days'`), ordered `starts_at ASC, id ASC`, `LIMIT 200`. Prevents unbounded payloads while keeping recently cancelled events visible with `STATUS:CANCELLED` so client calendars remove/strike them cleanly.
2. **Client refresh hint (`PT6H`) + Nginx edge cache (`max-age=300`):** Emits RFC 7986 `REFRESH-INTERVAL;VALUE=DURATION:PT6H` and `X-PUBLISHED-TTL:PT6H`; Nginx caches `API-156` for 5 minutes to absorb concurrent calendar fetcher bursts.
3. **One-time personal token display (`API-159`) + non-recoverable `GET` status (`API-158`):** Matching [`tokens.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/tokens.rs), only the SHA-256 `token_hash` lives in PostgreSQL. `API-158` reports whether an active feed exists (`status`, `created_at`, public URLs); `API-159` creates or rotates the feed and displays the `?token=` URL once.
4. **Confirmed participations & scheduled speaker talk `VEVENT`s (`API-157`):** Personal feeds include events where the user holds `attendee/registered` or `speaker/approved` (plus Wave 5 `co_speaker/approved`) within `[now() - 90d, +inf)` (`starts_at ASC, id ASC`, `LIMIT 200`), excluding `pending`/`waitlisted`/`rejected`/`cancelled` user participations (while keeping `events.status = 'cancelled'` as `STATUS:CANCELLED` so the calendar entry updates). Approved speaker submissions with scheduled `session_starts_at` / `session_ends_at` emit an extra `VEVENT` (`UID:session-{submission_pid}@{domain}`).

---

## 2. Database, Nginx, and iCalendar builder contracts

### 2.1. Schema migration (`add_user_calendar_feeds`)

Forward-only raw SQL migration (no manual `BEGIN`/`COMMIT`; `NOSUPERUSER` `app_owner` compatible):

```sql
SET LOCAL lock_timeout = '5s';

CREATE TABLE user_calendar_feeds (
  id          BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
  pid         UUID NOT NULL,
  user_id     BIGINT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  token_hash  CHAR(64) NOT NULL,
  status      VARCHAR(16) NOT NULL,
  revoked_at  TIMESTAMPTZ NULL,
  created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
  CONSTRAINT uq_user_calendar_feeds_pid UNIQUE (pid),
  CONSTRAINT uq_user_calendar_feeds_token_hash UNIQUE (token_hash),
  CONSTRAINT ck_user_calendar_feeds_status CHECK (
    status IN ('active', 'revoked')
  ),
  CONSTRAINT ck_user_calendar_feeds_revoked_fields CHECK (
    (status = 'revoked') = (revoked_at IS NOT NULL)
  )
);

-- At most one active feed per user; historical 'revoked' rows coexist under REVOKE DELETE.
CREATE UNIQUE INDEX uq_user_calendar_feeds_user_active
  ON user_calendar_feeds (user_id)
  WHERE status = 'active';

-- Powers user feed lookup and indexes the ON DELETE RESTRICT FK on users(id).
CREATE INDEX ix_user_calendar_feeds_user_history
  ON user_calendar_feeds (user_id, created_at DESC, id DESC);
```

Dev-only `down` migration:
```sql
SET LOCAL lock_timeout = '5s';
DROP TABLE IF EXISTS user_calendar_feeds;
```

Required companion updates:
1. **[`deploy/postgres/harden.sql`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/postgres/harden.sql):**
   ```sql
   -- Wave 5 (Finding 36): personal calendar feed tokens are revoked in place, never physically deleted.
   REVOKE DELETE ON user_calendar_feeds FROM app_runtime;
   ```
2. **[`src/app.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/app.rs#L197-L198) (`App::truncate`):**
   Insert `truncate_table(&ctx.db, user_calendar_feeds::Entity).await?;` immediately before `truncate_table(&ctx.db, users::Entity).await?;` (and list it in the FK-order comment above `App::truncate`).

### 2.2. Explicit Nginx `location` blocks for `.ics` feeds (`API-156` & `API-157`)

Insert in [`deploy/nginx/nginx.conf.template`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/nginx/nginx.conf.template#L118-L120) immediately **before** `location /api/`:

```nginx
    # Public community calendar feed (API-156): cacheable for 5 minutes; overrides api-headers.conf
    # (`Cache-Control: no-store`). Must appear BEFORE `location /api/` so exact match wins.
    location = /api/v1/calendar/events.ics {
        limit_req zone=api burst=${PROXY_API_BURST} nodelay;
        error_page 429 = @rate_limited;
        add_header Strict-Transport-Security "max-age=15552000; includeSubDomains" always;
        add_header Cache-Control "public, max-age=300" always;
        add_header X-Content-Type-Options "nosniff" always;
        proxy_hide_header Strict-Transport-Security;
        proxy_hide_header Cache-Control;
        proxy_hide_header X-Content-Type-Options;
        proxy_pass http://api_upstream;
    }

    # Personal secret-token calendar feed (API-157): never cacheable by shared proxies or browsers.
    # Placed explicitly BEFORE `location /api/` to preserve `Cache-Control: private, no-store` and
    # `X-Content-Type-Options: nosniff` alongside HSTS without relying on api-headers.conf.
    location = /api/v1/calendar/personal.ics {
        limit_req zone=api burst=${PROXY_API_BURST} nodelay;
        error_page 429 = @rate_limited;
        add_header Strict-Transport-Security "max-age=15552000; includeSubDomains" always;
        add_header Cache-Control "private, no-store" always;
        add_header X-Content-Type-Options "nosniff" always;
        proxy_hide_header Strict-Transport-Security;
        proxy_hide_header Cache-Control;
        proxy_hide_header X-Content-Type-Options;
        proxy_pass http://api_upstream;
    }
```

**Why this resolves the `api-headers.conf` conflict:**
- Exact matches `location = /api/v1/calendar/events.ics` and `location = /api/v1/calendar/personal.ics` take highest Nginx location precedence over `location /api/` ([`nginx.conf.template:120`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/nginx/nginx.conf.template#L120)), bypassing [`api-headers.conf`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/nginx/api-headers.conf).
- `proxy_hide_header` + `add_header` repeats `Strict-Transport-Security` (because location-level `add_header` suppresses the server-level HSTS at line 56), preserves `Cache-Control: public, max-age=300` on `API-156` and `Cache-Control: private, no-store` on `API-157` (instead of `api-headers.conf`'s bare `no-store`), and emits exactly one `X-Content-Type-Options: nosniff`.

### 2.3. Multi-`VEVENT` iCalendar feed builder ([`icalendar.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/icalendar.rs) extension)

Refactor [`src/services/icalendar.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/icalendar.rs) to extract a shared internal helper `push_event_vevent_lines(lines: &mut Vec<String>, event: &EventModel, frontend: &str, domain: &str, now: DateTime<Utc>, include_online_url: bool) -> Result<(), AppError>` called by both `build_event_ics` (`API-76`) and `build_calendar_feed` (`API-156`, `API-157`):

```rust
/// Input for a multi-event RFC 5545 calendar feed (`API-156` public, `API-157` personal).
#[derive(Debug)]
pub struct CalendarFeedInput<'a> {
    pub cal_name: &'a str,
    pub events: &'a [FeedEventInput<'a>],
    pub frontend_url: &'a str,
    pub mail_domain: &'a str,
    pub now: DateTime<Utc>,
}

/// One event entry in a calendar feed.
#[derive(Debug)]
pub struct FeedEventInput<'a> {
    pub event: &'a EventModel,
    /// Must stay `false` for all subscribable feeds (`API-156` & `API-157`) so external calendar
    /// proxies never cache or leak `events.online_url`.
    pub include_online_url: bool,
    /// Scheduled approved speaker talk slots for this event (personal feed only).
    pub sessions: &'a [FeedSessionInput<'a>],
}

/// A scheduled speaker session (`speaker_submissions`) belonging to the feed owner.
#[derive(Debug)]
pub struct FeedSessionInput<'a> {
    pub submission_pid: uuid::Uuid,
    pub topic_title: &'a str,
    pub session_starts_at: DateTime<Utc>,
    pub session_ends_at: DateTime<Utc>,
    pub session_room: Option<&'a str>,
}
```

**`build_calendar_feed` serialization rules:**
1. Header properties (all folded with `fold_ics_line`, `escape_ics_text` on `cal_name`):
   - `BEGIN:VCALENDAR`, `VERSION:2.0`, `PRODID:-//Event Platform//Event Calendar Feed//VI`, `CALSCALE:GREGORIAN`, `METHOD:PUBLISH`
   - `NAME:{cal_name}` (RFC 7986) and `X-WR-CALNAME:{cal_name}` (Google/Apple compatibility)
   - `REFRESH-INTERVAL;VALUE=DURATION:PT6H` (RFC 7986) and `X-PUBLISHED-TTL:PT6H` (Outlook/Apple compatibility)
2. For each `FeedEventInput`:
   - Build event `VEVENT` via `push_event_vevent_lines`: `build_event_ics` (`API-76`) continues returning `Err(AppError::NotFound)` on `Draft` events, while `build_calendar_feed` defensively skips any `Draft` event (never leaking drafts even if passed directly).
   - Emit event `VEVENT` (`UID:event-{event.pid}@{domain}`, `SEQUENCE:{schedule_revision}`, `STATUS:CONFIRMED` | `CANCELLED`, with `include_online_url = false` on all feeds).
   - For each `FeedSessionInput`:
     - Compute `session_status` from parent `event.status` (`CANCELLED` if parent event is `cancelled`, otherwise `CONFIRMED`), `SEQUENCE:{event.schedule_revision.max(0)}`.
     - Compute `LOCATION`: if `event.location_type == "online"`, emit `"Trực tuyến (xem liên kết trong ứng dụng)"` (never `online_url`, matching [`icalendar.rs:161–163`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/icalendar.rs#L161-L163)); otherwise combine `session_room` with `join_physical_venue(event.venue_name, event.venue_address)` (e.g. `"{session_room} — {venue}"` or `{venue}`).
     - Emit `BEGIN:VEVENT` with `UID:session-{submission_pid}@{domain}`, `DTSTAMP`, `DTSTART:{session_starts_at}`, `DTEND:{session_ends_at}`, `SEQUENCE`, `STATUS`, `SUMMARY:[Diễn giả] {topic_title}`, `LOCATION`, `DESCRIPTION`, `URL:{frontend}/events/{event.pid}`, `END:VEVENT`.
3. Closing property: `END:VCALENDAR`. Even when `events` is empty, emits a valid zero-`VEVENT` `VCALENDAR` document.

### 2.4. Token lifecycle & auto-revoke hooks

1. **Generation / Rotation (`API-159`):** Inside `begin_locking_tx(&ctx.db)`:
   - Lock `users FOR SHARE` (`id = actor.id`; verify active).
   - Lock any active row in `user_calendar_feeds FOR UPDATE` (`WHERE user_id = $1 AND status = 'active' ORDER BY id ASC`).
   - If active row exists, update `status = 'revoked'`, `revoked_at = now()`, `updated_at = now()`.
   - Generate `(raw_token, token_hash) = tokens::generate()` outside or inside tx (fast CSPRNG + SHA-256).
   - Insert new row (`pid = Uuid::new_v4()`, `user_id = actor.id`, `token_hash`, `status = 'active'`, `revoked_at = None`), commit, and return `raw_token` once inside `CalendarFeedRotatedView`.
2. **Verification (`API-157`):**
   - Validate query `token` syntactically (`len == 43 && chars.all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')`). If missing or invalid syntax → `AppError::Forbidden` (zero DB hit).
   - Compute `digest = tokens::hash(raw)`.
   - Query `user_calendar_feeds` joined with `users` where `token_hash = $1 AND feed.status = 'active' AND user.status = 'active'`. If `None` → `AppError::Forbidden`.
3. **Auto-revoke on suspension ([`identity.rs:798–819`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/identity.rs#L798-L819)):**
   - Inside `suspend_in_tx(tx, target_id, ...)` right after `am.update(tx).await?`, call `user_calendar_feeds::Model::revoke_all_for_user_in_tx(tx, target_id).await?`, executing:
     ```sql
     UPDATE user_calendar_feeds
        SET status = 'revoked', revoked_at = now(), updated_at = now()
      WHERE user_id = $1 AND status = 'active'
     ```
   - Cross-plan hook: when Wave 2 `API-90` (`identity::deactivate_in_tx`) is implemented, call `revoke_all_for_user_in_tx(tx, actor_id)` in that same transaction. Meanwhile, `API-157`'s `user.status = 'active'` filter guarantees immediate denial for any non-active status.
4. **Manual revoke (`API-160`):** Locks `users FOR SHARE` + `user_calendar_feeds FOR UPDATE` inside `begin_locking_tx` and calls `revoke_all_for_user_in_tx`. Idempotent `200 OK` if already revoked or absent.

---

## 3. HTTP API contracts (`API-156..160`)

### 3.1. `API-156` — `GET /api/v1/calendar/events.ics`

- **Auth:** Public (none; no `Authorization` inspection).
- **Query (`ValidQuery<PublicCalendarQuery>`):**
  - `location_type: Option<String>`: `all` (default) | `in_person` | `online` | `hybrid` (`AppError::validation("location_type", "invalid_location_type", "Hình thức tổ chức không hợp lệ.")` → `400` otherwise).
  - `series: Option<String>`: optional Wave 5 Finding 34 series slug (`1..=80` chars matching `[a-z0-9-]`; `400 validation_failed` on `"series"` with `"invalid_series"` if malformed). Checked via `to_regclass('public.event_series')`: if table exists, filters `series.slug = $series AND series.status = 'active'` (empty `VCALENDAR` if unknown); if Finding 34 is not yet migrated, returns an empty `VCALENDAR` when `series` is provided.
- **Query SQL scope:** `events` where `status IN ('published', 'completed', 'cancelled')` AND (`(status = 'published' AND ends_at >= now() - interval '90 days')` OR `(status IN ('completed', 'cancelled') AND starts_at >= now() - interval '90 days')`), ordered by `starts_at ASC, id ASC`, `LIMIT 200`. Zero `draft` events.
- **Response `200 OK`:**
  - Headers: `Content-Type: text/calendar; charset=utf-8`, `Content-Disposition: inline; filename="events.ics"`, `Cache-Control: public, max-age=300`, `X-Content-Type-Options: nosniff`.
  - Body: `build_calendar_feed` with `cal_name = "FCAJ Sự kiện cộng đồng"`, `include_online_url = false`, `sessions = &[]`.

### 3.2. `API-157` — `GET /api/v1/calendar/personal.ics`

- **Auth:** Query parameter `token: Option<String>` (`?token=<43-char>`).
- **Query SQL scope (for active `user_id` from active `token_hash`):**
  1. Fetch up to 200 events (`ORDER BY e.starts_at ASC, e.id ASC LIMIT 200`) where `e.status IN ('published', 'completed', 'cancelled')` AND `e.starts_at >= now() - interval '90 days'` AND an `event_participations` row `ep` exists with `ep.event_id = e.id AND ep.user_id = $user_id AND ((ep.participation_type = 'attendee' AND ep.status = 'registered') OR (ep.participation_type IN ('speaker', 'co_speaker') AND ep.status = 'approved'))`.
  2. Strictly enforce `include_online_url = false` on every `VEVENT` ([`icalendar.rs:161–163`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/icalendar.rs#L161-L163)), emitting `"Trực tuyến (xem liên kết trong ứng dụng)"` for `online` events and `URL:{frontend}/events/{event.pid}` so external calendar pollers/proxies never cache or leak `events.online_url`. (`API-76` remains the authenticated Bearer route for `online_url` export.)
  3. Fetch scheduled approved speaker submissions for those events where `ep.participation_type = 'speaker' AND ep.status = 'approved' AND ss.session_starts_at IS NOT NULL AND ss.session_ends_at IS NOT NULL` (plus `to_regclass('public.speaker_submission_co_speakers')` hook for Wave 5 Finding 31).
- **Response `200 OK`:**
  - Headers: `Content-Type: text/calendar; charset=utf-8`, `Content-Disposition: inline; filename="personal.ics"`, `Cache-Control: private, no-store`, `X-Content-Type-Options: nosniff`.
  - Body: `build_calendar_feed` with `cal_name = "FCAJ Lịch sự kiện của tôi"`.
- **Response `403 forbidden`:** Missing, malformed, unknown, or revoked `token`, or owner `users.status != 'active'`.

### 3.3. `API-158` — `GET /api/v1/me/calendar-feed`

- **Auth:** `CurrentUser` (Bearer JWT).
- **Response `200 OK` (`CalendarFeedStatusView`, `Cache-Control: no-store`):**
  - When active feed exists:
    ```json
    {
      "status": "active",
      "feed_id": "018f0000-0000-7000-8000-000000000158",
      "created_at": "2026-11-18T02:00:00Z",
      "public_feed_url": "https://events.example.test/api/v1/calendar/events.ics",
      "public_feed_webcal_url": "webcal://events.example.test/api/v1/calendar/events.ics"
    }
    ```
  - When no active feed exists:
    ```json
    {
      "status": "none",
      "feed_id": null,
      "created_at": null,
      "public_feed_url": "https://events.example.test/api/v1/calendar/events.ics",
      "public_feed_webcal_url": "webcal://events.example.test/api/v1/calendar/events.ics"
    }
    ```
  *(Note: Never returns a secret personal token because only `token_hash` is persisted in DB.)*

### 3.4. `API-159` — `POST /api/v1/me/calendar-feed/rotate`

- **Auth:** `CurrentUser` (Bearer JWT).
- **Request body:** Empty / `{}`.
- **Response `200 OK` (`CalendarFeedRotatedView`, `Cache-Control: no-store`):**
  ```json
  {
    "status": "active",
    "feed_id": "018f0000-0000-7000-8000-000000000159",
    "created_at": "2026-11-18T02:05:00Z",
    "public_feed_url": "https://events.example.test/api/v1/calendar/events.ics",
    "public_feed_webcal_url": "webcal://events.example.test/api/v1/calendar/events.ics",
    "personal_feed_url": "https://events.example.test/api/v1/calendar/personal.ics?token=<43-char-raw-token>",
    "personal_feed_webcal_url": "webcal://events.example.test/api/v1/calendar/personal.ics?token=<43-char-raw-token>"
  }
  ```
  Revokes any prior active feed atomically in the same transaction; the old token immediately returns `403` on `API-157`.

### 3.5. `API-160` — `DELETE /api/v1/me/calendar-feed`

- **Auth:** `CurrentUser` (Bearer JWT).
- **Behavior:** Executes `UPDATE` (`status = 'revoked'`, `revoked_at = now()`) via `revoke_all_for_user_in_tx` (zero SQL `DELETE`). Idempotent.
- **Response `200 OK` (`CalendarFeedStatusView`, `Cache-Control: no-store`):** Same JSON shape as `API-158` with `status: "none"`, `feed_id: null`, `created_at: null`.

*(Error mapping: Reuses existing `AppError::Forbidden` (`403 forbidden`) on `API-157` and `AppError::validation(...)` (`400 validation_failed`) on `API-156`—zero new `AppError` variants needed.)*

---

## 4. Frontend UX contract

1. **Public Discovery Subscription Bar ([`EventsDiscoveryPage.tsx`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/pages/public/EventsDiscoveryPage.tsx)):**
   - Below the filter card (around lines 368–370), add a compact subscription bar `"Đăng ký lịch sự kiện cộng đồng"` (scoped to current `locationType` filter when selected, defaulting to all events):
     - **`webcal://` anchor (`<a href={publicWebcalUrl}>`):** `"Đăng ký qua ứng dụng lịch (webcal)"` (`Calendar` icon), triggering OS/Apple/Outlook calendar subscription directly.
     - **Copy `https://` button:** Copies `publicHttpsUrl` to clipboard with temporary `"Đã sao chép liên kết"` feedback for Google Calendar *"From URL"* paste.
     - Zero inline `style={{}}` attributes.
2. **Personal Calendar Feed Sync Card ([`PersonalCalendarSyncCard.tsx`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/components/events/PersonalCalendarSyncCard.tsx) mounted in [`MyParticipationsPage.tsx`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/pages/me/MyParticipationsPage.tsx)):**
   - Placed right above the tabs in `MyParticipationsPage.tsx` (leaving `AccountPage.tsx` untouched to avoid contention with Wave 5 Findings 35/38 while keeping all calendar features next to the user's participations & single-event `.ics` buttons).
   - Fetches `API-158` (`GET /api/v1/me/calendar-feed`) on mount with `AbortController`.
   - **When `status === 'none'`:** Shows `"Tạo liên kết đồng bộ lịch cá nhân"` button calling `API-159` (`POST /api/v1/me/calendar-feed/rotate`).
   - **When `status === 'active'` without one-time URL in component memory (subsequent page load):** Shows active badge + creation date, plus clear note *"Liên kết bí mật chỉ hiển thị một lần lúc tạo. Nhấn Đổi liên kết mới nếu bạn muốn thêm vào thiết bị khác."* alongside `"Đổi liên kết mới"` (`Modal` confirmation → `API-159`) and `"Thu hồi liên kết"` (`Modal` confirmation → `API-160`).
   - **When `API-159` just returned `personal_feed_url` / `personal_feed_webcal_url` (kept strictly in React state, never `sessionStorage`/`localStorage`):** Shows one-time `"Mở trong ứng dụng lịch (webcal)"` link and `"Sao chép liên kết HTTPS"` button + warning to save/add it before navigating away.
   - Zero inline `style={{}}` attributes; add CSS utility/layout classes to [`global.css`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/styles/global.css).
3. **Existing Single-Event `.ics` Downloads Preserved:**
   - [`MyParticipationsPage.tsx:84–117`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/pages/me/MyParticipationsPage.tsx#L84-L117) (`handleDownloadRowIcs` / `downloadEventIcs`) remains intact for one-off single-event imports.
4. **Non-Retryable Mutation Guard ([`api.ts`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/lib/api.ts#L85-L114)):**
   - Add `cleanPath === '/api/v1/me/calendar-feed/rotate' && method === 'POST'` to `isNonRetryableMutation` so transient 503 retries never silently invalidate the just-returned token.

---

## 5. File and interface map

| File | Planned change |
|---|---|
| `migration/src/m20261118_*_add_user_calendar_feeds.rs` & [`migration/src/lib.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/migration/src/lib.rs) | Create `user_calendar_feeds` table, `CHECK` constraints, `uq_user_calendar_feeds_token_hash`, partial unique `uq_user_calendar_feeds_user_active`, and `ix_user_calendar_feeds_user_history`; register at `// inject-above`. |
| [`deploy/postgres/harden.sql`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/postgres/harden.sql) & [`tests/queue/db_roles.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/tests/queue/db_roles.rs) | Add `REVOKE DELETE ON user_calendar_feeds FROM app_runtime;`; assert static + live Postgres 17 `DELETE` denial and `SELECT`/`INSERT`/`UPDATE` allowance. |
| [`deploy/nginx/nginx.conf.template`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/nginx/nginx.conf.template) | Add explicit `location = /api/v1/calendar/events.ics` (`Cache-Control: public, max-age=300`) and `location = /api/v1/calendar/personal.ics` (`Cache-Control: private, no-store`) blocks before `location /api/`, bypassing `api-headers.conf` and setting `X-Content-Type-Options: nosniff` + HSTS. |
| `src/models/_entities/{user_calendar_feeds,users,prelude,mod}.rs` & [`src/app.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/app.rs) | Regenerate SeaORM entities; add `user_calendar_feeds::Entity` before `users::Entity` in `App::truncate`; wire `controllers::calendar::routes()`. |
| [`src/services/icalendar.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/icalendar.rs) | Extract shared `push_event_vevent_lines`, add `CalendarFeedInput`, `FeedEventInput`, `FeedSessionInput`, and `build_calendar_feed` with RFC 7986 headers + scheduled session `VEVENT`s. |
| `src/models/user_calendar_feeds.rs` (new, exported in `src/models/mod.rs`) | Define `CalendarFeedStatus`, `before_save`, `find_active_by_token_hash`, `find_active_for_user`, `revoke_all_for_user_in_tx`, and `rotate_for_user_in_tx`. |
| `src/services/calendar_feeds.rs` (new, exported in `src/services/mod.rs`) | Implement `build_public_feed` (`API-156`), `build_personal_feed` (`API-157`), `get_feed_status` (`API-158`), `rotate_feed` (`API-159`), and `revoke_feed` (`API-160`). |
| `src/views/calendar_feeds.rs` (new, exported in `src/views/mod.rs`) | Define `CalendarFeedStatusView` and `CalendarFeedRotatedView`. |
| `src/controllers/calendar.rs` (new, exported in `src/controllers/mod.rs`) | Mount `GET /api/v1/calendar/events.ics` (`API-156`), `GET /api/v1/calendar/personal.ics` (`API-157`), `GET /api/v1/me/calendar-feed` (`API-158`), `POST /api/v1/me/calendar-feed/rotate` (`API-159`), and `DELETE /api/v1/me/calendar-feed` (`API-160`). |
| [`src/services/identity.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/identity.rs#L798-L819) | Call `user_calendar_feeds::Model::revoke_all_for_user_in_tx(tx, target_id).await?;` inside `suspend_in_tx` (plus comment/hook for Wave 2 `API-90` deactivation). |
| `tests/migration/tc_mig_calendar_feeds.rs`, `tests/requests/calendar_feeds.rs`, & `tests/migration/mod.rs` / [`tests/requests/mod.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/tests/requests/mod.rs) | Migration + partial-unique constraint tests, `db_roles` hardening test, Nginx config ordering check, and end-to-end `API-156..160` + auto-revoke + zero-token-logging tests. |
| [`frontend/src/types/api.ts`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/types/api.ts) & [`frontend/src/lib/api.ts`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/lib/api.ts) | Add `CalendarFeedStatusView`, `CalendarFeedRotatedView`, API client functions (`API-158..160`), and non-retryable mutation entry for `/api/v1/me/calendar-feed/rotate`. |
| `frontend/src/components/events/PersonalCalendarSyncCard.tsx` (new), [`EventsDiscoveryPage.tsx`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/pages/public/EventsDiscoveryPage.tsx), [`MyParticipationsPage.tsx`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/pages/me/MyParticipationsPage.tsx), & [`global.css`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/styles/global.css) | Public feed `webcal://` + copy bar on `EventsDiscoveryPage`, personal sync management card on `MyParticipationsPage`, CSS classes (zero `style={{}}`), and Vitest suites. |

---

## 6. Implementation tasks

### Task 1: Schema migration, `harden.sql`, `App::truncate`, `user_calendar_feeds` model, and multi-`VEVENT` builder

**Files:**
- Create: `migration/src/m20261118_*_add_user_calendar_feeds.rs`, `src/models/user_calendar_feeds.rs`, `tests/migration/tc_mig_calendar_feeds.rs`
- Modify: [`migration/src/lib.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/migration/src/lib.rs), [`deploy/postgres/harden.sql`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/postgres/harden.sql), [`tests/queue/db_roles.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/tests/queue/db_roles.rs), `tests/migration/mod.rs`, `src/models/_entities/*`, `src/models/mod.rs`, [`src/app.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/app.rs), [`src/services/icalendar.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/icalendar.rs)

- [ ] **Step 1: Write failing unit, migration, and DB-role tests** covering:
  - `icalendar::tests`: `build_calendar_feed` emits RFC 5545 + RFC 7986 headers (`NAME`, `X-WR-CALNAME`, `REFRESH-INTERVAL;VALUE=DURATION:PT6H`, `X-PUBLISHED-TTL:PT6H`), handles empty event lists cleanly, folds multi-byte Vietnamese titles/descriptions to `<= 75` UTF-8 octets with CRLF endings, preserves existing `build_event_ics` behavior, skips `Draft` events defensively, omits `online_url` when `include_online_url = false` (never leaking `online_url` across feed events or sessions), and emits `UID:session-{pid}@{domain}` with `STATUS:CANCELLED` when the parent event is `cancelled`.
  - `tc_mig_calendar_feeds`: verifies `uq_user_calendar_feeds_user_active` allows multiple `revoked` rows per `user_id` while rejecting two `active` rows, verifies `uq_user_calendar_feeds_token_hash`, and verifies `ck_user_calendar_feeds_revoked_fields`.
  - `db_roles`: verifies `app_runtime` is denied `DELETE FROM public.user_calendar_feeds` while permitted `SELECT`, `INSERT`, and `UPDATE`.
- [ ] **Step 2: Generate migration & SeaORM entities; update `harden.sql`, `App::truncate`, `models::user_calendar_feeds`, and `icalendar::build_calendar_feed`.**
- [ ] **Step 3: Run `cargo test --lib services::icalendar`, `cargo test --test mod migration::tc_mig_calendar_feeds`, and `cargo test --test mod queue::db_roles`** and verify green.

### Task 2: Nginx override, Calendar Feed Endpoints (`API-156..160`), and `suspend_in_tx` auto-revoke hook

**Files:**
- Create: `src/services/calendar_feeds.rs`, `src/views/calendar_feeds.rs`, `src/controllers/calendar.rs`, `tests/requests/calendar_feeds.rs`
- Modify: [`deploy/nginx/nginx.conf.template`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/nginx/nginx.conf.template), `src/services/mod.rs`, [`src/services/identity.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/identity.rs), `src/views/mod.rs`, `src/controllers/mod.rs`, [`src/app.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/app.rs), [`tests/requests/mod.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/tests/requests/mod.rs)

- [ ] **Step 1: Write failing integration tests (`tests/requests/calendar_feeds.rs`)** verifying:
  - Static Nginx assertion: [`nginx.conf.template`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/nginx/nginx.conf.template) defines both `location = /api/v1/calendar/events.ics` (`Cache-Control "public, max-age=300"`) and `location = /api/v1/calendar/personal.ics` (`Cache-Control "private, no-store"`) BEFORE `location /api/`, excludes `api-headers.conf` from both, and sets `X-Content-Type-Options "nosniff"` + HSTS on both.
  - `API-156`: returns `text/calendar; charset=utf-8`, `Cache-Control: public, max-age=300`, `X-Content-Type-Options: nosniff`; omits `draft` events and omits `online_url` across all `online`/`hybrid` events; includes recent `cancelled` (`STATUS:CANCELLED`) and `completed` events; respects `?location_type=` filter (`400` on invalid value) and 200-event cap.
  - `API-158` & `API-159` & `API-160`: `GET` returns `status: "none"` initially and never returns raw secret tokens; `POST /rotate` mints 43-char token, returns `personal_feed_url`/`personal_feed_webcal_url` once (`Cache-Control: no-store`), and immediately invalidates the previous token (`403` on `API-157`); `DELETE` revokes in place (`status: "none"`, `403` on `API-157`, idempotent, zero SQL `DELETE`).
  - `API-157`: valid token returns only events where owner has `attendee/registered` or `speaker/approved` (not `pending`/`waitlisted`/`cancelled`), strictly enforces `include_online_url = false` (omits `events.online_url` across all `online`/`hybrid` events, emitting `"Trực tuyến (xem liên kết trong ứng dụng)"` and `URL:{frontend}/events/{event.pid}`), emits scheduled speaker session `VEVENT`s, emits `Cache-Control: private, no-store`, and returns uniform `403 forbidden` for missing, malformed, unknown, or revoked tokens.
  - Auto-revoke: after `identity::suspend_in_tx`, `API-157` returns `403 forbidden` and `user_calendar_feeds.status` is `'revoked'`.
  - Zero secret logging: verify `SafeRequestLog` / tracing output during `API-157` calls never contains the raw token substring.
- [ ] **Step 2: Implement Nginx override, `services::calendar_feeds`, `views::calendar_feeds`, `controllers::calendar`, and `identity::suspend_in_tx` hook.**
- [ ] **Step 3: Run `cargo test --test mod requests::calendar_feeds`, `cargo test --test mod requests::event_calendar_ics`, and `cargo test --test mod requests::admin_users`** and verify green.

### Task 3: Frontend calendar subscription UX (`EventsDiscoveryPage` + `PersonalCalendarSyncCard`)

**Files:**
- Create: `frontend/src/components/events/PersonalCalendarSyncCard.tsx`, `frontend/src/components/events/PersonalCalendarSyncCard.test.tsx`
- Modify: [`frontend/src/types/api.ts`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/types/api.ts), [`frontend/src/lib/api.ts`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/lib/api.ts), [`frontend/src/pages/public/EventsDiscoveryPage.tsx`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/pages/public/EventsDiscoveryPage.tsx), [`frontend/src/pages/me/MyParticipationsPage.tsx`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/pages/me/MyParticipationsPage.tsx), `frontend/src/styles/global.css` (+ discovery page tests)

- [ ] **Step 1: Consult `modern-web-guidance` skill first, then write failing Vitest tests** covering:
  - `EventsDiscoveryPage`: renders `"Đăng ký lịch sự kiện cộng đồng"` bar with `webcal://` anchor and copyable `https://` URL (reflecting active `locationType` filter when selected).
  - `PersonalCalendarSyncCard` on `MyParticipationsPage`: loads status (`API-158`), creates/rotates feed via confirmation `Modal` (`API-159`), displays one-time `webcal://` + copyable `https://` URL without writing to `sessionStorage`/`localStorage`, and revokes via confirmation `Modal` (`API-160`), with **zero** `style={{}}` attributes.
- [ ] **Step 2: Implement TypeScript types, API client functions + `isNonRetryableMutation` entry, `EventsDiscoveryPage` bar, `PersonalCalendarSyncCard`, and CSS rules.**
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

1. **One-time personal token display (`API-159`) + metadata-only status (`API-158`):** Because `user_calendar_feeds` stores only the SHA-256 `token_hash` (never plaintext tokens, matching [`tokens.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/tokens.rs)), `GET /api/v1/me/calendar-feed` cannot re-display a previously issued `?token=` URL; users click `"Đổi liên kết mới"` (`API-159`) if they need a fresh link for another calendar device. Confirm this one-time secret pattern?
2. **Public community feed (`API-156`) 5-minute Nginx cache + 200-event / 90-day past window:** Public feeds show up to 200 upcoming `published` + 90-day `completed`/`cancelled` events (zero `online_url`) with `Cache-Control: public, max-age=300` and `REFRESH-INTERVAL:PT6H`. Are these bounds right?
3. **Query-string token auth (`?token=<43-char>`) with uniform `403 forbidden`:** Query-string auth is required for `webcal://` clients (Google/Apple/Outlook), and both Nginx (`$uri`) and `SafeRequestLog` (`req.uri().path()`) exclude query strings from logs. Returning uniform `403 forbidden` on invalid/revoked/suspended-owner tokens prevents probing. Confirm?
4. **Partial unique index (`uq_user_calendar_feeds_user_active`) + no auto-restore after suspension:** Users have at most one `active` feed at a time while preserving `revoked` audit rows under `REVOKE DELETE`. Suspending (`API-45`) or deactivating (`API-90`) revokes active feeds; reactivating an account requires the user to mint a new feed explicitly. Confirm?
5. **Scheduled speaker session `VEVENT`s (`UID:session-{submission_pid}@`):** Approved speakers with scheduled talk times receive both the parent event `VEVENT` and individual talk slot `VEVENT`s in `personal.ics`. Include these?
