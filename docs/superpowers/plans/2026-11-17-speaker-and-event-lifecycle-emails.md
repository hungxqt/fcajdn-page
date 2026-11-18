# Speaker and Event Lifecycle Transactional Emails Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.
>
> **Execution boundary:** This document is a plan only. Do not implement code, run migrations, install dependencies, commit, or deploy until the user reviews this plan and explicitly authorizes execution. Resolve available equivalents of the template's skill names when implementation is requested. Do not modify `docs/SYSTEM_DESIGN.md` or `install.ps1` during planning.

**Goal:** Deliver reliable, deduplicated transactional emails when speaker submissions are received or reviewed (`approved` / `rejected`) and when a published event is cancelled or has its schedule/venue changed, plus give Admins notification-type filtering and accurate all-status browsing in the email monitor.

**Architecture:** Reuse the existing PostgreSQL transactional outbox (`outbox_events`), `OutboxDispatchWorker`, `SendEmailNotificationWorker`, embedded Tera templates (`EventNotificationMailer`), and `v1.6` email ownership policy (`require_email_ownership_for_event_emails`). Single-recipient speaker notifications extend the existing single-recipient outbox dispatcher; multi-recipient event cancellation and schedule-change notifications use bounded keyset pagination over `event_participations` with monotonic `events.schedule_revision` fencing so stale unsent schedule edits automatically skip.

**Tech Stack:** Existing Rust 1.95.0, Loco 1.3.1, Axum 0.8, SeaORM 2.0, PostgreSQL 17, Tera 2, React 19, TypeScript, Vite, Vitest and Testing Library. Zero new Rust crates, zero new npm packages, zero new background workers or cron jobs.

**Spec:** Finding 1 in `docs/superpowers/2026-11-17-feature-recommendations.md` and sections 1–6 below. Baseline references: `docs/SYSTEM_DESIGN.md` §7.15 (v1.6 email ownership policy), §10.4–10.18 (outbox, lease fencing, transactional notifications, `Q36`), `AGENTS.md`, `.claude/skills/loco/SKILL.md`, and `docs/UI_DESIGN/DESIGN.md`. All new contracts in this document are **Proposed / Pending review**.

---

## Global constraints

- Follow `AGENTS.md`, `.claude/skills/loco/SKILL.md`, and `.claude/skills/loco/doctrine.md`.
- **“Generate, then edit.”** Generate the new migration via `cargo loco generate migration speaker_and_event_lifecycle_notifications` (or append `m20261801_000001_speaker_and_event_lifecycle_notifications` in `migration/src/lib.rs` matching existing `m20261401..m20261702` naming) and regenerate `src/models/_entities/*` with `cargo loco db entities` after migrating the dev database; never hand-edit `_entities/`. Never edit any already-applied migration (`m2022*`..`m20261702*`).
- **“Use the batteries.”** Reuse `OutboxDispatchWorker`, `SendEmailNotificationWorker`, `outbox_sweep`, `email_notification_sweep`, `RateLimiter`, and `EventNotificationMailer`. Do not add a worker, scheduler entry, or crate.
- **“Fat model, slim controller.”** Keep controller handlers as thin request/response adapters; put new model constants, dedupe-key builders/parsers, and query helpers on models while extending the existing transactional workflows in `src/services/{speaker_submissions,events,outbox,email_notifications,admin_notifications}.rs`.
- **Raw SQL migration safety:** No manual `BEGIN`/`COMMIT` inside `MigrationTrait::up`; start with `SET LOCAL lock_timeout = '5s';` and add updated `CHECK` constraints with `NOT VALID` followed by `VALIDATE CONSTRAINT`.
- **Global lock order (`docs/SYSTEM_DESIGN.md` §5.6):** `events FOR UPDATE` → `event_participations` (`id ASC`) → `speaker_submissions` → `speaker_submission_fallbacks` → `attendee_applications` → `users FOR SHARE` (`id ASC`) → domain updates/inserts → `outbox_events` insert (leaf). Enqueue `OutboxDispatchWorker` only **after** `tx.commit()` via `outbox::enqueue_after_commit`.
- **Zero PII / private-text leak rule:** Never place `online_url`, `review_note`, `notes_to_admin`, `speaker_bio`, `topic_description`, `attendee_reason`, `cancellation_reason`, or raw email addresses in `outbox_events.payload`, operational logs, or public DTOs. Escape every user/admin string in `html.t` using `| escape_html`, and strip `\r`/`\n` from rendered `subject.t` (already enforced by `render_from_dir`).
- **Transactional email semantics:** All four new email types are transactional (not marketing): they ignore `notification_preferences`, never render unsubscribe links, and always enforce `email_ownership_policies.require_email_ownership_for_event_emails` (`v1.6`) at both outbox dispatch and pre-SMTP recheck.
- **Build gotcha on this Windows host:** If `CC` points to MSYS2 `gcc.exe`, unset `CC` in the shell command invocation before running `cargo` so `aws-lc-sys` links cleanly with MSVC.
- Future verification commands before completion: `cargo fmt --all`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `npm.cmd --prefix frontend run lint`, `npm.cmd --prefix frontend test`, and `npm.cmd --prefix frontend run build`.

