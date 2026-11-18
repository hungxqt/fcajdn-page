# Calendar `.ics` Export and Pre-Event Reminder Emails Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.
>
> **Execution boundary:** This document is a plan only. Do not implement code, run migrations, install dependencies, commit, or deploy until the user reviews this plan and explicitly authorizes execution. Resolve available equivalents of the template's skill names when implementation is requested. Do not modify `docs/SYSTEM_DESIGN.md` or `install.ps1` during planning.

**Goal:** Let visitors and participants export any published/completed/cancelled event as a standards-compliant RFC 5545 `.ics` file (with `online_url` strictly gated to authorized viewers), and automatically send a deduplicated 24-hour pre-event reminder email to confirmed `registered` attendees and `approved` speakers.

**Architecture:** Add a pure-Rust RFC 5545 `VCALENDAR`/`VEVENT` serializer served by `GET /api/v1/events/{event_id}/calendar.ics` (`API-76`) using `OptionalUser` + `policies::can_view_online_url`, paired with an authenticated `fetch` + `Blob` download helper in the SPA (required because JWT auth uses `Authorization: Bearer`, not cookies). For reminders, add a Loco `Task` (`enqueue_event_reminders`) triggered every 5 minutes by the Loco scheduler (`config/*.yaml`), inserting at most one `event.reminder_24h:<event_id>` row into `outbox_events` and fanning out via `OutboxDispatchWorker` + `SendEmailNotificationWorker` under `v1.6` email ownership rules.

**Tech Stack:** Existing Rust 1.95.0, Loco 1.3.1 (Task + Scheduler + Outbox + Mailer), Axum 0.8, SeaORM 2.0, PostgreSQL 17, Tera 2, React 19, TypeScript, Vite, Vitest and Testing Library. Zero new Rust crates and zero new npm packages.

**Spec:** Finding 3 in `docs/superpowers/2026-11-17-feature-recommendations.md` and sections 1–6 below. Baseline references: `docs/SYSTEM_DESIGN.md` §7.4 (`OptionalUser`), §7.10 (`can_view_online_url`), §7.15 (`v1.6` email ownership), §10.1–10.18 (scheduler, outbox, email worker), `AGENTS.md`, `.claude/skills/loco/SKILL.md`, `.claude/skills/loco/doctrine.md` (Task vs. Worker vs. Scheduler), and `docs/UI_DESIGN/DESIGN.md`. All new contracts in this document are **Proposed / Pending review**.

---

## Global constraints

- Follow `AGENTS.md`, `.claude/skills/loco/SKILL.md`, and `.claude/skills/loco/doctrine.md`.
- **“Generate, then edit.”** Use `cargo loco generate task enqueue_event_reminders` and `cargo loco generate migration event_reminder_notifications` (appending at `// inject-above` in `migration/src/lib.rs`) so task and migration wiring are registered cleanly. Never edit already-applied migrations or `_entities/`.
- **“Use the batteries.”** Do not add an external iCalendar crate (`icalendar`, `ics`, etc.): RFC 5545 single-event serialization with CRLF folding and text escaping is ~70 lines of pure, unit-tested Rust with zero dependency risk. Reuse Loco's `scheduler:` config block, `Task` runner, `OutboxDispatchWorker`, and `SendEmailNotificationWorker`.
- **“Fat model, slim controller.”** Keep the controller handler thin; place candidate-event queries on `events::Model`, RFC 5545 formatting in a dedicated domain module (`src/services/icalendar.rs` or `src/models/events.rs`), and reminder orchestration in `src/services/outbox.rs` / `src/services/email_notifications.rs`.
- **Raw SQL migration safety:** Start `MigrationTrait::up` with `SET LOCAL lock_timeout = '5s';` (no manual `BEGIN`/`COMMIT`) and apply updated `CHECK` constraints using `NOT VALID` + `VALIDATE CONSTRAINT`. Notice that if Plan 1 (`m20261801`) has already been applied when implementing this plan, the `CHECK` lists must preserve Plan 1's types (`speaker_submission.*`, `event.cancelled`, `event.schedule_changed`) alongside `event.reminder_24h` / `event_reminder_24h`! Always inspect the latest `ck_outbox_events_type` and `ck_email_notifications_type` definitions in `migration/src/` right before writing the migration.
- **Strict `online_url` privacy across `.ics` and email:**
  - **In `.ics` (`API-76`):** `online_url` is included **only** when `OptionalUser` resolves to an active `Admin`, `attendee/registered`, or `speaker/approved` for that event (`policies::can_view_online_url == true`). Every `API-76` response sets `Cache-Control: private, no-store`, `Vary: Authorization`, and `X-Content-Type-Options: nosniff`.
  - **In `event_reminder_24h` email:** Never embed `online_url` in email subject, plain text, or HTML (consistent with `src/mailers/event_notifications.rs:6`); link confirmed participants to `{FRONTEND_URL}/events/{event_pid}` / `{FRONTEND_URL}/me/participations`.
