# Venue Security CSV Roster Export and Post-Approval Speaker Controls Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.
>
> **Execution boundary:** This document is a plan only. Do not implement code, run migrations, install dependencies, commit, or deploy until the user reviews this plan and explicitly authorizes execution. Resolve available equivalents of the template's skill names when implementation is requested. Do not modify `docs/SYSTEM_DESIGN.md`, `install.ps1`, or `docs/superpowers/plans/2026-11-17-ticket-check-in.md` during planning.

**Goal:** Give organizers a formula-injection-safe UTF-8 BOM CSV guest-list export (`API-92`) for physical venue security and check-in desks, emergency post-approval speaker revocation (`API-93`, `Q42`), and non-destructive speaker proposal revision requests + speaker resubmissions (`API-94..95`).

**Architecture:**
1. **Venue Security CSV Roster Export (`API-92`):** Execute a `REPEATABLE READ READ ONLY` snapshot query on `models::event_participations::Model` (`find_roster_for_event`) joining `users`, `speaker_submissions`, and—when `event_tickets`/`event_check_ins` are present (`to_regclass(...) IS NOT NULL`)—issued `ticket_code` and `checked_in_at` timestamps. Serialize via a zero-dependency Rust RFC 4180 + OWASP CSV formula-injection-hardened formatter (`src/views/roster_csv.rs`) prefixed with UTF-8 BOM (`\u{FEFF}`), served with `Cache-Control: no-store` and `X-Content-Type-Options: nosniff`, and downloaded in the SPA via a Bearer-authenticated `fetch` → `Blob` → `URL.createObjectURL` helper on `AdminEventDetailPage.tsx`.
2. **Post-Approval Speaker Revocation (`API-93`, `Q42`) & Revision Workflow (`API-94..95`):** Expand `ck_event_participations_status` (`speaker` gains `revision_requested` and `revoked`), rebuild `uq_event_participations_active` (`create-new` → `drop-old` → `rename`) to include `revision_requested` while excluding terminal `revoked`, and add `speaker_submissions.revision_count` (`INTEGER NOT NULL DEFAULT 0`) to deduplicate multi-round revision emails cleanly. `API-93` atomically transitions `approved → revoked` before `event.starts_at` under `events FOR UPDATE` → `event_participations FOR UPDATE` → `speaker_submissions FOR UPDATE` → `speaker_submission_fallbacks FOR UPDATE` → `users FOR SHARE`, decrementing `events.approved_speaker_count - 1` and invalidating live ticket admission without deleting rows. `API-94` transitions `pending → revision_requested` while keeping any `requested` attendee fallback intact; `API-24` and `API-95` allow the owner to edit and resubmit (`revision_requested → pending`) up to `event.starts_at` even after `speaker_application_closes_at`. Both Admin transitions emit single-recipient transactional emails (`speaker_submission.revoked`, `speaker_submission.revision_requested`) honoring `v1.6` `require_email_ownership_for_event_emails`.

**Tech Stack:** Existing Rust 1.95.0, Loco 1.3.1, Axum 0.8, SeaORM 2.0, PostgreSQL 17, Tera 2, React 19, TypeScript, Vite, Vitest and Testing Library. Zero new Rust crates, zero new npm packages, zero new background workers or cron jobs.

**Spec:** Finding 10 in `docs/superpowers/2026-11-17-feature-recommendations.md` (`Q42`, `docs/SYSTEM_DESIGN.md` §1.2, §2.3.8, §5.6, §7.10, §10.4–10.18) and sections 1–6 below. Baseline references: `AGENTS.md`, `.claude/skills/loco/SKILL.md`, `.claude/skills/loco/doctrine.md`, `deploy/postgres/{roles,harden}.sql`, `docs/superpowers/plans/2026-11-17-speaker-and-event-lifecycle-emails.md`, and `docs/superpowers/plans/2026-11-17-ticket-check-in.md`. All new contracts in this document are **Proposed / Pending review**.

---

## Global constraints

- Follow `AGENTS.md`, `.claude/skills/loco/SKILL.md`, and `.claude/skills/loco/doctrine.md`.
- **“Generate, then edit.”** Generate the additive migration via `cargo loco generate migration speaker_revocation_and_revision_controls`, register it at `// inject-above` in `migration/src/lib.rs`, run `cargo loco db migrate` and `cargo loco db entities`, and never hand-edit `src/models/_entities/`. Never modify already-applied migrations (`m2022*`..`m20261702*` or `m20261117_150421_add_event_tickets_and_check_ins`).
- **“Use the batteries.”** Do not add an external `csv` crate: RFC 4180 serialization + OWASP formula-injection escaping is ~50 lines of pure, unit-tested Rust. Reuse `OutboxDispatchWorker`, `SendEmailNotificationWorker`, `EventNotificationMailer`, `RequireAdmin`, `CurrentUser`, `ValidJson`, `ValidQuery`, and `begin_locking_tx`.
- **“Fat model, slim controller.”** Place roster queries, `ACTIVE_STATUSES`, and `SpeakerParticipationStatus` helpers on `src/models/event_participations.rs` and `src/models/speaker_submissions.rs`; keep CSV formatting in `src/views/roster_csv.rs`; keep multi-aggregate locking + outbox orchestration in `src/services/{speaker_submissions,outbox,email_notifications}.rs`; keep HTTP controllers thin.
- **Raw SQL migration & PostgreSQL role/hardening safety:**
  1. Omit manual `BEGIN`/`COMMIT` inside `MigrationTrait::up`; start with `SET LOCAL lock_timeout = '5s';`.
  2. Add/replace every `CHECK` constraint on existing tables using `NOT VALID` followed immediately by `VALIDATE CONSTRAINT`.
  3. Rebuild `uq_event_participations_active` using `CREATE UNIQUE INDEX uq_event_participations_active_v19 ...` → `DROP INDEX uq_event_participations_active;` → `ALTER INDEX uq_event_participations_active_v19 RENAME TO uq_event_participations_active;` (matching `m20261701`) so active `(event_id, user_id)` uniqueness is never unenforced.
  4. Zero new tables are created and zero superuser-only features are used, so migrations succeed under `NOSUPERUSER` `app_owner` (`deploy/postgres/roles.sql`), `deploy/postgres/harden.sql` (`REVOKE DELETE ON event_participations, speaker_submissions, speaker_submission_fallbacks FROM app_runtime;` already enforced) needs no new revokes, and `App::truncate` (`src/app.rs`) needs no new table entries.
  5. Right before applying the migration, inspect the latest `ck_outbox_events_type` and `ck_email_notifications_type` in `migration/src/` and union any Wave 1 / Wave 2 types already applied (`speaker_submission.received`, `speaker_submission.reviewed`, `event.cancelled`, `event.schedule_changed`, `event.reminder_24h`) so no prior type is dropped.
- **Global lock order (`docs/SYSTEM_DESIGN.md` §5.6):** `events FOR UPDATE` → `event_participations FOR UPDATE` (`id ASC`) → `speaker_submissions FOR UPDATE` → `speaker_submission_fallbacks FOR UPDATE` → `attendee_applications` → `users FOR SHARE` (`id ASC`, deduplicated when identical) → domain updates → leaf `outbox_events` insert. Call `outbox::enqueue_after_commit` strictly **after** `tx.commit()`.
- **OWASP CSV Formula Injection & privacy invariants:**
  1. Prefix `'` (`0x27`) **before** RFC 4180 quoting on any string cell whose raw value—or value after stripping leading ASCII/Unicode whitespace, control chars, and zero-width format chars—starts with `=`, `+`, `-`, `@`, `\t` (`0x09`), or `\r` (`0x0D`), and normalize embedded `\r\n`/`\r`/`\n` to `' '` (`0x20`) while stripping `\0`.
  2. Never include `online_url`, `review_note`, `notes_to_admin`, `attendee_reason`, `cancellation_reason`, `password`, or internal `BIGINT` IDs in `API-92` CSV output, `outbox_events.payload`, email bodies, or operational logs.
