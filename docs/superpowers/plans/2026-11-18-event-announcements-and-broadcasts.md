# Targeted Organizer Event Announcements and Participant Broadcasts Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.
>
> **Execution boundary:** This document is a plan only. Do not implement code, run migrations, install dependencies, commit, or deploy until the user reviews this plan and explicitly authorizes execution. Resolve available equivalents of the template's skill names when implementation is requested. Do not modify `docs/SYSTEM_DESIGN.md`, `install.ps1`, or `docs/superpowers/plans/2026-11-17-ticket-check-in.md` during planning.

**Goal:** Enable organizers (Admins) to compose and broadcast targeted announcements—both by transactional email and via an in-app participant feed—to confirmed event participants (`confirmed_all`, `registered_attendees`, or `approved_speakers`) on `published` and `completed` events, with per-event anti-spam rate limiting, append-only auditability, and per-announcement delivery telemetry.

**Architecture:**
1. **Append-Only Persistence & Outbox Fan-Out (`API-102`):** Store organizer broadcasts in an append-only `event_announcements` table (`ON DELETE RESTRICT` to `events` and `users`, `ON DELETE SET NULL` to `outbox_events`, `REVOKE UPDATE, DELETE ON event_announcements FROM app_runtime;` in `deploy/postgres/harden.sql`). Under `events FOR UPDATE` → `users FOR SHARE`, validate `event.status IN ('published', 'completed')`, enforce configurable per-event anti-spam limits (`max_per_event_24h = 3`, `min_interval_seconds = 300`), and atomically insert `outbox_events` (`event_type = 'event.announcement'`, `aggregate_type = 'event_announcement'`, `aggregate_id = announcement.id`, `dedupe_key = "event.announcement:<announcement_id>"`, `fanout_upper_bound = COALESCE(max(event_participations.id), 0)`) + `event_announcements` in one transaction without requiring `UPDATE` privileges on `event_announcements`.
2. **Keyset Delivery & Pre-SMTP Recheck:** Extend `OutboxDispatchWorker` (`fan_out_event_announcement`) to keyset-batch over `event_participations` matching the announcement's `audience` under `v1.6` `require_email_ownership_for_event_emails`, inserting `email_notifications` rows (`dedupe_key = "event_announcement:<announcement_id>:<user_id>"`). In `recheck_and_render`, permit `event_status IN ('published', 'completed')` (so post-event thank-you, slide, or recording broadcasts deliver on `completed` events while `cancelled` events skip cleanly), re-verify live audience membership, escape every `subject`/`body` line via Tera `| escape_html`, and never embed `events.online_url`.
3. **Admin Delivery History (`API-103`) & Participant In-App Feed (`API-104`):** Expose paginated Admin history with single-query batch-aggregated delivery `StatusCounts` (`API-103`) on `AdminEventDetailPage.tsx`, and a role-scoped `CurrentUser` announcement feed (`API-104`) rendered via `SafeMarkdown` on `EventDetailPage.tsx` for confirmed participants and Admins (`403 announcement_ineligible` for non-participants, `pending`, or `waitlisted` users).

**Tech Stack:** Existing Rust 1.95.0, Loco 1.3.1, Axum 0.8, SeaORM 2.0, PostgreSQL 17, Tera 2, React 19, TypeScript, Vite, Vitest and Testing Library. Zero new Rust crates, zero new npm packages, zero new background workers or cron jobs.