---

## 1. Verified baseline and scope

Inspected on 2026-11-17. Recheck before implementation.

| Existing file | Relevant current behavior |
|---|---|
| `migration/src/m20261230_000001_notifications.rs` | Defines `ck_outbox_events_fanout_bound` (`event_type <> 'event.published' OR fanout_upper_bound IS NOT NULL`), `ck_outbox_events_type`, and `ck_email_notifications_type`. |
| `migration/src/m20261702_000001_waitlist_fallback_notification_types.rs` | Current authoritative `CHECK` allowlist on `outbox_events.event_type` (6 types) and `email_notifications.notification_type` (6 types). |
| `src/models/outbox_events.rs` | Constants, `OutboxStatus`, and `dedupe_key` builders for the 6 existing outbox event types. |
| `src/models/email_notifications.rs` | `EmailNotificationType`, `ApplicationDecision`, and `dedupe_key` builders/parsers. |
| `src/services/outbox.rs` | Keyset batch fan-out (`fan_out_event_published` / `fan_out_batch_in_tx`) for `event.published`, and single-recipient dispatch (`create_single_recipient_in_tx`) for `attendee_application.*`, `waitlist.*`, and `speaker_fallback.unavailable`. |
| `src/workers/outbox_dispatch.rs` | Routes claimed `outbox_events` rows by `event_type` to fan-out or single-recipient dispatch. `log_run` sets `event_id` only for `EVENT_PUBLISHED`. |
| `src/services/email_notifications.rs` | `recheck_and_render` (line 441) skips every notification except `SpeakerFallbackUnavailable` whenever `event_status != Some("published")`! Must be generalized so `EventCancelled` expects `event_status == Some("cancelled")`. |
| `src/mailers/event_notifications.rs` | Embedded Tera templates via `include_dir!`, `format_starts_at_local`, `location_label`, and `render_from_dir`. |
| `src/services/speaker_submissions.rs` | `submit_proposal` (`API-21`), `admin_approve` (`API-40`), and `admin_reject` (`API-41`). Currently only `admin_reject` writes an outbox row, and **only** when `fallback.intent_status == "requested"`. |
| `src/services/events.rs` | `update` (`API-32`, lines 360–500) updates event fields and runs `waitlist::promote_eligible_in_tx`; `cancel` (`API-34`, lines 630–653) sets `status = 'cancelled'`, `cancelled_at`, `cancellation_reason` with no outbox write. |
| `src/services/admin_notifications.rs` & `src/controllers/admin_notifications.rs` | `API-37` (`event_summary`) filters `TYPE_EVENT_PUBLISHED` only; `API-47` (`list_emails`) defaults `status = None` to `EmailStatus::Failed` and has no `notification_type` filter. |
| `frontend/src/pages/admin/AdminNotificationsPage.tsx` | Sends `status: undefined` when `"Tất cả trạng thái"` (`all`) is selected — unintentionally showing only `failed` rows — and renders raw `row.notification_type` strings with no type filter. |

### Proposed product defaults (for user review)

1. **Single email per speaker rejection (`API-41`):**
   - If the rejected speaker submission had **no active fallback** (`None` or `intent_status == 'cancelled'`), emit `speaker_submission.reviewed` (`decision = "rejected"`).
   - If the rejected speaker submission **had** `intent_status == 'requested'`, `v1.7` already emits exactly one outcome email (`attendee_application.received` with fallback sentence for Case A, `waitlist.joined` with fallback sentence for Case B, or `speaker_fallback.unavailable` for Case C), each of which explicitly informs the applicant that their speaker proposal was not selected. Keeping `speaker_submission.reviewed (rejected)` exclusive to the non-fallback path prevents sending two emails in the same second for a single Admin action.
2. **Speaker withdrawal (`API-25`) does not send an email:** Consistent with attendee self-cancellation (`API-20`), user-initiated withdrawal returns immediate UI confirmation and emits no email.
3. **Who receives `event_cancelled` (`API-34`):** Every active participant on the cancelled event whose `event_participations.status IN ('registered', 'approved', 'pending', 'waitlisted')`. Because `uq_event_participations_active` guarantees at most one row across those 4 statuses per `(event_id, user_id)`, each affected person receives at most one email; users who already cancelled, withdrew, or were rejected beforehand receive nothing.
4. **When `event_schedule_changed` (`API-32`) triggers and who receives it:**
   - Triggers **only** when updating an already-`published` event before its new `starts_at` (`now < starts_at`) AND at least one material logistics column actually changed value: `starts_at`, `ends_at`, `timezone`, `location_type`, `venue_name`, or `venue_address`. Editing `title`, `description`, `capacity`, `max_speakers`, deadline columns, or `online_url` alone does **not** trigger a schedule-change blast.
   - Recipients: confirmed participants (`(participation_type = 'attendee' AND status = 'registered') OR (participation_type = 'speaker' AND status = 'approved')`). Unconfirmed `pending`/`waitlisted` applicants see live dates on the event page and receive exact details if later approved.
   - Superseded edits: rapid back-to-back edits increment `events.schedule_revision`; if `revision 1` has not yet been sent over SMTP when `revision 2` commits, `recheck_and_render` skips `revision 1` (`superseded_schedule_revision`) so recipients only get the latest schedule.