- **Concurrent workspace file note:** Re-read `migration/src/lib.rs`, `src/views/speaker_submissions.rs`, `frontend/src/types/api.ts`, `frontend/src/pages/admin/AdminEventDetailPage.tsx`, and `frontend/src/pages/me/MySubmissionDetailPage.tsx` immediately before editing so concurrent `ticket-check-in` (`API-70..72`) changes are preserved intact.
- Future verification commands before completion: `cargo fmt --all`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `npm.cmd --prefix frontend run lint`, `npm.cmd --prefix frontend test`, and `npm.cmd --prefix frontend run build`.

---

## 1. Verified baseline and scope

Inspected on 2026-11-17. Recheck before implementation.

| Existing file | Relevant current behavior |
|---|---|
| `migration/src/m20261301_000001_event_participations.rs` (lines 50–55, 71–104) | Defines `ck_event_participations_cancel` (`(status IN ('cancelled','withdrawn')) = (cancelled_at IS NOT NULL)`) and `speaker_submissions` (`ck_speaker_submissions_lengths` requiring `review_note` `1..=1000` when non-null, `ck_speaker_submissions_review`). |
| `migration/src/m20261701_000001_waitlist_and_speaker_fallback.rs` (lines 23–36, 73–107) | Defines `ck_event_participations_status` (`speaker` has `'pending'`, `'approved'`, `'rejected'`, `'withdrawn'`), `uq_event_participations_active` (`WHERE status IN ('registered','pending','waitlisted','approved')`), and `speaker_submission_fallbacks` (`requested`, `cancelled`, `superseded_approved`, `activated`, `unavailable`). |
| `migration/src/m20261702_000001_waitlist_fallback_notification_types.rs` | Current 6-type `CHECK` allowlists `ck_outbox_events_type` and `ck_email_notifications_type` on `main`. |
| `migration/src/m20261117_150421_add_event_tickets_and_check_ins.rs` & `src/models/{event_tickets,event_check_ins}.rs` | Defines `event_tickets` (`participation_id UNIQUE`, `ticket_code`, `TicketModel::is_admissible_participation` checking `("attendee","registered") \| ("speaker","approved")`) and `event_check_ins` (`ticket_id UNIQUE`, `uq_event_check_ins_person (event_id, user_id)`). |
| `src/models/event_participations.rs` (lines 19, 91–181) | Defines `ACTIVE_STATUSES: [&str; 4] = ["registered", "pending", "waitlisted", "approved"]`, `SpeakerParticipationStatus`, `effective_status_for_participation`, and `effective_status_for_participation_at`. |
| `src/models/attendee_applications.rs` (lines 162, 196) | `Model::reconcile_invariants` checks `active_participation_duplicates` (surfaced in `ops::collect_snapshot` at `src/services/ops.rs:41`) using a SQL `WHERE status IN (...)` list that must stay synchronized with `uq_event_participations_active`. |
| `src/models/speaker_submission_fallbacks.rs` (line 262) | `Model::reconcile_waitlist` checks `fallback_stuck` (`WHERE f.intent_status = 'requested' AND p.status = 'rejected'`), which must expand to `p.status IN ('rejected', 'withdrawn', 'revoked')` so any unclosed fallback on a terminal speaker row is flagged. |
| `src/errors.rs` (lines 95–96) | `AppError::EventNotOpenForSpeakerApplications { reason }` maps to `409 event_not_open_for_speaker_applications` with `errors.reason` (`cancelled`, `completed`, `disabled`, `closed`, extended with `started` for post-start review/revoke/resubmit guards). |
| `src/authz/policies.rs` (lines 38–68, 73, 103, 146, 152) | `can_manage_events`, `can_view_online_url`, `can_view_own_participation`, `can_review_submission(actor, applicant_id)` (self-review prevention), `is_public_program_entry`, and `can_manage_own_submission_files`. |
| `src/services/speaker_submissions.rs` | Implements `submit_proposal` (`API-21`), `edit_pending_proposal` (`API-24`), `withdraw_proposal` (`API-25`), `admin_approve` (`API-40`), `admin_reject` (`API-41` + `activate_fallback`), `drop_speaker_counter`, `list_mine` (`API-22`), and `admin_list` (`API-38`). |
| `src/controllers/{admin_events,admin_speaker_submissions,speaker_submissions}.rs` & `src/views/speaker_submissions.rs` | Admin event endpoints (`API-30..36`, `API-68`), Admin submission review endpoints (`API-38..42`), author endpoints (`API-21..29`), and `SpeakerSubmissionView` (locked by exact-key unit test `owner_speaker_submission_view_exposes_participation_id_and_exact_keys` at line 593). |
| `src/services/{outbox,email_notifications}.rs`, `src/workers/outbox_dispatch.rs`, `src/mailers/event_notifications.rs` | Single-recipient outbox claim/dispatch, pre-SMTP `recheck_and_render` with `v1.6` `require_email_ownership_for_event_emails`, and Tera `.t` templates. |
| `frontend/src/lib/{api,format,errors}.ts` & `frontend/src/pages/{admin/AdminEventDetailPage,admin/AdminSubmissionDetailPage,admin/AdminReviewQueuePage,me/MySubmissionDetailPage,me/MyParticipationsPage}.tsx` | JWT stored in memory/`sessionStorage` (`getAccessToken()`), attached as `Authorization: Bearer` in `apiFetch`; no CSV roster button, speaker revocation modal, revision-request card, or resubmit button yet. |

### Proposed product defaults (for user review)

1. **API numbering (`API-92..95`):** Following `API-01..69` (`main`), `API-70..72` (`ticket-check-in`), `API-73..83` (Wave 1 Plans 2–5), `API-84..86` (Plan 7), `API-87..90` (Plan 8), and `API-91` (Plan 9), this plan allocates **`API-92..95`** with zero collisions:
   - **`API-92`**: `GET /api/v1/admin/events/{event_id}/roster.csv`
   - **`API-93`**: `POST /api/v1/admin/speaker-submissions/{id}/revoke`
   - **`API-94`**: `POST /api/v1/admin/speaker-submissions/{id}/request-changes`
   - **`API-95`**: `POST /api/v1/me/speaker-submissions/{id}/resubmit`
2. **Roster CSV default scope (`include=confirmed`) & optional `include=all` / `type=attendee|speaker`:**
   - Default `include=confirmed` exports only confirmed venue guests (`attendee/registered` + `speaker/approved`)—the exact list building security needs—ordered deterministically with speakers first, then alphabetical `lower(users.name)`, then `ep.id`.
   - `include=all` exports all participation rows on the event across statuses for organizer post-mortem/audit spreadsheets.
   - `ticket_code` and `checked_in_at` columns are always present in the CSV header; when `event_tickets`/`event_check_ins` exist and a row has a ticket/check-in, they populate automatically, otherwise `""`.
3. **Dedicated terminal `revoked` status (distinct from `withdrawn` and `rejected`):**
   - `revoked` records an **Admin-initiated post-approval revocation** (`cancelled_at IS NULL`, `reviewed_by` / `reviewed_at` / `review_note` set on `speaker_submissions`), preserving `ck_event_participations_cancel` (`cancelled_at IS NOT NULL` remains strictly for user-initiated `cancelled`/`withdrawn` rows) and keeping audit history distinct from speaker self-withdrawal (`withdrawn`) and pre-approval rejection (`rejected`).
   - Unlike `admin_approve`, `admin_revoke` (`API-93`) **succeeds even if the speaker's account was suspended** (`AccountStatus::Suspended`), so organizers can remove a suspended speaker's talk from the public program (`API-16`) and free up `approved_speaker_count`.
4. **Revision cycle & `speaker_submission_fallbacks` preservation:**
   - `revision_requested` stays inside `uq_event_participations_active` (the speaker still holds their active participation slot on the event) and keeps any `requested` fallback intent untouched.
   - While in `revision_requested`, the owner can edit (`API-24`), upload/replace slides (`API-26..28` before `speaker_materials_closes_at`), withdraw (`API-25`), or resubmit (`API-95`) up to `event.starts_at`—**even if `speaker_application_closes_at` has passed or `speaker_applications_enabled` was turned off**.
   - If a speaker in `revision_requested` becomes unresponsive before the event, Admins may also directly `reject` (`API-41`, activating any `requested` attendee fallback cleanly) or `approve` (`API-40`) without forcing a speaker resubmit.