- **Bearer-aware SPA download:** Because the SPA stores access tokens in session/memory storage and attaches `Authorization: Bearer <token>` via `fetch` (`frontend/src/lib/api.ts:151`), never use a bare `<a href="/api/v1/events/.../calendar.ics">` link (which would omit the `Authorization` header and downgrade signed-in attendees to guest `.ics` files). Always fetch via `Authorization`-aware `fetch` → `Blob` → `URL.createObjectURL` → `<a download>` → `URL.revokeObjectURL`.
- Future verification commands before completion: `cargo fmt --all`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `npm.cmd --prefix frontend run lint`, `npm.cmd --prefix frontend test`, and `npm.cmd --prefix frontend run build`.

---

## 1. Verified baseline and scope

Inspected on 2026-11-17. Recheck before implementation.

| Existing file | Relevant current behavior |
|---|---|
| `src/tasks/complete_past_events.rs` & `src/app.rs` (`register_tasks`) | Canonical Loco `Task` pattern (`TaskInfo` + `run`), wired in `App::register_tasks` and scheduled in `config/{development,production}.yaml`. |
| `config/development.yaml` & `config/production.yaml` | `scheduler.jobs` runs `complete_past_events` every 10m and sweeps every 1m (`cargo loco start --all` or `cargo loco scheduler`). Production CSP sets `default-src 'self'; connect-src 'self' <STORAGE_PUBLIC_ORIGIN>; img-src 'self' blob:`. |
| `src/extractors/current_user.rs` | `OptionalUser` returns `Ok(OptionalUser(None))` when `AUTHORIZATION` header is absent, and validates JWT + `token_version` + `AccountStatus::Active` when present (never silently downgrading a bad/revoked token!). |
| `src/authz/policies.rs` (`can_view_online_url`, lines 60–68) | Authorizes `online_url` exclusively for active `Admin`, `("attendee", "registered")`, and `("speaker", "approved")`. |
| `src/services/events.rs` (`get_for_viewer`, lines 825–904) | Loads an event + viewer participation context; rejects `draft` for non-admins. |
| `src/services/outbox.rs` & `src/services/email_notifications.rs` | Keyset fan-out (`fanout_cursor`, `fanout_upper_bound`) and pre-SMTP recheck (`recheck_and_render`) honoring `v1.6` `require_email_ownership_for_event_emails`. |
| `frontend/src/lib/api.ts` | Attaches `Authorization: Bearer ${token}` on same-origin `/api/*` requests; parses `ErrorDetailBody` on errors. |
| `frontend/src/pages/public/EventDetailPage.tsx` & `frontend/src/pages/me/MyParticipationsPage.tsx` | Event detail header/sidebar and user's confirmed registrations / approved submissions list; neither currently offers `.ics` export. |

### Proposed product defaults (for user review)

1. **API numbering (`API-76`):** Following `API-01..69` (`main`), `API-70..72` (`2026-11-17-ticket-check-in.md`), and `API-73..75` (Plan 2), `.ics` export is allocated **`API-76`** (`GET /api/v1/events/{event_id}/calendar.ics`). Verify the live API registry immediately before implementation.
2. **Draft vs. Cancelled `.ics` behavior:**
   - `draft` events return `404 not_found` on `API-76` (even for Admins, matching `API-16` public program semantics — drafts are unpublished working copies).
   - `published` and `completed` events export `STATUS:CONFIRMED`.
   - `cancelled` events remain exportable with `STATUS:CANCELLED` (`METHOD:PUBLISH`) so participants who previously imported the `.ics` can re-import to mark the calendar slot cancelled (with `online_url` always omitted on cancelled events).
