# Post-v1.7 Feature Recommendations & Findings

> **Status:** Planning, Implementation & Verification Document (updated 2026-11-18)
> **Scope:** Documents **all 38 planned findings** across Wave 1, Wave 2 (+ Addition), Wave 3, Wave 4, and Wave 5 based on direct inspection of the repository:
> - **Wave 1 (Findings 1–5):** Core post-v1.7 participant & organizer lifecycle features (`API-73..83`, migrations `m20261801`..`m20261805` — **Implemented & Verified locally (working tree)** alongside `API-70..72` ticket check-in).
> - **Wave 2 (Findings 6–13) + Addition (Finding 14):** UX polish, organizer productivity tools, operational observability, security gate closures, codebase modularization, and Admin manual email dispatch across all 14 email types (all implementation plans created under `docs/superpowers/plans/`, proposing `API-84..101`).
> - **Wave 3 (Findings 15–22):** Targeted event announcements, automated `ts-rs` contract sync & route bundle splitting, public `OpenGraph`/`JSON-LD` SEO & dynamic titles, reusable speaker profiles & public avatars/portfolio (`Q45`/`Q61`), Admin TOTP MFA, batch curated attendee review (`Q57`/`Q60`), mobile `375px` ergonomics (aligned with `main`'s English & light monochrome `docs/UI_DESIGN/DESIGN.md` baseline), and RFC 8058 one-click unsubscribe (`Q15`) + PostgreSQL SMTP rate limiter (`ADR-009`) + Playwright browser E2E (`V76`) (**Implemented on `feat/wave-3`**, renumbered `+5` from initial draft proposals to `API-107..117`).
> - **Wave 4 (Findings 23–30):** Scoped per-event staff roles (`check_in_staff` & `co_organizer`), email hard-bounce & spam-complaint suppression (`SMTP 5xx` + HMAC webhook), persistent in-app notification center bridging `v1.6` unproven-mailbox skips, OpenMetrics `/_metrics` exporter + `app_owner`-only `backup_runs` heartbeats + keyset cursors + live `harden.sql` & 8 FK/purge/sort indexes, post-event knowledge hub (video/repo/recap) & verifiable attendance/speaker certificates, WAL-free `UNLOGGED` app-layer & Campus-NAT-safe HTTP rate limiting, custom per-event registration intake questions & workshop prerequisites, and offline-resilient encrypted check-in queue + React Router v7 Data-Router unsaved-form guards + `20,000`-char validation parity (all implementation plans created and verified under `docs/superpowers/plans/`, proposing `API-113..130`).
> - **Wave 5 (Findings 31–38):** Co-speakers & multi-speaker sessions (`speaker_submission_co_speakers`), in-app live event & session audience Q&A with upvoting & moderation (`event_questions`), zero-migration organizer longitudinal analytics & funnel/retention dashboard (`/admin/analytics`), event series/regional chapters & granular series/topic email subscriptions (`event_series`), active multi-device session registry (`sid`), single-session logout, sliding renewal & `FIDO2` WebAuthn Passkeys (`user_sessions`, `user_passkeys`), live subscribable RFC 5545 `.ics` calendar feeds (`webcal://` community & personal sync), community topic bank & open Call-for-Speakers demand voting (`community_topic_requests`), and self-service personal data portability archive (`Vietnam Decree 13/2023/NĐ-CP`) + `SEC-18` unverified-signup squatting reclaim (all implementation plans created and verified under `docs/superpowers/plans/`, proposing `API-131..166`).
> **Workflow:** Plan files are created under `docs/superpowers/plans/` and gated on explicit user review before implementation.

---

## 0. Verified Repository Baseline (2026-11-18)

| Area | Current State on `main` / Working Tree | Key Evidence |
|---|---|---|
| **Domain & Participation** | Admin-only event management (`draft → published → completed \| cancelled`); unified `event_participations` (`attendee` and `speaker`) with partial unique index `uq_event_participations_active` covering `('registered', 'pending', 'waitlisted', 'approved')`. | `src/models/event_participations.rs`, `src/services/{events,participation,waitlist,speaker_submissions}.rs` |
| **Attendee & Waitlist (v1.4 + v1.7 + v1.10)** | Approval-based `attendee_applications` (`pending → registered \| rejected`), FIFO `waitlisted` queue with bypass guard on `API-17`, synchronous auto-promotion `waitlisted → pending`, speaker fallback intents (`speaker_submission_fallbacks`), and `v1.10` two-ledger capacity (`general_registered_count` + `extra_registered_count` / `event_extra_slot_allocations` in `m20261901`). | `migration/src/m20261401*`, `m20261701*`, `m20261901*`, `src/controllers/admin_waitlist.rs` |
| **Identity, Avatars & Policy (v1.5 + v1.6)** | Separate `email_verified_at` (account gate) vs. `email_ownership_verified_at` (mailbox proof), configurable `email_ownership_policies` singleton + append-only audit log, sanitized S3/MinIO avatars with `If-Match`. | `src/services/{identity,avatars,email_ownership_policies}.rs` |
| **Outbox & Notifications** | PostgreSQL transactional outbox (`outbox_events`) + leased per-recipient delivery (`email_notifications`), supporting 13 live notification types through `m20261902` in the working tree (`event.published` opt-in fan-out + 12 lifecycle/participation/reminder/extra-slot/stalled-alert types). | `migration/src/m20261902*`, `src/services/{outbox,email_notifications}.rs`, `src/mailers/event_notifications.rs` |
| **Frontend SPA** | Same-origin React 19 + TypeScript + Vite SPA with Vietnamese UI (`Asia/Ho_Chi_Minh` display formatting via `frontend/src/lib/format.ts`), public cards + FullCalendar month/agenda discovery (`@fullcalendar/react` v7). | `frontend/src/App.tsx`, `frontend/src/pages/**` |
| **API Numbering & Existing Plans** | `API-01..88` (`v1.3..v1.10`) and Wave 2 (`API-89..106`, Findings 6–14) are implemented on `main`. Wave 3 (Findings 15–22) is **implemented on `feat/wave-3`** with IDs shifted `+5` to `API-107..117` (avoiding overlap with `API-102..106` from Wave 2 F11/F14). Initial draft Wave 4/5 plans (`API-113..166`) will need `+5` renumbering starting at `API-118+` when scheduled. | `docs/SYSTEM_DESIGN.md`, `docs/superpowers/plans/` |

---

# Part I — Wave 1: Core Post-v1.7 Lifecycle Features (Findings 1–5)

## Finding 1 — Transactional Emails for Speaker Reviews & Event Lifecycle Changes

### Gap Observed in Current Codebase
1. **Silent speaker lifecycle transitions:** Unlike attendee applications (`API-17`, `API-50`, `API-51`) and waitlist/fallback transitions (`API-65`, `API-67/68`, `API-41` with fallback), speaker proposals in `src/services/speaker_submissions.rs` emit **zero** emails when:
   - A user submits a speaker proposal (`submit_proposal`, `API-21`).
   - An Admin approves a speaker proposal (`admin_approve`, `API-40`) — leaving approved speakers without confirmation or a reminder of `speaker_materials_closes_at`.
   - An Admin rejects a speaker proposal (`admin_reject`, `API-41`) **without** an active attendee fallback — leaving rejected speakers completely unnotified (explicitly flagged in `docs/SYSTEM_DESIGN.md` `Q36` as a recommended post-MVP addition).
2. **Silent event cancellations and schedule/venue changes:** In `src/services/events.rs`:
   - `events::cancel` (`API-34`) marks a `published` event `cancelled` without notifying active participants (`registered`, `approved`, `pending`, `waitlisted`).
   - `events::update` (`API-32`) allows Admins to change `starts_at`, `ends_at`, `timezone`, `location_type`, `venue_name`, or `venue_address` on a live `published` event without alerting confirmed `registered` attendees and `approved` speakers.
3. **Admin email monitor (`API-47` / `AdminNotificationsPage.tsx`) gap:** `AdminNotificationsPage.tsx` defaults its status dropdown to `"all"` (`status === 'all' ? undefined : status`), which `EmailFilter::parse` in `src/services/admin_notifications.rs:147` interprets as `EmailStatus::Failed` only, and lacks a `notification_type` filter.

### Proposed Scope & Architectural Fit
- Add 4 transactional outbox/email pairs reusing `OutboxDispatchWorker`, `SendEmailNotificationWorker`, Tera templates, and the `v1.6` email ownership policy (`require_email_ownership_for_event_emails`):
  1. `speaker_submission.received` → `speaker_submission_received` (single-recipient on `API-21`).
  2. `speaker_submission.reviewed` → `speaker_submission_reviewed` (single-recipient on `API-40` approve, and on `API-41` reject when no `requested` fallback already emits a fallback-outcome email — preventing double emails on a single rejection).
  3. `event.cancelled` → `event_cancelled` (keyset-batched fan-out over active `event_participations` on `API-34`, with explicit exemption from the `event_status == "published"` recheck guard in `src/services/email_notifications.rs:441`).
  4. `event.schedule_changed` → `event_schedule_changed` (keyset-batched fan-out over confirmed `registered`/`approved` participants when material time/venue fields change on `API-32`, tracked via `events.schedule_revision` so repeated edits are deduplicated per revision and stale unsent revisions skip cleanly).
- Add additive `notification_type` and `status=all` query support to `API-47` (`GET /api/v1/admin/email-notifications`) and update `AdminNotificationsPage.tsx`. No new API endpoint numbers needed.
- **Plan File:** `docs/superpowers/plans/2026-11-17-speaker-and-event-lifecycle-emails.md` (**Implemented & Verified locally (working tree)**).

---

## Finding 2 — Event Agenda / Session Scheduling & Post-Event Slide Sharing

### Gap Observed in Current Codebase
1. **Unscheduled flat program (`API-16`):** `GET /api/v1/events/{event_id}/program` (`src/controllers/events.rs`, `src/views/speaker_submissions.rs`) returns approved `speaker_submissions` (`topic_title`, `topic_description`, `speaker_bio`, `estimated_duration_minutes`, `tags`), but has no session start/end timestamps, room/track name, or explicit agenda ordering. `EventDetailPage.tsx` renders approved talks as an unordered list rather than a timed schedule.
2. **Strictly private presentation files (`Q37`):** `speaker_submission_files` (`src/services/submission_files.rs`) restricts presigned download URLs (`API-28` owner, `API-42` Admin) to the speaker and Admins. Even after an event starts or completes, confirmed `registered` attendees have no way to download slides when the speaker and Admin want to share them (`docs/SYSTEM_DESIGN.md` §1.2, `Q37`).

### Proposed Scope & Architectural Fit
- **Session scheduling on `speaker_submissions`:**
  - Additive nullable columns on `speaker_submissions`: `session_starts_at timestamptz`, `session_ends_at timestamptz`, `session_room varchar(120)`, `display_order integer NOT NULL DEFAULT 0`, with DB `CHECK` constraints (`(session_starts_at IS NULL) = (session_ends_at IS NULL)` and `session_starts_at < session_ends_at`).
  - Admin endpoint (`API-73`, `PATCH /api/v1/admin/speaker-submissions/{id}/schedule`) under `events FOR UPDATE` → `event_participations FOR UPDATE` → `speaker_submissions FOR UPDATE` validating that scheduled bounds fall within `[event.starts_at, event.ends_at]`, paired with an out-of-bounds guard on `API-32` (`409 session_schedule_out_of_bounds`).
  - Expose schedule fields on `PublicProgramItemView` (`API-16`), ordered deterministically by `(session_starts_at ASC NULLS LAST, display_order ASC, reviewed_at ASC NULLS LAST, id ASC)`, and render a responsive agenda timeline on `EventDetailPage.tsx`.
- **Two-party opt-in attendee slide sharing (`ADR-022` safe):**
  - Require both `speaker_share_slides = true` (`API-74`) and `admin_share_slides_approved = true` (`API-73`, disallowing self-approval and auto-resetting to `false` on any file replacement/deletion in `API-27`/`API-28`).
  - Protected download endpoint (`API-75`) for confirmed participants (`registered` attendees, `approved` speakers of the event, and Admins) once `now >= event.starts_at` and `event.status IN ('published', 'completed')`, issuing short-lived presigned GET URLs (`Cache-Control: no-store`).
- **Plan File:** `docs/superpowers/plans/2026-11-17-event-agenda-and-slide-sharing.md` (**Implemented & Verified locally (working tree)**).

---

## Finding 3 — `.ics` Calendar Export & Pre-Event Reminder Emails

### Gap Observed in Current Codebase
1. **No calendar export (`.ics`):** Although `/events` now offers FullCalendar discovery (`frontend/src/components/events/EventsCalendar.tsx`) and `events` carries `starts_at`, `ends_at`, `timezone`, and `location`, users cannot export an event to Apple Calendar, Outlook, or Google Calendar.
2. **No pre-event reminders:** Between approval (`API-50` / `API-40`) — which may happen weeks before `starts_at` — and event start, no reminder email is sent. Confirmed attendees and approved speakers can forget the start time or miss last-minute preparation.

### Proposed Scope & Architectural Fit
- **RFC 5545 `.ics` export endpoint (`API-76`):**
  - Optional-auth endpoint `GET /api/v1/events/{event_id}/calendar.ics` returning `text/calendar; charset=utf-8` (`Content-Disposition: attachment; filename="event-<pid>.ics"`, `Cache-Control: private, no-store`, `Vary: Authorization`).
  - Uses `OptionalUser` + `policies::can_view_online_url` so guests, `pending`, and `waitlisted` viewers receive public venue/time metadata only (`online_url` strictly excluded), while authenticated `registered` attendees, `approved` speakers, and Admins receive authorized details via a Bearer-aware `fetch` + `Blob` download helper in the SPA.
- **Scheduled 24-hour pre-event reminder emails:**
  - Add a Loco `Task` (`enqueue_event_reminders`) wired into `config/*.yaml` scheduler (`run every 5 minutes`), scanning `published` events whose `starts_at` falls in `(now() + 1h, now() + 24h]`.
  - Enqueues one deduplicated outbox event `event.reminder_24h:<event_id>` per event (`ON CONFLICT (dedupe_key) DO NOTHING`), fanning out via `OutboxDispatchWorker` to confirmed `registered` attendees and `approved` speakers under `v1.6` `require_email_ownership_for_event_emails`, skipping if `starts_at <= now()` before SMTP.
- **Plan File:** `docs/superpowers/plans/2026-11-17-calendar-ics-and-event-reminders.md` (**Implemented & Verified locally (working tree)**).

---

## Finding 4 — Event-Day Check-In, QR Tickets & Admin Attendance/No-Show History

### Gap Observed in Current Codebase
1. **No attendance truth after `registered` / `approved`:** Once an event transitions to `completed`, `event_participations` records who was approved (`registered` / `approved`), while `event_tickets` + `event_check_ins` (`docs/superpowers/plans/2026-11-17-ticket-check-in.md`, `API-70..72`) add event-day QR/manual admission.
2. **Curated review blind spot (`AdminUserDetailPage` / `AdminRegistrationsQueuePage` / `AdminWaitlistPage`):** Because seats are scarce and curated by Admins (`v1.4` approval + `v1.7` waitlist promotion), repeat no-shows waste seats that could have gone to waitlisted applicants — yet Admins reviewing a `pending` application or `waitlisted` candidate have no visibility into the applicant's past confirmed-vs-checked-in record, and `event_check_ins` initially indexes only leading `event_id` (not leading `user_id`).

### Proposed Scope & Architectural Fit
- **Phase 2 companion atop `2026-11-17-ticket-check-in.md` (`API-70..72`):**
  - Add `ix_event_check_ins_user_time (user_id, checked_in_at DESC, id DESC)` for fast single-user and batch-applicant lookups.
  - Compute **cutover-safe & unscanned-event-safe `no_show_count`** (counting a completed `attendee/registered` row only when an `event_tickets` row was issued **and** at least one check-in was recorded at that event, preventing false positives on pre-cutover events, online webinars, or unscanned meetups).
  - Add `API-77` (`GET /api/v1/admin/users/{id}/attendance`) and extend `API-44` (`AdminUserDetailView`), `API-50..53` (`AdminRegistrationView`), `API-66` (`AdminWaitlistItemView`), and `API-36` (`AttendeeView` / `AttendeeSummary`).
- **Plan File:** `docs/superpowers/plans/2026-11-17-attendance-and-no-show-insights.md` (**Implemented & Verified locally (working tree)**, companion to `docs/superpowers/plans/2026-11-17-ticket-check-in.md`).

---

## Finding 5 — Post-Event Feedback & Speaker Session Ratings

### Gap Observed in Current Codebase
1. **Lifecycle dead-end after `completed`:** Once `complete_past_events` marks an event `completed`, neither organizers nor speakers receive structured feedback, ratings, or takeaways from attendees.
2. **No closed-loop speaker growth:** Speakers invest effort into proposals and slides (`speaker_submissions` + `speaker_submission_files`), yet `MySubmissionDetailPage.tsx` has no post-event attendee rating summary or constructive feedback view.

### Proposed Scope & Architectural Fit
- **Event & session feedback schema:**
  - `event_feedbacks` (1:1 per `(event_id, user_id)`, `overall_rating 1..5`, optional `comment 1..2000`) and `speaker_session_feedbacks` (1:1 per `(submission_id, user_id)`, `rating 1..5`, optional `comment 1..1000`), with `ON DELETE RESTRICT`, `REVOKE DELETE` in `deploy/postgres/harden.sql`, and child-first truncation in `App::truncate`.
- **Eligibility & privacy invariants (`API-78..83`):**
  - Active `attendee/registered` participants can submit/edit within `[event.ends_at, event.ends_at + 30 days]` (opening immediately at `ends_at` even before the 10-minute `complete_past_events` cron tick); self-rating own talk is forbidden (`403`).
  - Public endpoints expose zero ratings; speakers see aggregate stats + strictly anonymized `{ rating, comment }` items for their own talk (`API-81`, honoring `BL-06` owner-only isolation); Admins get full summary + attributed paginated feedback (`API-82..83`) on `AdminEventDetailPage.tsx`.
- **Plan File:** `docs/superpowers/plans/2026-11-17-post-event-feedback-and-ratings.md` (**Implemented & Verified locally (working tree)**).

---

# Part II — Wave 2: UX Polish, Organizer Operations & Production Hardening (Findings 6–13)

## Finding 6 — Vietnamese Diacritic-Insensitive & Cross-Program Search (`f_vn_fold` + `đ/Đ` + `pg_trgm`)

### Gap Observed in Current Codebase
1. **Diacritic-sensitive `ILIKE` misses natural Vietnamese queries:** In `src/models/events.rs:517-522` (`"events"."title" ILIKE $1 ESCAPE chr(92)`), `src/services/admin_users.rs`, and `src/services/waitlist.rs`, substring search is accent-sensitive. Typing `"da nang"`, `"chia se"`, or `"nguyen an"` fails to match `"Đà Nẵng"`, `"Chia sẻ"`, or `"Nguyễn An"`. Furthermore, PostgreSQL's `unaccent` extension is neither `trusted` (would fail under `NOSUPERUSER` `app_owner` in `deploy/postgres/roles.sql` / `tests/queue/db_roles.rs`), nor `IMMUTABLE`, nor able to fold `đ`/`Đ`.
2. **Title-only public search (`API-14`):** Visitors searching `/events` for a venue name, an approved speaker's name, a talk topic, or a technology tag (e.g. `"rust"`, `"postgres"`) get zero results unless that exact word also appears in `events.title`.
3. **Unindexed leading-wildcard `%...%` scans & missing Admin queue search:** Plain `ILIKE '%term%'` cannot use a standard B-tree index as event and user tables grow, and `API-36`, `API-38`, and `API-52` lack a `q` search filter.

### Proposed Scope & Architectural Fit
- **Superuser-free database normalization & indexing:**
  - Enable PostgreSQL 17's trusted `pg_trgm` extension (`CREATE EXTENSION IF NOT EXISTS pg_trgm;`, runnable by `NOSUPERUSER` `app_owner`) and define a pure SQL `IMMUTABLE PARALLEL SAFE STRICT` helper `public.f_vn_fold(text)` (`normalize(lower($1), NFD)` + `translate(..., 'đłø', 'dlo')` + combining-mark strip) paired with an identical zero-dependency Rust folder (`parse_vn_search_patterns`).
  - Create `GIN (... gin_trgm_ops)` expression indexes on `f_vn_fold(events.title)`, `f_vn_fold(COALESCE(events.venue_name, ''))`, `f_vn_fold(users.name)`, `lower(users.email)`, and `f_vn_fold(speaker_submissions.topic_title)`.
- **Search query enhancements:**
  - Upgrade `API-14`/`API-30` (events), `API-43` (admin users), and `API-66` (admin waitlist), plus add additive `q` (`2..=100` folded chars) to `API-36` (event attendees), `API-38` (admin speaker submissions), and `API-52` (admin registrations).
  - Extend `API-14`/`API-30` event search (`q`) to match `events.title`, `events.venue_name`, **or** an `EXISTS` subquery over `approved` `speaker_submissions` (`topic_title`, `tags`, speaker `users.name`) — strictly excluding unapproved proposals and `online_url`.
- **Plan File:** `docs/superpowers/plans/2026-11-17-vietnamese-search-and-program-discovery.md` (**Reviewed & Approved**).

---

## Finding 7 — Event Cover Banners & Safe Markdown Formatting

### Gap Observed in Current Codebase
1. **Text-only event cards and headers:** `EventsDiscoveryPage.tsx` and `EventDetailPage.tsx` have no cover/banner image support, making event discovery visually uniform even though the backend already ships a hardened image decode, color-profile strip, resize, WebP/PNG/JPEG re-encode, and S3/MinIO storage pipeline (`image` + `moxcms` + `If-Match` version fencing + orphan cleanup) in `src/services/avatars.rs`.
2. **Plain-text-only long descriptions:** Event `description` (up to 20,000 chars) and speaker `topic_description` (up to 5,000 chars) render only with `white-space: pre-line`, preventing structured headings, bullet lists, code blocks, or links in technical talk abstracts.

### Proposed Scope & Architectural Fit
- **Event cover banners (`API-84..86`, reusing the `v1.5` avatar architecture):**
  - Add an `event_banners` lifecycle table (`pending` → `active` → `retired`, with `banner_version` `If-Match` fencing on `events` and `ON DELETE SET NULL` + immutable `event_pid` so `API-33` draft hard-deletes retire banners cleanly under `REVOKE DELETE`) and generalize `src/services/avatar_codec.rs` (`image` + `moxcms` + shared `decode_semaphore`, max `1280x720` sRGB lossless WebP, stripping all EXIF/metadata) plus scheduled `event_banner_cleanup`.
  - Serve active banners for non-draft events from same-origin `/api/v1/events/{event_id}/banner/{banner_id}` (`public, max-age=86400, immutable`, matching `img-src 'self' blob:`; `draft` banners gated to Admins) and render responsive `aspect-ratio: 16 / 9` cover images with zero CLS on `EventCard.tsx` and `EventDetailPage.tsx`.
- **CSP-safe CommonMark rendering (`SafeMarkdown`):**
  - Render `events.description` and `speaker_submissions.topic_description` through a zero-dependency TypeScript CommonMark subset AST → React JSX renderer (`SafeMarkdown.tsx`) with soft-break preservation (`\n` → `<br />`), `https:`/`mailto:` link allowlisting (`rel="noopener noreferrer"`), **zero `dangerouslySetInnerHTML`**, raw HTML escaped as literal text, and no external `<img>` embeds, paired with `Soạn thảo` / `Xem trước` form tabs.
- **Plan File:** `docs/superpowers/plans/2026-11-17-event-banners-and-safe-markdown.md` (**Reviewed & Approved**).

---

## Finding 8 — Self-Service Verified Email Change & Account Deactivation

### Gap Observed in Current Codebase
1. **Immutable user email (`docs/SYSTEM_DESIGN.md` §1.2):** Users who switch workplaces, graduate from university, or lose access to a corporate domain cannot update `users.email` in `/me` (`AccountPage.tsx`).
2. **No self-service account closure:** Users cannot deactivate/close their own account without contacting an Admin to suspend them, and hard-deleting `users` is intentionally forbidden (`ON DELETE RESTRICT` + `REVOKE DELETE` in `deploy/postgres/harden.sql`).

### Proposed Scope & Architectural Fit
- **Two-step verified email change (`API-87..89`, `v1.5`/`v1.6` ownership-preserving):**
  - Add `pending_email`, `email_change_token_hash` (SHA-256 of OS CSPRNG token), `email_change_requested_at`, `email_change_sent_at`, `email_change_notice_sent_at`, `email_change_request_tv`, and `email_change_generation` on `users`.
  - Step 1 (`API-87`, `POST /api/v1/me/email-change`): requires `CurrentUser` + **current password verification** outside DB locks (sharing `SEC-02` Argon2id lockout/semaphore protection), checks normalized `new_email` uniqueness against `users.email`, and dispatches secret-free `AuthEmailWorker` jobs to the **new** address (`EmailChangeConfirm`) and **old** address (`EmailChangeNotice`, covered by `auth_email_sweep`).
  - Step 2 (`API-88`, `POST /api/v1/me/email-change/confirm`): requires `CurrentUser`, locks `users FOR UPDATE`, atomically updates `email = pending_email`, sets **both** `email_verified_at = now()` and `email_ownership_verified_at = now()` (`account_verification_method = 'email_link'`), appends an `account_verification_audits` row (`event_kind = 'ownership_established'`, `method = 'email_link'`, `source = 'email_change'`), clears outstanding reset/verification tokens, increments `token_version = token_version + 1` to revoke other sessions, and returns a fresh `LoginResponse`. `API-89` (`DELETE /api/v1/me/email-change`) cancels a pending request idempotently and bumps `email_change_generation`.
- **Self-service account deactivation (`API-90`, `POST /api/v1/me/deactivate`):**
  - Requires `CurrentUser` + current password confirmation outside locks and blocks if the caller is the last active Admin (`409 cannot_deactivate_last_admin` per `V52`).
  - Inside a single locking transaction strictly in global lock order (`events` → `event_participations` → child tables → `users` → `user_avatars`): cancels/withdraws all active future participations (`attendee/registered` decrementing `registered_count - 1` and triggering `v1.7` FIFO waitlist auto-promotion via `waitlist::promote_eligible_in_tx`; `attendee/pending` & `waitlisted` → `cancelled`; `speaker/pending` & `approved` → `withdrawn` decrementing `approved_speaker_count - 1` and resolving `requested` fallback to `speaker_withdrawn`), disables `notification_preferences`, retires avatars for S3 purge, increments `token_version + 1`, and transitions to terminal `status = 'deactivated'` (`deactivated_at = now()`) while keeping historical rows intact for `ON DELETE RESTRICT` integrity.
- **Plan File:** `docs/superpowers/plans/2026-11-17-verified-email-change-and-account-deactivation.md` (**Created — Ready for Review**).

---

## Finding 9 — One-Click Event Cloning (`POST /api/v1/admin/events/{event_id}/clone`)

### Gap Observed in Current Codebase
1. **Repetitive manual data entry for recurring community events:** Organizers running recurring series (e.g., monthly FCAJ sharing sessions at the same venue or hybrid setup) must manually copy and re-type 13 fields (`title`, `description`, `timezone`, `location`, `capacity`, `speaker_applications_enabled`, `max_speakers`, and 4 separate deadline timestamps) on `AdminEventFormPage.tsx`.

### Proposed Scope & Architectural Fit
- **Clone-to-Draft endpoint (`API-91`, `POST /api/v1/admin/events/{event_id}/clone`, `RequireAdmin`):**
  - Accepts `{ title?: string, starts_at: DateTime, ends_at?: DateTime }` across all 4 source statuses (`draft`, `published`, `completed`, `cancelled`), defaulting `title` via Unicode-scalar-safe 200-char truncation to `"<source.title> (Bản sao)"`.
  - Computes source duration `(source.ends_at - source.starts_at)` to set `new.ends_at = new.starts_at + duration` (when `ends_at` is omitted), and preserves relative lead-time offsets (`offset = source.starts_at - source.<deadline>`) clamped within `ck_events_deadlines` for `registration_closes_at`, `cancellation_deadline`, `speaker_application_closes_at`, and `speaker_materials_closes_at` around `new.starts_at`.
  - Runs under `events FOR UPDATE` → `users FOR SHARE` (`lock_and_guard`), inserts a brand-new `draft` event (`status = 'draft'`, `registered_count = 0`, `approved_speaker_count = 0`, `published_at = None`, zero copied participations, tickets, banners, or outbox rows), and navigates the Admin straight to `/admin/events/:newEventId/edit` via `CloneEventModal` on `AdminEventDetailPage.tsx` and `AdminEventsPage.tsx`.
- **Plan File:** `docs/superpowers/plans/2026-11-17-event-cloning.md` (**Created — Ready for Review**).

---

## Finding 10 — Venue Security CSV Roster Export & Post-Approval Speaker Controls (`Q42`)

### Gap Observed in Current Codebase
1. **No guest-list export for venue security desks:** Physical venues, office towers, and university hosts routinely require an attendee + speaker CSV roster (`name`, `email`, `participation_type`, `ticket_id`, `checked_in_at`) prior to or after an `in_person`/`hybrid` event, which Admins cannot currently export from `AdminEventDetailPage.tsx`.
2. **No Admin post-approval speaker revocation (`Q42`) or revision request (`docs/SYSTEM_DESIGN.md` §1.2, §2.3.8):**
   - If an `approved` speaker has an emergency or becomes unreachable and cannot log in to withdraw (`API-25`), Admins have no way to remove their talk from the public program (`API-16`) and free up `max_speakers` capacity.
   - If a `pending` speaker proposal has a minor issue (e.g., missing bio detail or overly broad abstract), Admins can only `approve` or terminally `reject` (`API-41`), forcing the speaker to start a brand-new submission from scratch.

### Proposed Scope & Architectural Fit
- **Formula-injection-safe CSV export (`API-92`, `GET /api/v1/admin/events/{event_id}/roster.csv`, `RequireAdmin`):**
  - Streams UTF-8 BOM (`\u{FEFF}` so Microsoft Excel renders Vietnamese diacritics accurately) RFC 4180 CSV (`REPEATABLE READ READ ONLY` snapshot with `to_regclass`-guarded `ticket_code`/`checked_in_at` columns) served with `Cache-Control: no-store`, `X-Content-Type-Options: nosniff`, and `Content-Disposition: attachment`, downloaded via a Bearer-authenticated SPA `Blob` helper (`downloadApiFile`).
  - **CSV Injection Defense (OWASP):** Prefixes any cell value starting with `=`, `+`, `-`, `@`, `\t`, or `\r` (raw or after stripping leading ASCII/Unicode whitespace, control chars, and zero-width format chars) with a single quote `'` before RFC 4180 quoting so attacker-chosen names/titles can never execute spreadsheet formulas on an Admin's machine.
- **Post-approval speaker revocation & revision requests (`API-93..95`):**
  - **Admin revoke (`API-93`, `POST /api/v1/admin/speaker-submissions/{id}/revoke`):** Transitions `approved → revoked` with a mandatory `review_note` (`1..=1000` chars) under `events FOR UPDATE` → `event_participations FOR UPDATE` → `speaker_submissions FOR UPDATE` → `speaker_submission_fallbacks FOR UPDATE` → `users FOR SHARE`, atomically decrementing `approved_speaker_count - 1` before `event.starts_at`, invalidating live ticket admission while preserving `speaker_submission_fallbacks`, recording `reviewed_by`/`reviewed_at`, and emitting a transactional `speaker_submission.revoked` notification.
  - **Request changes (`API-94`, `POST /api/v1/admin/speaker-submissions/{id}/request-changes`) & speaker resubmit (`API-95`, `POST /api/v1/me/speaker-submissions/{id}/resubmit`):** `API-94` transitions `pending → revision_requested` (kept in `uq_event_participations_active` with `speaker_submissions.revision_count`-deduped `speaker_submission.revision_requested` notification), allowing the speaker to edit (`API-24`) even after `speaker_application_closes_at` has passed (up to `event.starts_at`) and resubmit back to `pending` via `API-95`.
- **Plan File:** `docs/superpowers/plans/2026-11-17-roster-csv-and-speaker-revocation.md` (**Created — Ready for Review**).

---

## Finding 11 — In-App System Health Dashboard (`ops_report` UI) & Unified Admin Audit Log (`V53` / `Q51`)

### Gap Observed in Current Codebase
1. **CLI-only operational visibility (`src/services/ops.rs`):** `ops::collect_snapshot` already computes 20+ golden operational & data-integrity metrics (`outbox_pending`, `outbox_failed`, `email_pending_stale_1h`, `expired_outbox_leases_5m`, `queue_backlog_5m`, `registration_counter_drift`, `approved_speaker_count_drift`, `attendee_decision_mismatch`, etc.), but is only accessible by SSH-ing into the VM to run `cargo loco task ops_report`.
2. **Fragmented Admin audit trail (`V53` / `Q51` in `docs/IMPLEMENTATION_BACKLOG_v1.3.md`):** While `v1.5` added `account_verification_audits` and `v1.6` added `email_ownership_policy_audits`, high-impact Admin mutations — role changes (`API-49`), user suspensions/reactivations (`API-45/46`), event cancellations (`API-34`), and manual FIFO waitlist overrides (`API-67` with `override_fifo = true`) — are logged only to stdout/tracing or scattered columns, with no unified append-only DB audit table or Admin viewer.

### Proposed Scope & Architectural Fit
- **In-app System Health screen (`/admin/health` + `API-96`, `GET /api/v1/admin/ops/health`):**
  - Thin `RequireAdmin` controller calling `ops::collect_snapshot(&ctx)` (+ `v1.7` waitlist/fallback invariant checks and storage cleanup gauges, preserving PostgreSQL 17 `app_runtime` vs `loco_queue` role isolation via a bounded 1-connection `QueueMonitorPool` in `ctx.shared_store`) with `Cache-Control: no-store`.
  - Renders green/red `healthy` banner, breached threshold pills (`OpsSnapshot::breaches()`), queue/outbox/email/storage gauges, and zero-drift invariant checkmarks directly in the Admin SPA (`AdminHealthPage.tsx`).
- **Unified append-only `admin_audit_logs` (`API-97`, `GET /api/v1/admin/audit-logs`, closing `V53` / `Q51`):**
  - Create `admin_audit_logs` (`id`, `pid`, `actor_user_id`, `action`, `target_type`, `target_pid`, `metadata jsonb`, `created_at`) with `REVOKE UPDATE, DELETE ON admin_audit_logs FROM app_runtime;` in `deploy/postgres/harden.sql`, child-first `App::truncate`, and zero PII/passwords/tokens in `metadata` (`AuditPayload` + read-time display resolution).
  - Write audit rows inside the existing transactions of `admin_users::{change_role, suspend, reactivate}`, `identity` (admin account verification), `events::{publish, cancel, delete}`, `waitlist::{admin_promote, admin_promote_next}`, and `email_ownership_policies::update_admin_settings`, surfaced in a filterable `/admin/audit-logs` viewer (`AdminAuditLogsPage.tsx`).
- **Plan File:** `docs/superpowers/plans/2026-11-17-ops-health-dashboard-and-admin-audit-log.md` (**Created — Ready for Review**).

---

## Finding 12 — Close Open Security & Phase 6 Production Gates (`V26`, `V11`, `V27/V28/V35`, `V51`, `SEC-13`)

### Gap Observed in Current Codebase
Tracked as open or `Risk Acceptance Proposed` in `docs/security-review.md` (§5 & §7) and `docs/IMPLEMENTATION_BACKLOG_v1.3.md`:
1. **`V26` (`R2` / `RR2` — Post-`complete_upload` PUT overwrite window):** `speaker_submission_files` does not store the object `etag` returned by `ctx.storage.stat()` during `complete_upload` (`API-27`), leaving a residual window within the 600s presigned-PUT TTL where the uploader could overwrite the S3 object with different bytes after magic-byte/size verification passed.
2. **`SEC-13` (CI supply-chain hardening):** Third-party GitHub Actions in `.github/workflows/ci.yaml` are not all pinned to full 40-char commit SHAs, and CI does not yet run a container/filesystem vulnerability scan (`Trivy`) on the production `Dockerfile` image.
3. **Pending Phase 6 external/release verification gates:**
   - **`V11`:** `services::identity::tests::argon2id_release_timing` is `#[ignore]` in debug builds and awaits recorded `--release` timing & concurrency verification on target CPU sizing.
   - **`V51`:** `deploy/release.sh --maintenance` has been verified against PostgreSQL 17 with a stubbed `docker compose` CLI (`test_m5_gate_and_release.sh`), awaiting a recorded live multi-container Compose stop-then-migrate transcript.
   - **`V27` / `V28` / `V35` (AWS S3 leg):** Verified locally on MinIO (including STS Policy B without `s3:ListBucket`), awaiting staging AWS S3 verification (or formal Product confirmation that production runs self-hosted MinIO).
   - **Minor compose hygiene (`SEC-14` note):** Remove unused `FRONTEND_ORIGIN` env remnants from `deploy/docker-compose.prod.yml` and `deploy/.env.prod.example`.

### Proposed Scope & Architectural Fit
- **Close `V26` in code (zero new API IDs; hardens `API-27`, `API-29`, and `API-42` in place, reusable by `API-75`):** Add nullable `etag varchar(128)` (`NOT VALID` + `VALIDATE CONSTRAINT`) to `speaker_submission_files`, bracket `read_magic_prefix` between pre/post `stat_object` TOCTOU checks in `complete_upload` (`API-27`), re-verify `stat.etag` + `size_bytes` (`409 file_integrity_mismatch`) before minting download URLs (`API-29` owner, `API-42` Admin), and add opportunistic legacy `etag` backfill + `submission_file_cleanup mode:audit`.
- **Supply-chain (`SEC-13`), Compose (`SEC-14`), & Phase 6 gate closures (`V11`, `V51`, `V27/V28/V35`):** Pin all `.github/workflows/{ci.yaml,deploy.yml}` actions to immutable 40-char commit SHAs, add a blocking post-incident `aquasecurity/trivy-action` (`v0.35.0+`) container scan job, clean up unused `FRONTEND_ORIGIN` declarations in `deploy/` and `.env.example`, and execute + record the `V11` (`cargo test --release -- --ignored argon2id_release_timing`), `V51` live multi-container Compose maintenance rehearsal, and `V27/V28/V35` storage verification artifacts under `docs/verification/`.
- **Plan File:** `docs/superpowers/plans/2026-11-17-security-and-phase6-gate-closures.md` (**Created — Ready for Review**).

---

## Finding 13 — Modularize Large Service & Frontend Page Files ("Fat Model, Slim Controller" Alignment)

### Gap Observed in Current Codebase
Rapid feature delivery across `v1.3` → `v1.7` produced several 700–2,106 line files that concentrate SQL queries, domain state machines, and orchestration in `src/services/` or single React page/editor components:
- Backend: `src/services/submission_files.rs` (~2,106 lines), `src/services/participation.rs` (~1,991 lines), `src/services/avatars.rs` (~1,819 lines), `src/services/speaker_submissions.rs` (~1,701 lines), `src/settings.rs` (~1,505 lines), `src/services/avatar_codec.rs` (~1,459 lines), `src/services/email_notifications.rs` (~1,110 lines), `src/services/outbox.rs` (~1,036 lines), `src/services/events.rs` (~998 lines).
- Frontend: `frontend/src/pages/admin/AdminUserDetailPage.tsx` (~1,002 lines), `frontend/src/components/account/AvatarEditor.tsx` (~817 lines), `frontend/src/pages/me/MyParticipationsPage.tsx` (~792 lines), `frontend/src/pages/public/EventDetailPage.tsx` (~773 lines), `frontend/src/pages/admin/AdminEventDetailPage.tsx` (~704 lines).

As Wave 1 and Wave 2 features land, continuing to append to these files increases merge conflicts, slows review comprehension, and drifts from the model-centric conventions in `.claude/skills/loco/doctrine.md`.

### Proposed Scope & Architectural Fit
- **Pure behavior-preserving 6-task structural refactor (zero new API IDs, zero schema or wire-format changes):**
  - Split `src/services/{outbox,email_notifications}.rs` (`claim`, `published_fanout`, `single_recipient`, `recheck`, `delivery`), `src/services/submission_files.rs` (`validation`, `storage_driver`, `upload`, `download`, `cleanup`), `src/services/speaker_submissions.rs` (`proposals`, `admin_review`, `fallback`, `queries`), `src/services/{participation,events}.rs`, `src/services/{avatars,avatar_codec}.rs`, and `src/settings.rs` into focused directory modules with full `mod.rs` `pub`/`pub(crate)`/`#[doc(hidden)]` re-exports, moving single-table queries, atomic counters, and consuming `ActiveModel` transitions onto `src/models/*` per `.claude/skills/loco/doctrine.md`.
  - Decompose `AdminUserDetailPage.tsx`, `EventDetailPage.tsx`, `MyParticipationsPage.tsx`, `AdminEventDetailPage.tsx`, and `AvatarEditor.tsx` into cohesive subcomponents under `frontend/src/components/{admin,events,participations,account}/` (removing all 6 `react-refresh/only-export-components` suppressions with zero DOM/ARIA regressions).
  - Gate every slice on 100% green `cargo fmt --all --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `npm.cmd --prefix frontend run lint`, `npm.cmd --prefix frontend test`, and `npm.cmd --prefix frontend run build` with zero test deletions.
- **Plan File:** `docs/superpowers/plans/2026-11-17-modularize-services-and-pages.md` (**Created — Ready for Review**).

---

## Finding 14 — Admin Manual Email Dispatch & Template Test Console (All 14 Email Types)

### Gap Observed in Current Codebase
1. **Failed-only retry & no manual send/resend:** `API-48` (`POST /api/v1/admin/email-notifications/{id}/retry`) in `src/services/email_notifications.rs:1317-1348` only allows retrying rows with `status == 'failed'`. Admins cannot manually trigger an auth email (`verification`, `password_reset`, `email_ownership`), send an on-demand `event_reminder_24h` outside the 24h cron window, or re-send a previously `sent` or `skipped` notification after a user updates their email ownership or asks for another copy.
2. **No template preview or SMTP test console:** Admins have no in-app way to preview rendered Tera templates (`subject.t`, `text.t`, `html.t`) or send a safe `[THỬ NGHIỆM]` test email across all 14 email types (and their `approved`/`rejected`/`fallback_source` variants) without mutating live domain rows.

### Proposed Scope & Architectural Fit
- **Zero-migration manual dispatch & preview endpoints (`API-98..101`):**
  - `API-98` (`POST /api/v1/admin/emails/preview`) & `API-99` (`POST /api/v1/admin/emails/send-test`): render and test-send `[THỬ NGHIỆM]`-prefixed previews for all 14 email types (3 `AuthEmailKind` + 11 `EmailNotificationType`) with non-functional placeholder tokens, zero `online_url`, per-Admin rate limiting, and active-Admin recipient restriction in production (`test_allow_any_recipient = false`).
  - `API-100` (`POST /api/v1/admin/emails/dispatch`) & `API-101` (`POST /api/v1/admin/email-notifications/{id}/resend`): synchronously validate real DB state preconditions and `v1.6` email ownership / opt-in rules before enqueueing `AuthEmailWorker` (binding `email_ownership_request_tv = user.token_version`), upserting/resetting `email_notifications` (minting a fresh `Message-ID` when re-sending a `sent` row so Gmail/Exchange does not deduplicate it), or re-arming `outbox_events` fan-outs.
  - Add `ManualEmailModal.tsx` (`Gửi thực tế` + `Xem trước & Gửi thử` tabs) wired into `AdminNotificationsPage.tsx` (alongside `skipped_reason` display and row-level `"Gửi lại"`), `AdminUserDetailPage.tsx`, and `AdminEventDetailPage.tsx`.
- **Plan File:** `docs/superpowers/plans/2026-11-18-admin-manual-email-dispatch.md` (**Created — Ready for Review**).

---

# Part III — Wave 3: Community Growth, Organizer Power Tools, Auth Resilience & DX Quality (Findings 15–22)

## Finding 15 — Targeted Organizer Event Announcements & Participant Broadcasts

### Gap Observed in Current Codebase
1. **Lifecycle-only automated emails (`src/services/outbox.rs`, `src/mailers/event_notifications.rs`):** The outbox and notification pipeline only triggers on automated state transitions (`event.published`, cancellation, schedule edits, 24h reminders, and application/fallback outcomes).
2. **Read-only Admin notification tab (`AdminEventDetailPage.tsx:658-695`):** Organizers have **zero way** to compose targeted custom logistics or follow-up broadcasts to an event's confirmed participants (e.g., pre-workshop GitHub/setup prerequisites, building gate/parking/Wi-Fi instructions for `registered` attendees, AV/rehearsal briefings for `approved` speakers, or post-event recording/thank-you notes on `completed` events).

### Proposed Scope & Architectural Fit
- **Append-only `event_announcements` model & outbox fan-out (`API-107..109`):**
  - Create `event_announcements` (`event_id`, `sent_by`, `audience` in `'confirmed_all' | 'registered_attendees' | 'approved_speakers'`, `subject` `3..=160` single-line, `body` `10..=10_000` multi-line, `outbox_event_id` `ON DELETE SET NULL` for `purge_history` safety) with `ON DELETE RESTRICT` to `events`/`users` (safe for `API-33` draft deletion because announcements require `event.status IN ('published', 'completed')`), `REVOKE UPDATE, DELETE ON event_announcements FROM app_runtime;` in `deploy/postgres/harden.sql`, child-first `App::truncate`, and `NOT VALID` + `VALIDATE CONSTRAINT` expansion of `m20261803`'s 11 outbox/email types to 12.
  - Under `events FOR UPDATE` → `users FOR SHARE`, enforce per-event anti-spam limits (`max_per_event_24h = 3`, `min_interval_seconds = 300`) and atomically insert `outbox_events` (`event.announcement:<announcement_id>`) + `event_announcements` via `nextval` without requiring `UPDATE` privileges.
  - Keyset-batch recipients through `OutboxDispatchWorker` + `SendEmailNotificationWorker` under `v1.6` `require_email_ownership_for_event_emails` (allowing `published | completed` events in `recheck_and_render`, escaping every line via Tera `| escape_html`, and never embedding `events.online_url`), paired with Admin delivery telemetry (`API-108`, `GET /api/v1/admin/events/{event_id}/announcements`) on `AdminEventDetailPage.tsx` and a role-scoped `SafeMarkdown` feed (`API-109`, `GET /api/v1/events/{event_id}/announcements`) on `EventDetailPage.tsx`.
- **Plan File:** `docs/superpowers/plans/2026-11-18-event-announcements-and-broadcasts.md` (**Implemented (`feat/wave-3`, renumbered `API-107..109`)**).

---

## Finding 16 — Automated `ts-rs` API Contract Generation, Live Drift Fixes & Route-Level Bundle Splitting

### Gap Observed in Current Codebase
1. **Compiled-but-unused `ts-rs` & verified Rust↔TS contract drift:** `Cargo.toml:45` already ships `ts-rs = { version = "12", features = ["chrono-impl", "serde-compat"] }` (without `"uuid-impl"`), yet **0 of the 12 modules (88 structs) in `src/views/*.rs`** derive `TS`. `frontend/src/types/api.ts` (`947` lines) is 100% hand-maintained and already contains 6 verified wire/UI drift bugs:
   - `AdminEmailView` (`src/views/notifications.rs:120-133` vs `api.ts:626-638`): Rust sends `event: Option<EmailEventView>`, `last_error_code`, and `failed_at`; TypeScript declares nonexistent `event_id`, `user_id`, and `next_retry_at` and omits `event`, `last_error_code`, and `failed_at`.
   - `NotificationSummaryView` (`notifications.rs:78-79` vs `api.ts:602-603`): `fanout_cursor` and `fanout_upper_bound` serialize as JSON numbers (`Option<i64>`), typed in TS as `string | null`.
   - `AdminEventSummaryView` / `AdminEventView` (`events.rs:253-285` vs `api.ts:188-217`): missing in TS (`AdminEventsPage.tsx:50` drops `waitlisted_count`; `AdminEventDetailPage.tsx` omits the waitlist stat card and `<option value="waitlisted">` attendee filter).
   - `AdminSpeakerSubmissionSummaryView` (`speaker_submissions.rs:489` vs `api.ts:490-505`) omits `attendee_fallback: AttendeeFallbackSummaryView`, and `DownloadUrlView` (`71-75` vs `api.ts:476-480`) marks required fields optional.
   - `AttendeeBrief.email` (`registrations.rs:219` vs `api.ts:289`) is `Option<String>` in Rust but non-null `string` in TS.
   - `ApplyToSpeakPage.tsx:82-84` only guards `status === 'registered' || status === 'pending'`, missing `'waitlisted'` (`v1.7`), letting waitlisted users complete the proposal form before failing with `409 participation_conflict`.
2. **Zero route-level code splitting (`frontend/src/App.tsx:5-33`):** All 29 page components (including all 13 `/admin/*` screens, `AdminCheckInPage` + `qr-scanner`, and `MyTicketPage` + `qrcode.react`) are eagerly imported in the root entry bundle.

### Proposed Scope & Architectural Fit
- **Zero-migration, zero-new-API-ID contract automation & bundle splitting:**
  - Enable `uuid-impl` on `ts-rs = "12"` (binding to existing locked `uuid 1.29.2`), bridge `PagerMeta` via `PageMeta` + `#[ts(as = "PageMeta")]`, annotate all 54 `i64`/`u64`/`usize` view fields with `#[ts(type = "number")]` / `"number | null"` (preserving omitted `Debug` on `TicketView` & `CheckInResponseView`), and export deterministic LF-normalized bindings to `frontend/src/types/generated/` via a sequential Windows-safe `tests/ts_bindings.rs` gate (`!content.contains("bigint")` + zero-orphan check + `.github/workflows/ci.yaml` drift check).
  - Keep `frontend/src/types/api.ts` as the backward-compatible barrel + request-payload module and fix all 6 verified UI/status drift bugs across `AdminNotificationsPage.tsx`, `AdminEventsPage.tsx`, `AdminEventDetailPage.tsx`, `AdminReviewQueuePage.tsx`, `AdminCheckInPage.tsx`, and `ApplyToSpeakPage.tsx`.
  - Keep public discovery and primary auth (`EventsDiscoveryPage`, `EventDetailPage`, `LoginPage`, `RegisterPage`, `NotFoundPage`) eager while splitting the remaining 24 `/admin/*`, QR, and secondary `/me/*` screens behind auth-first `React.lazy()` + `<Suspense fallback={<LoadingState />}>` + a CSP-safe `ChunkErrorBoundary` (`vite:preloadError` single-reload guard).
- **Plan File:** `docs/superpowers/plans/2026-11-18-ts-rs-contracts-and-bundle-splitting.md` (**Implemented (`feat/wave-3`)**).

---

## Finding 17 — Public SEO, Social Link Unfurling (`OpenGraph` / `JSON-LD` `Event` Schema), `/sitemap.xml` & Dynamic Page Titles (`WCAG 2.4.2`)

### Gap Observed in Current Codebase
1. **Static stub HTML shell (`frontend/index.html` & `config/production.yaml:59-67`):** `frontend/index.html` contains only `<title>FCAJ DN</title>` with zero `<meta name="description">`, `og:*`, `twitter:*`, canonical URL, or `schema.org/Event` `application/ld+json`. Non-JS link unfurlers (Zalo, Facebook, Slack, Discord, Telegram, LinkedIn, Google) render every shared `/events/{event_id}` link as a blank `"FCAJ DN"` card, and neither `/robots.txt` nor `/sitemap.xml` exists.
2. **Static `document.title` across all SPA routes (`WCAG 2.4.2`):** Zero pages update `document.title`, leaving every browser tab, history entry, and screen-reader route announcement titled `"FCAJ DN"`.

### Proposed Scope & Architectural Fit
- **Zero-migration, CSP-preserving public crawler routes & dynamic page titles (zero `/api/v1/*` API IDs):**
  - Pre-split `frontend/dist/index.html` once at boot into `Arc<SpaShellTemplate>` in `ctx.shared_store` and register read-only Axum routes `GET /robots.txt` (`Disallow: /admin`, `/me`, `/api`), `GET /sitemap.xml` (bounded XML-escaped public non-draft events), and `GET /events/{event_id}` (running before Loco's `StaticAssets` fallback).
  - Enrich `<head>` on `GET /events/{event_id}` **only** for `status IN ('published', 'completed', 'cancelled')` with HTML-escaped `<title>`, `Asia/Ho_Chi_Minh` + Markdown-stripped `<meta name="description">`, `og:*` / `twitter:*` tags (integrating Wave 2's `event_banners` via `to_regclass('public.event_banners')`), and a W3C CSP Level 3 `script-src 'self'`-compliant `<script type="application/ld+json">` (`\u003c`/`\u003e`/`\u0026`/`\u2028`/`\u2029`-escaped `schema.org/Event` with **zero `online_url`**; `draft`/unknown/invalid UUIDs all return unmodified `default_html` `200 OK` to prevent draft enumeration while preserving Admin SPA preview).
  - Add a zero-dependency `useDocumentTitle` hook across all 28 SPA routes / 25 pages.
- **Plan File:** `docs/superpowers/plans/2026-11-18-seo-opengraph-and-page-titles.md` (**Implemented (`feat/wave-3`)**).

---

## Finding 18 — Reusable Speaker Profile Defaults, Public Program Avatars (`Q61`), `Q45` Active-Speaker Filter & Speaker Portfolio

### Gap Observed in Current Codebase
1. **Dead v1.2 `speaker_profiles` read & repetitive bio entry:** `ApplicantView::new` (`src/views/speaker_submissions.rs:366`) reads from the frozen v1.2 `speaker_profiles` table (`None` for all post-v1.2 users), while `users` lacks reusable `headline`, `default_speaker_bio`, or social links—forcing returning speakers to re-enter `speaker_bio` on every `SubmissionForm.tsx`.
2. **Missing public program avatars (`Q61`), suspended speakers on `API-16` (`Q45`), & no speaker portfolio:** `API-56` restricts user avatars to `CurrentUser` (Own/Admin), leaving `ProgramTab.tsx` without speaker photos (`Q61`); `events::public_program` (`API-16`) does not filter `users.status = 'active'` (`Q45`); and visitors have no `/speakers/:speakerId` portfolio of a speaker's approved talks across FCAJ events.

### Proposed Scope & Architectural Fit
- **User speaker profile defaults + `Q45(b)` / `Q61` closures + Speaker Portfolio (`API-110..111`):**
  - Add nullable `headline`, `default_speaker_bio`, `github_url`, `linkedin_url`, and `website_url` on `users` (`NOT VALID` + `VALIDATE CONSTRAINT` length and POSIX `^https://[^[:space:]]+$` checks), editable via `double_option` `PATCH /api/v1/me` (`API-09`), read by `ApplicantView` (with legacy `speaker_profiles` fallback), and pre-filling `SubmissionForm.tsx` (plus optional atomic `save_as_default_bio` on `API-21` in strict global lock order).
  - Filter `API-16` and `API-75` in SQL before `fetch_page` to `users.status = 'active'` (`Q45(b)`, zero pagination drift), batch-load active avatars in 1 query (`Q61`), and expose `API-110` (`GET /api/v1/speakers/{speaker_id}`, `Cache-Control: no-store`) + `API-111` (`GET /api/v1/speakers/{speaker_id}/avatar/{avatar_id}`, streaming EXIF-stripped 512px WebP with Nginx `Cache-Control: public, max-age=86400, immutable` passthrough on `200 OK` and strict `404` anti-enumeration for non-speakers/suspended accounts) + `/speakers/:speakerId` (`SpeakerPortfolioPage.tsx`).
- **Plan File:** `docs/superpowers/plans/2026-11-18-reusable-speaker-profiles-and-portfolio.md` (**Implemented (`feat/wave-3`, renumbered `API-110..111`)**).

---

## Finding 19 — Admin Multi-Factor Authentication (RFC 6238 TOTP, Recovery Codes & Admin Policy)

### Gap Observed in Current Codebase
1. **Single-factor Admin authentication (`src/controllers/auth.rs:100-108`):** `POST /api/v1/auth/login` (`API-04`) authenticates all accounts—including `role = 'admin'`—with password alone (`docs/SYSTEM_DESIGN.md:439`), despite an Admin session carrying platform-wide blast radius (PII exports, `API-63` `email_ownership_policies` toggles noted in `ADR-031`, manual account verification `API-57`, role changes `API-49`, and live event cancellation `API-35`).

### Proposed Scope & Architectural Fit
- **Zero-new-crate RFC 6238 TOTP, recovery codes & `V52`-safe governance (`API-112..115` + `API-04/08/62..64`):**
  - Encrypt 160-bit TOTP secrets at rest with **AES-256-GCM** (`aws-lc-rs 1.19` already in `Cargo.lock`, `user_id` AAD, boot-validated `MFA_ENCRYPTION_KEY`) in `REVOKE DELETE`-safe `user_totp_credentials` + SHA-256 `user_recovery_codes` (`child-first` `App::truncate`), enforcing strictly monotonic 30s step replay protection (`s > COALESCE(last_used_step, -1)` under `FOR UPDATE`).
  - Two-step login (`API-04` returning `200 { status: "mfa_required", mfa_challenge_token, expires_in: 300 }` without resetting `failed_login_attempts` → `API-112` `POST /api/v1/auth/login/mfa`), self-service enrollment (`API-113` `setup`, `API-114` `enable`, `API-115` `disable` with `token_version + 1` rotation, up-front `SEC-02` `locked_until` checks, and Nginx `zone=auth` rate limiting on `/api/v1/me/mfa/`), and a `V52`-safe `require_mfa_for_admins` toggle on `AdminSettingsPage.tsx` (`caller_mfa_required_first` + `last_mfa_admin_protected` + `RequireAdmin` `403 admin_mfa_enrollment_required`).
- **Plan File:** `docs/superpowers/plans/2026-11-18-admin-totp-mfa.md` (**Implemented (`feat/wave-3`, renumbered `API-112..115`)**).

---

## Finding 20 — Transactional Batch Curated Attendee Review (`Q60`) & Stale `pending` Bottleneck Controls (`Q57`)

### Gap Observed in Current Codebase
1. **Sequential single-row review bottleneck (`Q60`):** `AdminRegistrationsQueuePage.tsx` only approves or rejects one row at a time (`API-50`/`API-51`), disabling every action button across the table during each network round-trip.
2. **Stale unreviewed `pending` rows silently stall `v1.7` waitlist promotion (`Q57`):** In `src/services/waitlist.rs:103-116`, `slots_to_promote = max(0, (capacity - registered_count) - active_pending_count)`. Because `pending` rows never expire before `starts_at`, stale unreviewed `pending` applications hold review slots and block `waitlisted` candidates from auto-promoting when `registered` attendees cancel (`API-20`).

### Proposed Scope & Architectural Fit
- **Zero-migration atomic curated batch review & staleness controls (`API-116` + `API-30..36/52`):**
  - Add `API-116` (`POST /api/v1/admin/events/{event_id}/registrations/batch-review`, `RequireAdmin`) accepting `1..=50` explicit `registration_ids`, `decision: 'approve' | 'reject'`, and `review_note`. Under strict global lock order (`events FOR UPDATE` → `event_participations ORDER BY id ASC` → `attendee_applications ORDER BY id ASC` → `users FOR SHARE ORDER BY id ASC`), enforce all-or-nothing `404`/`403` self-review/`409` capacity & state checks, issue `event_tickets` (`v1.8`) on approve, run `waitlist::promote_eligible_in_tx` (`v1.7`) once after batch reject, and enqueue all outbox notifications post-commit.
  - Add `promoted_at`-aware `stale_hours` filtering (`COALESCE(promoted_at, registered_at)`) and `stale_pending_count` (`> 48h`) across `API-52`, `API-36`, `AdminEventView`, and `AdminEventSummaryView`, powering multi-select `BatchReviewModal`, `"Pending > 48h"` filter chips, and waitlist bottleneck callouts.
- **Plan File:** `docs/superpowers/plans/2026-11-18-batch-attendee-review-and-stale-pending.md` (**Implemented (`feat/wave-3`, renumbered `API-116`)**).

---

## Finding 21 — Mobile Ergonomics (`375px`), Bilingual `VI / EN` UI Toggle (`Q25`) & Monochromatic Dark Mode

### Gap Observed in Current Codebase
1. **`375px` horizontal header overflow & mobile Admin nav pushdown:** `.app-header-inner` overflows horizontally (`406px > 375px`, noted in `docs/SYSTEM_DESIGN.md:11779`), `.admin-sidebar` below `900px` renders an always-open multi-row stack pushing `/admin/check-in` down the viewport on phones, and `.admin-users-table` mobile card stacking is not shared with other Admin tables.
2. **Vietnamese-only UI (`Q25`) & light-only CSS tokens:** Hardcoded Vietnamese strings create friction for expat/international speakers in Vietnam (`Q25`), and `tokens.css` lacks a monochromatic dark theme for evening venue check-in.

### Proposed Scope & Architectural Fit
- **Zero-dependency, zero-API-ID responsive, bilingual & dark-mode UX:**
  - Eliminate horizontal overflow down to `320px–375px` via native `<dialog>` `MobileNavDrawer` (`>= 44×44px` targets), collapse `< 900px` `.admin-sidebar` into a sticky `48px` section switcher + `AdminNavDrawer` keeping `/admin/check-in` above the fold, and generalize `.table-responsive-cards` (`data-label`) across Admin queues.
  - Ship a 100% CSP-safe (`script-src 'self'; style-src 'self'`), zero-FOUC monochromatic dark mode (`system | light | dark` via `tokens.css` `@media (prefers-color-scheme: dark)` + line-1 `main.tsx` `themeInit`, WCAG AA `>= 4.5:1` contrast, preserving `#ffffff` QR quiet zones) and a `tsc -b`-checked `VI / EN` dictionary (`frontend/src/i18n/*`) preserving `Asia/Ho_Chi_Minh` wall-clock formatting (`Q67`).
- **Plan File:** `docs/superpowers/plans/2026-11-18-mobile-ergonomics-i18n-and-dark-mode.md` (**Mobile `375px` Ergonomics Implemented (`feat/wave-3`); VI/EN toggle & dark mode superseded by `main`'s English & light monochrome `docs/UI_DESIGN/DESIGN.md` design system**).

---

## Finding 22 — RFC 8058 One-Click `List-Unsubscribe` (`Q15`), PostgreSQL-Coordinated SMTP Rate Limiter (`ADR-009`) & Playwright Browser E2E CI (`V76`)

### Gap Observed in Current Codebase
1. **Missing RFC 8058 One-Click `List-Unsubscribe` (`Q15`, `F8`, `docs/security-review.md:288`):** `EventNotificationMailer` sets only `Message-ID` because `loco_rs::mailer::EmailHeaders` lacks `List-Unsubscribe` / `List-Unsubscribe-Post`, and `API-13` only accepts JSON `{ "token": ... }` rather than RFC 8058 `List-Unsubscribe=One-Click` form POSTs required by Gmail/Yahoo for bulk senders.
2. **Process-local SMTP `RateLimiter` & coupled `worker`+`scheduler` container (`Q16`):** `src/services/rate_limiter.rs` uses an in-memory `Mutex`, `AuthEmailWorker` bypasses it, and `deploy/docker-compose.prod.yml` pins `worker` (`--worker --scheduler`) to `replicas: 1`.
3. **No real-browser Playwright E2E CI gate (`V76`):** `.github/workflows/ci.yaml` runs `axum-test` and `jsdom` Vitest, with no headless Chromium job verifying CSP (`0` `securitypolicyviolation`), Web Worker QR bundling, or `375px` viewport reflow.

### Proposed Scope & Architectural Fit
- **RFC 8058 `API-117`, PostgreSQL `smtp_rate_limits` (`ADR-009`), & Playwright CI (`V76`):**
  - Bridge `ctx.mailer`'s `EmailTransport::{Smtp, Test}` via already-locked `lettre 0.11.23` to emit `List-Unsubscribe` + `List-Unsubscribe-Post: List-Unsubscribe=One-Click` on marketing `event_published` mails, backed by scanner-safe `POST /api/v1/notification-preferences/unsubscribe-one-click` (`API-117`, `405` on `GET`/`HEAD`, verified zero `?token=` logging in Nginx `$uri` and `SafeRequestLog`).
  - Coordinate SMTP permits across **both** `SendEmailNotificationWorker` and `AuthEmailWorker` via an atomic self-healing singleton `smtp_rate_limits (id = 1)` table (`REVOKE DELETE` in `harden.sql`, `< 0.2ms` lock hold, zero Redis dependency), and split scalable `worker` (`start --worker --no-banner`) from `replicas: 1` `scheduler` (`scheduler`) in `deploy/docker-compose.prod.yml` and `deploy/release.sh`.
  - Add a deterministic Playwright Chromium suite (`frontend/e2e/`) + `.github/workflows/ci.yaml` `e2e-browser` job asserting `0` CSP violations, `0` horizontal overflow at `375x812`, full `register -> Mailpit -> login -> apply/waitlist -> Admin approve -> QR check-in`, and live RFC 8058 one-click POST.
- **Plan File:** `docs/superpowers/plans/2026-11-18-one-click-unsubscribe-db-rate-limiter-and-e2e.md` (**Implemented (`feat/wave-3`, renumbered `API-117`)**).

---

# Part IV — Wave 4: Scoped Staff Authz, Deliverability Protection, In-App Inbox, Observability & Event-Day Resilience (Findings 23–30)

## Finding 23 — Scoped Event Staff Roles: Door Check-In Volunteers & Co-Organizers (`event_staff_assignments`)

### Gap Observed in Current Codebase
1. **All-or-nothing global `admin` blast radius (`OWASP API5`, `ADR-017`, `ADR-019`):** `src/authz/mod.rs` and `RequireAdmin` (`src/extractors/current_user.rs:29, 72-85`) enforce a strictly binary global `users.role` (`'user' | 'admin'`). To let 2–4 student volunteers scan QR tickets at the venue door (`API-71`, `API-72`) or let a partner chapter lead co-curate one workshop (explicitly deferred as *"đồng tổ chức"* in `docs/SYSTEM_DESIGN.md:491`), organizers must promote them to global `admin`—granting cross-event PII access across all users (`API-43..44`), account suspension (`API-45`), policy toggles (`API-63`), and live event cancellation (`API-35`).

### Proposed Scope & Architectural Fit
- **Per-event least-privilege `event_staff_assignments` preserving `ADR-017` (`API-113..116` + scoped authorization extensions):**
  - Keep `users.role` strictly `'user' | 'admin'` and add `event_staff_assignments` (`event_id BIGINT NULL REFERENCES events(id) ON DELETE SET NULL`, immutable `event_pid UUID NOT NULL`, `staff_role IN ('check_in_staff', 'co_organizer')`, `status IN ('active', 'revoked')`, `CHECK ((event_id IS NOT NULL) OR (status = 'revoked'))`, `REVOKE DELETE` in `deploy/postgres/harden.sql`, pre-delete draft retirement in `API-33` `events::delete`, and child-first `App::truncate`).
  - Enforce `users.status = 'active'` and `users.email_verified_at IS NOT NULL` both at assignment (`API-114` → `409 staff_user_ineligible`) and at runtime on every scoped request under canonical lock order (`events FOR UPDATE` → `event_participations FOR UPDATE` → detail table → `event_staff_assignments FOR SHARE` → `users FOR SHARE`). `check_in_staff` receives **only** `API-116` (`GET /api/v1/me/staff-events`, zero `online_url`) and `API-71..72` (plus Finding 30 `API-129..130`) on their assigned `event_id` (blocking self-check-in `403 cannot_check_in_own_ticket`); `co_organizer` adds event-scoped read/review of registrations (`API-36`, `API-50..53`, `API-111`), waitlist (`API-66..69`), speaker proposals/schedules (`API-38..42`, `API-73`, `API-92..94`), announcements (`API-102..103`), and feedback (`API-82..83`) while preserving 100% of self-review `403` guards and keeping event create/publish/cancel/delete, staff management (`API-113..115`), `/admin/users`, `/admin/settings`, and `/admin/health` global-Admin-only.
  - Expose `API-113` (`GET /api/v1/admin/events/{event_id}/staff`), `API-114` (`POST /api/v1/admin/events/{event_id}/staff`), `API-115` (`POST /api/v1/admin/events/{event_id}/staff/{staff_id}/revoke`), `API-116` (`GET /api/v1/me/staff-events`), and additive `viewer.staff_role` on `API-15`, paired with `<RequireEventStaffOrAdmin>` on `/admin/check-in` and a global-Admin `"Nhân sự sự kiện"` tab on `AdminEventDetailPage.tsx`.
- **Plan File:** `docs/superpowers/plans/2026-11-18-scoped-event-staff-roles.md` (**Created — Ready for Review**).

---

## Finding 24 — Email Deliverability Protection: Hard-Bounce & Spam-Complaint Suppression Pipeline (`SMTP 5xx` + Authenticated SES Webhook + Admin Controls)

### Gap Observed in Current Codebase
1. **Dead addresses are never suppressed & async post-`250 OK` bounces/complaints are invisible (`docs/security-review.md:79, 286-289`):** `AuthEmailWorker` (`src/workers/auth_email.rs:175-225`) and `email_notifications::fail_permanent` (`src/services/email_notifications.rs:1056-1076`) mark individual `SMTP 5xx` failures terminal without adding the recipient address to any suppression list, `email_notifications.message_id` (`m20261230_000001_notifications.rs:86, 101-105`) has no B-tree index for webhook correlation, and post-`250 OK` Amazon SES hard bounces and ISP spam complaints are completely uningested—risking SES `5%` hard-bounce or `0.1%` complaint account suspension.

### Proposed Scope & Architectural Fit
- **`REVOKE DELETE`-hardened `email_suppressions`, zero-SSRF HMAC webhook & pre-SMTP gates (`API-117..119`):**
  - Add `email_suppressions` (keyed by `email_normalized VARCHAR(320) UNIQUE`, lifted in place via `active = false` + `lifted_by` + `lift_reason`) and append-only PII-hashed `email_delivery_events` (`provider_event_id UNIQUE`, `email_sha256 CHAR(64)`, partial `ix_email_delivery_events_notif_id` for `purge_history` safety), plus partial index `ix_email_notifications_message_id` matching `<...>` and bare `Message-ID`s.
  - Expose `API-117` (`POST /api/v1/webhooks/email/delivery-events`, Nginx `zone=webhook`, `<= 256 KiB` body) verified over raw bytes via constant-time `Hmac<Sha256>` (`|now - ts| <= 300s`, boot-validated `>= 32B` `settings.mail.webhook_secret`, **zero** outbound `SubscribeURL` HTTP fetches / zero SSRF), only upserting `email_suppressions` when a new `provider_event_id` is inserted so delayed webhook retries never re-suppress an Admin-lifted mailbox.
  - Capture synchronous `SMTP 5xx` hard bounces strictly on `"smtp_permanent" | "invalid_address"` (never on template/config errors), enforce pre-SMTP suppression across `outbox`, `recheck_and_render` (`SKIP_EMAIL_SUPPRESSED`), anti-enumeration `auth_email::{issue_token, sweep_unsent}`, `API-48`, and Finding 14 `API-100/101` (`409 recipient_email_suppressed`), auto-disable `event_published` opt-in on `complaint`, surface `email_bounces_24h` / `email_complaints_24h` in `ops::collect_snapshot`, and add `API-118` (`GET /api/v1/admin/email-suppressions`) + `API-119` (`POST /api/v1/admin/email-suppressions/{suppression_id}/lift`) on `AdminNotificationsPage.tsx`.
- **Plan File:** `docs/superpowers/plans/2026-11-18-bounce-and-complaint-suppression.md` (**Created — Ready for Review**).

---

## Finding 25 — In-App Notification Center: Unread Bell, Persistent Inbox & Action Links (Bridging `v1.6` Unproven-Mailbox Skips)

### Gap Observed in Current Codebase
1. **`v1.6` unproven-mailbox accounts & `.edu.vn` mail delays leave users blind to time-sensitive transitions:** Under `require_email_ownership_for_event_emails = true` (`v1.6`), `outbox` and `recheck_and_render` intentionally skip all event/transactional emails for `admin_manual`-verified (`API-57`) and pre-`v1.5` legacy users (`email_ownership_verified_at IS NULL`). Meanwhile, `email_notifications` is an Admin-only SMTP log (`API-47`) and `AppShell.tsx` has **zero** in-app notification bell or `/me/notifications` inbox—so affected users silently miss `v1.7` waitlist promotions, registration/speaker review decisions, 24h reminders, and schedule/cancellation updates unless they manually revisit each page.

### Proposed Scope & Architectural Fit
- **Outbox-materialized `user_notifications` inbox & zero-WebSocket SPA (`API-120..122`, `ADR-009`):**
  - Create `user_notifications` (`ON DELETE RESTRICT` to `users`, `ON DELETE SET NULL` to `events` and `outbox_events`, `UNIQUE (dedupe_key)`, `CHECK (target_path ~ '^/[a-zA-Z0-9/_?=&-]+$' AND target_path !~ '^//')`, 6 composite/partial indexes, `app_runtime` `DELETE` preserved in `harden.sql` for bounded `purge_history` `90d` read / `180d` abandoned-unread `FOR UPDATE SKIP LOCKED` pruning).
  - Idempotently materialize `user_notifications` inside `OutboxDispatchWorker` (`services::outbox` dual-CTE preserving `event.published` `notification_preferences.email_enabled = true` opt-in and `outbox_events.recipients_created` invariants) for active `email_verified_at IS NOT NULL` users **even when `email_ownership_verified_at IS NULL`**, strictly omitting `events.online_url`, raw tokens, and private review notes.
  - Expose `BL-06` owner-only `API-120` (`GET /api/v1/me/notifications` with `unread_count` & `unread_only`), `API-121` (`POST /api/v1/me/notifications/{notification_id}/read`, returning `404` even for global Admins on foreign rows), and `API-122` (`POST /api/v1/me/notifications/read-all` with `up_to_id` cursor), paired with CSP-clean `NotificationBell.tsx` in `AppShell.tsx` and `/me/notifications` (`NotificationsPage.tsx`) using `>= 30s`-throttled navigation/`visibilitychange` refresh.
- **Plan File:** `docs/superpowers/plans/2026-11-18-in-app-notification-center.md` (**Created — Ready for Review**).

---

## Finding 26 — OpenMetrics `/_metrics` Exporter, Tamper-Proof Backup Heartbeats (`backup_runs`), Keyset Pagination & PostgreSQL `harden.sql` / FK-Index Remediation

### Gap Observed in Current Codebase
1. **Live `deploy/postgres/harden.sql` gap & 8 missing FK/`purge_history`/sort indexes:** `deploy/postgres/harden.sql` never revokes `UPDATE, DELETE` on append-only `event_tickets` and `event_check_ins`; `email_notifications.outbox_event_id` (`ON DELETE SET NULL`) lacks an index (causing `purge_history` `DELETE FROM outbox_events` to sequentially scan 180 days of `email_notifications` under row locks); and 7 additional FK/purge/sort columns across `outbox_events`, `email_notifications`, `event_check_ins`, `attendee_applications`, `event_feedbacks`, and `speaker_session_feedbacks` are unindexed.
2. **Unmonitored `pg_dump` RPO, interactive-JWT-only `API-96` & deep `OFFSET`/`COUNT(*)` cost:** `deploy/backup.sh` records zero DB heartbeat (`ops::collect_snapshot` cannot detect silent cron backup failures), Prometheus/Grafana Agent cannot scrape short-lived Admin JWTs on `API-96`, and `PageParams` allows `MAX_PAGE = 1_000_000` (`OFFSET` up to `100,000,000`) while running `SELECT COUNT(*)` on every `API-47`/`API-72`/`API-97` poll.

### Proposed Scope & Architectural Fit
- **PostgreSQL `harden.sql` + 8-index remediation, `app_owner`-only `backup_runs`, `GET /_metrics` & keyset cursors (zero `/api/v1/*` API IDs):**
  - Add `REVOKE UPDATE, DELETE ON event_tickets, event_check_ins FROM app_runtime;` (retaining `UPDATE` + `REVOKE DELETE` on `event_feedbacks, speaker_session_feedbacks` for `API-79..80` upserts) and create `backup_runs` written exclusively as `app_owner` by `deploy/backup.sh` and `deploy/release.sh --maintenance` (`REVOKE INSERT, UPDATE, DELETE ON backup_runs FROM app_runtime;` so `app_runtime` is `SELECT`-only, all verified in `tests/queue/db_roles.rs`), plus add all 8 missing B-tree indexes (`ix_email_notifications_outbox_event`, `ix_outbox_events_processed_purge`, `ix_email_notifications_created_id`, `ix_event_check_ins_checked_in_by`, `ix_attendee_applications_promoted_by`, `ix_event_feedbacks_user_id`, `ix_speaker_session_feedbacks_user_id`, `ix_speaker_session_feedbacks_participation_id`).
  - Expose zero-crate Prometheus `0.0.4` `GET /_metrics` gated in `deploy/nginx/nginx.conf.template` alongside `/_(ping|health|readiness)` (`127.0.0.0/8`, `::1`, `${PROXY_HEALTH_ALLOW_CIDR}`) plus optional constant-time `Authorization: Bearer <METRICS_SCRAPE_TOKEN>`, backed by a 5s singleflight `MetricsSnapshotCache` (sharing Wave 2 Plan 11's `QueueMonitorPool`), `last_backup_age_seconds` / `backup_healthy`, Argon2 & avatar semaphore permits, and LIFO-outermost lock-free `[AtomicU64]` HTTP counters/histograms with zero PII or UUID labels.
  - Cap unauthenticated listings (`API-14`, `API-16`) via `PublicPageParams` (`MAX_PUBLIC_PAGE = 1_000`) and add backward-compatible `cursor` / `next_cursor` keyset pagination (`(sort_ts, id) < ($1, $2)` with `LIMIT (page_size + 1)`, skipping `COUNT(*)` when `cursor` is supplied) on `API-47`, `API-72`, and Wave 2 `API-97`.
- **Plan File:** `docs/superpowers/plans/2026-11-18-openmetrics-backup-heartbeat-and-db-hardening.md` (**Created — Ready for Review**).

---

## Finding 27 — Post-Event Knowledge Hub: Session Video Recordings, Demo Repo Links, Event Recap & Verifiable Attendance / Speaker Certificates

### Gap Observed in Current Codebase
1. **`completed` events freeze without post-event learning resources & lack attendance/speaker certificates:** Once `complete_past_events` (`src/tasks/complete_past_events.rs`) marks an event `completed`, `API-32` rejects edits and neither `events` nor `speaker_submissions` has fields for an organizer recap, YouTube/video replay URLs, or workshop GitHub demo repositories. Furthermore, despite `event_check_ins` (`API-71`) recording verified door admission, university students (needing club/extracurricular training-point proof — *điểm rèn luyện*) and speakers have no verifiable FCAJ certificates.

### Proposed Scope & Architectural Fit
- **Archive resource links + append-only, no-show-proof `event_certificates` (`API-123..126`):**
  - Add nullable `events.{recap_markdown, recording_url}` and `speaker_submissions.{recording_url, repo_url, resources_locked_by_admin}` (`NOT VALID` + `VALIDATE CONSTRAINT` POSIX `^https://[^[:space:]]+$`), editable without reopening `API-32` schedule/capacity fields via `API-123` (`PATCH /api/v1/admin/events/{event_id}/recap`) and `API-124` (`PATCH /api/v1/me/speaker-submissions/{id}/resources`, with Admin edit/clear/lock moderation on `API-73`), rendered via Wave 2's `SafeMarkdown` and `rel="noopener noreferrer"` external links (preserving `events.online_url` gating and strict `style-src 'self'` CSP with zero iframes).
  - Create append-only `event_certificates` (`REVOKE UPDATE, DELETE` in `harden.sql`, child-first `App::truncate`, 80-bit `OsRng` unambiguous Crockford Base32 `certificate_code` `FCAJ-XXXX-XXXX-XXXX-XXXX`, immutable name/event/topic snapshots). Mint or fetch idempotently via `BL-06` owner-only `API-125` (`POST /api/v1/me/participations/{participation_id}/certificate`) under `events FOR SHARE` → `event_participations FOR UPDATE` → `users FOR SHARE` on `completed` events, **strictly requiring verified `event_check_ins` admission** for `attendee/registered` (`403 attendance_not_verified` for no-shows) or `speaker/approved`.
  - Expose PII-free, `Q45(b)`-safe public verification at `API-126` (`GET /api/v1/certificates/{certificate_code}`, Nginx `zone=auth` throttled) alongside zero-dependency `@media print` A4 landscape `MyCertificatePage.tsx` and `CertificateVerifyPage.tsx` (`QRCodeSVG`).
- **Plan File:** `docs/superpowers/plans/2026-11-18-post-event-knowledge-hub-and-certificates.md` (**Created — Ready for Review**).

---

## Finding 28 — Application-Layer Per-User, Per-Target & Campus-NAT-Safe HTTP Rate Limiting (`UNLOGGED TABLE http_rate_limits`)

### Gap Observed in Current Codebase
1. **Zero app-layer HTTP rate limiting & Campus/Venue Wi-Fi NAT false positives (`OWASP API4 / API6`, `SEC-03`, `Q17`):** `src/client_ip.rs:3-5` notes that all HTTP rate limiting is delegated to Nginx `$binary_remote_addr` (`zone=auth` `10r/m`, `burst=5`). When 50–200 students share a single university or venue Wi-Fi NAT IPv4 during live registration or door sign-in, legitimate users hit `429` errors; conversely, multi-IP attackers bypass per-IP Nginx limits to spam verification/password-reset emails per target address, and invalid ticket scans on `API-71` (`src/models/event_check_ins.rs:380-393`) acquire exclusive `events FOR UPDATE` locks up to `300/min` per IP.

### Proposed Scope & Architectural Fit
- **WAL-free `UNLOGGED TABLE http_rate_limits`, HMAC-blinded buckets & `API-71` pre-lock guard (zero new API IDs):**
  - Add `UNLOGGED TABLE http_rate_limits` (`ADR-009` zero-Redis, zero WAL/PITR archive bloat, `< 1ms` `MATERIALIZED clock_timestamp()` token-bucket & non-consuming `peek` SQL, `app_runtime` `DELETE` preserved for `purge_history` cleanup) keyed by domain-separated `Hmac<Sha256>` (`"fcaj-http-rl-v1:subkey"`) over canonical IPv4 / `/64`-normalized IPv6 `RemoteIP` (`ip_hmac`), normalized emails (`email_hmac`, zero PII at rest, identical pre-DB behavior for existing and non-existent emails), and `user:<actor.id>:<scope>`.
  - Raise `PROXY_AUTH_RATE` from `10r/m` (`burst=5`) to Campus-NAT-safe `60r/m` (`burst=20`) paired with pre-Argon2id / pre-lock `5/min` `email_hmac` and `sensitive_account` budgets across `API-01..06`, `API-09..10`, `API-12..13`, `API-17`, `API-20..21`, `API-24..25`, `API-58..59`, `API-65`, `API-74`, and `API-79..80`, returning header-preserving `429 rate_limited` responses with `Retry-After` and `Cache-Control: no-store`.
  - Add a fast unlocked `events` + `event_tickets` existence pre-check on `API-71` (`event_check_ins::Model::admit`) plus a `20/min` invalid-scan penalty bucket so bogus ticket codes fail with `404`/`429` **before** `begin_locking_tx` / `events FOR UPDATE`, and surface `http_rate_limited_1h` & `http_rate_limit_active_buckets` in `ops_report`.
- **Plan File:** `docs/superpowers/plans/2026-11-18-app-layer-http-rate-limiting.md` (**Created — Ready for Review**).

---

## Finding 29 — Custom Per-Event Registration Intake Questions & Workshop Prerequisites

### Gap Observed in Current Codebase
1. **Single unstructured `reason` textarea for curated workshops (`docs/SYSTEM_DESIGN.md:492`):** Explicitly deferred in §1.2 (*"bộ câu hỏi tùy biến"*), `attendee_applications` (`src/controllers/registrations.rs:39-49`, `migration/src/m20261401_000001_attendee_applications.rs:26-47`) captures only `reason` (`10..1000` chars). Hands-on cloud/coding workshop and university-partner organizers cannot enforce mandatory prerequisite checkboxes (e.g., *"Laptop with Docker installed"*), structured skill-level/track selectors, or university/company fields, nor export structured columns to venue security CSVs (`API-92`).

### Proposed Scope & Architectural Fit
- **Declarative `event_intake_questions`, typed `attendee_application_answers` & speaker fallback parity (`API-127..128`):**
  - Create `REVOKE DELETE`-safe `event_intake_questions` (`event_id BIGINT NULL REFERENCES events(id) ON DELETE SET NULL`, immutable `event_pid`, up to `10` active questions per event across `'short_text' | 'single_select' | 'multi_select' | 'boolean'`, `'archived'` retirement in `API-33` `events::delete` before `DELETE FROM events`), append-only `attendee_application_answers` (`REVOKE UPDATE, DELETE`), and `speaker_submission_fallbacks.intake_answers` JSONB materialized into `attendee_application_answers` on `API-41` fallback activation.
  - Expose `API-127` (`GET /api/v1/admin/events/{event_id}/intake-questions`) and `API-128` (`PUT /api/v1/admin/events/{event_id}/intake-questions` under `events FOR UPDATE`, automatically archiving-and-replacing any question whose `field_type` changes once `answer_count > 0` so historical answers stay 100% type-consistent), plus clone active questions in Wave 2 `API-91`.
  - Validate answers atomically on `API-17`, `API-65`, and `API-21/24` (`422 invalid_intake_questions` on stale/archived `question_id`s vs `400 validation_failed` with `prerequisite_required` requiring `answer_bool == true` on required `boolean` items), expose active definitions on `API-15`, and batch-load answers in **1 SQL `JOIN` query** (`0` N+1) strictly for owners (`API-17..25`) and event Admins/`co_organizer`s (`API-36`, `API-39..41`, `API-50..53`, `API-66`, plus OWASP formula-sanitized columns in Wave 2 `API-92` `roster.csv`).
- **Plan File:** `docs/superpowers/plans/2026-11-18-custom-event-intake-questions.md` (**Created — Ready for Review**).

---

## Finding 30 — Offline-Resilient Event-Day Check-In Queue, Data-Router Unsaved-Form Guards (`useBlocker`) & `20,000`-Char Validation Parity

### Gap Observed in Current Codebase
1. **Network-dependent door check-in (`AdminCheckInPage.tsx:314-381`, `2026-11-17-ticket-check-in.md:52`):** Every QR/manual scan awaits a live `POST /api/v1/admin/events/{id}/check-ins` (`API-71`) round-trip; venue basement or conference Wi-Fi dead-zones stall the admission line completely.
2. **Legacy `<BrowserRouter>` blocks `useBlocker` & `AdminEventFormPage.tsx` `10,000` vs `20,000` char mismatch:** `frontend/src/main.tsx:13-19` mounts `<BrowserRouter>` instead of `createBrowserRouter`, leaving long forms (`AdminEventFormPage`, `ApplyToSpeakPage`, `MySubmissionDetailPage`, `AccountPage`) with zero unsaved-changes protection, while `AdminEventFormPage.tsx:107-108` caps `description` at `10,000` UTF-16 code units despite `src/controllers/admin_events.rs:43, 125` allowing `DESCRIPTION_MAX = 20_000` Unicode scalar chars.

### Proposed Scope & Architectural Fit
- **Zero-migration encrypted offline check-in pack/sync (`API-129..130`), Data-Router `useUnsavedChangesGuard` & `20,000`-char parity:**
  - Add `API-129` (`GET /api/v1/admin/events/{event_id}/check-in-pack`, `Cache-Control: no-store`, `[starts_at - 24h, ends_at)`, compatible with Finding 23 `check_in_staff`) emitting **only 64-char SHA-256 hex digests** of canonical `ticket_code`s (`ticket_code_sha256`), `registration_id`, `participant_name`, `participation_type`, and `checked_in_at`—**zero** raw `ticket_code` secrets, emails, or `online_url`. Encrypt pack + offline queue in `IndexedDB` (`jsdom` fallback) via non-extractable Web Crypto `AES-GCM-256` (`offlineCheckInStore.ts`, wiped on `logout`/`logoutAll`/`401`/`expires_at`), and reconcile via `API-130` (`POST /api/v1/admin/events/{event_id}/check-ins/sync`, `1..=100` items in chronological isolated `begin_locking_tx` transactions clamping `checked_in_at` to `[opens_at, min(server_now, closes_at))` so one rejected scan never rolls back valid peers).
  - Upgrade `main.tsx`/`App.tsx` to `createBrowserRouter(appRoutes)` while preserving `<MemoryRouter>`-compatible `AppRoutes()` across all 26 existing Vitest suites, wire `UNSAFE_DataRouterContext`-gated `useUnsavedChangesGuard` (`useBlocker` `<Modal>` + `beforeunload`) across event, speaker proposal, and account forms, and align `AdminEventFormPage.tsx` to `EVENT_DESCRIPTION_MAX = 20_000` Unicode scalar characters (`countChars`).
- **Plan File:** `docs/superpowers/plans/2026-11-18-offline-check-in-and-unsaved-form-guards.md` (**Created — Ready for Review**).

---

# Part V — Wave 5: Multi-Speaker Sessions, Live Q&A, Organizer Analytics, Event Series, Passkeys & Ecosystem Sync (Findings 31–38)

## Finding 31 — Co-Speakers, Panel Discussions & Multi-Speaker Sessions (`speaker_submission_co_speakers`)

### Gap Observed in Current Codebase
1. **Strict 1:1 single-speaker schema per session:** `migration/src/m20261301_000001_event_participations.rs:71-93` binds `speaker_submissions` 1:1 to a single `(event_id, user_id)` participation via `uq_speaker_submissions_participation UNIQUE (participation_id)` and `fk_speaker_submissions_participation`, while `PublicProgramItemView` (`src/views/speaker_submissions.rs:545-575`), `events::public_program` (`src/services/events.rs:1518-1532, 1662-1676`), `ProgramTab.tsx:152-168`, and `src/authz/policies.rs:202-231, 278-282, 367-389` model only a single `speaker: PublicProgramSpeakerView` / `speaker_user_id`.
2. **Broken workshop/panel workarounds & `ops_report` drift trap:** Co-taught Cloud/AI labs, pair-programming demos, and 3–4 person panels currently force co-speakers either to register as `attendee` (consuming `events.capacity` / `general_registered_count`, hiding them from `API-16` and Wave 3 `/speakers/:speakerId` `API-105`, and denying speaker certificates on Wave 4 `API-125`) or submit duplicate `speaker_submissions` (duplicating sessions and burning `events.max_speakers` at `src/services/speaker_submissions.rs:1005-1013`). Adding raw `participation_type = 'speaker'` rows for co-speakers would breach `approved_speaker_count_drift` in `src/services/ops.rs:113-115, 251-257` and `src/models/events.rs:444-458`.

### Proposed Scope & Architectural Fit
- **Zero-drift `co_speaker` participation type + two-party consent `speaker_submission_co_speakers` (`API-131..134`):**
  - Keep `events.approved_speaker_count` strictly session/lead-scoped (`0` drift in `ops.rs:251-257`). Expand `event_participations` `CHECK` constraints via `NOT VALID` + `VALIDATE CONSTRAINT` (`m20261301:49-54`, `m20261701:24-28`, `m20261901:77-88`): add `'co_speaker'` to `ck_event_participations_type`, `OR (participation_type = 'co_speaker' AND status IN ('approved', 'withdrawn', 'revoked'))` to `ck_event_participations_status`, `(status IN ('cancelled', 'withdrawn', 'revoked')) = (cancelled_at IS NOT NULL)` to `ck_event_participations_cancel`, and `participation_type IN ('speaker', 'co_speaker') AND capacity_source IS NULL` to `ck_event_participations_capacity_source` (preserving `uq_event_participations_active` and `v110_capacity_invariant_drift`), plus expand `m20261902`'s 13 outbox/email `CHECK` types to 14 with `'co_speaker.invited'` / `'co_speaker_invited'`.
  - Create `speaker_submission_co_speakers` (`submission_id`, `user_id`, `speaker_bio`, `display_order BETWEEN 1 AND 3`, `status IN ('invited', 'accepted', 'declined', 'removed', 'withdrawn')`, `participation_id NULL REFERENCES event_participations(id) ON DELETE RESTRICT`, `ON DELETE RESTRICT` FKs, `REVOKE DELETE` in `deploy/postgres/harden.sql`, child-first `App::truncate` in `src/app.rs`, and `co_speaker_invariant_drift` in `ops::collect_snapshot`).
  - Under canonical global lock order (`events FOR UPDATE` → `event_participations ORDER BY id ASC FOR UPDATE` → `speaker_submissions FOR UPDATE` → `speaker_submission_co_speakers ORDER BY id ASC FOR UPDATE` → `users ORDER BY id ASC FOR SHARE`), once **both** the invitee accepts (`BL-06` owner-only `API-133..134`) and the submission is `approved` (`API-40`), materialize `co_speaker/approved` and issue a QR ticket (`event_tickets::Model`), granting `online_url`/shared-slide access (`policies.rs:60-68, 312-338`), door check-in (`API-71..72`, `API-92` CSV, `API-129..130`), speaker portfolio (`API-105`, `Q45(b)` `users.status = 'active'`), speaker certificates (`API-125`), and self-review/self-rating `403` guards (`policies.rs:103-105, 278-282, 367-389`), plus additive `co_speakers` on `API-16`, `API-22..23`, `API-38..39`, and `API-105`.
- **Plan File:** `docs/superpowers/plans/2026-11-18-co-speakers-and-multi-speaker-sessions.md` (**Created — Ready for Review**).

---

## Finding 32 — In-App Live Event & Session Audience Q&A with Upvoting & Moderation (`event_questions`)

### Gap Observed in Current Codebase
1. **Dead interaction window during live events & third-party Q&A CSP/identity breaks:** On `frontend/src/pages/public/EventDetailPage.tsx:499-561`, between `event.starts_at` and `event.ends_at` attendees see only static overview/program tabs (`can_submit_event_feedback` at `src/authz/policies.rs:344-360` opens strictly **after** `now >= event.ends_at`, and Wave 3 Finding 15 `event_announcements` is one-way organizer broadcast). External Slido/form links lose confirmed-attendee gating and cannot be embedded under `config/production.yaml:53-56` (`Content-Security-Policy` omits `frame-src`; `X-Frame-Options: "DENY"`).

### Proposed Scope & Architectural Fit
- **Zero-Redis, zero-WebSocket (`ADR-009`), `REVOKE DELETE` & `API-33`-safe Q&A (`API-135..139`):**
  - Add `qa_enabled BOOLEAN NOT NULL DEFAULT true` and `qa_require_check_in BOOLEAN NOT NULL DEFAULT false` on `events` (cloned by `API-91`), plus `event_questions` (`event_id`, nullable `submission_id`, `author_user_id`, `body` `5..=500` chars, `is_anonymous`, `status IN ('visible', 'answered', 'hidden', 'withdrawn')`, `is_pinned`, `upvote_count >= 0`) and `event_question_upvotes` (`UNIQUE (question_id, user_id)`, `active BOOLEAN`). Because posting opens only on `published` events during `[starts_at - 2h, ends_at)` (matching `CHECK_IN_EARLY_HOURS = 2` at `src/models/event_tickets.rs:29`), `API-33` draft deletion (`src/services/events.rs:833-843`) is 100% unaffected under `ON DELETE RESTRICT` + `REVOKE DELETE ON event_questions, event_question_upvotes FROM app_runtime;` + child-first `App::truncate` + `question_upvote_counter_drift` in `ops::collect_snapshot`.
  - Asking (`API-136`, `<= 10` active/user/event, Wave 4 `http_rate_limits` throttled) and upvoting (`API-137`, `1`/user/question under `event_questions FOR UPDATE`) require an `active` user holding `attendee/registered` or `speaker`/`co_speaker` `approved` on that event (plus verified `event_check_ins` row when `qa_require_check_in = true`). Public/participant DTOs (`API-135`) omit `author_name` when `is_anonymous = true`, while event Admins / Wave 4 `co_organizer`s see display name in moderation view (never `email`, and never exposed to speakers). Session speakers can `pin`/`unpin` (`<= 3`) and mark `answered` on their own `submission_id` (`API-139`); Admins/`co_organizer`s can moderate any question including `status = 'hidden'`. Surfaces a CSP-clean `"Hỏi & Đáp (Q&A)"` tab on `EventDetailPage.tsx` with visibility-gated `15s` foreground polling (`document.visibilityState === 'visible'`) during the live window and static archive view on `completed` events.
- **Plan File:** `docs/superpowers/plans/2026-11-18-live-event-and-session-qa.md` (**Created — Ready for Review**).

---

## Finding 33 — Organizer Longitudinal Analytics, Funnel Conversion & Community Retention Dashboard (`/admin/analytics`)

### Gap Observed in Current Codebase
1. **Single-event Admin silos & technical-only `ops_report`:** `frontend/src/App.tsx:130-241` and `AppShell.tsx:120-178` ship 8 operational Admin views with **zero** cross-event analytics dashboard (`AdminEventDetailPage.tsx`, `API-36`, `API-72`, `API-82..83` are strictly single-event), while `src/services/ops.rs:19-52` tracks only queue/outbox/counter health—offering zero organizer intelligence on application-to-check-in conversion, no-show rates over time, waitlist overflow vs. `v1.10` capacity sizing, newcomer vs. repeat-attendee retention, speaker CFP funnel, or top-rated talks.

### Proposed Scope & Architectural Fit
- **Zero-migration `REPEATABLE READ READ ONLY` analytics queries (`API-140..141`, `SET LOCAL statement_timeout = '5s'`, 30s TTL cache in `ctx.shared_store`, `ADR-009`):**
  - Filterable by `from`, `to` (default 365d), `location_type`, and optional Finding 34 `series_id`, returning zero participant PII on `API-140` (`GET /api/v1/admin/analytics/overview`) and `API-141` (`GET /api/v1/admin/analytics/events.csv`).
  - Covers `v1.10`-aware Funnel & Capacity Utilization (`attendee_applications.promotion_mode` in `m20261901:96-119`, `general_registered_count` + `extra_registered_count` vs. `capacity` / `venue_capacity_limit` in `m20261901:22-26`), cutover-safe & unscanned-event-safe Turnout/No-Show Trend reusing the exact tracked-event rule from `src/models/event_check_ins.rs:727-746, 868-875` (`e.status = 'completed' AND EXISTS (event_tickets) AND EXISTS (event_check_ins)`), first-time newcomer vs. returning verified attendee cohort retention, speaker CFP → approved → scheduled → shared-slide funnel, and cross-event rating distributions + top-rated sessions (`event_feedbacks`, `speaker_session_feedbacks`).
  - Surfaces a CSP-clean `/admin/analytics` (`AdminAnalyticsPage.tsx`) using zero-dependency accessible `<svg>` charts styled exclusively with CSS classes (`0` inline `style` attributes per `config/production.yaml:53` `style-src 'self'`) + UTF-8 BOM `\u{FEFF}` OWASP formula-sanitized KPI CSV export for university/sponsor reporting.
- **Plan File:** `docs/superpowers/plans/2026-11-18-organizer-longitudinal-analytics.md` (**Created — Ready for Review**).

---

## Finding 34 — Event Series, Regional Chapters & Granular Series/Topic Email Subscriptions (`event_series` + Scoped `notification_preferences`)

### Gap Observed in Current Codebase
1. **Flat ungrouped `events` & all-or-nothing global marketing opt-in:** `migration/src/m20261220_000001_events.rs:15-58` and `src/models/events.rs:715-785` lack `series_id` and `topic_tags` (with no `/series` or `/series/:slug` pages for recurring chapters/tracks like *FCAJ Đà Nẵng*, *FCAJ TP.HCM*, *Hands-on Cloud Lab*), while `migration/src/m20261230_000001_notifications.rs:19, 24-26` (`notification_type VARCHAR(64)`, `ck_notification_preferences_type CHECK (notification_type IN ('event_published'))`), `src/services/outbox.rs:241-254`, and `AccountPage.tsx:338-365` force members to either receive blasts for every city/topic or unsubscribe globally.

### Proposed Scope & Architectural Fit
- **`REVOKE DELETE`-safe `event_series` + `events.topic_tags` & colon-free scoped preferences (`API-142..145`):**
  - Create `event_series` (`slug VARCHAR(80) UNIQUE`, `title`, `kind IN ('chapter', 'series', 'workshop_track')`, `region_label`, `description`, `status IN ('active', 'archived')`, `REVOKE DELETE` in `harden.sql`, child-first `App::truncate`) + nullable `events.series_id REFERENCES event_series(id) ON DELETE RESTRICT` and `events.topic_tags TEXT[] NOT NULL DEFAULT '{}'` with `NOT VALID` + `VALIDATE CONSTRAINT` `ck_events_topic_tags_cardinality CHECK (cardinality(topic_tags) <= 8)` and `GIN` index `ix_events_topic_tags`, cloned by `API-91`, managed via `API-144..145`, listed via `API-142..143` (`Cache-Control: no-store`, `Vary: Authorization`), and filterable via `?series=<slug>&tag=<tag>` on `API-14`/`API-30`.
  - Widen `notification_preferences.notification_type` from `VARCHAR(64)` to `VARCHAR(96)` (instant PostgreSQL metadata-only DDL) and expand `ck_notification_preferences_type` (`NOT VALID` + `VALIDATE CONSTRAINT`) to accept `'event_published'`, `'series_published.<series_pid>'` (`53` chars), and `'tag_published.<slug_tag>'` (`<= 62` chars, capped `<= 25` active subscriptions/user). Because `.` (never `:`) is used, `unsubscribe_tokens::{issue, verify}` (`src/services/unsubscribe_tokens.rs:27-28, 65-69`), `API-13`, and Wave 3's RFC 8058 One-Click `List-Unsubscribe` (`API-112`) work unchanged. Update `outbox.rs:241-265` (`dedupe_key = 'event_published:' || event_id || ':' || user_id` preventing duplicate emails on overlapping matches) and `recheck_and_render` (`src/services/email_notifications.rs:544-546, 605-625`) to resolve the active matched preference scope (`'event_published'` > `'series_published.<pid>'` > `'tag_published.<tag>'`) when minting each email's `List-Unsubscribe` token.
- **Plan File:** `docs/superpowers/plans/2026-11-18-event-series-chapters-and-subscriptions.md` (**Created — Ready for Review**).

---

## Finding 35 — Active Multi-Device Session Registry (`user_sessions`), Server-Side Single-Session Logout, Sliding Renewal & WebAuthn Passkeys (`FIDO2`)

### Gap Observed in Current Codebase
1. **Client-only `logout()`, coarse `token_version`-only revocation, hard 24h expiry cliff & phishable factors:** `src/models/users.rs:310-316` (`generate_jwt`) and `src/services/identity.rs:516-526` (`issue_session`) mint 24h HS512 JWTs carrying only `{ pid, exp, tv }`, checked in `src/extractors/current_user.rs:38-52` solely via `tv == user.token_version`. `src/controllers/auth.rs:130-147` exposes only nuclear `POST /api/v1/auth/logout-all` (`API-07`); client `logout()` (`AuthContext.tsx:79-86`) only clears `sessionStorage` locally (leaving copied bearer tokens valid server-side for up to 24h); `AccountPage.tsx` offers zero active-device list or per-device revocation; users hit an abrupt `/login` redirect at 24h; and passwords + 6-digit TOTP remain vulnerable to real-time AITM phishing unlike origin-bound `FIDO2` Passkeys.

### Proposed Scope & Architectural Fit
- **`REVOKE DELETE`-hardened `user_sessions` (`sid` UUID claim) + zero-new-crate `FIDO2` Passkeys atop locked `aws-lc-rs 1.19.0` (`API-146..155`, `Cargo.lock:408-416`):**
  - Create `user_sessions` (`pid` = JWT `sid`, `user_id`, `token_version`, `auth_method IN ('password', 'password_totp', 'passkey')`, sanitized `device_label VARCHAR(120)` with zero raw User-Agent in logs per `SEC-06`, `created_at`, `last_seen_at`, `expires_at`, `max_expires_at`, `revoked_at`, `revoked_reason`, `REVOKE DELETE` in `harden.sql`, child-first `App::truncate`). `CurrentUser` validates `sid` (`revoked_at IS NULL AND expires_at > now() AND token_version == user.token_version`) with throttled `last_seen_at` updates (`>= 5m`), while `token_version + 1` paths (`identity.rs:658-669, 722-753, 798-819`) bulk-stamp `revoked_at = COALESCE(revoked_at, now())`. `AuthContext.tsx` calls `POST /api/v1/auth/logout` (`API-146`) on sign-out and proactively renews via `POST /api/v1/auth/renew` (`API-147`) when `< 2h` remains up to `max_expires_at = created_at + 7 days`, alongside `/me/sessions` (`API-148..149`).
  - Verify `ES256`, `EdDSA`, and `RS256` WebAuthn assertions over W3C `authenticatorData || SHA256(clientDataJSON)` via a bounded deterministic CBOR/`COSE_Key` verifier (`attestation: "none"`, `rpIdHash == SHA256(rp_id)`, `clientDataJSON.origin == settings.frontend_url`, `UP`+`UV` flags, monotonic `sign_count` clone guard). Store `REVOKE DELETE`-hardened `user_passkeys` (`credential_id BYTEA NOT NULL CHECK (octet_length(credential_id) BETWEEN 16 AND 1023)` omitted from `UserPasskeyView`, `status IN ('active', 'revoked')`) + 5m single-use `webauthn_challenges` (`challenge_hash CHAR(64)`, consumed in place with zero `DELETE` by `app_runtime`), gated by Nginx `zone=auth` and satisfying Wave 3 Finding 19's `require_mfa_for_admins` with a `V52`-safe `users FOR UPDATE -> user_passkeys FOR UPDATE` last-MFA-Admin guard on `API-155`.
- **Plan File:** `docs/superpowers/plans/2026-11-18-active-sessions-and-webauthn-passkeys.md` (**Created — Ready for Review**).

---

## Finding 36 — Live Subscribable RFC 5545 `.ics` Calendar Feeds (`webcal://` Community Discovery Feed & Personal Schedule Sync)

### Gap Observed in Current Codebase
1. **Static single-event `.ics` downloads never auto-sync (`API-76`) & calendar pollers cannot send `sessionStorage` Bearer JWTs:** `src/services/icalendar.rs:132-211`, `src/services/events.rs:1691-1748`, and `MyParticipationsPage.tsx:84-117` export one event at a time as a static attachment (`event-{pid}.ics`). Subsequent venue/time updates (`API-32` `events.schedule_revision`), cancellations (`API-35`), speaker session slot assignments (`API-73`), or newly approved/promoted events never propagate to Google/Apple/Outlook Calendar, and external background calendar pollers cannot authenticate with `sessionStorage` JWTs.

### Proposed Scope & Architectural Fit
- **Multi-`VEVENT` pure-Rust `src/services/icalendar.rs` extension + Public (`API-156`) & Secret-Token Personal (`API-157..160`) Feeds:**
  - Emit `X-WR-CALNAME`, RFC 7986 `REFRESH-INTERVAL;VALUE=DURATION:PT6H`, `X-PUBLISHED-TTL:PT6H`, stable `UID:event-{pid}@{mail_domain}` (plus `UID:session-{submission_pid}@{mail_domain}` for scheduled speaker talks), `SEQUENCE:{schedule_revision}`, and `STATUS:CONFIRMED` / `STATUS:CANCELLED` reusing 75-octet UTF-8-safe `fold_ics_line` (`lines 69-114`) and `escape_ics_text` (`lines 40-55`).
  - Expose `API-156` (`GET /api/v1/calendar/events.ics`, bounded `<= 200` upcoming `published` + 90d `completed`/`cancelled`, optional `?series=&location_type=`, explicit Nginx `location = /api/v1/calendar/events.ics` before `location /api/` with `Cache-Control: public, max-age=300`, `X-Content-Type-Options: nosniff`, **zero `online_url`**) and `API-157` (`GET /api/v1/calendar/personal.ics?token=<43-char>`, explicit Nginx `location = /api/v1/calendar/personal.ics` with `Cache-Control: private, no-store` and **strictly `include_online_url = false`** so third-party calendar proxies never cache or leak `events.online_url`).
  - Back `API-157..160` with `user_calendar_feeds` (`user_id UNIQUE`, `token_hash CHAR(64) UNIQUE` SHA-256 over 32-byte `OsRng` base64url token via `src/services/tokens.rs`, `status IN ('active', 'revoked')`, `REVOKE DELETE` in `harden.sql`, child-first `App::truncate`, auto-revoked on `identity::suspend_in_tx` and Wave 2 `API-90` deactivation, with zero query-string logging in Nginx `log_format safe` at `deploy/nginx/nginx.conf.template:7` and `SafeRequestLog` at `src/request_log.rs:48`).
- **Plan File:** `docs/superpowers/plans/2026-11-18-subscribable-ics-calendar-feeds.md` (**Created — Ready for Review**).

---

## Finding 37 — Community Topic Bank & Open Call-for-Speakers Demand Voting (`community_topic_requests`)

### Gap Observed in Current Codebase
1. **CFP is completely closed between published events & lacks audience demand signals:** `speaker_submissions::submit_proposal` (`src/services/speaker_submissions.rs:429-455`) requires an already-`published` `event_id` with `speaker_applications_enabled = true` and `now < speaker_application_closes_at`, and `ApplyToSpeakPage.tsx` (`frontend/src/App.tsx:90-95`) only mounts at `/events/:eventId/apply`—leaving zero year-round topic intake between meetups and no way for verified members to request or upvote tech topics they want covered next.

### Proposed Scope & Architectural Fit
- **`REVOKE DELETE` & `API-33`-safe `community_topic_requests` + `community_topic_votes` (`API-161..165` + `API-21` link):**
  - Create `community_topic_requests` (`author_user_id`, `title VARCHAR(160)`, `description`, `tags TEXT[] CHECK (cardinality(tags) <= 8)`, `desired_format IN ('talk', 'workshop', 'panel', 'lightning')`, `status IN ('open', 'scheduled', 'fulfilled', 'archived', 'hidden', 'withdrawn')`, `vote_count >= 0`, `linked_event_id NULL REFERENCES events(id) ON DELETE SET NULL`, `linked_submission_id NULL REFERENCES speaker_submissions(id) ON DELETE SET NULL`, `ON DELETE SET NULL`-safe `ck_community_topic_requests_link_state CHECK ((status IN ('scheduled', 'fulfilled')) OR (linked_event_id IS NULL AND linked_submission_id IS NULL))`) + `community_topic_votes` (`UNIQUE (topic_id, user_id)`, `active BOOLEAN`), with `REVOKE DELETE ON community_topic_requests, community_topic_votes FROM app_runtime;` in `harden.sql`, child-first `App::truncate`, `f_vn_fold` trigram search (Wave 2 Finding 6), draft link reset in `events::delete` (`API-33`), and `topic_vote_counter_drift` in `ops::collect_snapshot`.
  - Active account-verified members (`email_verified_at IS NOT NULL`) propose topics (`API-162`, `<= 5` open/30d), toggle `1` upvote/topic under `community_topic_requests FOR UPDATE` (`API-163`), and withdraw unscheduled topics (`API-164`). On `/topics` (`TopicBankPage.tsx`), speakers click `"Nhận trình bày chủ đề này"` to pre-fill `ApplyToSpeakPage.tsx` (`?topic_request_id=<pid>`, passing optional `source_topic_request_id` on `API-21` and cleaning up inline `style` attributes in `ApplyToSpeakPage.tsx`); approving the proposal (`API-40`) or Admin curation (`API-165`) transitions `open → scheduled`, and `events::Model::complete_past` (`src/models/events.rs:564-609`) auto-transitions `scheduled → fulfilled` when the event completes.
- **Plan File:** `docs/superpowers/plans/2026-11-18-community-topic-bank-and-cfp-voting.md` (**Created — Ready for Review**).

---

## Finding 38 — Self-Service Personal Data Portability Archive (`Vietnam Decree 13/2023/NĐ-CP` / GDPR Art. 20) & `SEC-18` Unverified-Signup Squatting Hygiene

### Gap Observed in Current Codebase
1. **No self-service personal data export (`Vietnam Decree 13/2023/NĐ-CP` Arts. 9 & 14 / GDPR Art. 20):** `src/controllers/me.rs:153-165` exposes only profile/password/email-ownership routes (`API-08..10`, `API-58..59`, `API-64`) and `AccountPage.tsx` has zero personal data export—even prior to Wave 2 self-service deactivation (`API-90`). User data spans **14 live tables** (`users`, `user_avatars`, `account_verification_audits`, `notification_preferences`, `event_participations`, `attendee_applications`, `event_extra_slot_allocations`, `speaker_submissions`, `speaker_submission_files`, `speaker_submission_fallbacks`, `event_tickets`, `event_check_ins`, `event_feedbacks`, `speaker_session_feedbacks`), several of which (`account_verification_audits` at `src/models/account_verification_audits.rs:108-125`, `event_extra_slot_allocations` at `m20261901:202-242`) have **zero `/me/*` read route**.
2. **Open `SEC-18` unverified-signup squatting (`docs/security-review.md:225-228`):** `identity::register_in_tx` (`src/services/identity.rs:252-304`) opens `ctx.db.begin()` without `lock_timeout` and lets anyone pre-register a victim's email with an attacker-chosen `name` and `subscribe_event_announcements = true`, while `purge_history` (`src/tasks/purge_history.rs:26-57`) never reclaims unverified rows under `REVOKE DELETE ON users` (`deploy/postgres/harden.sql:7`).

### Proposed Scope & Architectural Fit
- **Password-confirmed, `BL-06` owner-only JSON Portability Archive (`API-166`) + `REVOKE DELETE`-safe `SEC-18` squatting reclaim on `API-01`:**
  - `POST /api/v1/me/data-export` (`API-166`) requires `CurrentUser` with `user.status == 'active'` and `user.email_verified_at.is_some()` (`403 email_not_verified` otherwise, preventing unverified `SEC-18` squatters from exporting) + `current_password` verified outside DB locks via `verify_blocking` + `SEC-02` `record_failed_login` (`identity.rs:184-193, 530-552, 690-703`, returning `401 invalid_credentials` on both locked accounts and wrong passwords), Nginx `zone=auth`, and a `1/hour` per-user cooldown (`users.last_data_export_at TIMESTAMPTZ NULL`). Runs inside a single `REPEATABLE READ READ ONLY` transaction (`SET LOCAL statement_timeout = '5s'`), streaming a schema-versioned UTF-8 JSON attachment (`Cache-Control: no-store`, `X-Content-Type-Options: nosniff`) via Bearer `fetch` + `Blob` on `AccountPage.tsx`. Enforces strict `BL-06` / `API3` redaction (`docs/security-review.md:258`, `src/views/registrations.rs:50-62`) aligned with all 14 `src/models/_entities/*.rs` models (`to_regclass`-guarded for Wave 3/4/5 tables), stripping all internal `BIGINT` IDs/FKs, password/token hashes, `api_key`, `ticket_code`, S3 `object_key`s, `events.online_url`, and foreign Admin/staff actor IDs & override reasons (`reviewed_by`, `promoted_by`, `promotion_override_reason`, `approval_override_reason`, `granted_by`, `grant_reason`, `revoked_by`, `revoked_reason`, `fifo_override_reason`, `checked_in_by`, `actor_user_id`, `account_verification_audits.reason`).
  - Switch `identity::register_in_tx` (`src/services/identity.rs:252-304`) to `begin_locking_tx(&ctx.db)` (`src/services/mod.rs:35-40`, `SET LOCAL lock_timeout = '3s'`) + `Model::find_by_email_for_update`; if an existing row has `status = 'active'`, `email_verified_at IS NULL`, `email_ownership_verified_at IS NULL`, zero `event_participations`, and `email_verification_requested_at < now() - interval '48 hours'`, overwrite `name` + `password` in place, clear `email_verification_token = NULL`, `email_verification_sent_at = NULL`, `failed_login_attempts = 0`, `locked_until = NULL`, bump `token_version` and `email_verification_generation` (`checked_next_i32`), reset `notification_preferences` strictly to the new caller's `subscribe_event_announcements` choice, and enqueue fresh verification mail (preserving identical `202 Accepted` behavior and **never** unsuspending suspended accounts).
- **Plan File:** `docs/superpowers/plans/2026-11-18-personal-data-export-and-sec18-reclaim.md` (**Created — Ready for Review**).

---

# Master Roadmap & Status Matrix (Findings 1–38)

## Wave 1 — Implemented & Verified Core Features (Findings 1–5)

> **Verification Evidence (2026-11-18, working tree):**
> - **Rust Backend:** `cargo fmt --all -- --check` (`0` diffs), `cargo clippy --workspace --all-targets -- -D warnings` (`0` warnings/errors), Wave 1 integration suites **`20/20` passed** (`migration::{tc_mig_v18_notifications,tc_mig_agenda_sharing,tc_mig_feedback}` `3/3`, `models::attendance_insights` `1/1`, `requests::{lifecycle_emails,program_agenda_and_slides,event_calendar_ics,admin_user_attendance,feedback}` `9/9`, `services::feedback_concurrency` + `tasks::enqueue_event_reminders` + `workers::{lifecycle_notifications,event_reminder_notifications}` `7/7`), and `cargo test --lib` **`192/192` passed** (`1` ignored).
> - **Frontend SPA:** `npm run lint` (`0` errors), `npm run build` (`0` errors), `npm test` (Vitest) **`26/26` files / `169/169` tests passed**.

| # | Finding | Primary Value | Schema Impact | API Impact | Plan File | Status |
|---|---|---|---|---|---|---|
| **1** | **Speaker & Event Lifecycle Transactional Emails** | Closes silent notification gaps on speaker review, event cancel, and schedule/venue edits | 1 additive migration (`events.schedule_revision` + outbox/email `CHECK`s) | Additive query params on `API-47` (`notification_type`, `status=all`) | `docs/superpowers/plans/2026-11-17-speaker-and-event-lifecycle-emails.md` | **Implemented & Verified locally (working tree)** (`tc_mig_17`, `requests::lifecycle_emails` `2/2`, `workers::lifecycle_notifications` `4/4`, Vitest `169/169`) |
| **2** | **Event Agenda Scheduling & Opt-In Slide Sharing** | Turns flat speaker list into timed schedule; lets confirmed attendees download opt-in slides | 1 additive migration on `speaker_submissions` | Extend `API-16` DTO + Admin schedule & attendee slide download (`API-73..75`) | `docs/superpowers/plans/2026-11-17-event-agenda-and-slide-sharing.md` | **Implemented & Verified locally (working tree)** (`tc_mig_18`, `requests::program_agenda_and_slides` `2/2`, Vitest `169/169`) |
| **3** | **`.ics` Calendar Export & 24h Event Reminders** | Reduces no-shows with native calendar export + automated 24h pre-event reminder emails | 1 additive migration (reminder outbox/email `CHECK`s) | New `.ics` export endpoint (`API-76`) + scheduled Loco task `enqueue_event_reminders` | `docs/superpowers/plans/2026-11-17-calendar-ics-and-event-reminders.md` | **Implemented & Verified locally (working tree)** (`tc_mig_17`, `requests::event_calendar_ics` `1/1`, `tasks::enqueue_event_reminders` `1/1`, `workers::event_reminder_notifications` `1/1`, `--lib` `192/192`, Vitest `169/169`) |
| **4** | **Check-In, QR Tickets & Admin No-Show Insights** | Tracks real attendance via QR/manual ID and surfaces cutover-safe no-show history to Admins | 1 index migration (`ix_event_check_ins_user_time`) atop `event_tickets`/`event_check_ins` | Companion to `API-70..72` (`2026-11-17-ticket-check-in.md`): adds `API-77` + extends `API-36`, `API-44`, `API-52/53`, `API-66` | `docs/superpowers/plans/2026-11-17-attendance-and-no-show-insights.md` | **Implemented & Verified locally (working tree)** (`tc_mig_19`, `models::attendance_insights` `1/1`, `requests::admin_user_attendance` `2/2`, Vitest `169/169`) |
| **5** | **Post-Event Feedback & Speaker Session Ratings** | Captures attendee ratings/comments for completed events and anonymized per-talk feedback for speakers | 1 additive migration (`event_feedbacks`, `speaker_session_feedbacks`) | Attendee feedback endpoints + Speaker anonymized summary + Admin analytics (`API-78..83`) | `docs/superpowers/plans/2026-11-17-post-event-feedback-and-ratings.md` | **Implemented & Verified locally (working tree)** (`tc_mig_19`, `requests::feedback` `2/2`, `services::feedback_concurrency` `1/1`, Vitest `169/169`) |

## Wave 2 — UX Polish, Organizer Operations & Production Hardening

| # | Category | Finding | Primary Value | Recommended Priority | Plan File | Status |
|---|---|---|---|---|---|---|
| **6** | UX & Discovery | **Vietnamese Diacritic-Insensitive & Cross-Program Search** (`f_vn_fold` + `đ/Đ` + `pg_trgm`) | Makes Vietnamese search natural (`"da nang"` → `"Đà Nẵng"`) and finds events by venue/speaker/topic/tag (extends `API-14/30/36/38/43/52/66`, zero new API IDs) | **High** | `docs/superpowers/plans/2026-11-17-vietnamese-search-and-program-discovery.md` | **Reviewed & Approved** |
| **7** | UX & Content | **Event Cover Banners & Safe Markdown Descriptions** | Adds 16:9 sanitized WebP event banners (`API-84..86`, reusing `avatar_codec.rs`) and CSP-safe CommonMark abstracts | Medium | `docs/superpowers/plans/2026-11-17-event-banners-and-safe-markdown.md` | **Reviewed & Approved** |
| **8** | Account Lifecycle | **Verified Email Change & Self-Service Account Deactivation** | Two-step mailbox-verified email change (`API-87..89`) + self-service account deactivation (`API-90`) preserving `v1.5`/`v1.6` ownership & `v1.7` waitlist promotion | Medium | `docs/superpowers/plans/2026-11-17-verified-email-change-and-account-deactivation.md` | **Created — Ready for Review** |
| **9** | Organizer Ops | **One-Click Event Cloning** (`POST /api/v1/admin/events/{event_id}/clone`) | Clones any event to a clean `draft` (`API-91`), preserving duration and shifting relative deadline offsets | **High** | `docs/superpowers/plans/2026-11-17-event-cloning.md` | **Created — Ready for Review** |
| **10** | Organizer Ops | **Venue Security CSV Roster Export & Speaker Revoke/Revision (`Q42`)** | Formula-safe UTF-8 BOM CSV roster export (`API-92`) + post-approval speaker revoke & revision workflow (`API-93..95`) | **High** | `docs/superpowers/plans/2026-11-17-roster-csv-and-speaker-revocation.md` | **Created — Ready for Review** |
| **11** | Observability & Gov | **In-App `ops_report` Health UI & Unified Admin Audit Log (`V53`)** | Real-time `/admin/health` dashboard (`API-96`) + append-only `admin_audit_logs` viewer (`API-97`, closing `V53`/`Q51`) | **High** | `docs/superpowers/plans/2026-11-17-ops-health-dashboard-and-admin-audit-log.md` | **Created — Ready for Review** |
| **12** | Security & Prod Gates | **Close `V26` (`etag` Pinning), `SEC-13` (CI/Trivy), `V11` & `V51`** | Closes post-complete PUT overwrite window (`V26` on `API-27/29/42`, zero new API IDs) + CI SHA/Trivy & Phase 6 sign-off gates | **High** (Pre-prod) | `docs/superpowers/plans/2026-11-17-security-and-phase6-gate-closures.md` | **In Progress (Wave 2 — CI/Compose/Smoke/Verification Harnesses & Matrices Applied; Live S3/Compose/V11 Execution & V26 Rust Sign-Off Pending)** |
| **13** | Architecture | **Modularize Large Service & Frontend Page Files** | 6-task behavior-preserving split of 700–2,106 line backend/React files aligned with Loco fat-model doctrine (zero new API IDs) | Medium (Ongoing) | `docs/superpowers/plans/2026-11-17-modularize-services-and-pages.md` | **Created — Ready for Review** |
| **14** | Organizer Ops & Mail | **Admin Manual Email Dispatch & Template Test Console** | Operational send/re-send + `[THỬ NGHIỆM]` preview/test across all 14 email types (`API-98..101`, zero schema migration) | **High** | `docs/superpowers/plans/2026-11-18-admin-manual-email-dispatch.md` | **Created — Ready for Review** |

## Wave 3 — Community Growth, Organizer Power Tools, Auth Resilience & DX Quality

| # | Category | Finding | Primary Value | Schema / API Impact | Plan File | Status |
|---|---|---|---|---|---|---|
| **15** | Organizer Power Tools | **Targeted Event Announcements & Participant Broadcasts** | Custom organizer logistics/update broadcasts + `SafeMarkdown` participant feed on `published`/`completed` events | 1 additive migration (`m20261903` + `m20261907`, outbox/email `CHECK`s); `API-107..109` | `docs/superpowers/plans/2026-11-18-event-announcements-and-broadcasts.md` | **Implemented (`feat/wave-3`)** |
| **16** | DX, Type Safety & Perf | **Automated `ts-rs` API Contract Generation, Live Drift Fixes & Route Bundle Splitting** | Eliminates Rust↔TS wire drift across 123 generated TS modules + CI drift check (`tests/ts_bindings.rs`) and lazy-loads routes via `lazyNamed` | Zero migrations; zero new API IDs | `docs/superpowers/plans/2026-11-18-ts-rs-contracts-and-bundle-splitting.md` | **Implemented (`feat/wave-3`)** |
| **17** | Growth, SEO & A11y | **Public `OpenGraph` / `JSON-LD` Event Unfurling, `/sitemap.xml` & `WCAG 2.4.2` Page Titles** | Rich Zalo/Facebook/Slack/Google event previews without loosening CSP or leaking `draft`s/`online_url` + dynamic tab titles (`FCAJ Da Nang`) | Zero migrations; public `GET /robots.txt` (`banner` + `speakers/*/avatar`), `/sitemap.xml` (`/`, `/events`, events), `/events/{event_id}` | `docs/superpowers/plans/2026-11-18-seo-opengraph-and-page-titles.md` | **Implemented (`feat/wave-3`)** |
| **18** | Community & Speakers | **Reusable Speaker Profile Defaults, Public Program Avatars (`Q61`), `Q45` Filter & Speaker Portfolio** | Ends repetitive bio entry, hides suspended speakers (`Q45(b)`), displays public program avatars (`Q61`), and adds `/speakers/:speakerId` | 1 additive `users` migration (`m20261904`); `API-110..111` + extend `API-08/09/16/21/38..41/73/75` | `docs/superpowers/plans/2026-11-18-reusable-speaker-profiles-and-portfolio.md` | **Implemented (`feat/wave-3`)** |
| **19** | Security & Auth | **Admin Multi-Factor Authentication (RFC 6238 TOTP, Recovery Codes & Admin Policy)** | Protects Admin accounts with AES-256-GCM TOTP, single-use recovery codes, step replay guard, and `V52`-safe `require_mfa_for_admins` | 1 additive migration (`m20261905`: `user_totp_credentials`, `user_recovery_codes`); `API-112..115` + extend `API-04/08/62..64` | `docs/superpowers/plans/2026-11-18-admin-totp-mfa.md` | **Implemented (`feat/wave-3`)** |
| **20** | Organizer Ops & Waitlist | **Transactional Batch Curated Attendee Review (`Q60`) & Stale `pending` Controls (`Q57`)** | Reviews `1..=50` curated applications atomically (`v1.8` tickets + `v1.7` FIFO promotion) and flags `pending > 48h` bottlenecks | Zero migrations; `API-116` + additive `stale_hours` / `stale_pending_count` on `API-30..36/52` | `docs/superpowers/plans/2026-11-18-batch-attendee-review-and-stale-pending.md` | **Implemented (`feat/wave-3`)** |
| **21** | UX, Mobile & i18n | **Mobile Ergonomics (`375px`), Aligned with `DESIGN.md` Light English Baseline** | `375px` responsive Admin/Public layout ergonomics & zero horizontal overflow (`VI/EN` toggle & dark mode superseded by `main` `DESIGN.md`) | Zero migrations; zero new API IDs | `docs/superpowers/plans/2026-11-18-mobile-ergonomics-i18n-and-dark-mode.md` | **Partial / Aligned with `main` (`feat/wave-3`)** |
| **22** | Deliverability, Ops & QA | **RFC 8058 One-Click Unsubscribe (`Q15`), PG SMTP Rate Limiter (`ADR-009`) & Playwright E2E (`V76`)** | Gmail/Yahoo one-click `List-Unsubscribe`, multi-replica DB SMTP limiter + `scheduler` split, and Chromium CSP/mobile/Wave 3 lifecycle E2E | 1 singleton table (`m20261906`: `smtp_rate_limits`); `API-117` | `docs/superpowers/plans/2026-11-18-one-click-unsubscribe-db-rate-limiter-and-e2e.md` | **Implemented (`feat/wave-3`)** |

## Wave 4 — Scoped Staff Authz, Deliverability Protection, In-App Inbox, Observability & Event-Day Resilience

| # | Category | Finding | Primary Value | Schema / API Impact | Plan File | Status |
|---|---|---|---|---|---|---|
| **23** | Organizer Ops & Least-Privilege Authz | **Scoped Event Staff Roles: Door Check-In Volunteers & Co-Organizers (`event_staff_assignments`)** | Delegates per-event `check_in_staff` and `co_organizer` duties without granting global `admin` or cross-event PII (`OWASP API5`, `ADR-017`) | 1 additive migration (`event_staff_assignments`); `API-113..116` + scoped auth on `API-15/36/38..42/50..53/66..69/71..73/82..83` | `docs/superpowers/plans/2026-11-18-scoped-event-staff-roles.md` | **Created — Ready for Review** |
| **24** | Deliverability & Security Ops | **Email Hard-Bounce & Spam-Complaint Suppression Pipeline (`SMTP 5xx` + SES Webhook)** | Protects SES `5%` bounce / `0.1%` complaint thresholds via `SMTP 5xx` capture, zero-SSRF HMAC webhook, pre-SMTP gates, and Admin lift UI | 1 additive migration (`email_suppressions`, `email_delivery_events`, `ix_email_notifications_message_id`); `API-117..119` | `docs/superpowers/plans/2026-11-18-bounce-and-complaint-suppression.md` | **Created — Ready for Review** |
| **25** | Attendee & Speaker UX | **In-App Notification Center: Unread Bell, Persistent Inbox & Action Links** | Ensures `v1.6` unproven-mailbox (`email_ownership_verified_at IS NULL`) and `.edu.vn` users never miss promotions, reviews, or reminders | 1 additive migration (`user_notifications` + 6 indexes); `API-120..122` | `docs/superpowers/plans/2026-11-18-in-app-notification-center.md` | **Created — Ready for Review** |
| **26** | Observability, DR & DB Hardening | **OpenMetrics `/_metrics` Exporter, `backup_runs` Heartbeats, Keyset Cursors & `harden.sql` / FK Indexes** | Closes `event_tickets`/`event_check_ins` `REVOKE UPDATE, DELETE`, adds 8 FK/purge/sort indexes, tracks `pg_dump` RPO, exports `GET /_metrics`, and adds keyset cursors | 1 additive migration (`backup_runs` + 8 indexes) + `harden.sql`; internal `GET /_metrics` + keyset `cursor` on `API-47/72/97` + `MAX_PUBLIC_PAGE = 1_000` on `API-14/16` (zero `/api/v1/*` IDs) | `docs/superpowers/plans/2026-11-18-openmetrics-backup-heartbeat-and-db-hardening.md` | **Created — Ready for Review** |
| **27** | Community Growth & Archival | **Post-Event Knowledge Hub (Video, Repo, Recap) & Verifiable Certificates** | Preserves replays/repos/recaps on `completed` events and issues no-show-proof, QR-verifiable Attendance & Speaker Certificates | 1 additive migration (`events`/`speaker_submissions` resource columns, `event_certificates`); `API-123..126` + extend `API-14..16/18..25/30..35/38..41/73..74/105` | `docs/superpowers/plans/2026-11-18-post-event-knowledge-hub-and-certificates.md` | **Created — Ready for Review** |
| **28** | API Security & NAT Fairness | **App-Layer Per-User, Per-Target & Campus-NAT-Safe HTTP Rate Limiting (`UNLOGGED http_rate_limits`)** | Eliminates university/venue Wi-Fi NAT `429` false positives while blocking multi-IP email spam and pre-lock `API-71` scan abuse (`ADR-009`) | 1 additive migration (`UNLOGGED TABLE http_rate_limits`); zero new API IDs (hardens `API-01..06/09..10/12..13/17/20..21/24..25/58..59/65/71/74/79..80`) | `docs/superpowers/plans/2026-11-18-app-layer-http-rate-limiting.md` | **Created — Ready for Review** |
| **29** | Curated Registration & Organizer Ops | **Custom Per-Event Registration Intake Questions & Workshop Prerequisites** | Adds up to 10 typed per-event questions & required prerequisite checkboxes across apply, waitlist, speaker fallback, and CSV roster export | 1 additive migration (`event_intake_questions`, `attendee_application_answers`, `speaker_submission_fallbacks.intake_answers`); `API-127..128` + extend `API-15/17..25/36/39..41/50..53/65..66/91..92` | `docs/superpowers/plans/2026-11-18-custom-event-intake-questions.md` | **Created — Ready for Review** |
| **30** | Frontend & Event-Day Resilience | **Offline-Resilient Check-In Queue, Data-Router Unsaved-Form Guards (`useBlocker`) & `20,000`-Char Parity** | Keeps QR/manual check-in working offline (`AES-GCM-256` SHA-256 pack + batch sync), guards dirty drafts, and fixes `20,000`-char event validation | Zero migrations; `API-129..130` | `docs/superpowers/plans/2026-11-18-offline-check-in-and-unsaved-form-guards.md` | **Created — Ready for Review** |

## Wave 5 — Multi-Speaker Sessions, Live Q&A, Organizer Analytics, Event Series, Passkeys & Ecosystem Sync

| # | Category | Finding | Primary Value | Schema / API Impact | Plan File | Status |
|---|---|---|---|---|---|---|
| **31** | Speaker UX, Workshops & Program | **Co-Speakers, Panel Discussions & Multi-Speaker Sessions (`speaker_submission_co_speakers`)** | Supports 2–4 person panels and co-taught workshops with two-party consent, QR tickets, door check-in, portfolio, and certificates without `approved_speaker_count_drift` | 1 additive migration (`speaker_submission_co_speakers` + `event_participations` `co_speaker` `CHECK`s + `co_speaker.invited` outbox/email `CHECK`s); `API-131..134` + extend `API-16/22..23/38..39/105` | `docs/superpowers/plans/2026-11-18-co-speakers-and-multi-speaker-sessions.md` | **Created — Ready for Review** |
| **32** | Live Event UX & Speaker Interaction | **In-App Live Event & Session Audience Q&A with Upvoting & Moderation (`event_questions`)** | Confirmed-participant live Q&A (`[starts_at - 2h, ends_at)`), 1-upvote-per-user ranking, accountable anonymity, and speaker/organizer moderation without 3rd-party iframes (`ADR-009`) | 1 additive migration (`events.{qa_enabled, qa_require_check_in}`, `event_questions`, `event_question_upvotes`); `API-135..139` | `docs/superpowers/plans/2026-11-18-live-event-and-session-qa.md` | **Created — Ready for Review** |
| **33** | Organizer Intelligence & Capacity Planning | **Organizer Longitudinal Analytics, Funnel Conversion & Community Retention Dashboard (`/admin/analytics`)** | Cross-event `v1.10` funnel conversion, cutover-safe turnout/no-show trends, newcomer vs. repeat-attendee retention, CFP funnel, and CSP-clean `<svg>` charts + KPI CSV export | Zero migrations (`REPEATABLE READ READ ONLY` + 30s cache); `API-140..141` | `docs/superpowers/plans/2026-11-18-organizer-longitudinal-analytics.md` | **Created — Ready for Review** |
| **34** | Community Growth, Discovery & Retention | **Event Series, Regional Chapters & Granular Series/Topic Email Subscriptions (`event_series`)** | Groups recurring chapters/tracks (`/series/:slug`) and enables colon-free `'series_published.<pid>'` & `'tag_published.<tag>'` opt-ins compatible with RFC 8058 `List-Unsubscribe` | 1 additive migration (`event_series`, `events.{series_id, topic_tags}` + `GIN` index, `notification_preferences.notification_type VARCHAR(96)`); `API-142..145` + extend `API-11..15/30..32/91/112` | `docs/superpowers/plans/2026-11-18-event-series-chapters-and-subscriptions.md` | **Created — Ready for Review** |
| **35** | Security, Modern Auth & Session UX | **Active Multi-Device Session Registry (`sid`), Single-Session Logout, Sliding Renewal & WebAuthn Passkeys (`FIDO2`)** | Per-device `user_sessions` revocation, 7-day bounded sliding renewal, and phishing-resistant `FIDO2` Passkeys (`ES256`/`EdDSA`/`RS256` atop `aws-lc-rs 1.19.0`) with `V52`-safe Admin MFA guard | 1 additive migration (`user_sessions`, `user_passkeys`, `webauthn_challenges`); `API-146..155` | `docs/superpowers/plans/2026-11-18-active-sessions-and-webauthn-passkeys.md` | **Created — Ready for Review** |
| **36** | Calendar Ecosystem & Turnout UX | **Live Subscribable RFC 5545 `.ics` Calendar Feeds (`webcal://` Community & Personal Sync)** | Auto-syncs new events, schedule revisions (`SEQUENCE`), cancellations, and personal confirmed/speaker slots to Google/Apple/Outlook Calendar with zero `online_url` leakage | 1 additive migration (`user_calendar_feeds`); `API-156..160` | `docs/superpowers/plans/2026-11-18-subscribable-ics-calendar-feeds.md` | **Created — Ready for Review** |
| **37** | Community Co-Creation & Evergreen CFP | **Community Topic Bank & Open Call-for-Speakers Demand Voting (`community_topic_requests`)** | Year-round topic proposals, member demand upvoting, 1-click CFP pre-fill (`?topic_request_id=<pid>`), and automatic `open → scheduled → fulfilled` lifecycle tracking | 1 additive migration (`community_topic_requests`, `community_topic_votes`); `API-161..165` + optional `source_topic_request_id` on `API-21` | `docs/superpowers/plans/2026-11-18-community-topic-bank-and-cfp-voting.md` | **Created — Ready for Review** |
| **38** | Privacy Compliance & Identity Security | **Self-Service Personal Data Export (`Vietnam Decree 13/2023/NĐ-CP`) & `SEC-18` Squatting Hygiene** | Password-confirmed, `BL-06`-redacted 14-table JSON portability archive (`REPEATABLE READ READ ONLY`, `1/hour` cooldown) + `REVOKE DELETE`-safe 48h `SEC-18` unverified-signup reclaim on `API-01` | 1 additive migration (`users.last_data_export_at`); `API-166` + `SEC-18` reclaim on `API-01` | `docs/superpowers/plans/2026-11-18-personal-data-export-and-sec18-reclaim.md` | **Created — Ready for Review** |