5. **Privacy in transactional notifications:**
   - `API-93` emits `speaker_submission.revoked` and `API-94` emits `speaker_submission.revision_requested` (keyed by monotonic `speaker_submissions.revision_count` so a second revision request is never dropped by `ON CONFLICT (dedupe_key)`). Consistent with Plan 1, `review_note` is omitted from email bodies; emails link directly to `{FRONTEND_URL}/me/submissions/{submission_pid}`. Self-service `API-95` (`resubmit`) returns immediate UI confirmation without sending a redundant email to the author.

---

## 2. Database, state-machine, and notification contracts

### 2.1. Schema migration (`speaker_revocation_and_revision_controls`)

Additive forward-only raw SQL migration (no manual `BEGIN`/`COMMIT`):

```sql
SET LOCAL lock_timeout = '5s';

-- 1. Monotonic revision counter on speaker_submissions so multi-round revision requests emit distinct outbox/email keys
ALTER TABLE speaker_submissions
  ADD COLUMN revision_count INTEGER NOT NULL DEFAULT 0;

ALTER TABLE speaker_submissions
  ADD CONSTRAINT ck_speaker_submissions_revision_count_nonneg
  CHECK (revision_count >= 0) NOT VALID;
ALTER TABLE speaker_submissions
  VALIDATE CONSTRAINT ck_speaker_submissions_revision_count_nonneg;

-- 2. Speaker participation status gains 'revision_requested' (active) and 'revoked' (terminal).
--    Note: ck_event_participations_cancel ((status IN ('cancelled','withdrawn')) = (cancelled_at IS NOT NULL))
--    remains unchanged because both 'revision_requested' and 'revoked' are Admin review states (cancelled_at IS NULL).
ALTER TABLE event_participations DROP CONSTRAINT ck_event_participations_status;
ALTER TABLE event_participations
  ADD CONSTRAINT ck_event_participations_status CHECK (
    (participation_type = 'attendee' AND status IN ('pending', 'waitlisted', 'registered', 'rejected', 'cancelled'))
    OR (participation_type = 'speaker' AND status IN ('pending', 'revision_requested', 'approved', 'rejected', 'withdrawn', 'revoked'))
  ) NOT VALID;
ALTER TABLE event_participations VALIDATE CONSTRAINT ck_event_participations_status;

-- 3. Active partial unique index includes 'revision_requested' and excludes terminal 'revoked'
--    (create-new, drop-old, rename so uniqueness is never unenforced)
CREATE UNIQUE INDEX uq_event_participations_active_v19
  ON event_participations (event_id, user_id)
  WHERE status IN ('registered', 'pending', 'waitlisted', 'revision_requested', 'approved');
DROP INDEX uq_event_participations_active;
ALTER INDEX uq_event_participations_active_v19 RENAME TO uq_event_participations_active;

-- 4. Expand outbox_events & email_notifications type allowlists.
--    IMPORTANT: At implementation time, union all types present in the latest migration in migration/src/
--    (e.g. Plan 1 'event.cancelled', 'event.schedule_changed', 'speaker_submission.received',
--    'speaker_submission.reviewed' and Plan 3 'event.reminder_24h' if already applied).
ALTER TABLE outbox_events DROP CONSTRAINT ck_outbox_events_type;
ALTER TABLE outbox_events
  ADD CONSTRAINT ck_outbox_events_type CHECK (
    event_type IN (
      'event.published',
      'attendee_application.received',
      'attendee_application.reviewed',
      'waitlist.joined',
      'waitlist.promoted',
      'speaker_fallback.unavailable',
      'speaker_submission.revoked',
      'speaker_submission.revision_requested'
    )
  ) NOT VALID;
ALTER TABLE outbox_events VALIDATE CONSTRAINT ck_outbox_events_type;

ALTER TABLE email_notifications DROP CONSTRAINT ck_email_notifications_type;
ALTER TABLE email_notifications
  ADD CONSTRAINT ck_email_notifications_type CHECK (
    notification_type IN (
      'event_published',
      'attendee_application_received',
      'attendee_application_reviewed',
      'waitlist_joined',
      'waitlist_promoted',
      'speaker_fallback_unavailable',
      'speaker_submission_revoked',
      'speaker_submission_revision_requested'
    )
  ) NOT VALID;
ALTER TABLE email_notifications VALIDATE CONSTRAINT ck_email_notifications_type;
```

### 2.2. Speaker state machine, counters, tickets & reconciliation invariants

| Transition | Endpoint & Actor | Preconditions (`published` event, `now < starts_at`) | `approved_speaker_count` | `uq_event_participations_active` | `speaker_submission_fallbacks` | `event_tickets` |
|---|---|---|---|---|---|---|
| `pending → revision_requested` | `API-94` (`RequireAdmin`, `admin != owner`) | `applicant` `Active`; `review_note` `1..=1000` chars (allowed after `speaker_application_closes_at`) | `0` delta | Stays occupied (`revision_requested` is active) | `requested` kept intact (`requested_at` preserved) | None issued |
| `revision_requested → revision_requested` (edit) | `API-24` (`CurrentUser` owner) | `actor` `Active`; allowed after `speaker_application_closes_at` and even if `speaker_applications_enabled = false` | `0` delta | Stays occupied | `apply_fallback_patch` (keep/edit reason, uncheck, or opt-in if `registration_closes_at` open) | None issued |
| `revision_requested → pending` (resubmit) | `API-95` (`CurrentUser` owner) | `actor` `Active`; allowed up to `event.starts_at` regardless of `speaker_application_closes_at` | `0` delta | Stays occupied (`pending` is active) | Unchanged (`requested` stays `requested`) | None issued |
| `revision_requested → withdrawn` | `API-25` (`CurrentUser` owner) | `now < starts_at` | `0` delta | Freed (`cancelled_at = now()`) | `requested → cancelled` (`speaker_withdrawn`) | None issued |
| `pending \| revision_requested → approved` | `API-40` (`RequireAdmin`, `admin != owner`) | `applicant` `Active`; `approved_speaker_count < max_speakers` | `+1` | Stays occupied (`approved` is active) | `requested → superseded_approved` (`speaker_approved`) | Issued via `TicketModel::issue_in_tx` |
| `pending \| revision_requested → rejected` | `API-41` (`RequireAdmin`, `admin != owner`) | `review_note` `1..=1000` chars | `0` delta | Speaker row freed; fallback may insert active attendee row | `requested` resolved via `activate_fallback` (`pending` / `waitlisted` / `unavailable`) | None issued |
| `approved → revoked` (`Q42`) | `API-93` (`RequireAdmin`, `admin != owner`) | `review_note` `1..=1000` chars (`applicant` may be `Active` or `Suspended`) | `-1` (`drop_speaker_counter` guarded `> 0`) | Freed (`cancelled_at IS NULL`; user may reapply if windows open) | Already `superseded_approved` / `cancelled` / `None` (if `requested` on legacy seed, resolve `SpeakerApproved`) | Row retained (`REVOKE DELETE`); `TicketModel::evaluate_live_eligibility` immediately returns `Ineligible(ParticipationIneligible)` |

Synchronized model & reconciliation updates:
- `src/models/event_participations.rs`:
  - `pub const ACTIVE_STATUSES: [&str; 5] = ["registered", "pending", "waitlisted", "revision_requested", "approved"];`
  - `SpeakerParticipationStatus`: add `RevisionRequested` (`"revision_requested"`) and `Revoked` (`"revoked"`).
  - `effective_status_for_participation`:
    - `("speaker", "revision_requested", EventStatus::Cancelled) => "event_cancelled"`
    - `("speaker", "revision_requested", EventStatus::Completed) => "event_completed"`
    - `("speaker", "revision_requested", EventStatus::Draft | EventStatus::Published) => "revision_requested"`
    - `("speaker", "revoked", _) => "revoked"`