3. **24-hour reminder window (`(now + 1h, now + 24h]`):**
   - `reminder_lead_hours = 24` and `reminder_min_lead_minutes = 60` in `settings.notifications` (`config/*.yaml`), with scheduler running `enqueue_event_reminders` every `5 minutes`.
   - Why the 60-minute lower bound: prevents sending a "24-hour reminder" if an event was published <60 minutes before start or if a long scheduler outage recovers right as the event begins.
   - Pre-SMTP guard: if an individual email is delayed in retry backoff until `now >= event.starts_at`, `recheck_and_render` skips it with `skipped_reason = "event_already_started"` so reminders are never delivered after the event starts.
4. **At-most-once reminder per event (`event.reminder_24h:<event_id>`):** Each published event emits at most one 24-hour reminder batch to confirmed `attendee/registered` and `speaker/approved` participants (`dedupe_key = event.reminder_24h:<event_id>`). Transactional delivery: does not require marketing `event_published` opt-in, includes no unsubscribe link, and skips any user who cancelled/withdrew before SMTP (`participation_status_changed`).

---

## 2. RFC 5545 `.ics` contract (`API-76`)

### 2.1. Endpoint & HTTP headers

- **Route:** `GET /api/v1/events/{event_id}/calendar.ics` (`API-76`, registered in `src/controllers/events.rs`).
- **Extractor:** `OptionalUser(viewer)`.
  - No `Authorization` header → guest export (`online_url` redacted).
  - Valid `Authorization` header for active `Admin`, `attendee/registered`, or `speaker/approved` on `event_id` (and `event.status != 'cancelled'`) → authorized export (`online_url` included).
  - Invalid/expired/revoked JWT → `401 unauthorized`; suspended user → `403 account_suspended` (existing `OptionalUser` behavior, never silently downgrading).
- **Response headers (`200 OK`):**
  - `Content-Type: text/calendar; charset=utf-8`
  - `Content-Disposition: attachment; filename="event-<event.pid>.ics"`
  - `Cache-Control: private, no-store`
  - `Vary: Authorization`
  - `X-Content-Type-Options: nosniff`

### 2.2. Wire format & escaping rules (`src/services/icalendar.rs`)

1. **Line endings & folding (RFC 5545 §3.1):**
   - Every content line ends with `\r\n` (CRLF).
   - Lines exceeding **75 octets** (UTF-8 bytes, excluding `\r\n`) are folded by inserting `\r\n ` (CRLF + single ASCII space `0x20`), splitting strictly on UTF-8 character boundaries (`str::is_char_boundary`) so multi-byte Vietnamese UTF-8 code points are never split mid-sequence!