5. **No free-text admin notes in email bodies:** `review_note` (on speaker approve/reject) and `cancellation_reason` (on event cancel) are omitted from emails; emails link directly to `/me/submissions/{submission_pid}` or `/events/{event_pid}` where those notes are already displayed with proper authorization.

---

## 2. Database, outbox, and worker contracts

### 2.1. Schema migration (`m20261801_000001_speaker_and_event_lifecycle_notifications`)

Additive forward-only raw SQL migration:

```sql
SET LOCAL lock_timeout = '5s';

-- 1. Monotonic schedule revision counter on events for deduplicating repeated schedule/venue edits
ALTER TABLE events
  ADD COLUMN schedule_revision integer NOT NULL DEFAULT 0;

ALTER TABLE events
  ADD CONSTRAINT ck_events_schedule_revision_nonneg
  CHECK (schedule_revision >= 0) NOT VALID;
ALTER TABLE events VALIDATE CONSTRAINT ck_events_schedule_revision_nonneg;

-- 2. Expand outbox_events type allowlist and fan-out bound invariant
ALTER TABLE outbox_events DROP CONSTRAINT ck_outbox_events_type;
ALTER TABLE outbox_events
  ADD CONSTRAINT ck_outbox_events_type CHECK (
    event_type IN (
      'event.published',
      'event.cancelled',
      'event.schedule_changed',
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
    event_type NOT IN ('event.published', 'event.cancelled', 'event.schedule_changed')
    OR fanout_upper_bound IS NOT NULL
  ) NOT VALID;
ALTER TABLE outbox_events VALIDATE CONSTRAINT ck_outbox_events_fanout_bound;

-- 3. Expand email_notifications type allowlist
ALTER TABLE email_notifications DROP CONSTRAINT ck_email_notifications_type;
ALTER TABLE email_notifications
  ADD CONSTRAINT ck_email_notifications_type CHECK (
    notification_type IN (
      'event_published',
      'event_cancelled',
      'event_schedule_changed',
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

`notification_preferences` (`ck_notification_preferences_type`) remains untouched (`'event_published'` only).

### 2.2. Outbox & email catalogue

| Outbox `event_type` | `aggregate_type` / `aggregate_id` | Outbox `dedupe_key` | Outbox `payload` | Dispatch mode | Email `notification_type` | Email `dedupe_key` |
|---|---|---|---|---|---|---|
| `speaker_submission.received` | `speaker_submission` / `sub.id` | `speaker_submission_received:<sub.id>` | `{"submission_id": <i64>}` | Single-recipient | `speaker_submission_received` | `speaker_submission_received:<sub.id>` |
| `speaker_submission.reviewed` | `speaker_submission` / `sub.id` | `speaker_submission_reviewed:<sub.id>:<approved\|rejected>` | `{"submission_id": <i64>, "decision": "approved"\|"rejected"}` | Single-recipient | `speaker_submission_reviewed` | `speaker_submission_reviewed:<sub.id>:<approved\|rejected>` |
| `event.cancelled` | `event` / `event.id` | `event.cancelled:<event.id>` | `{"event_pid": "<uuid>"}` | Keyset fan-out (`fanout_upper_bound = max(ep.id)`) | `event_cancelled` | `event_cancelled:<event.id>:<user_id>` |
| `event.schedule_changed` | `event` / `event.id` | `event.schedule_changed:<event.id>:<rev>` | `{"event_pid": "<uuid>", "schedule_revision": <i32>}` | Keyset fan-out (`fanout_upper_bound = max(ep.id)`) | `event_schedule_changed` | `event_schedule_changed:<event.id>:<rev>:<user_id>` |

### 2.3. Dispatch & pre-SMTP recheck matrix

1. **Single-recipient speaker dispatch (`src/services/outbox.rs`):**
   - Add `TARGET_FROM_SUBMISSION` joining `speaker_submissions s` → `event_participations p ON p.id = s.participation_id` → `users u ON u.id = p.user_id` (`WHERE s.id = $1::bigint`), computing `eligible` with the exact same `u.status = 'active' AND u.email_verified_at IS NOT NULL AND (NOT $5::boolean OR u.email_ownership_verified_at IS NOT NULL)` predicate as `TARGET_FROM_APPLICATION`. Missing submission row → permanent error `"outbox:submission_not_found"`.
2. **Participant keyset fan-out (`fan_out_event_participants` in `src/services/outbox.rs`):**
   - Used by `event.cancelled` and `event.schedule_changed`.
   - Renews lease and reads `(aggregate_id, fanout_cursor, fanout_upper_bound, event_type, schedule_revision)`.
   - Early-exit guard on `events`:
     - For `event.cancelled`: if `events.status != 'cancelled'`, return `BatchStep::Done`.
     - For `event.schedule_changed`: if `events.status != 'published'` **or** `events.schedule_revision != payload_revision` **or** `events.starts_at <= now()`, return `BatchStep::Done` (stopping remaining batches immediately when superseded by a newer edit, cancelled, or already started!).
   - Keyset batch CTE over `event_participations p JOIN users u ON u.id = p.user_id`:
     - Filters `p.event_id = $event_id`, `p.id > $fanout_cursor`, `p.id <= $fanout_upper_bound`, `ORDER BY p.id ASC LIMIT $fanout_batch_size`.
     - Participation status filter:
       - `event.cancelled`: `p.status IN ('registered', 'approved', 'pending', 'waitlisted')`
       - `event.schedule_changed`: `(p.participation_type = 'attendee' AND p.status = 'registered') OR (p.participation_type = 'speaker' AND p.status = 'approved')`
     - User eligibility filter: `u.status = 'active' AND u.email_verified_at IS NOT NULL AND (NOT $require_ownership OR u.email_ownership_verified_at IS NOT NULL)`.
     - Advances `fanout_cursor` to `max(batch.participation_id)` and increments `recipients_created` by `cardinality(inserted_ids)` under `WHERE id = $outbox_id AND lease_token = $token`.
3. **Pre-SMTP `recheck_and_render` (`src/services/email_notifications.rs`):**
   - **Event status check:**
     - `SpeakerFallbackUnavailable`: any event status allowed (unchanged).
     - `EventCancelled`: requires `event_status == Some("cancelled")`; otherwise skip with `SKIP_EVENT_STATUS_CHANGED` (`"event_status_changed"`).
     - All other types (`EventPublished`, `EventScheduleChanged`, `AttendeeApplication*`, `Waitlist*`, `SpeakerSubmission*`): require `event_status == Some("published")`; otherwise skip with `SKIP_EVENT_NOT_PUBLISHED`.
   - **Account & `v1.6` ownership check:** unchanged (`SKIP_USER_INACTIVE`, `SKIP_EMAIL_OWNERSHIP_UNPROVEN`).
   - **Type-specific rechecks:**
     - `SpeakerSubmissionReceived`: `s.id` matches user/event and `p.status == "pending"`; else `Skip("submission_status_changed")`.
     - `SpeakerSubmissionReviewed`: `s.id` matches user/event and `p.status` matches decision (`"approved"` or `"rejected"`); if speaker withdrew after approval (`"withdrawn"`), `Skip("submission_status_changed")`.
     - `EventCancelled`: user still has a participation on `event_id` in `('registered', 'approved', 'pending', 'waitlisted')`; else `Skip("participation_status_changed")`.
     - `EventScheduleChanged`: `event_starts_at > now()` (else `Skip("event_already_started"`)), `events.schedule_revision == parsed_revision` (else `Skip("superseded_schedule_revision")`), and user still holds `attendee/registered` or `speaker/approved` on `event_id` (else `Skip("participation_status_changed")`).

---

## 3. API & UI contracts

### 3.1. Additive extension to `API-47` (`GET /api/v1/admin/email-notifications`)

No new API endpoint numbers are allocated (`API-01..69` unchanged; `API-70..72` remain free).

| Query parameter | Proposed semantics |
|---|---|
| `status` | Omitted still defaults to `failed` (preserving existing API-47 callers and tests). Explicit `status=all` returns rows across all 5 statuses (`pending`, `sending`, `sent`, `failed`, `skipped`). Explicit status name filters that status. Unknown values return `400 validation_failed` (`field: "status"`, `code: "invalid_status"`). |
| `notification_type` | Optional. When omitted or empty, returns all notification types. When present, must match one of the 10 `EmailNotificationType` strings; unknown values return `400 validation_failed` (`field: "notification_type"`, `code: "invalid_notification_type"`). |
| `event_id`, `sort`, `page`, `page_size` | Unchanged (`-created_at` default; `-failed_at` allowed). Note: when `sort=-failed_at` is combined with `status=all`, keep `ORDER BY failed_at DESC NULLS LAST, id DESC` so non-failed rows sort predictably at the tail. |

`API-37` (`GET /api/v1/admin/events/{event_id}/notification-summary`) remains scoped to `event_published` fan-out metrics as documented today, avoiding breaking existing `NotificationSummaryView` semantics.

### 3.2. Email templates (`src/mailers/event_notifications/`)

All templates are UTF-8 `.t` files (`subject.t`, `text.t`, `html.t`) embedded via `include_dir!`:

1. **`speaker_submission_received`**:
   - Subject: `Đã nhận đề xuất trình bày: {{ event.title }}`
   - Context: `recipient_name`, `event.title`, `topic_title`, `submission_url` (`{FRONTEND_URL}/me/submissions/{submission_pid}`).
   - Copy: confirms the proposal `"{{ topic_title }}"` is `Đang chờ duyệt` (`pending`) and links to the submission detail page to upload slides or manage fallback options.
2. **`speaker_submission_reviewed`**:
   - Subject: `Kết quả đề xuất trình bày: {{ event.title }}`
   - Context: `recipient_name`, `event.title`, `topic_title`, `approved` (`bool`), `status_label` (`"đã được duyệt"` / `"không được chọn"`), `materials_closes_at_local` (`Option<String>`, formatted in event timezone when `approved`), `submission_url`.
   - Copy: when `approved`, congratulates the speaker, notes slide upload deadline if set, and directs to `submission_url` for full event details; when `rejected`, thanks them and directs to `submission_url` to view Admin feedback (`review_note` is never embedded in the email).
3. **`event_cancelled`**:
   - Subject: `Sự kiện đã hủy: {{ event.title }}`
   - Context: `recipient_name`, `event.title`, `starts_at_local`, `event_url` (`{FRONTEND_URL}/events/{event_pid}`).
   - Copy: notifies the participant that `"{{ event.title }}"` (scheduled for `starts_at_local`) has been cancelled by the organizer and links to `event_url` for details (`cancellation_reason` is never embedded in the email).
4. **`event_schedule_changed`**:
   - Subject: `Cập nhật lịch/địa điểm sự kiện: {{ event.title }}`
   - Context: `recipient_name`, `event.title`, `starts_at_local`, `ends_at_local`, `location_type`, `location_label`, `venue_name`, `venue_address`, `event_url` (`{FRONTEND_URL}/events/{event_pid}`).
   - Copy: states that the time or venue of `"{{ event.title }}"` has been updated, lists the updated local start/end time and physical venue (if `in_person` / `hybrid`), and directs online/hybrid participants to `event_url` / `/me/participations` to access online joining links (`online_url` is never embedded in the email).

### 3.3. Admin Email Monitor UI (`frontend/src/pages/admin/AdminNotificationsPage.tsx`)

- Pass `status: status` explicitly to `/api/v1/admin/email-notifications` (including `status=all` instead of `undefined`) so selecting `"Tất cả trạng thái"` genuinely loads all statuses.
- Add an accessible `<select aria-label="Lọc loại thông báo">` bound to URL search param `notification_type` (`""` = `"Tất cả loại email"`, plus all 10 types with clear Vietnamese labels).
- Render human-readable Vietnamese labels (with raw code in a subtle secondary hint or `title`) in the `"Loại"` table column via a shared helper in `frontend/src/lib/format.ts`.

---

## 4. File and interface map

Paths below are planned changes, not edits made during planning.

| Action | Path | Responsibility |
|---|---|---|
| Create | `migration/src/m20261801_000001_speaker_and_event_lifecycle_notifications.rs` | Additive DDL: `events.schedule_revision` + expanded `outbox_events` and `email_notifications` `CHECK` constraints. |
| Modify | `migration/src/lib.rs`, `src/models/_entities/events.rs` | Wire migration; regenerate `_entities` so `events::Model` includes `schedule_revision: i32`. |
| Modify | `src/models/outbox_events.rs` | Constants and `dedupe_key` helpers for the 4 new outbox types + `AGGREGATE_SPEAKER_SUBMISSION`. |
| Modify | `src/models/email_notifications.rs` | 4 new `EmailNotificationType` variants, `SpeakerReviewDecision` (or generalized `ReviewDecision`), and `dedupe_key` builders/parsers. |
| Modify | `src/mailers/event_notifications.rs` + 4 new template dirs `src/mailers/event_notifications/{speaker_submission_received,speaker_submission_reviewed,event_cancelled,event_schedule_changed}/{subject,text,html}.t` | Mail input structs, `format_time_local` helper, Tera rendering, HTML-escaping and newline-stripping unit tests. |
| Modify | `src/services/outbox.rs`, `src/workers/outbox_dispatch.rs` | Insert helpers (`insert_speaker_submission_received`, `insert_speaker_submission_reviewed`, `insert_event_cancelled`, `insert_event_schedule_changed`), `TARGET_FROM_SUBMISSION`, `fan_out_event_participants`, worker match arms, and `event_id` logging. |
| Modify | `src/services/email_notifications.rs` | Pre-SMTP recheck & render branches for the 4 new types, `EventCancelled` status rule, `EventScheduleChanged` revision-supersede skip rule. |
| Modify | `src/services/speaker_submissions.rs` | Emit outbox rows in `submit_proposal` (`API-21`), `admin_approve` (`API-40`), and non-fallback `admin_reject` (`API-41`); post-commit enqueue. |
| Modify | `src/services/events.rs` | Detect material schedule/venue diffs in `update` (`API-32`) to bump `schedule_revision` + insert `event.schedule_changed`; insert `event.cancelled` in `cancel` (`API-34`); post-commit enqueue. |
| Modify | `src/services/admin_notifications.rs`, `src/controllers/admin_notifications.rs` | `EmailStatusFilter` (`All` vs `Specific(EmailStatus)` with `None => Specific(Failed)`), optional `notification_type: Option<EmailNotificationType>`, `NULLS LAST` on `-failed_at`. |
| Modify | `frontend/src/pages/admin/AdminNotificationsPage.tsx`, `frontend/src/lib/format.ts` | Explicit `status=all`, `notification_type` filter control, Vietnamese notification-type labels. |
| Create / Extend | `tests/migration/tc_mig_v18_notifications.rs`, `tests/workers/lifecycle_notifications.rs`, `tests/requests/{speaker_submissions,events_write,admin_notifications}.rs`, `frontend/src/components/__tests__/AdminNotificationsPage.test.tsx` | Full migration, worker/recheck, request/idempotency, ownership-policy, and UI test coverage. |

---

## 5. Implementation tasks

Each task is a self-contained red/green vertical slice. Do not execute until authorized.

### Task 1: Schema migration, entity regeneration, and model dedupe-key helpers

**Files:** Create `migration/src/m20261801_000001_speaker_and_event_lifecycle_notifications.rs`, `tests/migration/tc_mig_v18_notifications.rs`. Modify `migration/src/lib.rs`, `src/models/_entities/*` (via `cargo loco db entities`), `src/models/outbox_events.rs`, `src/models/email_notifications.rs`, `tests/migration/mod.rs`.

- [ ] Generate or create `m20261801_000001_speaker_and_event_lifecycle_notifications.rs` implementing exact DDL in §2.1 (`SET LOCAL lock_timeout = '5s'`, `NOT VALID` + `VALIDATE CONSTRAINT`), wire it at the tail of `migration/src/lib.rs`, run `cargo loco db migrate` and `cargo loco db entities`, and verify only `events.rs` gains `schedule_revision: i32` under `src/models/_entities/`.
- [ ] Write failing unit tests in `src/models/outbox_events.rs` and `src/models/email_notifications.rs` for round-trip parsing of all 10 `EmailNotificationType` variants and exact `dedupe_key` formatting/parsing:
  - `speaker_submission_received:42`
  - `speaker_submission_reviewed:42:approved` and `speaker_submission_reviewed:42:rejected`
  - `event.cancelled:7` / `event_cancelled:7:99`
  - `event.schedule_changed:7:3` / `event_schedule_changed:7:3:99`
- [ ] Write PostgreSQL migration tests in `tests/migration/tc_mig_v18_notifications.rs` proving:
  - `events.schedule_revision` defaults to `0` and rejects `-1` (`ck_events_schedule_revision_nonneg`).
  - `outbox_events` accepts all 4 new `event_type` values, rejects `event.cancelled` or `event.schedule_changed` when `fanout_upper_bound IS NULL` (`ck_outbox_events_fanout_bound`), and still allows `NULL` `fanout_upper_bound` for `speaker_submission.*`.
  - `email_notifications` accepts all 4 new `notification_type` values and rejects unknown types.
- [ ] Implement the model enums, constants, and key parsers until `cargo test tc_mig_v18` and `cargo test --lib` pass.

### Task 2: Mailer templates and privacy/XSS unit tests

**Files:** Modify `src/mailers/event_notifications.rs`; create `subject.t`, `text.t`, and `html.t` under `src/mailers/event_notifications/{speaker_submission_received,speaker_submission_reviewed,event_cancelled,event_schedule_changed}/`.

- [ ] Write failing unit tests in `src/mailers/event_notifications.rs` covering:
  - `build_speaker_submission_received`: renders `topic_title`, `event.title`, `/me/submissions/<pid>`, deterministic `<en-<email_pid>@<domain>>` `Message-ID`, no `unsubscribe`, no `online_url`.
  - `build_speaker_submission_reviewed`: renders both `Approved` (with and without `materials_closes_at`) and `Rejected` variants, links `/me/submissions/<pid>`, never contains `review_note` or `online_url`.
  - `build_event_cancelled`: renders `starts_at_local` in the event's IANA timezone, links `/events/<event_pid>`, never contains `cancellation_reason` or `online_url`.
  - `build_event_schedule_changed`: renders `starts_at_local`, `ends_at_local`, `location_label`, and optional `venue_name`/`venue_address`, links `/events/<event_pid>`, never contains `online_url` or `unsubscribe`.
  - HTML escaping & header-injection safety across all 4 builders: `recipient_name = "<b>Lan</b>"`, `event_title = "<script>alert(1)</script>\r\nBcc: evil@example.test"`, `topic_title = "<img src=x onerror=alert(1)>"`, `venue_name = Some("<a>Hall</a>")` produce zero raw tags in `html`, escaped entities in `html`, and zero `\r`/`\n` in `subject`.
- [ ] Create the 12 template files and mailer builders in `src/mailers/event_notifications.rs`. Run `cargo test --lib mailers::event_notifications` and verify all pass.

### Task 3: Outbox insert/dispatch, keyset participant fan-out, and pre-SMTP recheck

**Files:** Modify `src/services/outbox.rs`, `src/workers/outbox_dispatch.rs`, `src/services/email_notifications.rs`; create `tests/workers/lifecycle_notifications.rs` and wire into `tests/workers/mod.rs`.

- [ ] Write failing integration tests in `tests/workers/lifecycle_notifications.rs` (seeding rows via SQL/fixtures like `tests/workers/waitlist_notifications.rs`) asserting:
  1. `speaker_submission.received` and `speaker_submission.reviewed` (`approved` and `rejected`) each create at most 1 `email_notifications` row on dispatch and retry idempotently (`ON CONFLICT (dedupe_key) DO NOTHING`).
  2. `speaker_submission_received` skips with `submission_status_changed` if the proposal is already `approved`, `rejected`, or `withdrawn` before SMTP; `speaker_submission_reviewed (approved)` skips with `submission_status_changed` if the speaker withdrew before SMTP.
  3. `event.cancelled` fans out across multiple batches (`fanout_batch_size = 2` in test settings) to `registered`, `approved`, `pending`, and `waitlisted` participants while excluding `cancelled`, `withdrawn`, and `rejected` rows; `recheck_and_render` **delivers** when `events.status == 'cancelled'` (regression test for the old `event_status != 'published'` check!).
  4. `event.schedule_changed` fans out only to `attendee/registered` and `speaker/approved` rows (excluding `pending`, `waitlisted`, `cancelled`, `rejected`, `withdrawn`); when `events.schedule_revision` advances from `1` to `2` before `revision 1` sends, `recheck_and_render` marks `revision 1` `skipped` with `skipped_reason = 'superseded_schedule_revision'` and sends `revision 2`.
  5. `v1.6` email ownership policy (`require_email_ownership_for_event_emails = true` vs `false`): unproven accounts (`email_ownership_verified_at IS NULL`) are excluded at outbox dispatch when `true`, skipped with `email_ownership_unproven` at pre-SMTP recheck if toggled `false → true` mid-flight, and delivered when `false`.
- [ ] Implement `insert_speaker_submission_received`, `insert_speaker_submission_reviewed`, `insert_event_cancelled`, `insert_event_schedule_changed`, `TARGET_FROM_SUBMISSION`, and `fan_out_event_participants` in `src/services/outbox.rs`; wire `OutboxDispatchWorker::perform` (`src/workers/outbox_dispatch.rs`); implement recheck & render branches in `src/services/email_notifications.rs`.
- [ ] Run `cargo test lifecycle_notifications` and existing `cargo test workers` to confirm zero regressions.

### Task 4: Domain service wiring in `speaker_submissions` and `events`

**Files:** Modify `src/services/speaker_submissions.rs`, `src/services/events.rs`; extend `tests/requests/speaker_submissions.rs` and `tests/requests/events_write.rs`.

- [ ] Write failing request/integration tests covering:
  - `POST /api/v1/events/{id}/speaker-submissions` (`API-21`): commits 1 `speaker_submission.received` outbox row and delivers 1 email in `ForegroundBlocking` test mode.
  - `POST /api/v1/admin/speaker-submissions/{id}/approve` (`API-40`): commits 1 `speaker_submission.reviewed` (`approved`) outbox row; idempotent repeat `POST /approve` returns `200` and creates **no** second outbox row.
  - `POST /api/v1/admin/speaker-submissions/{id}/reject` (`API-41`):
    - Without fallback (or with `cancelled` fallback): commits 1 `speaker_submission.reviewed` (`rejected`) outbox row.
    - With `requested` fallback (Cases A, B, and C): emits **only** the fallback outbox row (`attendee_application.received`, `waitlist.joined`, or `speaker_fallback.unavailable`) and **zero** `speaker_submission.reviewed` rows (1 email total, never 2).
    - Idempotent repeat `POST /reject` returns `200` with no additional outbox work.
  - `POST /api/v1/admin/events/{id}/cancel` (`API-34`): commits 1 `event.cancelled` outbox row with `fanout_upper_bound`, notifies active participants, and idempotent repeat `POST /cancel` writes nothing.
  - `PATCH /api/v1/admin/events/{id}` (`API-32`):
    - Updating `draft` event times/venue: `schedule_revision` stays `0`, zero outbox rows.
    - Updating `published` event `title`, `description`, `capacity` (still running `waitlist::promote_eligible_in_tx`!), `max_speakers`, or `online_url` alone: `schedule_revision` unchanged, zero `event.schedule_changed` rows.
    - Updating `published` event with identical `starts_at`/`venue_name` values (no-op patch): `schedule_revision` unchanged, zero outbox rows.
    - Updating `published` event `starts_at`, `ends_at`, `timezone`, `location_type`, `venue_name`, or `venue_address` to a different value: increments `schedule_revision` by `+1`, writes `event.schedule_changed:<id>:1`, and a subsequent time edit increments to `2` and writes `event.schedule_changed:<id>:2`.
- [ ] Implement the transactional outbox inserts (as leaf writes right before `tx.commit()`) and `outbox::enqueue_after_commit` hooks in `src/services/speaker_submissions.rs` and `src/services/events.rs`. Note in `events::update` that both `promoted_ids` (from `waitlist::promote_eligible_in_tx`) and the optional `schedule_changed_outbox_id` must be enqueued after commit.
- [ ] Run `cargo test speaker_submissions` and `cargo test events_write`.

### Task 5: Admin email notification filter (`API-47`) & `AdminNotificationsPage` UI

**Files:** Modify `src/services/admin_notifications.rs`, `src/controllers/admin_notifications.rs`, `frontend/src/lib/format.ts`, `frontend/src/pages/admin/AdminNotificationsPage.tsx`; extend `tests/requests/admin_notifications.rs` and create `frontend/src/components/__tests__/AdminNotificationsPage.test.tsx`.

- [ ] Write failing backend request tests in `tests/requests/admin_notifications.rs`:
  - `GET /api/v1/admin/email-notifications` with omitted `status` still returns `failed` rows only (backward compatibility).
  - `GET /api/v1/admin/email-notifications?status=all` returns `sent`, `pending`, `skipped`, and `failed` rows together.
  - `GET /api/v1/admin/email-notifications?status=all&notification_type=speaker_submission_reviewed` filters accurately; `?notification_type=bogus` returns `400 validation_failed` on field `notification_type` (`code: "invalid_notification_type"`).
  - `GET /api/v1/admin/events/{id}/notification-summary` (`API-37`) still counts only `event_published` rows even when `event_cancelled` or `event_schedule_changed` emails exist on the same event.
- [ ] Implement `EmailStatusFilter` and `notification_type: Option<EmailNotificationType>` in `src/services/admin_notifications.rs` and `src/controllers/admin_notifications.rs`.
- [ ] Write failing Vitest tests in `frontend/src/components/__tests__/AdminNotificationsPage.test.tsx` verifying:
  - Default load sends `status=all` explicitly (not `undefined`).
  - Selecting a `notification_type` updates the URL query and triggers a filtered API request, resetting `page` to `1`.
  - All 10 notification types display clear Vietnamese labels rather than raw snake_case identifiers.
- [ ] Update `frontend/src/lib/format.ts` and `frontend/src/pages/admin/AdminNotificationsPage.tsx`. Run `npm.cmd --prefix frontend test -- AdminNotificationsPage`, `npm.cmd --prefix frontend run lint`, and `npm.cmd --prefix frontend run build`.

### Task 6: Reconciliation queries, documentation sync, and full verification

**Files:** Modify `deploy/monitoring/queries.sql`, `docs/SYSTEM_DESIGN.md` (only when implementation is authorized), `docs/runbooks/failed-emails.md`.

- [ ] Add a reconciliation check to `deploy/monitoring/queries.sql` verifying cancelled events (`cancelled_at > now() - interval '30 days'`) have a corresponding `event.cancelled:<id>` outbox row, mirroring the existing `published_without_outbox` check.
- [ ] Update `docs/runbooks/failed-emails.md` and `docs/SYSTEM_DESIGN.md` with the 4 new transactional notification types and their skip reasons.
- [ ] Run the full verification suite and report actual results:

```powershell
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test
npm.cmd --prefix frontend run lint
npm.cmd --prefix frontend test
npm.cmd --prefix frontend run build
```

---

## 6. Completion criteria & review questions for user

### Completion checklist (for future implementation)
- [ ] `API-21` (`submit_proposal`), `API-40` (`admin_approve`), and non-fallback `API-41` (`admin_reject`) each enqueue and deliver one deduplicated transactional email without leaking `review_note`, `notes_to_admin`, or `online_url`.
- [ ] `API-41` with an active `requested` attendee fallback continues to send exactly 1 fallback outcome email (never double-emailing).
- [ ] `API-34` (`events::cancel`) notifies active participants (`registered`, `approved`, `pending`, `waitlisted`) in bounded keyset batches and passes pre-SMTP recheck when `events.status == 'cancelled'`.
- [ ] `API-32` (`events::update`) bumps `events.schedule_revision` and fans out `event_schedule_changed` to confirmed `registered`/`approved` participants **only** when material time/venue columns actually change on a `published` future event, skipping superseded revisions before SMTP.
- [ ] All 4 new email types honor `v1.6` `require_email_ownership_for_event_emails`, escape HTML in `html.t`, and sanitize `subject.t`.
- [ ] `API-47` supports `status=all` and `notification_type` filtering without breaking default `status=failed` behavior or `API-37` summary counts.

### Design choices to confirm during your review
1. **Rejected speaker with fallback (`API-41`):** Do you agree with emitting `speaker_submission_reviewed (rejected)` **only** when no `requested` fallback is active (so fallback users receive 1 combined outcome email instead of 2 simultaneous emails)?
2. **`event_schedule_changed` recipients (`API-32`):** Should schedule/venue change emails go only to confirmed participants (`attendee/registered` + `speaker/approved`, proposed above), or also include `pending` and `waitlisted` applicants?
3. **Admin notes in emails:** Keep `review_note` and `cancellation_reason` in-app only (linking the recipient to `/me/submissions/:id` or `/events/:id`, proposed above), or include them inside the email body?