- `src/services/speaker_submissions.rs` (`withdraw_proposal`, `API-25`, lines 772–818):
  - Explicitly reject `part.status == "revoked"` with `AppError::InvalidStateTransition { from: "revoked".to_string(), to: "withdrawn".to_string() }` (`409 invalid_state_transition`) alongside `part.status == "rejected"` so an owner can never overwrite an Admin-revoked `status = "revoked"` row with `"withdrawn"` (`cancelled_at = now()`).
  - Update `let was_pending = matches!(part.status.as_str(), "pending" | "revision_requested");` (line 801) so withdrawing from `revision_requested` resolves any `requested` fallback to `OutcomeReason::SpeakerWithdrawn` (`intent_status = 'cancelled'`) instead of stranding `intent_status = 'requested'` on a `withdrawn` row.
- `src/models/speaker_submission_fallbacks.rs` (`Model::reconcile_waitlist`, line 262): update the `fallback_stuck` subquery predicate from `p.status = 'rejected'` to `p.status IN ('rejected', 'withdrawn', 'revoked')` so any `requested` fallback stranded on a terminal speaker participation is immediately caught by reconciliation.
- `src/models/attendee_applications.rs` (`Model::reconcile_invariants`, lines 162 & 196): update both `active_participation_duplicates` subqueries to `WHERE status IN ('registered', 'pending', 'waitlisted', 'revision_requested', 'approved')` so `ops::collect_snapshot` (`src/services/ops.rs`) stays 100% consistent with `uq_event_participations_active`.
- `src/authz/policies.rs` (`can_manage_own_submission_files`, line 163) & `src/services/submission_files.rs` (`ensure_materials_editable`): permit `"revision_requested"` alongside `"pending"` and `"approved"` while `event_status == EventStatus::Published` and `now < coalesce(speaker_materials_closes_at, starts_at)` so speakers can upload/replace slides requested by the Admin before resubmitting; deny `"revoked"`.

### 2.3. Transactional outbox & email notification contract

| Outbox `event_type` | `aggregate_type` / `aggregate_id` | Outbox `dedupe_key` | Outbox `payload` | Email `notification_type` | Email `dedupe_key` |
|---|---|---|---|---|---|
| `speaker_submission.revoked` | `speaker_submission` / `sub.id` | `speaker_submission_revoked:<sub.id>` | `{"submission_id": <i64>}` | `speaker_submission_revoked` | `speaker_submission_revoked:<sub.id>` |
| `speaker_submission.revision_requested` | `speaker_submission` / `sub.id` | `speaker_submission_revision_requested:<sub.id>:<rev>` | `{"submission_id": <i64>, "revision_count": <i32>}` | `speaker_submission_revision_requested` | `speaker_submission_revision_requested:<sub.id>:<rev>` |

Dispatch & pre-SMTP `recheck_and_render` rules:
1. **Single-recipient outbox dispatch (`src/services/outbox.rs` & `src/workers/outbox_dispatch.rs`):**
   - Resolve target via `speaker_submissions s JOIN event_participations p ON p.id = s.participation_id JOIN users u ON u.id = p.user_id WHERE s.id = $1::bigint` (reusing `TARGET_FROM_SUBMISSION` if Plan 1 has landed, or defining it cleanly in `src/services/outbox.rs`).
   - Enforce `u.status = 'active' AND u.email_verified_at IS NOT NULL AND (NOT $require_ownership OR u.email_ownership_verified_at IS NOT NULL)` using `email_ownership_policies::load_effective_policy(tx)` (`v1.6`). Note: if `admin_revoke` revoked a **suspended** user's talk, the DB revocation and `approved_speaker_count - 1` commit cleanly while outbox dispatch sees `eligible = false` and completes the outbox row with `0` emails created—never failing or retrying!
2. **Pre-SMTP recheck (`src/services/email_notifications.rs`):**
   - Requires `event_status == Some("published")`, active & verified user, and `v1.6` `require_email_ownership_for_event_emails` (`SKIP_EMAIL_OWNERSHIP_UNPROVEN` if toggled mid-flight).
   - `SpeakerSubmissionRevoked`: verifies `s.id` belongs to `(row_user_id, row_event_id)` and `p.status == "revoked"`; otherwise `Skip("submission_status_changed")`.
   - `SpeakerSubmissionRevisionRequested`: parses `(submission_id, revision_count)` from `dedupe_key` (`parse_speaker_revision_dedupe_key`), verifies `event_starts_at > now()` (else `Skip("event_already_started")`), `p.status == "revision_requested"`, and `s.revision_count == revision_count` (else `Skip("submission_status_changed")`, so a stale round-1 email skips cleanly if the speaker already resubmitted or round-2 was issued).
3. **Tera templates (`src/mailers/event_notifications/{speaker_submission_revoked,speaker_submission_revision_requested}/{subject,text,html}.t`):**
   - `speaker_submission_revoked`: Subject `Thông báo thu hồi bài trình bày: {{ event.title }}`; informs `recipient_name` that `"{{ topic_title }}"` is no longer in the program for `{{ event.title }}` and links to `{FRONTEND_URL}/me/submissions/{submission_pid}` to view the organizer's note (`review_note` never embedded in email).
   - `speaker_submission_revision_requested`: Subject `Yêu cầu chỉnh sửa đề xuất trình bày: {{ event.title }}`; informs `recipient_name` that the organizer requested revisions to `"{{ topic_title }}"`, notes that edits and resubmission remain open before `starts_at_local`, and links to `{FRONTEND_URL}/me/submissions/{submission_pid}`.
   - All user/event strings in `html.t` use `| escape_html`; `render_from_dir` strips `\r`/`\n` in `subject.t`; no unsubscribe header/link.

---

## 3. API & CSV contracts (`API-92..95` + `API-24` extension)

### 3.1. Endpoint summary

| ID | Method & Path | Auth | Request Query / Body | Success & Error Responses |
|---|---|---|---|---|
| **`API-92`** | `GET /api/v1/admin/events/{event_id}/roster.csv` | `RequireAdmin` | Query (`ValidQuery<RosterExportQuery>`): `include=confirmed\|all` (default `confirmed`), `type=attendee\|speaker` (optional). | `200 OK` UTF-8 BOM (`\u{FEFF}`) + RFC 4180 CSV (`Content-Type: text/csv; charset=utf-8`, `Content-Disposition: attachment; filename="event-<event_pid>-roster.csv"`, `X-Content-Type-Options: nosniff`, `Cache-Control: no-store`). Errors: `400 validation_failed` (`invalid_include`, `invalid_type`), `401`, `403`, `404 not_found`. |
| **`API-93`** | `POST /api/v1/admin/speaker-submissions/{id}/revoke` | `RequireAdmin` | Body (`ValidJson<AdminRevokeParams>`): `{ "review_note": string }` (`single_line`, `1..=1000` chars). | `200 OK` `AdminSpeakerSubmissionView` (idempotent `200` if already `revoked`). Errors: `400 validation_failed` (`review_note`), `401`, `403 forbidden` / `403 cannot_review_own_submission` (`policies::can_review_submission`), `404 not_found`, `409 invalid_state_transition` (`status != "approved"` or `event.status == "draft"`), `409 event_not_open_for_speaker_applications` (`reason: "cancelled" \| "completed" \| "started"`). |
| **`API-94`** | `POST /api/v1/admin/speaker-submissions/{id}/request-changes` | `RequireAdmin` | Body (`ValidJson<AdminRequestChangesParams>`): `{ "review_note": string }` (`single_line`, `1..=1000` chars). | `200 OK` `AdminSpeakerSubmissionView` (idempotent `200` if already `revision_requested` with no extra outbox row). Errors: `400 validation_failed`, `401`, `403 cannot_review_own_submission`, `404 not_found`, `409 submission_not_pending`, `409 applicant_not_active`, `409 event_not_open_for_speaker_applications` (`"cancelled" \| "completed" \| "started"`). |
| **`API-95`** | `POST /api/v1/me/speaker-submissions/{id}/resubmit` | `CurrentUser` (owner-only) | Empty body or `{}`. | `200 OK` `SpeakerSubmissionView` (`status = "pending"`, idempotent `200` if already `pending` with `revision_count > 0` before `starts_at`). Errors: `401`, `403`, `404 not_found` (non-owner including Admin per `BL-06`), `409 invalid_state_transition` (`status != "revision_requested"`), `409 event_not_open_for_speaker_applications` (`"cancelled" \| "completed" \| "started"`). |