2. **Property value escaping (RFC 5545 §3.3.11 `TEXT`):**
   - Escape `\` → `\\`, `;` → `\;`, `,` → `\,`, `\r\n` / `\r` / `\n` → literal `\n` (`0x5C 0x6E`), and strip ASCII control characters `0x00..=0x08`, `0x0B..=0x1F`, `0x7F` to prevent property-line injection!
3. **Properties emitted:**
   - `BEGIN:VCALENDAR`
   - `VERSION:2.0`
   - `PRODID:-//Event Platform//Event Calendar//VI`
   - `CALSCALE:GREGORIAN`
   - `METHOD:PUBLISH`
   - `BEGIN:VEVENT`
   - `UID:event-<event.pid>@<settings.mail.domain>`
   - `DTSTAMP:<now in YYYYMMDDTHHMMSSZ>`
   - `DTSTART:<event.starts_at in UTC YYYYMMDDTHHMMSSZ>`
   - `DTEND:<event.ends_at in UTC YYYYMMDDTHHMMSSZ>`
   - `SEQUENCE:<0 or event.schedule_revision if present>`
   - `STATUS:CONFIRMED` (for `published`/`completed`) or `STATUS:CANCELLED` (for `cancelled`)
   - `SUMMARY:<escaped event.title>`
   - `LOCATION:<escaped location string>`:
     - `in_person`: joined non-empty `venue_name` and `venue_address` (`"venue_name, venue_address"`).
     - `online`: `online_url` when authorized and non-cancelled; otherwise `"Trực tuyến (xem liên kết trong ứng dụng)"`.
     - `hybrid`: joined non-empty `venue_name` and `venue_address` (physical venue always in `LOCATION`).
   - `DESCRIPTION:<escaped description block>`:
     - Event `description`, event timezone note (`Múi giờ sự kiện: <event.timezone>`), canonical event page link (`{FRONTEND_URL}/events/{event.pid}`), and—**only** when authorized and `event.status != 'cancelled'` and `online_url` is present—`Liên kết trực tuyến: <online_url>`.
   - `URL:<{FRONTEND_URL}/events/{event.pid}>` (unfolded raw URI before RFC 5545 line folding, never `online_url` so meeting credentials aren't auto-scraped by URL previewers).
   - `END:VEVENT`
   - `END:VCALENDAR`

---

## 3. 24-Hour Reminder Task, Outbox, and Worker contracts

### 3.1. Schema & configuration

Additive raw SQL migration (`event_reminder_notifications`):

```sql
SET LOCAL lock_timeout = '5s';

-- Include all existing types present in migration/src/ at implementation time plus 'event.reminder_24h'
ALTER TABLE outbox_events DROP CONSTRAINT ck_outbox_events_type;
ALTER TABLE outbox_events
  ADD CONSTRAINT ck_outbox_events_type CHECK (
    event_type IN (
      'event.published',
      'event.reminder_24h',
      'attendee_application.received',
      'attendee_application.reviewed',
      'waitlist.joined',
      'waitlist.promoted',
      'speaker_fallback.unavailable'
      -- + Plan 1 types ('event.cancelled', 'event.schedule_changed', 'speaker_submission.*') if Plan 1 is applied first
    )
  ) NOT VALID;
ALTER TABLE outbox_events VALIDATE CONSTRAINT ck_outbox_events_type;

ALTER TABLE outbox_events DROP CONSTRAINT ck_outbox_events_fanout_bound;
ALTER TABLE outbox_events
  ADD CONSTRAINT ck_outbox_events_fanout_bound CHECK (
    event_type NOT IN (
      'event.published',
      'event.reminder_24h'
      -- + 'event.cancelled', 'event.schedule_changed' if Plan 1 is applied first
    )
    OR fanout_upper_bound IS NOT NULL
  ) NOT VALID;
ALTER TABLE outbox_events VALIDATE CONSTRAINT ck_outbox_events_fanout_bound;

ALTER TABLE email_notifications DROP CONSTRAINT ck_email_notifications_type;
ALTER TABLE email_notifications
  ADD CONSTRAINT ck_email_notifications_type CHECK (
    notification_type IN (
      'event_published',
      'event_reminder_24h',
      'attendee_application_received',
      'attendee_application_reviewed',
      'waitlist_joined',
      'waitlist_promoted',
      'speaker_fallback_unavailable'
      -- + Plan 1 types if Plan 1 is applied first
    )
  ) NOT VALID;
ALTER TABLE email_notifications VALIDATE CONSTRAINT ck_email_notifications_type;
```

Configuration additions in `config/{development,test,test_queue,production}.yaml` and `src/settings.rs`:
- `settings.notifications.reminder_lead_hours: 24` (boot validation `1..=168`)
- `settings.notifications.reminder_min_lead_minutes: 60` (boot validation `5..=1440`, and `< reminder_lead_hours * 60`)
- `scheduler.jobs.enqueue_event_reminders`:
  ```yaml
  enqueue_event_reminders:
    run: "enqueue_event_reminders"
    schedule: "run every 5 minutes"
  ```

### 3.2. Task `enqueue_event_reminders` (`src/tasks/enqueue_event_reminders.rs`)

1. Select up to `100` candidate event IDs (`ORDER BY e.starts_at ASC, e.id ASC`) matching:
   ```sql
   SELECT e.id
     FROM events e
    WHERE e.status = 'published'
      AND e.starts_at >  now() + make_interval(mins  => $1::integer)
      AND e.starts_at <= now() + make_interval(hours => $2::integer)
      AND NOT EXISTS (
        SELECT 1 FROM outbox_events o
         WHERE o.dedupe_key = 'event.reminder_24h:' || e.id::text
      )
    ORDER BY e.starts_at ASC, e.id ASC
    LIMIT 100
   ```
2. For each candidate `event_id`:
   - Start `begin_locking_tx(&ctx.db)`, lock `events` row `FOR UPDATE`, re-check `status == 'published'` and the `(min_lead, lead_hours]` time window against Postgres `now()`.
   - Insert into `outbox_events`:
     - `event_type = 'event.reminder_24h'`
     - `aggregate_type = 'event'`, `aggregate_id = event.id`
     - `dedupe_key = 'event.reminder_24h:<event.id>'`
     - `payload = jsonb_build_object('event_pid', event.pid::text)`
     - `fanout_upper_bound = (SELECT COALESCE(max(id), 0) FROM event_participations WHERE event_id = event.id)`
     - `ON CONFLICT (dedupe_key) DO NOTHING RETURNING id`
   - Commit transaction; if `Some(outbox_id)` was inserted, call `outbox::enqueue_after_commit(ctx, outbox_id)`.
3. Log structured summary: `tracing::info!(task = "enqueue_event_reminders", scanned = ..., inserted = ..., "enqueue_event_reminders finished")`.

### 3.3. Fan-out & pre-SMTP recheck

- **Fan-out (`OutboxDispatchWorker` / `src/services/outbox.rs`):**
  - Early-exit guard: if `events.status != 'published'` or `events.starts_at <= now()`, return `BatchStep::Done` (completing the outbox row cleanly without creating stale email rows).
  - Keyset batch over `event_participations p JOIN users u ON u.id = p.user_id` (`p.event_id = $event_id AND p.id > $fanout_cursor AND p.id <= $fanout_upper_bound ORDER BY p.id ASC LIMIT $fanout_batch_size`):
    - Participation filter: `(p.participation_type = 'attendee' AND p.status = 'registered') OR (p.participation_type = 'speaker' AND p.status = 'approved')`.
    - User filter: `u.status = 'active' AND u.email_verified_at IS NOT NULL AND (NOT $require_ownership OR u.email_ownership_verified_at IS NOT NULL)`.
    - Per-recipient `dedupe_key`: `event_reminder_24h:<event.id>:<user_id>`.
- **Pre-SMTP `recheck_and_render` (`src/services/email_notifications.rs`):**
  - Event is `published` (else `SKIP_EVENT_NOT_PUBLISHED`).
  - `event_starts_at > now()` (else `Skip("event_already_started")`).
  - User is `active`, email-verified, and passes `v1.6` `require_email_ownership_for_event_emails`.
  - User still holds `attendee/registered` or `speaker/approved` on `event_id` (else `Skip("participation_status_changed")`).
  - Renders `src/mailers/event_notifications/event_reminder_24h/{subject,text,html}.t`:
    - Subject: `Nhắc lịch sự kiện sắp diễn ra: {{ event.title }}`
    - Body: greeting, event title, formatted `starts_at_local` and `ends_at_local` in `event.timezone`, `location_label`, physical `venue_name` / `venue_address` when present, and links to `{FRONTEND_URL}/events/{event_pid}` and `{FRONTEND_URL}/me/participations` (noting online joining links are available inside the app for online/hybrid events; never rendering `online_url` or an unsubscribe link).

---

## 4. User interface

1. **Authenticated `.ics` download helper (`frontend/src/lib/calendarIcs.ts`):**
   - `downloadEventIcs(eventId: string, signal?: AbortSignal): Promise<void>`
   - Calls `fetch('/api/v1/events/' + encodeURIComponent(eventId) + '/calendar.ics', { headers })`, attaching `Authorization: Bearer ${token}` when `getAccessToken()` is non-empty.
   - On `401`, invokes `unauthorizedHandler` (if token was sent) and throws `ApiError`; on other non-2xx JSON errors, parses `ErrorDetailBody` and throws `ApiError`.
   - On `200`, validates `Content-Type` starts with `text/calendar`, creates a `Blob`, generates an object URL (`URL.createObjectURL(blob)`), triggers `<a href={blobUrl} download={`event-${eventId}.ics`}>`, removes the anchor, and schedules `URL.revokeObjectURL(blobUrl)`.
2. **Event Detail Page (`frontend/src/pages/public/EventDetailPage.tsx`):**
   - Add a secondary action button `"Thêm vào lịch (.ics)"` (with `Calendar` / `Download` icon from `lucide-react` and `loading` guard while downloading) in the event detail sidebar/actions card for `published`, `completed`, and `cancelled` events.
   - Surface download errors inline via existing `actionError` `<Alert tone="destructive">`.
3. **My Participations Page (`frontend/src/pages/me/MyParticipationsPage.tsx`):**
   - On `registered` attendee rows and `approved` speaker rows whose event is `published`, add a compact `"Tải lịch (.ics)"` button using `downloadEventIcs(row.event.id)` with per-row loading state so confirmed participants can export their personalized `.ics` (containing `online_url` for online/hybrid events) in one click.

---

## 5. File and interface map

Paths below are planned changes, not edits made during planning.

| Action | Path | Responsibility |
|---|---|---|
| Create | `src/services/icalendar.rs` (wired in `src/services/mod.rs`) | Pure RFC 5545 `build_event_ics` serializer, UTF-8-safe 75-octet CRLF folding, and `TEXT` escaping + unit tests. |
| Modify | `src/controllers/events.rs`, `src/services/events.rs` | `API-76` (`GET /api/v1/events/{event_id}/calendar.ics`) handler, `OptionalUser` + `can_view_online_url` check, and response headers. |
| Create | `migration/src/m20261803_000001_event_reminder_notifications.rs` *(or generator timestamp)* | Expand `ck_outbox_events_type`, `ck_outbox_events_fanout_bound`, and `ck_email_notifications_type` for `event.reminder_24h` / `event_reminder_24h`. |
| Modify | `migration/src/lib.rs`, `config/{development,test,test_queue,production}.yaml`, `src/settings.rs` | Wire migration, add `reminder_lead_hours` & `reminder_min_lead_minutes` settings + validation, and add `enqueue_event_reminders` scheduler job. |
| Create | `src/tasks/enqueue_event_reminders.rs` (wired in `src/tasks/mod.rs` & `src/app.rs`) | Scheduled Loco task scanning `(now + min_lead, now + lead_hours]` published events and inserting deduplicated `event.reminder_24h` outbox rows. |
| Modify | `src/models/{outbox_events.rs, email_notifications.rs}`, `src/services/{outbox.rs, email_notifications.rs}`, `src/workers/outbox_dispatch.rs` | Outbox/email constants, keyset participant fan-out, and pre-SMTP `event_already_started` / `participation_status_changed` rechecks. |
| Modify | `src/mailers/event_notifications.rs` + create `src/mailers/event_notifications/event_reminder_24h/{subject,text,html}.t` | `EventReminderMail` struct, Tera builder, HTML-escaping and no-`online_url` unit tests. |
| Create | `frontend/src/lib/calendarIcs.ts`, `frontend/src/lib/__tests__/calendarIcs.test.ts` | Authenticated `.ics` fetch + Blob download helper and unit tests. |
| Modify | `frontend/src/pages/public/EventDetailPage.tsx`, `frontend/src/pages/me/MyParticipationsPage.tsx`, `frontend/src/components/__tests__/CalendarIcsExport.test.tsx` | `.ics` export buttons, loading/error UX, and component tests. |
| Create | `tests/requests/event_calendar_ics.rs`, `tests/tasks/enqueue_event_reminders.rs`, `tests/workers/event_reminder_notifications.rs` | HTTP privacy/RFC-5545 request tests, task window/idempotency tests, and worker delivery/skip tests. |

---

## 6. Implementation tasks

Each task is a self-contained red/green vertical slice. Do not execute until authorized.

### Task 1: Pure-Rust RFC 5545 `.ics` serializer & `API-76` endpoint

**Files:** Create `src/services/icalendar.rs`, `tests/requests/event_calendar_ics.rs`; modify `src/services/mod.rs`, `src/services/events.rs`, `src/controllers/events.rs`, `tests/requests/mod.rs`.

- [ ] Write failing unit tests in `src/services/icalendar.rs` proving:
  - Every line ends with `\r\n` and no unfolded physical line exceeds 75 UTF-8 bytes (`line.as_bytes().len() <= 75`).
  - Long Vietnamese UTF-8 titles/descriptions (`"Sự kiện chia sẻ kỹ thuật Rust & PostgreSQL chuyên sâu tại Đà Nẵng..."`) fold cleanly on character boundaries and unfold back to the exact original UTF-8 text without replacement characters.
  - Special characters `\`, `;`, `,`, `\r\n`, `\n`, and control characters in `title`, `description`, `venue_name`, and `venue_address` cannot inject a fake `.ics` property (e.g., `title = "Talk\r\nATTENDEE:mailto:evil@example.test"` escapes `\r\n` to literal `\n`).
  - `STATUS:CONFIRMED` vs `STATUS:CANCELLED` and `DTSTART`/`DTEND` UTC `Z` formatting (`20261220T020000Z`).
- [ ] Write failing HTTP request tests in `tests/requests/event_calendar_ics.rs` asserting:
  - `draft` event returns `404` for guests, users, and Admins.
  - `online` and `hybrid` published event:
    - Guest, `attendee/pending`, `attendee/waitlisted`, `attendee/rejected`, `attendee/cancelled`, and `speaker/pending` receive `200 text/calendar; charset=utf-8` (`Cache-Control: private, no-store`, `Vary: Authorization`, `Content-Disposition: attachment`) whose unfolded body **does not** contain `online_url`.
    - Confirmed `attendee/registered`, `speaker/approved` (same event), and active `Admin` receive `200` whose unfolded `DESCRIPTION` (and `LOCATION` for `online`) **does** contain `online_url`.
  - `cancelled` event returns `STATUS:CANCELLED` and **omits** `online_url` even for formerly `registered` attendees.
  - Invalid Bearer token returns `401`; suspended user token returns `403`.
- [ ] Implement `src/services/icalendar.rs` and `API-76` in `src/services/events.rs` + `src/controllers/events.rs`. Run `cargo test icalendar` and `cargo test event_calendar_ics` until green.

### Task 2: Migration, settings, and `event_reminder_24h` mailer templates

**Files:** Create `migration/src/m20261803_000001_event_reminder_notifications.rs`, `src/mailers/event_notifications/event_reminder_24h/{subject,text,html}.t`; modify `migration/src/lib.rs`, `src/settings.rs`, `config/{development,test,test_queue,production}.yaml`, `src/models/{outbox_events.rs, email_notifications.rs}`, `src/mailers/event_notifications.rs`.

- [ ] Generate/create the additive migration expanding `ck_outbox_events_type`, `ck_outbox_events_fanout_bound`, and `ck_email_notifications_type` (preserving all previously applied notification types!), wire in `migration/src/lib.rs`, and run `cargo loco db migrate`.
- [ ] Add `reminder_lead_hours` (`24`) and `reminder_min_lead_minutes` (`60`) to `NotificationSettings` (`src/settings.rs`) with boot-time range validation and config entries in all 4 `config/*.yaml` files.
- [ ] Write failing unit tests in `src/models/{outbox_events.rs, email_notifications.rs}` and `src/mailers/event_notifications.rs` verifying:
  - Dedupe keys `event.reminder_24h:7` and `event_reminder_24h:7:42`.
  - `build_event_reminder_24h`: formats `starts_at_local` and `ends_at_local` in `event.timezone`, escapes HTML in `html.t`, strips `\r`/`\n` in `subject.t`, links `/events/<pid>` and `/me/participations`, and contains neither `online_url` nor `unsubscribe`.
- [ ] Implement the constants, settings, templates, and mailer builder until `cargo test --lib` passes.

### Task 3: Outbox dispatch, pre-SMTP recheck, and scheduled `enqueue_event_reminders` task

**Files:** Create `src/tasks/enqueue_event_reminders.rs`, `tests/tasks/enqueue_event_reminders.rs`, `tests/workers/event_reminder_notifications.rs`; modify `src/tasks/mod.rs`, `src/app.rs`, `config/{development,production}.yaml`, `src/services/{outbox.rs, email_notifications.rs}`, `src/workers/outbox_dispatch.rs`, `tests/tasks/mod.rs`, `tests/workers/mod.rs`.

- [ ] Generate task scaffolding via `cargo loco generate task enqueue_event_reminders` and verify registration in `src/app.rs` (`cargo loco scheduler --list` after adding to `config/{development,production}.yaml`).
- [ ] Write failing task & worker integration tests asserting:
  1. `enqueue_event_reminders` selects **only** `published` events with `now + 60m < starts_at <= now + 24h`:
     - Skips `draft`, `cancelled`, and `completed` events.
     - Skips `published` events starting in `30 minutes` (`<= 60m` lower bound) and events starting in `25 hours` (`> 24h` upper bound).
     - Running the task twice back-to-back (or concurrently) inserts **exactly 1** `outbox_events` row (`event.reminder_24h:<id>`).
  2. Outbox fan-out creates `email_notifications` rows **only** for `attendee/registered` and `speaker/approved` participants (`u.status = 'active'`, `email_verified_at IS NOT NULL`, honoring `v1.6` `require_email_ownership_for_event_emails`), excluding `pending`, `waitlisted`, `rejected`, `cancelled`, and `withdrawn` rows.
  3. Pre-SMTP `recheck_and_render`:
     - Skips with `event_not_published` if the event was cancelled after the outbox ran.
     - Skips with `event_already_started` if `starts_at <= now()` by the time the worker claims the email.
     - Skips with `participation_status_changed` if the attendee cancelled or speaker withdrew after the outbox ran.
     - Delivers regardless of `notification_preferences.event_published` (`false` opt-in user still receives reminder for an event they are confirmed to attend!).
- [ ] Implement the task, fan-out branch, and pre-SMTP recheck. Run `cargo test enqueue_event_reminders`, `cargo test event_reminder_notifications`, and `cargo loco scheduler --list`.

### Task 4: Frontend `.ics` download helper & UI integration

**Files:** Create `frontend/src/lib/calendarIcs.ts`, `frontend/src/lib/__tests__/calendarIcs.test.ts`, `frontend/src/components/__tests__/CalendarIcsExport.test.tsx`; modify `frontend/src/pages/public/EventDetailPage.tsx`, `frontend/src/pages/me/MyParticipationsPage.tsx`, `frontend/src/pages/admin/AdminNotificationsPage.tsx` (if notification type label list already exists, add `event_reminder_24h`: `"Nhắc lịch sự kiện (24h)"`).

- [ ] Write failing unit & component tests verifying:
  - `downloadEventIcs` sends `Authorization: Bearer <token>` when authenticated, omits `Authorization` when guest, creates & revokes the `Blob` URL cleanly, triggers `<a download="event-<id>.ics">`, and surfaces structured `ApiError` messages on failure.
  - `EventDetailPage` renders `"Thêm vào lịch (.ics)"`, disables it while in flight to prevent double downloads, and shows an inline error alert if download fails.
  - `MyParticipationsPage` renders `"Tải lịch (.ics)"` on `registered` attendee cards and `approved` speaker cards for `published` events, and hides it on `pending`, `waitlisted`, `rejected`, and `cancelled` rows.
- [ ] Implement `calendarIcs.ts` and the buttons in `EventDetailPage.tsx` and `MyParticipationsPage.tsx`. Run `npm.cmd --prefix frontend test -- calendarIcs CalendarIcsExport`, `npm.cmd --prefix frontend run lint`, and `npm.cmd --prefix frontend run build`.

### Task 5: Operational monitoring, documentation sync, and full verification

**Files:** Modify `deploy/monitoring/queries.sql`, `docs/SYSTEM_DESIGN.md` (only when implementation is authorized), `docs/runbooks/go-live-checklist.md`.

- [ ] Add an informational/alerting query to `deploy/monitoring/queries.sql` checking for `published` events in `(now() + interval '1 hour', now() + interval '23 hours')` that still lack an `event.reminder_24h:<id>` outbox row (detecting if the scheduler process stopped running!).
- [ ] Update `docs/SYSTEM_DESIGN.md` and `docs/runbooks/go-live-checklist.md` (verifying `cargo loco scheduler --list` includes `enqueue_event_reminders`).
- [ ] Run the full verification suite and report actual results:

```powershell
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo loco scheduler --list
npm.cmd --prefix frontend run lint
npm.cmd --prefix frontend test
npm.cmd --prefix frontend run build
```

---

## 7. Completion criteria & review questions for user

### Completion checklist (for future implementation)
- [ ] `API-76` (`GET /api/v1/events/{event_id}/calendar.ics`) emits valid RFC 5545 CRLF-folded `.ics` files, gating `online_url` strictly via `OptionalUser` + `policies::can_view_online_url` with `Cache-Control: private, no-store` and `Vary: Authorization`.
- [ ] SPA downloads `.ics` via Bearer-authenticated `fetch` + `Blob` so confirmed attendees and approved speakers receive their authorized `.ics` without leaking tokens in query strings.
- [ ] `enqueue_event_reminders` runs idempotently via the Loco scheduler, creating at most one `event.reminder_24h:<id>` outbox row per event in `(now + 1h, now + 24h]` and fanning out only to confirmed `registered` attendees and `approved` speakers under `v1.6` email ownership policy.
- [ ] Delayed reminder emails never send after `event.starts_at` (`event_already_started` skip) or after cancellation/withdrawal.

### Design choices to confirm during your review
1. **Reminder window (`(now + 1h, now + 24h]`):** Does a single 24-hour reminder window (skipping events published <1 hour before start) fit your events well, or would you also want a second closer reminder (e.g. 1 hour before start)?
2. **Transactional vs. opt-out preference for reminders:** Keep `event_reminder_24h` transactional for confirmed `registered` attendees and `approved` speakers (so registrants with `event_published = false` still receive reminders for events they actively signed up for), or add a separate `event_reminder` toggle in `notification_preferences`?
3. **Cancelled event `.ics`:** Allow exporting `STATUS:CANCELLED` `.ics` files on cancelled events (with `online_url` stripped) so users can update external calendars, or return `409` on cancelled events?