**Spec:** Wave 3 Finding 15 (Rank #1 / item 14 in Wave 3 discovery, shifted +1 after Finding 14 `Admin Manual Email Dispatch` `API-98..101` in `docs/superpowers/2026-11-17-feature-recommendations.md`) and sections 1–6 below. Baseline references: `migration/src/m20261803_000001_event_reminder_notifications.rs`, `src/models/{outbox_events,email_notifications}.rs`, `src/services/{events,outbox,email_notifications,admin_notifications}.rs`, `src/mailers/event_notifications.rs`, `deploy/postgres/{roles,harden}.sql`, `docs/superpowers/plans/2026-11-17-event-banners-and-safe-markdown.md`, `AGENTS.md`, and `.claude/skills/loco/{SKILL,doctrine}.md`. All new contracts in this document are **Proposed / Pending review**.

---

## Global constraints

- Follow `AGENTS.md`, `.claude/skills/loco/SKILL.md`, and `.claude/skills/loco/doctrine.md`.
- **“Generate, then edit.”** Generate scaffolding via:
  - `cargo loco generate model event_announcements audience:string! subject:string! body:text! event:references` (or `cargo loco generate migration add_event_announcements`)
  - `cargo loco generate controller announcements --api`
  Replace the generated migration SQL with §2.1 before running `cargo loco db migrate` and `cargo loco db entities`, register the migration at `// inject-above` in `migration/src/lib.rs`, wire routes in `src/app.rs`, and never hand-edit `src/models/_entities/` or already-applied migrations (`m2022*`..`m20261805*` or `m20261117_150421_add_event_tickets_and_check_ins`).
- **“Use the batteries.”** Add zero Rust crates and zero npm packages. Reuse `OutboxDispatchWorker`, `SendEmailNotificationWorker`, `EventNotificationMailer`, `RequireAdmin`, `CurrentUser`, `ValidJson`, `ValidQuery`, `PageParams`, `begin_locking_tx`, and typed `AppSettings` (`settings.announcements`).
- **“Fat model, slim controller.”** Place `AnnouncementAudience`, `Validatable` rules, per-event cooldown/24h window SQL, atomic `outbox_events` + `event_announcements` insertion, paginated feed queries, and batch `email_notifications` status aggregation on `src/models/event_announcements.rs`; keep locking + post-commit `outbox::enqueue_after_commit` orchestration thin in `src/services/announcements.rs` and HTTP translation thin in `src/controllers/announcements.rs`.
- **Draft deletion (`API-33`) + append-only `ON DELETE RESTRICT` + `REVOKE UPDATE, DELETE` invariants (CRITICAL):**
  1. **Why `event_id REFERENCES events(id) ON DELETE RESTRICT` never blocks `API-33` (`events::delete`):** `API-102` creates announcements **only** when `event.status IN ('published', 'completed')` (never on `draft` or `cancelled`), `events` never transition backward to `draft`, and `src/services/events.rs::delete` (`API-33`, line 558) hard-deletes **only** `draft` events (`g.status == EventStatus::Draft`). Therefore a `draft` event has `0` `event_announcements` rows by invariant, `API-33` never encounters an FK conflict, and `published`/`completed`/`cancelled` announcements remain immutable!
  2. **Append-only runtime privilege & `purge_history` compatibility:** Add `REVOKE UPDATE, DELETE ON event_announcements FROM app_runtime;` in `deploy/postgres/harden.sql`. To link `event_announcements.outbox_event_id` and `outbox_events.aggregate_id` **without** `UPDATE` on `event_announcements`, allocate `announcement_id` via `SELECT nextval(pg_get_serial_sequence('event_announcements', 'id'))`, `INSERT INTO outbox_events` first (`RETURNING id`), and `INSERT INTO event_announcements` with both `id` and `outbox_event_id` inside the same transaction. When `purge_history` (`src/tasks/purge_history.rs:43`) later deletes aged `processed` `outbox_events` rows as `app_runtime`, PostgreSQL executes the `ON DELETE SET NULL` FK referential trigger under the table owner's (`app_owner`) security context, cleanly nulling `event_announcements.outbox_event_id` while direct `UPDATE`/`DELETE` by `app_runtime` stays forbidden.
  3. **Child-first `App::truncate` (`src/app.rs`):** Because `event_announcements` holds foreign keys to `events`, `users`, **and** `outbox_events` (and `loco_rs::db::truncate_table` runs `TRUNCATE TABLE` without `CASCADE`), place `truncate_table(&ctx.db, event_announcements::Entity).await?;` **before** `email_notifications::Entity`, `outbox_events::Entity`, `events::Entity`, and `users::Entity` in `App::truncate`.
- **Raw SQL migration & `CHECK` constraint safety:**
  1. Omit manual `BEGIN`/`COMMIT`; start with `SET LOCAL lock_timeout = '5s';`.
  2. Expand `ck_outbox_events_type`, `ck_outbox_events_fanout_bound`, and `ck_email_notifications_type` additively from `m20261803`'s 11 live types to 12 types using `DROP CONSTRAINT` → `ADD CONSTRAINT ... NOT VALID` → `VALIDATE CONSTRAINT`.
  3. **Cross-plan migration union check:** If Wave 2 Plan 10 (`2026-11-17-roster-csv-and-speaker-revocation.md`, adding `speaker_submission.revoked` / `speaker_submission.revision_requested`) has been applied before this migration runs, union its types into `ck_outbox_events_type` and `ck_email_notifications_type` so no prior type is dropped.
- **Global lock order (`docs/SYSTEM_DESIGN.md` §5.6):** `events FOR UPDATE` → `users FOR SHARE` (`actor.id`) → read anti-spam window on `event_announcements` → leaf `outbox_events` + `event_announcements` inserts → `tx.commit()` → `outbox::enqueue_after_commit`.
- **Privacy, XSS & CSP hard invariants (`config/production.yaml`):**
  1. **Zero `online_url` in emails (`ADR-022` / design §10.6):** `EventAnnouncementMail` never receives or renders `events.online_url`. Furthermore, the Admin composer displays a prominent warning advising organizers never to paste secret meeting URLs or passcodes into broadcast text.
  2. **Email HTML & header-injection safety:** `subject` is single-line (`clean_single_line`, `3..=160` chars) and `render_from_dir` strips `\r`/`\n`; in `html.t`, `recipient_name`, `event.title`, `announcement_subject`, and every line of `announcement_body` pass through Tera `| escape_html` with zero raw HTML interpolation and zero inline `style="..."` attributes.
  3. **SPA `SafeMarkdown` & strict CSP (`style-src 'self'; script-src 'self'; img-src 'self' blob:`):** Render announcement bodies in the SPA via `SafeMarkdown` (zero `dangerouslySetInnerHTML`, `https:`/`mailto:` link allowlist, raw HTML escaped as literal text, zero `<img>` embeds).
- **Concurrent workspace file note:** Re-read `migration/src/lib.rs`, `src/app.rs`, `deploy/postgres/harden.sql`, `frontend/src/pages/admin/AdminEventDetailPage.tsx`, and `frontend/src/pages/public/EventDetailPage.tsx` immediately before editing so live Wave 1 and `ticket-check-in` (`API-70..72`) changes remain intact.
- Future verification commands before completion: `cargo fmt --all`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `npm.cmd --prefix frontend run lint`, `npm.cmd --prefix frontend test`, and `npm.cmd --prefix frontend run build`.

---

## 1. Verified baseline and scope

Inspected on 2026-11-18. Recheck before implementation.

| Existing file | Relevant current behavior |
|---|---|
| `migration/src/m20261803_000001_event_reminder_notifications.rs` (lines 18–68) | Latest notification constraint migration in `migration/src/lib.rs`: defines **11** types in `ck_outbox_events_type` and `ck_email_notifications_type`, and **4** fan-out types (`event.published`, `event.cancelled`, `event.schedule_changed`, `event.reminder_24h`) in `ck_outbox_events_fanout_bound`. |
| `src/models/outbox_events.rs` (lines 13–43, 80–153) | Defines `EVENT_*` / `AGGREGATE_*` constants and `dedupe_key` constructors; no `EVENT_ANNOUNCEMENT` or `AGGREGATE_EVENT_ANNOUNCEMENT` yet. |
| `src/models/email_notifications.rs` (lines 14–96, 231–414) | Defines `EmailNotificationType` (`ALL: [Self; 11]`), `EmailStatus`, and `dedupe_key` format/parse helpers. Adding `EventAnnouncement` automatically enables `notification_type=event_announcement` filtering on `API-47` (`src/services/admin_notifications.rs:170`). |
| `src/services/outbox.rs` (lines 930–1179) & `src/workers/outbox_dispatch.rs` (lines 170–185) | `fan_out_event_participants` keyset-batches over `event_participations` where `outbox_events.aggregate_id` is `events.id`. Because `event.announcement` sets `aggregate_id = announcement.id`, it requires joining `event_announcements a JOIN events e ON e.id = a.event_id` so `email_notifications.event_id` receives `a.event_id`. |
| `src/services/email_notifications.rs` (lines 510–994, 1317–1348) | `recheck_and_render` skips non-`published` events by default (`line 575`) except `SpeakerFallbackUnavailable` and `EventCancelled`, checks active verified user + `v1.6` `require_email_ownership_for_event_emails` (`line 587`), and supports `admin_retry` (`API-48`) from `dedupe_key` even when `outbox_event_id` is `NULL`. |
| `src/mailers/event_notifications.rs` (lines 27–52, 619–664) | Embeds Tera `.t` template directories via `include_dir!`, strips `\r`/`\n` from `subject.t`, and sets deterministic `<en-{email_pid}@{mail.domain}>` `Message-ID`. |
| `src/services/events.rs` (lines 234–248, 551–565) | `lock_and_guard` locks `events FOR UPDATE` then `users FOR SHARE` and checks `policies::can_manage_events`; `delete` (`API-33`) hard-deletes **only** `EventStatus::Draft`. |
| `src/authz/policies.rs` (lines 38–68) | `can_manage_events` (`Admin` + `Active`) and `can_view_online_url` (`Admin` or `("attendee", "registered")` or `("speaker", "approved")`). |
| `src/tasks/purge_history.rs` (lines 26–57) | Deletes terminal `email_notifications` older than `email_retention_days` (`180`) and `processed` `outbox_events` older than `outbox_retention_days` (`30`), relying on `ON DELETE SET NULL` for `outbox_event_id`. |
| `deploy/postgres/harden.sql` & `src/app.rs` (lines 157–194) | Revokes `UPDATE, DELETE` on append-only audit tables for `app_runtime`; `App::truncate` truncates child tables before `outbox_events`, `events`, and `users`. |
| `frontend/src/pages/admin/AdminEventDetailPage.tsx` (lines 658–695) | `"Thông báo email"` tab currently shows only a read-only `NotificationSummaryView` card for `event.published`, with no announcement composer or broadcast history. |
| `frontend/src/pages/public/EventDetailPage.tsx` (lines 361–541) | Computes `hasConfirmedAttendee`, `participation?.type === 'speaker' && participation.status === 'approved'`, and `event.viewer?.can_manage`, with tabs `overview`, `program`, and `feedback`—no organizer announcement feed yet. |

### Proposed product defaults (for user review)

1. **Assigned API numbering (`API-102..104`):** Following `API-01..83` (live workspace including `ticket-check-in` `70..72` and Wave 1 `73..83`), `API-84..97` (Wave 2 Plans 6–13), and `API-98..101` (Finding 14 `Admin Manual Email Dispatch`), this plan allocates **`API-102..104`**:
   - **`API-102`**: `POST /api/v1/admin/events/{event_id}/announcements`
   - **`API-103`**: `GET /api/v1/admin/events/{event_id}/announcements`
   - **`API-104`**: `GET /api/v1/events/{event_id}/announcements`
2. **Allowed event statuses (`published` & `completed` only):**
   - `published`: pre-event logistics, workshop setup prerequisites, parking/gate/Wi-Fi instructions, speaker rehearsal briefings.
   - `completed`: post-event thank-you notes, slide/recording links, feedback reminders.
   - `draft` and `cancelled`: rejected with `409 announcement_unavailable` (`errors.reason = "event_draft" | "event_cancelled"`). Event cancellations already have dedicated `event.cancelled` notifications.
3. **Configurable per-event anti-spam guard (`settings.announcements`):**
   - `enabled: true`, `max_per_event_24h: 3` (max 3 broadcasts per event per rolling 24 hours), `min_interval_seconds: 300` (minimum 5-minute cooldown between two broadcasts on the same event). Exceeding either limit returns `429 announcement_rate_limited` with an exact `Retry-After` header so accidental double-posts or runaway scripts cannot spam participants.
4. **Role-scoped participant visibility & late-approval catch-up on `API-104`:**
   - `API-104` requires `CurrentUser`. Active Admins see all 3 audiences; confirmed `attendee/registered` viewers see `audience IN ('confirmed_all', 'registered_attendees')`; confirmed `speaker/approved` viewers see `audience IN ('confirmed_all', 'approved_speakers')`. Non-participants, `pending`, `waitlisted`, `rejected`, `cancelled`, and `withdrawn` users receive `403 announcement_ineligible`.
   - Because `API-104` reads `event_announcements` live, attendees promoted from the waitlist or approved **after** an earlier broadcast immediately see all prior applicable announcements on `EventDetailPage.tsx`!
5. **Transactional classification (no marketing opt-out required, `v1.6` ownership enforced):**
   - Like `event_schedule_changed` and `event_reminder_24h`, organizer announcements target only users who actively hold a confirmed participation on that specific event (`registered` or `approved`), so they do not depend on `notification_preferences` (`event_published` marketing opt-in) and omit marketing unsubscribe links, while strictly honoring `v1.6` `require_email_ownership_for_event_emails`.

---

## 2. Database, anti-spam, outbox, and email contracts

### 2.1. Schema migration (`add_event_announcements`)

Forward-only raw SQL migration (no manual `BEGIN`/`COMMIT`):

```sql
SET LOCAL lock_timeout = '5s';

CREATE TABLE event_announcements (
  id              BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
  pid             UUID NOT NULL,
  event_id        BIGINT NOT NULL REFERENCES events(id) ON DELETE RESTRICT,
  sent_by         BIGINT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  audience        VARCHAR(32) NOT NULL,
  subject         VARCHAR(160) NOT NULL,
  body            TEXT NOT NULL,
  outbox_event_id BIGINT NULL REFERENCES outbox_events(id) ON DELETE SET NULL,
  created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
  CONSTRAINT uq_event_announcements_pid UNIQUE (pid),
  CONSTRAINT uq_event_announcements_outbox_event UNIQUE (outbox_event_id),
  CONSTRAINT ck_event_announcements_audience CHECK (
    audience IN ('confirmed_all', 'registered_attendees', 'approved_speakers')
  ),
  CONSTRAINT ck_event_announcements_subject CHECK (
    char_length(btrim(subject)) BETWEEN 3 AND 160
    AND position(chr(10) in subject) = 0
    AND position(chr(13) in subject) = 0
  ),
  CONSTRAINT ck_event_announcements_body CHECK (
    char_length(btrim(body)) BETWEEN 10 AND 10000
  )
);

CREATE INDEX ix_event_announcements_event_created
  ON event_announcements (event_id, created_at DESC, id DESC);

CREATE INDEX ix_event_announcements_sent_by
  ON event_announcements (sent_by);

-- Expand outbox_events & email_notifications CHECK allowlists from m20261803 (11 -> 12 types).
-- IMPORTANT: Before running, inspect the latest migration in migration/src/ and union any Wave 2
-- Plan 10 types ('speaker_submission.revoked', 'speaker_submission.revision_requested') if already applied.
ALTER TABLE outbox_events DROP CONSTRAINT ck_outbox_events_type;
ALTER TABLE outbox_events
  ADD CONSTRAINT ck_outbox_events_type CHECK (
    event_type IN (
      'event.published',
      'event.cancelled',
      'event.schedule_changed',
      'event.reminder_24h',
      'event.announcement',
      'attendee_application.received',
      'attendee_application.reviewed',
      'waitlist.joined',
      'waitlist.promoted',
      'speaker_fallback.unavailable',
      'speaker_submission.received',
      'speaker_submission.reviewed'
    )
  ) NOT VALID;
ALTER TABLE outbox_events VALIDATE CONSTRAINT ck_outbox_events_type;

ALTER TABLE outbox_events DROP CONSTRAINT ck_outbox_events_fanout_bound;
ALTER TABLE outbox_events
  ADD CONSTRAINT ck_outbox_events_fanout_bound CHECK (
    event_type NOT IN (
      'event.published',
      'event.cancelled',
      'event.schedule_changed',
      'event.reminder_24h',
      'event.announcement'
    )
    OR fanout_upper_bound IS NOT NULL
  ) NOT VALID;
ALTER TABLE outbox_events VALIDATE CONSTRAINT ck_outbox_events_fanout_bound;

ALTER TABLE email_notifications DROP CONSTRAINT ck_email_notifications_type;
ALTER TABLE email_notifications
  ADD CONSTRAINT ck_email_notifications_type CHECK (
    notification_type IN (
      'event_published',
      'event_cancelled',
      'event_schedule_changed',
      'event_reminder_24h',
      'event_announcement',
      'attendee_application_received',
      'attendee_application_reviewed',
      'waitlist_joined',
      'waitlist_promoted',
      'speaker_fallback_unavailable',
      'speaker_submission_received',
      'speaker_submission_reviewed'
    )
  ) NOT VALID;
ALTER TABLE email_notifications VALIDATE CONSTRAINT ck_email_notifications_type;
```

Hardening in `deploy/postgres/harden.sql`:
```sql
-- Wave 3 Plan 15: organizer event announcements are append-only audit/communication records.
REVOKE UPDATE, DELETE ON event_announcements FROM app_runtime;
```

Truncation order in `src/app.rs` (`App::truncate`, right before `email_notifications::Entity` and `outbox_events::Entity`):
```rust
truncate_table(&ctx.db, event_announcements::Entity).await?;
truncate_table(&ctx.db, email_notifications::Entity).await?;
truncate_table(&ctx.db, outbox_events::Entity).await?;
```

### 2.2. Settings (`src/settings.rs` & `config/{development,test,production}.yaml`)

Add `AnnouncementSettings` (`#[serde(default)] pub announcements: AnnouncementSettings` on `AppSettings`), validated at boot:
```yaml
announcements:
  enabled: true
  max_per_event_24h: 3
  min_interval_seconds: 300
```
Boot validation invariants:
- `max_per_event_24h >= 1` (`"settings.announcements.max_per_event_24h must be at least 1"`)
- `min_interval_seconds <= 86_400` (may be `0` in specific tests, default `300` in dev/prod; `<= 86_400` so cooldown never exceeds the 24h rolling window).

### 2.3. Locking, anti-spam check, and `UPDATE`-free atomic creation (`API-102`)

Inside `begin_locking_tx(&ctx.db)`:
1. **Lock `events FOR UPDATE` then `users FOR SHARE` (`actor.id`):**
   - Parse `event_id` UUID (`404 not_found` if malformed or missing).
   - Verify `policies::can_manage_events(actor_row.role()?, actor_row.account_status()?)` (`403 forbidden` otherwise).
   - Check `settings.announcements.enabled` (`409 announcement_unavailable` with `reason = "disabled"` if `false`).
   - Check `event.status_enum()?`:
     - `EventStatus::Published | EventStatus::Completed` → proceed.
     - `EventStatus::Draft` → `Err(AppError::AnnouncementUnavailable { reason: "event_draft" })` (`409`).
     - `EventStatus::Cancelled` → `Err(AppError::AnnouncementUnavailable { reason: "event_cancelled" })` (`409`).
2. **Per-event anti-spam check (`event_announcements::Model::check_rate_limit_in_tx`):**
   - Because `events` is locked `FOR UPDATE`, concurrent `API-102` requests on the same event serialize deterministically.
   - Using `ix_event_announcements_event_created` and PostgreSQL `now()`:
     ```sql
     WITH recent AS (
       SELECT created_at,
              row_number() OVER (ORDER BY created_at DESC, id DESC) AS rn
         FROM event_announcements
        WHERE event_id = $1::bigint
          AND created_at > now() - interval '24 hours'
     )
     SELECT (SELECT COUNT(*)::bigint FROM recent) AS count_24h,
            (SELECT GREATEST(1, CEIL(EXTRACT(EPOCH FROM ((created_at + make_interval(secs => $2::double precision)) - now()))))::bigint
               FROM recent
              WHERE rn = 1
                AND created_at > now() - make_interval(secs => $2::double precision)) AS cooldown_retry_secs,
            (SELECT GREATEST(1, CEIL(EXTRACT(EPOCH FROM ((created_at + interval '24 hours') - now()))))::bigint
               FROM recent
              WHERE rn = $3::bigint) AS window_retry_secs
     ```
   - If `$min_interval_seconds > 0` and `cooldown_retry_secs` is `Some(secs)`: abort with `AppError::AnnouncementRateLimited { reason: "min_interval", limit: 1, window_seconds: min_interval_seconds, retry_after_seconds: secs }`.
   - Else if `count_24h >= max_per_event_24h`: abort with `AppError::AnnouncementRateLimited { reason: "max_per_24h", limit: max_per_event_24h, window_seconds: 86_400, retry_after_seconds: window_retry_secs.unwrap_or(60) }`.
3. **Atomic `outbox_events` + `event_announcements` insert without `UPDATE` (`Model::insert_with_outbox_in_tx`):**
   - Step A: `SELECT nextval(pg_get_serial_sequence('event_announcements', 'id')) AS announcement_id` (`app_runtime` holds `USAGE, SELECT` on `public` sequences via `deploy/postgres/roles.sql`).
   - Step B: Insert `outbox_events`:
     ```sql
     INSERT INTO outbox_events
            (event_type, aggregate_type, aggregate_id, dedupe_key, payload, fanout_upper_bound)
     VALUES ('event.announcement',
             'event_announcement',
             $1::bigint,
             'event.announcement:' || $1::bigint::text,
             jsonb_build_object('announcement_id', $1::bigint, 'event_pid', $2::text),
             (SELECT COALESCE(max(id), 0) FROM event_participations WHERE event_id = $3::bigint))
     RETURNING id
     ```
     *(Payload contains zero PII, zero `subject`/`body`, and zero `online_url`.)*
   - Step C: Insert `event_announcements` (`id = $announcement_id`, `pid = Uuid::new_v4()`, `event_id`, `sent_by = actor.id`, `audience`, `subject`, `body`, `outbox_event_id = Some(outbox_id)`).
4. **Commit & post-commit enqueue:** `tx.commit().await?`, then `outbox::enqueue_after_commit(ctx, outbox_id).await` (recovered automatically by `outbox_sweep` if the queue is transiently unreachable).

### 2.4. Outbox keyset fan-out & pre-SMTP `recheck_and_render`

1. **Constants & dedupe helpers:**
   - `src/models/outbox_events.rs`:
     - `pub const EVENT_ANNOUNCEMENT: &str = "event.announcement";`
     - `pub const AGGREGATE_EVENT_ANNOUNCEMENT: &str = "event_announcement";`
     - `pub fn event_announcement_dedupe_key(announcement_id: i64) -> String` (`"event.announcement:<announcement_id>"`)
   - `src/models/email_notifications.rs`:
     - `pub const TYPE_EVENT_ANNOUNCEMENT: &str = "event_announcement";`
     - `EmailNotificationType::EventAnnouncement` (`EmailNotificationType::ALL` length `11 → 12`)
     - `pub fn event_announcement_recipient_dedupe_key(announcement_id: i64, user_id: i64) -> String` (`"event_announcement:<announcement_id>:<user_id>"`)
     - `pub fn parse_event_announcement_dedupe_key(dedupe_key: &str) -> Option<(i64, i64)>`
2. **Keyset batch fan-out (`outbox::fan_out_event_announcement` & `OutboxDispatchWorker`):**
   - Renew outbox lease (`renew_lease` returning `st.aggregate_id` = `announcement.id`, `st.fanout_cursor`, `st.fanout_upper_bound`).
   - Load announcement & live event status:
     ```sql
     SELECT a.id AS announcement_id, a.event_id, a.audience, e.status AS event_status
       FROM event_announcements a
       JOIN events e ON e.id = a.event_id
      WHERE a.id = $1::bigint
     ```
   - If missing or `event_status NOT IN ('published', 'completed')` (e.g., event was cancelled mid-fan-out): return `Ok(BatchStep::Done)`.
   - Map `AnnouncementAudience::participation_sql_predicate(self)`:
     - `ConfirmedAll`: `"((p.participation_type = 'attendee' AND p.status = 'registered') OR (p.participation_type = 'speaker' AND p.status = 'approved'))"`
     - `RegisteredAttendees`: `"(p.participation_type = 'attendee' AND p.status = 'registered')"`
     - `ApprovedSpeakers`: `"(p.participation_type = 'speaker' AND p.status = 'approved')"`
   - Execute data-modifying CTE over `event_participations p JOIN users u ON u.id = p.user_id` where `p.event_id = a.event_id`, matching audience predicate, `u.status = 'active'`, `u.email_verified_at IS NOT NULL`, `(NOT $require_ownership OR u.email_ownership_verified_at IS NOT NULL)`, and `p.id > $cursor AND p.id <= $upper_bound ORDER BY p.id ASC LIMIT $batch_size`, inserting `email_notifications` with `event_id = a.event_id`, `outbox_event_id = $outbox_id`, `notification_type = 'event_announcement'`, and `dedupe_key = 'event_announcement:' || a.id::text || ':' || b.user_id::text` (`ON CONFLICT (dedupe_key) DO NOTHING RETURNING id`).
   - Advance `fanout_cursor` and `recipients_created` fenced by `lease_token`, commit batch, and enqueue `SendEmailNotificationWorker` for `inserted_ids`.
3. **Pre-SMTP `recheck_and_render` (`src/services/email_notifications.rs`):**
   - Event status gate (`line 568`): `EmailNotificationType::EventAnnouncement` requires `matches!(event_status.as_deref(), Some("published" | "completed"))` (returns `Prepared::Skip(SKIP_EVENT_STATUS_CHANGED)` if `cancelled` or `draft`).
   - User & `v1.6` policy gates: `user_status == "active" && verified` (`SKIP_USER_INACTIVE`), `require_email_ownership_for_event_emails` (`SKIP_EMAIL_OWNERSHIP_UNPROVEN`).
   - Parse `(announcement_id, parsed_user_id)` from `dedupe_key` (`parse_event_announcement_dedupe_key`, verifying `parsed_user_id == row_user_id`—works even after `purge_history` sets `outbox_event_id = NULL`!).
   - Load `event_announcements` row (`id = announcement_id`), verify `row_event_id == Some(ann.event_id)`, and recheck live `event_participations` membership against `ann.audience` (`SKIP_PARTICIPATION_STATUS_CHANGED` if the attendee cancelled or the speaker withdrew/was revoked before SMTP).
   - Render via `EventNotificationMailer::build_event_announcement`:
     - Templates under `src/mailers/event_notifications/event_announcement/{subject.t,text.t,html.t}`:
       - `subject.t`: `[{{ event.title }}] {{ announcement_subject }}` (`\r`/`\n` stripped by `render_from_dir`).
       - `text.t`: greeting (`recipient_name`), audience label, `announcement_subject`, `announcement_body`, event schedule/location (`starts_at_local`, `ends_at_local`, `location_label`, optional `venue_name`—**never** `online_url`), and `{FRONTEND_URL}/events/{event_pid}?tab=announcements` + `{FRONTEND_URL}/me/participations`.
       - `html.t`: splits `announcement_body` on `'\n'` into `announcement_lines: Vec<&str>` in Rust and renders `{% for line in announcement_lines %}{{ line | escape_html }}{% if not loop.last %}<br>{% endif %}{% endfor %}`, with `| escape_html` on every dynamic field (`recipient_name`, `event.title`, `audience_label`, `announcement_subject`, `starts_at_local`, `ends_at_local`, `location_label`, `venue_name`, URLs) and zero inline CSS.

---

## 3. HTTP API contracts (`API-102..104`)

### 3.1. Endpoint summary

| ID | Method & Path | Auth | Request Body / Query | Response & Error Codes |
|---|---|---|---|---|
| **`API-102`** | `POST /api/v1/admin/events/{event_id}/announcements` | `RequireAdmin` | `ValidJson<CreateAnnouncementParams>` (`#[serde(deny_unknown_fields)]`): `{ "audience": "confirmed_all" \| "registered_attendees" \| "approved_speakers", "subject": string (single_line, 3..=160), "body": string (multi_line, 10..=10000) }` | `201 Created` `AdminAnnouncementView` (`Cache-Control: no-store`). Errors: `400 invalid_request` / `400 validation_failed` (`audience`, `subject`, `body`, `contains_nul`), `401 unauthorized`, `403 forbidden`, `404 not_found`, `409 announcement_unavailable` (`reason: "event_draft" \| "event_cancelled" \| "disabled"`), `429 announcement_rate_limited` + `Retry-After: <secs>` (`reason: "min_interval" \| "max_per_24h"`). |
| **`API-103`** | `GET /api/v1/admin/events/{event_id}/announcements` | `RequireAdmin` | `ValidQuery<PageParams>`: `?page=1&page_size=25` (`1..=100`). | `200 OK` `ListResponse<AdminAnnouncementView>` ordered by `(created_at DESC, id DESC)` (`Cache-Control: no-store`). Allowed across all 4 event statuses for Admins (`draft` returns empty `data: []`). Errors: `400 validation_failed`, `401`, `403`, `404 not_found`. |
| **`API-104`** | `GET /api/v1/events/{event_id}/announcements` | `CurrentUser` | `ValidQuery<PageParams>`: `?page=1&page_size=25` (`1..=100`). | `200 OK` `ListResponse<ParticipantAnnouncementView>` ordered by `(created_at DESC, id DESC)` (`Cache-Control: private, no-store`, `Vary: Authorization`). Scoped by caller's role (`Admin`: all audiences; `attendee/registered`: `confirmed_all` + `registered_attendees`; `speaker/approved`: `confirmed_all` + `approved_speakers`). Errors: `400 validation_failed`, `401 unauthorized`, `403 announcement_ineligible` (non-participant / `pending` / `waitlisted` / `rejected` / `cancelled` / `withdrawn`), `404 not_found` (missing/malformed UUID, or `draft` event for non-Admin). |

### 3.2. Wire DTOs (`src/views/announcements.rs`)

`AdminAnnouncementView` (`API-102`, `API-103` — zero internal `i64` IDs exposed):
```json
{
  "id": "018f0000-0000-7000-8000-000000000010",
  "event_id": "3f2e0000-0000-4000-8000-000000000001",
  "audience": "confirmed_all",
  "subject": "Hướng dẫn gửi xe và Wi-Fi tại hội trường",
  "body": "Xin chào các bạn,\n\nCổng gửi xe mở từ 08:15 tại tầng hầm B1...",
  "sent_by": {
    "id": "8a100000-0000-4000-8000-000000000001",
    "name": "Admin Ban Tổ Chức"
  },
  "outbox_status": "processed",
  "delivery": {
    "total": 48,
    "pending": 0,
    "sending": 0,
    "sent": 46,
    "failed": 0,
    "skipped": 2
  },
  "created_at": "2026-11-18T02:15:00Z"
}
```
Batch status-count SQL for `API-103` (`event_announcements::Model::status_counts_for_announcements`, 1 query per page using `ix_email_notifications_event_status` and surviving `purge_history` `outbox_event_id = NULL` across the full 180-day `email_retention_days` window):
```sql
SELECT (split_part(dedupe_key, ':', 2))::bigint AS announcement_id,
       status,
       COUNT(*)::bigint AS n
  FROM email_notifications
 WHERE event_id = $1::bigint
   AND notification_type = 'event_announcement'
   AND dedupe_key ~ '^event_announcement:[0-9]+:[0-9]+$'
   AND (split_part(dedupe_key, ':', 2))::bigint = ANY($2::bigint[])
 GROUP BY 1, status
```

`ParticipantAnnouncementView` (`API-104` — omits `sent_by`, `outbox_status`, and `delivery` counts):
```json
{
  "id": "018f0000-0000-7000-8000-000000000010",
  "audience": "confirmed_all",
  "subject": "Hướng dẫn gửi xe và Wi-Fi tại hội trường",
  "body": "Xin chào các bạn,\n\nCổng gửi xe mở từ 08:15 tại tầng hầm B1...",
  "created_at": "2026-11-18T02:15:00Z"
}
```

---

## 4. `SafeMarkdown` & Frontend UX contracts

1. **`SafeMarkdown` integration (`frontend/src/lib/safeMarkdown.ts` & `frontend/src/components/ui/SafeMarkdown.tsx`):**
   - Reuse Wave 2 Plan 7's zero-dependency `SafeMarkdown` AST → React JSX renderer (`docs/superpowers/plans/2026-11-17-event-banners-and-safe-markdown.md` §4.1). If Plan 15 is executed before Plan 7 lands in `frontend/src/`, Task 4 creates `safeMarkdown.ts` + `SafeMarkdown.tsx` with the exact same contract (`<h3>`–`<h5>` heading clamping, soft `\n` → `<br />` preservation, `https:`/`mailto:` URL allowlist with `rel="noopener noreferrer" target="_blank"`, raw HTML escaped as literal text, zero `<img>` embeds, and zero `dangerouslySetInnerHTML`).
2. **Admin Event Announcements Composer & History (`AdminEventAnnouncementsSection.tsx` inside `AdminEventDetailPage.tsx` `"Thông báo email"` tab):**
   - Retains the existing `"Tiến độ gửi thông báo email công bố"` (`event.published`) summary card at the top of the tab, followed by `"Thông báo & Bản tin gửi người tham gia"`:
   - **Composer card** (enabled when `event.status === 'published' || event.status === 'completed'`; disabled with clear explanation on `draft` and `cancelled` events):
     - **Audience selector** displaying live confirmed counts from `EventView`:
       - `Tất cả người tham gia đã xác nhận` (`event.registered_count + event.approved_speaker_count`)
       - `Chỉ người tham dự đã xác nhận` (`event.registered_count`)
       - `Chỉ diễn giả đã duyệt` (`event.approved_speaker_count`)
     - **Subject input** (`3..=160` chars with character counter) and **Body editor** (`10..=10,000` chars) with **`Soạn thảo` / `Xem trước`** tabs (`<SafeMarkdown content={body} />`).
     - **Security warning banner (`Alert tone="warning"`):** Reminds organizers that announcements are delivered over standard email and must **never** include secret meeting URLs (`online_url`) or passcodes (confirmed participants already view `online_url` securely on the event page).
     - **Confirmation `Modal`** before `POST /api/v1/admin/events/{event_id}/announcements` (`API-102`) showing target audience label + recipient count (or an info note when current confirmed count is `0` that the post will still be published to the in-app board for future approved participants), plus friendly `429 Retry-After` countdown messaging via `frontend/src/lib/errors.ts`.
   - **Paginated history list (`API-103`):** Shows each sent announcement's subject, expandable/rendered `SafeMarkdown` body, audience badge, sender name, `formatEventDateTime(created_at)`, Outbox status badge, and delivery pills (`Đã gửi: X`, `Đang chờ/gửi: Y`, `Thất bại: Z`, `Bỏ qua: W`) with a quick link to `/admin/notifications?event_id={event.id}&notification_type=event_announcement&status=all`.
3. **Participant In-App Feed (`EventAnnouncementsTab.tsx` on `EventDetailPage.tsx`):**
   - Eligible when `Boolean(user) && (event.viewer?.can_manage || hasConfirmedAttendee || (participation?.type === 'speaker' && participation.status === 'approved')) && event.status !== 'draft'`.
   - Adds a `"Thông báo BTC"` tab (`?tab=announcements`, parsed in `parseRequestedEventTab` so email deep-links open directly on the feed!) with total item count badge, plus a compact `"Thông báo mới nhất từ Ban tổ chức"` preview card at the top of `"Tổng quan sự kiện"` when `announcements.meta.total_items > 0`.
   - Renders each `ParticipantAnnouncementView` with audience badge (`"Thông báo chung"`, `"Dành cho Người tham dự"`, `"Dành cho Diễn giả"`), timestamp in `Asia/Ho_Chi_Minh`, and `SafeMarkdown` body.

---

## 5. File and interface map

| File | Planned change |
|---|---|
| `migration/src/m20261901_000001_add_event_announcements.rs` (generated) & `migration/src/lib.rs` | Create `event_announcements` table + indexes and expand `ck_outbox_events_type`, `ck_outbox_events_fanout_bound`, and `ck_email_notifications_type` (11 → 12 types). |
| `deploy/postgres/harden.sql` & `tests/queue/db_roles.rs` | Add `REVOKE UPDATE, DELETE ON event_announcements FROM app_runtime;` and PostgreSQL 17 role-isolation tests verifying `UPDATE`/`DELETE` denial + `purge_history` `ON DELETE SET NULL` compatibility. |
| `src/models/_entities/{event_announcements,events,outbox_events,users,prelude,mod}.rs` | Regenerate via `cargo loco db entities`. |
| `src/models/event_announcements.rs` & `src/models/mod.rs` | Implement `AnnouncementAudience`, `Validatable` (`3..=160` subject, `10..=10000` body), `check_rate_limit_in_tx`, `insert_with_outbox_in_tx`, `list_for_admin_page`, `list_for_viewer_page`, and `status_counts_for_announcements`. |
| `src/settings.rs` & `config/{development,test,production}.yaml` | Add `AnnouncementSettings` (`enabled`, `max_per_event_24h: 3`, `min_interval_seconds: 300`) + boot validation. |
| `src/authz/policies.rs` & `src/errors.rs` | Add `policies::viewer_announcement_audiences` truth-table helper and `AppError::{AnnouncementIneligible, AnnouncementUnavailable, AnnouncementRateLimited}` (`403`, `409`, `429`). |
| `src/models/{outbox_events,email_notifications}.rs` | Add `EVENT_ANNOUNCEMENT`, `AGGREGATE_EVENT_ANNOUNCEMENT`, `TYPE_EVENT_ANNOUNCEMENT`, `EmailNotificationType::EventAnnouncement`, and `dedupe_key` format/parse helpers. |
| `src/services/{outbox,email_notifications,announcements}.rs` & `src/workers/outbox_dispatch.rs` | Add `fan_out_event_announcement`, `EventAnnouncement` branch in `recheck_and_render` (`published \| completed`), and `announcements::{create, admin_list, participant_list}` service orchestration. |
| `src/mailers/event_notifications.rs` & `src/mailers/event_notifications/event_announcement/{subject,text,html}.t` | Add `EventAnnouncementMail`, `build_event_announcement`, and HTML-escaped, line-preserving Tera templates without `online_url`. |
| `src/views/{announcements,mod}.rs`, `src/controllers/{announcements,mod}.rs`, & `src/app.rs` | Add `AdminAnnouncementView`, `ParticipantAnnouncementView`, `API-102..104` routes (`Cache-Control: no-store` + `429 Retry-After` header), and child-first `event_announcements` truncation in `App::truncate`. |
| `tests/requests/announcements.rs` (registered in `tests/requests/mod.rs`) | End-to-end HTTP, anti-spam `429`, outbox/SMTP delivery, `completed`-event broadcast, `cancelled` skip, `v1.6` ownership, `API-33` draft-delete compatibility, and `API-104` authorization/audience scoping tests. |
| `frontend/src/types/api.ts`, `frontend/src/lib/{api,errors,format}.ts` | Add `AnnouncementAudience`, `AdminAnnouncementView`, `ParticipantAnnouncementView`, `CreateAnnouncementPayload`, API helpers, and Vietnamese error/audience labels. |
| `frontend/src/lib/safeMarkdown.ts` & `frontend/src/components/ui/SafeMarkdown.tsx` | Reuse if Wave 2 Plan 7 is present; otherwise create the zero-HTML AST `SafeMarkdown` component + `.safe-markdown` styles in `frontend/src/styles/global.css` (or `index.css`). |
| `frontend/src/components/announcements/{AdminEventAnnouncementsSection,EventAnnouncementsTab}.tsx` & `*.test.tsx` | Admin composer + confirmation modal + delivery history, and participant `SafeMarkdown` feed. |
| `frontend/src/pages/{admin/AdminEventDetailPage,public/EventDetailPage}.tsx` | Wire Admin composer/history into `"Thông báo email"` tab and participant `"Thông báo BTC"` tab (`?tab=announcements`) + overview latest-announcement banner. |

---

## 6. Implementation tasks

### Task 1: Schema migration, `harden.sql`, `App::truncate`, settings, and `event_announcements` model

**Files:**
- Create: `migration/src/m20261901_000001_add_event_announcements.rs`, `src/models/event_announcements.rs`
- Modify: `migration/src/lib.rs`, `deploy/postgres/harden.sql`, `src/models/_entities/*`, `src/models/mod.rs`, `src/settings.rs`, `config/{development,test,production}.yaml`, `src/app.rs`, `tests/queue/db_roles.rs`

- [ ] **Step 1: Write failing tests** for `AnnouncementSettings::validate` (`src/settings.rs`), `AnnouncementAudience` parsing/SQL predicates (`src/models/event_announcements.rs`), and `app_runtime` privileges in `tests/queue/db_roles.rs` (asserting `UPDATE` and `DELETE` on `public.event_announcements` are denied to `app_runtime`, `nextval` + `INSERT` succeeds under `app_runtime`, and `DELETE FROM public.outbox_events` sets `event_announcements.outbox_event_id = NULL` cleanly).
- [ ] **Step 2: Generate migration, apply §2.1 SQL, run `cargo loco db migrate` & `cargo loco db entities`, update `deploy/postgres/harden.sql` & `App::truncate`, and implement `AnnouncementSettings` + `src/models/event_announcements.rs`.**
- [ ] **Step 3: Run `cargo test settings`, `cargo test event_announcements`, and `cargo test db_roles`** and verify green.

### Task 2: Outbox keyset fan-out, pre-SMTP `recheck_and_render`, and Tera email templates

**Files:**
- Create: `src/mailers/event_notifications/event_announcement/{subject.t,text.t,html.t}`
- Modify: `src/models/{outbox_events,email_notifications}.rs`, `src/services/{outbox,email_notifications}.rs`, `src/workers/outbox_dispatch.rs`, `src/mailers/event_notifications.rs`

- [ ] **Step 1: Write failing unit & worker integration tests** covering:
  - `event_announcement` dedupe key formatting/parsing and `EmailNotificationType::ALL` (`12` variants, enabling `API-47` `?notification_type=event_announcement`).
  - `EventNotificationMailer::build_event_announcement`: multi-line HTML escaping (`<script>`, `<img onerror>`), `<br>` line preservation, `\r\n` subject stripping, and zero `online_url` or `unsubscribe` links.
  - `outbox::fan_out_event_announcement` + `recheck_and_render`: audience filtering (`confirmed_all` vs `registered_attendees` vs `approved_speakers`), delivery on both `published` **and** `completed` events, clean `SKIP_EVENT_STATUS_CHANGED` when an event turns `cancelled`, `SKIP_PARTICIPATION_STATUS_CHANGED` when a registration is cancelled before SMTP, `v1.6` `SKIP_EMAIL_OWNERSHIP_UNPROVEN` enforcement, and `API-48` retry resilience when `outbox_event_id` is `NULL`.
- [ ] **Step 2: Implement model constants, `fan_out_event_announcement`, `recheck_and_render` `EventAnnouncement` branch, and `EventNotificationMailer::build_event_announcement` + `.t` templates.**
- [ ] **Step 3: Run `cargo test event_notifications`, `cargo test outbox`, and `cargo test email_notifications`** and verify green.

### Task 3: Policies, errors, service, views, and HTTP endpoints (`API-102..104`)

**Files:**
- Create: `src/services/announcements.rs`, `src/views/announcements.rs`, `src/controllers/announcements.rs`, `tests/requests/announcements.rs`
- Modify: `src/authz/policies.rs`, `src/errors.rs`, `src/services/mod.rs`, `src/views/mod.rs`, `src/controllers/mod.rs`, `src/app.rs`, `tests/requests/mod.rs`

- [ ] **Step 1: Write failing request tests in `tests/requests/announcements.rs`:**
  1. `API-102` (`POST /api/v1/admin/events/{event_id}/announcements`): creates announcement (`201`), enqueues outbox + delivers Fake SMTP emails to the exact target audience on `published` and `completed` events; rejects `draft` and `cancelled` events (`409 announcement_unavailable`), non-Admins (`403`), and invalid lengths/NUL bytes (`400 validation_failed`).
  2. Anti-spam guard on `API-102`: enforces `min_interval_seconds` cooldown and `max_per_event_24h` rolling cap (`429 announcement_rate_limited` + `Retry-After` header) independently per event.
  3. `API-33` draft deletion regression check: `DELETE /api/v1/admin/events/{draft_id}` still succeeds (`204`) with `event_announcements` `ON DELETE RESTRICT` active.
  4. `API-103` (`GET /api/v1/admin/events/{event_id}/announcements`): returns paginated `AdminAnnouncementView` with accurate `delivery` `StatusCounts` (`sent`, `skipped`, `failed`, `pending`) even after `purge_history` deletes the `processed` `outbox_events` row (`outbox_event_id = NULL`).
  5. `API-104` (`GET /api/v1/events/{event_id}/announcements`): allows `attendee/registered` (seeing `confirmed_all` + `registered_attendees` only, never `approved_speakers`), `speaker/approved` (seeing `confirmed_all` + `approved_speakers` only, never `registered_attendees`), and Admins (seeing all); returns `401` to guests, `403 announcement_ineligible` to non-participants, `attendee/pending`, `attendee/waitlisted`, `attendee/cancelled`, and `speaker/pending`, and `404` on `draft` events for non-Admins.
- [ ] **Step 2: Implement `policies::viewer_announcement_audiences`, `AppError` variants, `services::announcements`, `views::announcements`, and `controllers::announcements` (`admin_routes` + `event_routes`).**
- [ ] **Step 3: Run `cargo test --test requests announcements` and `cargo test --test requests events`** and verify green.

### Task 4: Frontend `SafeMarkdown` (if absent), Admin composer/history & Participant feed

**Files:**
- Create (or reuse if Plan 7 landed): `frontend/src/lib/safeMarkdown.ts`, `frontend/src/components/ui/SafeMarkdown.tsx` (+ tests)
- Create: `frontend/src/components/announcements/AdminEventAnnouncementsSection.tsx`, `frontend/src/components/announcements/AdminEventAnnouncementsSection.test.tsx`, `frontend/src/components/announcements/EventAnnouncementsTab.tsx`, `frontend/src/components/announcements/EventAnnouncementsTab.test.tsx`
- Modify: `frontend/src/types/api.ts`, `frontend/src/lib/{api,errors,format}.ts`, `frontend/src/pages/admin/AdminEventDetailPage.tsx`, `frontend/src/pages/public/EventDetailPage.tsx` (+ page Vitest suites)

- [ ] **Step 1: Write Vitest tests** covering:
  - `AdminEventAnnouncementsSection`: audience option counts, `Soạn thảo` / `Xem trước` (`SafeMarkdown` with XSS neutralization), security warning banner against pasting `online_url`, confirmation modal before `API-102` POST, `429 Retry-After` error display, disabled composer state on `draft`/`cancelled` events, and per-announcement delivery count badges (`API-103`).
  - `EventAnnouncementsTab` & `EventDetailPage`: `?tab=announcements` deep-link activation, latest-announcement overview card for confirmed attendees/speakers and Admins, `SafeMarkdown` rendering, and hidden tab for guests / `pending` / `waitlisted` viewers.
- [ ] **Step 2: Implement types, API helpers, components, and `AdminEventDetailPage` / `EventDetailPage` integrations.**
- [ ] **Step 3: Run full verification gates:**
  - `cargo fmt --all --check`
  - `cargo clippy --all-targets -- -D warnings`
  - `cargo test`
  - `npm.cmd --prefix frontend run lint`
  - `npm.cmd --prefix frontend test`
  - `npm.cmd --prefix frontend run build`

---

## 7. Completion criteria & review questions for user

Before authorizing implementation, please confirm if these product defaults look right:

1. **Per-event anti-spam defaults (`max_per_event_24h = 3`, `min_interval_seconds = 300`):** Caps organizer broadcasts at 3 per event per rolling 24 hours with a 5-minute cooldown between sends (`429` + `Retry-After`) to prevent accidental double-clicks or participant inbox fatigue. Keep `3 / 24h` and `5m`?
2. **Post-event broadcasts on `completed` events:** Allowing `API-102` and `recheck_and_render` on both `published` and `completed` events lets organizers send post-event thank-you notes, slide decks, and recording links without reopening completed events, while blocking `draft` and `cancelled` events. Confirm?
3. **Strict audience-scoped feed on `API-104`:** Confirmed `attendee/registered` participants see `confirmed_all` + `registered_attendees` posts, while `speaker/approved` participants see `confirmed_all` + `approved_speakers` posts (and Admins see all), keeping speaker-only AV/rehearsal briefings private from general attendees while letting late-approved waitlist promotees read all prior attendee announcements in-app. Confirm?