Additive updates to existing endpoints & error contract:
- **`API-24` (`PATCH /api/v1/me/speaker-submissions/{id}`):** Accepts `status == "revision_requested"` up to `event.starts_at` on `published` events even after `speaker_application_closes_at` has passed or when `speaker_applications_enabled == false`. `SpeakerSubmissionView::new` sets `can_edit = true` when `(status == "pending" && window_open) || (status == "revision_requested" && event.status == "published" && now < event.starts_at)`—preserving the exact 19 serialized keys tested in `src/views/speaker_submissions.rs:593`.
- **`API-25` (`POST /api/v1/me/speaker-submissions/{id}/withdraw`):** Accepts `status == "revision_requested"` before `event.starts_at` (resolving any `requested` fallback to `OutcomeReason::SpeakerWithdrawn`), and explicitly rejects `status == "revoked"` with `409 invalid_state_transition` (`from: "revoked", to: "withdrawn"`).
- **`API-22` (`GET /api/v1/me/speaker-submissions`) & `API-38` (`GET /api/v1/admin/speaker-submissions`):** Support `status=revision_requested` and `status=revoked` in query filtering.
- **`EventNotOpenForSpeakerApplications` (`src/errors.rs:95-96` & `frontend/src/lib/errors.ts`):** Align `API-93..95` on `reason: "started"` when `Utc::now() >= event.starts_at` (keeping existing `admin_approve` `API-40` `reason: "closed"` untouched for backward compatibility, while documenting `"started"` on `AppError::EventNotOpenForSpeakerApplications` in `src/errors.rs` and mapping `reason === 'started'` in `frontend/src/lib/errors.ts`).

### 3.2. CSV Wire Format & OWASP Formula-Injection Sanitizer (`src/views/roster_csv.rs`)

1. **Exact header & row columns (`\r\n` line endings, preceded by `\u{FEFF}`):**
   ```text
   \u{FEFF}name,email,participation_type,status,effective_status,topic_title,ticket_code,checked_in_at,registered_at\r\n
   ```
   - `name`: `users.name`
   - `email`: `users.email`
   - `participation_type`: `"attendee"` | `"speaker"`
   - `status`: raw `event_participations.status`
   - `effective_status`: `effective_status_for_participation_at(...)` at snapshot `Utc::now()`
   - `topic_title`: `speaker_submissions.topic_title` for `speaker`, `""` for `attendee`
   - `ticket_code`: `event_tickets.ticket_code` (`20`-char uppercase hex) when issued, else `""`
   - `checked_in_at`: RFC 3339 UTC timestamp from `event_check_ins` (`COALESCE(ci_by_ticket.checked_in_at, CASE WHEN ep.status IN ('registered', 'approved') THEN ci_by_person.checked_in_at END)`), else `""`
   - `registered_at`: RFC 3339 UTC `event_participations.registered_at`

2. **Exact cell sanitization & RFC 4180 escaping (`format_csv_cell`):**
   ```rust
   const FORMULA_TRIGGERS: [char; 6] = ['=', '+', '-', '@', '\t', '\r'];

   fn is_leading_ignorable(c: char) -> bool {
       !matches!(c, '\t' | '\r')
           && (c.is_whitespace()
               || c.is_control()
               || matches!(c, '\u{200B}'..='\u{200D}' | '\u{FEFF}'))
   }

   fn needs_formula_prefix(raw: &str) -> bool {
       raw.starts_with(FORMULA_TRIGGERS)
           || raw
               .trim_start_matches(is_leading_ignorable)
               .starts_with(FORMULA_TRIGGERS)
   }

   pub fn format_csv_cell(raw: &str) -> String {
       let prefix_quote = needs_formula_prefix(raw);
       // Strip NUL and normalize any embedded CR/LF into single ASCII spaces so broken
       // security-desk CSV importers cannot split rows or evaluate second-line formulas.
       let mut normalized = String::with_capacity(raw.len() + usize::from(prefix_quote));
       if prefix_quote {
           normalized.push('\'');
       }
       let mut chars = raw.chars().peekable();
       while let Some(ch) = chars.next() {
           match ch {
               '\0' => {}
               '\r' => {
                   if chars.peek() == Some(&'\n') {
                       let _ = chars.next();
                   }
                   normalized.push(' ');
               }
               '\n' => normalized.push(' '),
               other => normalized.push(other),
           }
       }
       let must_quote = prefix_quote
           || normalized.contains([',', '"', '\t'])
           || normalized.starts_with(' ')
           || normalized.ends_with(' ');
       if !must_quote {
           return normalized;
       }
       let mut out = String::with_capacity(normalized.len() + 2);
       out.push('"');
       for ch in normalized.chars() {
           if ch == '"' {
               out.push_str("\"\"");
           } else {
               out.push(ch);
           }
       }
       out.push('"');
       out
   }
   ```
   - Example adversarial inputs:
     - `=1+1` → `"'=1+1"`
     - `  +cmd|' /C calc'!A0` → `"'  +cmd|' /C calc'!A0"`
     - `\t@SUM(A1:A2)` → `"'\t@SUM(A1:A2)"`
     - `  \tfoo` → `"'  \tfoo"`
     - `  \rfoo` → `"'   foo"`
     - `\r-2+3, "Admin"` → `"' -2+3, ""Admin"""`
     - `Nguyễn Văn Đạt` → `Nguyễn Văn Đạt` (UTF-8 preserved after leading `\u{FEFF}` BOM)

---

## 4. Frontend UX & Bearer CSV download contract

1. **Bearer-authenticated file download helper (`downloadApiFile` in `frontend/src/lib/api.ts`):**
   - Because JWT access tokens live in memory/`sessionStorage` (`getAccessToken()`), never cookies, `<a href="/api/v1/admin/events/.../roster.csv">` would send an unauthenticated request (`401`).
   - Add `downloadApiFile(path: string, fallbackFilename: string, options?: { query?: ApiRequestOptions['query']; signal?: AbortSignal }): Promise<void>`:
     - Enforces `path.startsWith('/api/')` via `buildUrl(path, options?.query)` so Bearer tokens are never sent off-origin.
     - Sends `Authorization: Bearer ${token}` and `Accept: text/csv, application/octet-stream, */*`.
     - On non-2xx: reuses `parseErrorBody(res)` + `401` session cleanup and throws `ApiError` so callers show `getFriendlyErrorMessage(err)`.
     - On `200 OK`: reads `await res.blob()`, parses `filename="..."` from `Content-Disposition` (defaulting to `fallbackFilename`), creates `URL.createObjectURL(blob)`, triggers a hidden `<a download={filename}>` click, removes the element, and calls `URL.revokeObjectURL(objectUrl)`.
2. **`AdminEventDetailPage.tsx` (`frontend/src/pages/admin/AdminEventDetailPage.tsx`):**
   - Add a roster export control group in the event detail action bar / attendees toolbar:
     - Accessible `<select aria-label="Phạm vi xuất danh sách CSV">` with `"Đã xác nhận (Tham dự & Diễn giả)"` (`confirmed`, default) and `"Tất cả trạng thái đăng ký"` (`all`).
     - `<Button variant="outline" size="sm" loading={exportingCsv} onClick={handleExportRosterCsv}>` (`<Download size={14} aria-hidden="true" /> Xuất CSV khách mời`).
     - Errors surface via `actionError` (`Alert tone="destructive"`).
3. **`AdminSubmissionDetailPage.tsx` (`frontend/src/pages/admin/AdminSubmissionDetailPage.tsx`):**
   - **When `status === 'pending'` and `event.status === 'published'`:** add a **"Yêu cầu chỉnh sửa"** card alongside Approve and Reject, with a required `TextareaField` (`review_note`, `1..=1000` chars) calling `POST /api/v1/admin/speaker-submissions/${id}/request-changes` (`API-94`). Show a clear note that any `requested` attendee fallback stays intact.
   - **When `status === 'revision_requested'`:** display the latest `review_note` and `reviewed_by` badge (`"Cần chỉnh sửa"`), while still allowing non-author Admins on a `published` pre-start event to Approve (`API-40`) or Reject (`API-41`) if needed.
   - **When `status === 'approved'` and `event.status === 'published'` and `starts_at` is in the future:**
     - If `isSelfSubmission`: show an inline notice directing the Admin to `/me/submissions/${submission.id}` to self-withdraw (`API-25`) or ask another Admin (`policies::can_review_submission`).
     - Otherwise: render **"Thu hồi bài trình bày"** (`variant="destructive-outline"`), opening an accessible confirmation `Modal` with a required `TextareaField` (`review_note`, `1..=1000` chars) calling `POST /api/v1/admin/speaker-submissions/${id}/revoke` (`API-93`), warning that the talk leaves the public program, `approved_speaker_count` decreases by `1`, and the speaker's ticket becomes ineligible.
4. **`MySubmissionDetailPage.tsx` (`frontend/src/pages/me/MySubmissionDetailPage.tsx`):**
   - When `submission.status === 'revision_requested'`:
     - Render `Alert tone="warning" title="Ban tổ chức yêu cầu chỉnh sửa đề xuất"` showing `submission.review_note`.
     - Enable `"Chỉnh sửa đề xuất"` (`API-24`), `SlideUploader` (`canManageFiles`), `"Rút đề xuất"` (`API-25`), and a primary **"Gửi duyệt lại"** button (`POST /api/v1/me/speaker-submissions/${id}/resubmit`, `API-95`) while `submission.can_edit` is `true`.
   - When `submission.status === 'revoked'`:
     - Render `Alert tone="destructive" title="Bài trình bày đã bị Ban tổ chức thu hồi"` with `submission.review_note`, and keep `"Xem vé"` visible (`canViewTicket` includes `status === 'revoked'`) so the speaker can see the invalidated ticket status cleanly.
5. **Shared types, labels & queue filters (`types/api.ts`, `format.ts`, `errors.ts`, `AdminReviewQueuePage.tsx`, `MyParticipationsPage.tsx`):**
   - Extend `SubmissionStatus` with `'revision_requested' | 'revoked'`.
   - Update `computeEffectiveSubmissionStatus`, `submissionStatusLabel` (`'Cần chỉnh sửa'`, `'Đã thu hồi'`), `speakerApplicationStatusLabel`, `submissionStatusBadgeTone` (`'revoked'` → `'destructive'`), `errors.ts` (`event_not_open_for_speaker_applications` `reason === 'started'`), and status filter `<select>` options in `AdminReviewQueuePage.tsx` and `MyParticipationsPage.tsx`.

---

## 5. File and interface map

| File | Planned change |
|---|---|
| `migration/src/m20261117_*_speaker_revocation_and_revision_controls.rs` (generated) & `migration/src/lib.rs` | Add `speaker_submissions.revision_count`, expand `ck_event_participations_status`, rebuild `uq_event_participations_active`, expand `ck_outbox_events_type` & `ck_email_notifications_type`. |
| `src/models/_entities/speaker_submissions.rs` | Regenerate via `cargo loco db entities` (`revision_count: i32`). |
| `src/models/event_participations.rs` | Update `ACTIVE_STATUSES` (`+ "revision_requested"`), `SpeakerParticipationStatus` (`+ RevisionRequested, Revoked`), `effective_status_for_participation`, plus `RosterRow`, `RosterInclude`, and `Model::find_roster_for_event` (`REPEATABLE READ READ ONLY`, `to_regclass`-guarded `event_tickets`/`event_check_ins` `LEFT JOIN`). |
| `src/models/attendee_applications.rs` & `src/models/speaker_submission_fallbacks.rs` | Update `attendee_applications::Model::reconcile_invariants` duplicate-active-status SQL to include `'revision_requested'`; update `speaker_submission_fallbacks::Model::reconcile_waitlist` `fallback_stuck` predicate to `p.status IN ('rejected', 'withdrawn', 'revoked')`. |
| `src/errors.rs` | Document & test `reason: "started"` on `AppError::EventNotOpenForSpeakerApplications` (`409 event_not_open_for_speaker_applications`). |
| `src/models/{outbox_events,email_notifications}.rs` | Add constants, `EmailNotificationType::{SpeakerSubmissionRevoked, SpeakerSubmissionRevisionRequested}`, and `dedupe_key` builders/parsers (`speaker_submission_revoked:<id>`, `speaker_submission_revision_requested:<id>:<rev>`). |
| `src/authz/policies.rs` & `src/services/submission_files.rs` | Allow `"revision_requested"` in `can_manage_own_submission_files` and `ensure_materials_editable`; deny `"revoked"`. |
| `src/mailers/event_notifications.rs` + `src/mailers/event_notifications/{speaker_submission_revoked,speaker_submission_revision_requested}/{subject,text,html}.t` | Add Tera templates and builders (`build_speaker_submission_revoked`, `build_speaker_submission_revision_requested`) with HTML escaping and zero `review_note` / `online_url` leakage. |
| `src/services/{outbox,email_notifications}.rs` & `src/workers/outbox_dispatch.rs` | Add `insert_speaker_submission_revoked`, `insert_speaker_submission_revision_requested`, `TARGET_FROM_SUBMISSION` single-recipient dispatch, worker match arms, and pre-SMTP recheck/render branches. |
| `src/services/speaker_submissions.rs` | Add `admin_revoke` (`API-93`), `admin_request_changes` (`API-94`), `resubmit_proposal` (`API-95`); extend `edit_pending_proposal` (`API-24`), `withdraw_proposal` (`API-25`, rejecting `"revoked"` with `409 invalid_state_transition` and resolving `requested` fallback on `"revision_requested"` withdrawal), `admin_approve` (`API-40`), and `admin_reject` (`API-41`) for `revision_requested`. |
| `src/views/roster_csv.rs` & `src/views/{mod,speaker_submissions}.rs` | Implement `format_csv_cell` and `render_roster_csv` (`\u{FEFF}` BOM + OWASP formula-injection guard + RFC 4180); update `SpeakerSubmissionView::new` `can_edit` & `can_manage_files` for `revision_requested`. |
| `src/controllers/{admin_events,admin_speaker_submissions,speaker_submissions}.rs` | Wire `GET /{event_id}/roster.csv` (`API-92`), `POST /{id}/revoke` (`API-93`), `POST /{id}/request-changes` (`API-94`), and `POST /{id}/resubmit` (`API-95`). |
| `frontend/src/types/api.ts`, `frontend/src/lib/{api,format,errors}.ts` | Add `downloadApiFile`, extend `SubmissionStatus`, status labels/tones, and contextual error messages. |
| `frontend/src/pages/admin/{AdminEventDetailPage,AdminSubmissionDetailPage,AdminReviewQueuePage}.tsx` & `frontend/src/pages/me/{MySubmissionDetailPage,MyParticipationsPage}.tsx` | Add CSV export button + scope selector, Admin request-changes card & revoke confirmation modal, author revision banner + resubmit button, and queue filter options. |
| `tests/migration/tc_mig_speaker_controls.rs`, `tests/requests/{admin_roster_csv,speaker_revocation_and_revision}.rs`, `tests/workers/speaker_control_notifications.rs`, `frontend/src/components/__tests__/{AdminEventRosterCsv,SpeakerRevocationAndRevision}.test.tsx` | Full migration, CSV security, concurrency/fallback/ticket/outbox request, worker, and Vitest UI test suites. |

---

## 6. Implementation tasks

### Task 1: Schema migration, entity regeneration, and participation/reconciliation invariants

**Files:**
- Create: `migration/src/m20261117_*_speaker_revocation_and_revision_controls.rs`, `tests/migration/tc_mig_speaker_controls.rs`
- Modify: `migration/src/lib.rs`, `src/models/_entities/*` (via `cargo loco db entities`), `src/models/event_participations.rs`, `src/models/attendee_applications.rs`, `src/models/speaker_submission_fallbacks.rs`, `src/models/outbox_events.rs`, `src/models/email_notifications.rs`, `src/authz/policies.rs`, `src/errors.rs`, `tests/migration/mod.rs`

- [ ] **Step 1: Write failing unit & migration tests** covering:
  - `SpeakerParticipationStatus` round-trip parsing for `revision_requested` and `revoked`, `ACTIVE_STATUSES` (`len == 5`), `effective_status_for_participation` across all 4 `EventStatus` values, `AppError::EventNotOpenForSpeakerApplications { reason: "started" }` serialization (`errors.reason == "started"`), and `can_manage_own_submission_files` (`true` for `revision_requested` before deadline, `false` for `revoked`).
  - `dedupe_key` formatting/parsing for `speaker_submission_revoked:42` and `speaker_submission_revision_requested:42:1` / `:2`.
  - PostgreSQL migration tests (`tc_mig_speaker_controls.rs`):
    - `uq_event_participations_active` blocks a second active row (e.g. `attendee/pending` or `attendee/waitlisted`) when the user holds `speaker/revision_requested` (`SQLSTATE 23505`), and **allows** a new active row after `speaker/revoked`!
    - `ck_event_participations_cancel` rejects `cancelled_at IS NOT NULL` on `revision_requested` and `revoked`.
    - `ck_speaker_submissions_revision_count_nonneg` rejects `-1`.
    - `attendee_applications::Model::reconcile_invariants` reports `is_clean() == true` with `revision_requested` and `revoked` rows present, and `speaker_submission_fallbacks::Model::reconcile_waitlist` increments `fallback_stuck` if a `requested` fallback exists on any `rejected`, `withdrawn`, or `revoked` speaker row while reporting `fallback_stuck == 0` on `pending` and `revision_requested`.
- [ ] **Step 2: Generate migration, apply DDL in §2.1 (preserving all existing notification types in `migration/src/`), run `cargo loco db migrate` & `cargo loco db entities`, and update the model/policy/error modules.**
- [ ] **Step 3: Run `cargo test --lib` and `cargo test tc_mig_speaker_controls`** and verify 100% green.

### Task 2: Formula-injection-safe UTF-8 BOM CSV serializer & `API-92` (`roster.csv`)

**Files:**
- Create: `src/views/roster_csv.rs`, `tests/requests/admin_roster_csv.rs`
- Modify: `src/views/mod.rs`, `src/models/event_participations.rs`, `src/controllers/admin_events.rs`, `tests/requests/mod.rs`

- [ ] **Step 1: Write failing unit & request tests:**
  - Unit tests in `src/views/roster_csv.rs` for `format_csv_cell` and `render_roster_csv`:
    - Leading UTF-8 BOM (`bytes.starts_with(&[0xEF, 0xBB, 0xBF])`) + Vietnamese diacritics (`Nguyễn Văn Đạt`, `Đà Nẵng — Hệ thống phân tán`) preserved byte-for-byte.
    - OWASP CSV formula injection payloads: `=1+1`, `+cmd|' /C calc'!A0`, `-2+3`, `@SUM(1,1)`, `\t=1`, `\r+1`, `"  \tfoo"`, `"  \rfoo"`, `"   =HYPERLINK(\"https://evil.test\")"`, `"\u{00A0}@evil"`, `"\u{200B}+evil"`, and multi-line `"Alice\r\n=1+1, \"PhD\""` are all prefixed with `'` inside RFC 4180 quotes with `"` doubled to `""` and internal `\r`/`\n` normalized to `' '`.
  - Request tests in `tests/requests/admin_roster_csv.rs`:
    - `GET /api/v1/admin/events/{id}/roster.csv` enforces `RequireAdmin` (`401` guest, `403` non-admin/suspended admin, `404` unknown/malformed UUID).
    - Asserts `Content-Type: text/csv; charset=utf-8`, `Content-Disposition: attachment; filename="event-<pid>-roster.csv"`, `X-Content-Type-Options: nosniff`, `Cache-Control: no-store`.
    - Default `include=confirmed` includes only `attendee/registered` + `speaker/approved` (speakers ordered first, with `topic_title`, `ticket_code`, and `checked_in_at` populated when checked in via `API-71`, and `""` before check-in), while `include=all` includes `pending`/`waitlisted`/`revision_requested`/`rejected`/`cancelled`/`withdrawn`/`revoked`, and `type=speaker` / `type=attendee` filters accurately.
    - Asserts zero leakage of `online_url`, `notes_to_admin`, `review_note`, or `attendee_reason` in CSV bytes or logs.
- [ ] **Step 2: Implement `Model::find_roster_for_event` (`REPEATABLE READ READ ONLY`), `src/views/roster_csv.rs`, and `admin_events::roster_csv` (`API-92`).**
- [ ] **Step 3: Run `cargo test admin_roster_csv`** and verify green.

### Task 3: Transactional notifications for `speaker_submission.revoked` & `speaker_submission.revision_requested`

**Files:**
- Create: `src/mailers/event_notifications/speaker_submission_revoked/{subject,text,html}.t`, `src/mailers/event_notifications/speaker_submission_revision_requested/{subject,text,html}.t`, `tests/workers/speaker_control_notifications.rs`
- Modify: `src/mailers/event_notifications.rs`, `src/services/outbox.rs`, `src/workers/outbox_dispatch.rs`, `src/services/email_notifications.rs`, `tests/workers/mod.rs`

- [ ] **Step 1: Write failing mailer unit tests & worker integration tests:**
  - Mailer tests in `src/mailers/event_notifications.rs`: HTML escaping (`<script>` in `recipient_name` / `event_title` / `topic_title`), CR/LF stripping in `subject`, link to `/me/submissions/<pid>`, and strict absence of `review_note`, `online_url`, and `unsubscribe`.
  - Worker tests in `tests/workers/speaker_control_notifications.rs`:
    1. `speaker_submission.revoked` dispatches 1 email when `p.status == 'revoked'`, completes cleanly with `0` emails if the revoked speaker's account is `suspended`, and skips if status does not match.
    2. `speaker_submission.revision_requested` dispatches round `1` (`...:1`) and round `2` (`...:2`) independently; if round `1` is rechecked after the speaker already resubmitted (`p.status == 'pending'`) or after round `2` (`s.revision_count == 2`), round `1` skips with `submission_status_changed`.
    3. Both types honor `v1.6` `require_email_ownership_for_event_emails` at dispatch and pre-SMTP recheck (`email_ownership_unproven`).
- [ ] **Step 2: Create the 6 `.t` template files, mailer builders, outbox insert/dispatch helpers, worker arms, and `recheck_and_render` branches.**
- [ ] **Step 3: Run `cargo test speaker_control_notifications` and `cargo test --lib mailers`** and verify green.

### Task 4: Speaker revocation (`API-93`) & revision/resubmit workflow (`API-94`, `API-95`, `API-24..28`)

**Files:**
- Create: `tests/requests/speaker_revocation_and_revision.rs`
- Modify: `src/services/speaker_submissions.rs`, `src/services/submission_files.rs`, `src/views/speaker_submissions.rs`, `src/controllers/admin_speaker_submissions.rs`, `src/controllers/speaker_submissions.rs`, `tests/requests/mod.rs`

- [ ] **Step 1: Write failing request & concurrency/invariant tests in `tests/requests/speaker_revocation_and_revision.rs`:**
  1. **`API-93` (`revoke`, `Q42`):**
     - Active Admin revokes an `approved` talk on a future `published` event with `review_note`: `status == "revoked"`, `effective_status == "revoked"`, `events.approved_speaker_count` decrements by `1` (`ops::collect_snapshot` `approved_speaker_count_drift == 0`), public program `API-16` omits the talk, `API-15` hides `online_url`, `API-70`/`API-71` treat the previously issued ticket as `ineligible` (`409 participation_ineligible`), user can now apply as attendee (`API-17`) or submit a new proposal (`API-21`), and 1 `speaker_submission.revoked` email is queued.
     - Idempotent repeat `POST /revoke` returns `200` without decrementing `approved_speaker_count` again or creating a second outbox row.
     - Succeeds when the speaker's account is `suspended` (`API-45`) and cleanly skips email send.
     - Rejects self-revocation (`403 cannot_review_own_submission`), missing/empty/`>1000`-char/NUL `review_note` (`400`), non-`approved` status (`409 invalid_state_transition`), started/cancelled/completed events (`409 event_not_open_for_speaker_applications` with `errors.reason` in `"started" | "cancelled" | "completed"`), and owner calling `POST /me/speaker-submissions/{id}/withdraw` (`API-25`) on a `revoked` submission (`409 invalid_state_transition`, keeping `status == "revoked"` and `cancelled_at == None` intact).
  2. **`API-94` (`request-changes`), `API-24` (`PATCH`), `API-25` (`withdraw`), & `API-95` (`resubmit`):**
     - Admin requests changes on `pending` submission even **after** `speaker_application_closes_at` has passed (before `starts_at`): transitions `pending → revision_requested`, increments `revision_count` to `1`, keeps `requested` `speaker_submission_fallbacks` untouched, blocks concurrent `API-17` attendee application (`409 participation_conflict`), and queues `speaker_submission.revision_requested`.
     - Owner in `revision_requested` can `PATCH` (`API-24`) even after `speaker_application_closes_at` (and with `speaker_applications_enabled = false`), upload/replace slides (`API-26/27`), `POST /withdraw` (`API-25`, transitioning `revision_requested → withdrawn` and resolving any `requested` fallback to `cancelled` / `speaker_withdrawn` with `FallbackModel::reconcile_waitlist` `is_clean() == true`), or `POST /resubmit` (`API-95`) back to `pending`; non-owner (including Admin) calling `/me/.../resubmit` gets `404 not_found` (`BL-06`).
     - Second round (`pending → revision_requested` with `revision_count = 2`) emits a second notification cleanly; direct `API-41` (`reject`) on an unresubmitted `revision_requested` row activates the preserved `requested` attendee fallback (`FallbackModel::reconcile_waitlist` `is_clean() == true`)!
- [ ] **Step 2: Implement `admin_revoke`, `admin_request_changes`, `resubmit_proposal`, updated `edit_pending_proposal` / `withdraw_proposal` / `admin_approve` / `admin_reject`, `SpeakerSubmissionView` flags, and controller routes.**
- [ ] **Step 3: Run `cargo test speaker_revocation_and_revision`, `cargo test speaker_submissions`, and `cargo test speaker_fallback`** and verify 100% green (including `owner_speaker_submission_view_exposes_participation_id_and_exact_keys`).

### Task 5: Frontend CSV download, Admin speaker controls & Speaker resubmit UI

**Files:**
- Create: `frontend/src/components/__tests__/AdminEventRosterCsv.test.tsx`, `frontend/src/components/__tests__/SpeakerRevocationAndRevision.test.tsx`
- Modify: `frontend/src/types/api.ts`, `frontend/src/lib/api.ts`, `frontend/src/lib/format.ts`, `frontend/src/lib/errors.ts`, `frontend/src/pages/admin/AdminEventDetailPage.tsx`, `frontend/src/pages/admin/AdminSubmissionDetailPage.tsx`, `frontend/src/pages/admin/AdminReviewQueuePage.tsx`, `frontend/src/pages/me/MySubmissionDetailPage.tsx`, `frontend/src/pages/me/MyParticipationsPage.tsx`

- [ ] **Step 1: Consult `modern-web-guidance` (during implementation) for modal/form/download accessibility patterns, then write failing Vitest tests:**
  - `AdminEventRosterCsv.test.tsx`: clicking `"Xuất CSV khách mời"` calls `/api/v1/admin/events/<id>/roster.csv?include=confirmed` (and `include=all` when switched) with `Authorization: Bearer <token>`, creates/revokes a `Blob` object URL with the `Content-Disposition` filename, and renders a friendly `Alert` on `403`/`503` errors.
  - `SpeakerRevocationAndRevision.test.tsx`:
    - `AdminSubmissionDetailPage`: submits `"Yêu cầu chỉnh sửa"` (`API-94`) on `pending` proposals; opens `"Thu hồi bài trình bày"` modal and submits `API-93` on future `approved` proposals; hides/disables review & revoke buttons on self-submissions (`user.id === applicant.id`).
    - `MySubmissionDetailPage`: renders warning banner + `"Chỉnh sửa đề xuất"` + `"Gửi duyệt lại"` (`API-95`) when `status === 'revision_requested'` (`can_edit === true`), and destructive banner + `"Xem vé"` link when `status === 'revoked'`.
- [ ] **Step 2: Implement `downloadApiFile`, status formatters/error mappings, and UI updates across the Admin and Author pages.**
- [ ] **Step 3: Run full verification gates:**
  - `cargo fmt --all -- --check`
  - `cargo clippy --all-targets -- -D warnings`
  - `cargo test`
  - `npm.cmd --prefix frontend run lint`
  - `npm.cmd --prefix frontend test`
  - `npm.cmd --prefix frontend run build`

---

## 7. Completion criteria & review questions for user

### Completion checklist (for future implementation)
- [ ] `API-92` (`GET /api/v1/admin/events/{event_id}/roster.csv`) streams UTF-8 BOM (`\u{FEFF}`) RFC 4180 CSV with OWASP formula-injection defense (`'` prefix on `=`, `+`, `-`, `@`, `\t`, `\r` raw or whitespace/control-prefixed cells + CR/LF normalization), `Cache-Control: no-store`, `X-Content-Type-Options: nosniff`, optional `ticket_code` / `checked_in_at` columns, and Bearer `Blob` download in `AdminEventDetailPage.tsx`.
- [ ] `API-93` (`POST /api/v1/admin/speaker-submissions/{id}/revoke`, `Q42`) atomically transitions `approved → revoked` before `event.starts_at`, decrements `events.approved_speaker_count - 1` with zero drift, enforces `policies::can_review_submission` (`403 cannot_review_own_submission`), invalidates live QR ticket eligibility without deleting rows, frees `uq_event_participations_active`, and emits `speaker_submission.revoked`.
- [ ] `API-94` (`request-changes`), `API-24` (`PATCH`), and `API-95` (`resubmit`) support multi-round `pending ↔ revision_requested` cycles up to `event.starts_at` (even past `speaker_application_closes_at`), keep `revision_requested` inside `uq_event_participations_active`, preserve `requested` `speaker_submission_fallbacks`, and honor `v1.6` `require_email_ownership_for_event_emails`.

### Design choices to confirm during your review
1. **Roster CSV columns & default filter (`API-92`):** Defaulting `include=confirmed` (`attendee/registered` + `speaker/approved`) with columns `name,email,participation_type,status,effective_status,topic_title,ticket_code,checked_in_at,registered_at` gives venue security desks a clean, ready-to-print guest list while `?include=all` covers full organizer exports. Confirm this column set?
2. **Dedicated `revoked` status vs. reusing `withdrawn` (`API-93`, `Q42`):** Using a dedicated terminal `revoked` status (`Đã thu hồi`) keeps Admin emergency revocations auditable and distinct from speaker-initiated withdrawals (`withdrawn`) and pre-approval rejections (`rejected`), while freeing `uq_event_participations_active` and allowing revocation of suspended accounts. Confirm `revoked`?
3. **Stalled `revision_requested` submissions:** Allowing Admins to directly `reject` (`API-41`, triggering any `requested` attendee fallback) or `approve` (`API-40`) a `revision_requested` proposal if the speaker does not click `"Gửi duyệt lại"` before lineup lock avoids stranding applicants. Confirm?
