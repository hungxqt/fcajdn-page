# Co-Speakers, Panel Discussions & Multi-Speaker Sessions Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.
>
> **Execution boundary:** This document is a plan only. Do not implement code, run migrations, install dependencies, commit, or deploy until the user reviews this plan and explicitly authorizes execution. Resolve available equivalents of the template's skill names (and execute `modern-web-guidance` first before writing frontend HTML/CSS/TSX) when implementation is requested. Do not modify `docs/SYSTEM_DESIGN.md`, `docs/superpowers/2026-11-17-feature-recommendations.md`, `install.ps1`, or any other plan during planning.

## Goal

Enable multi-speaker sessions, pair-programming workshops, and 3–4 person panel discussions by adding two-party consent co-speaker invitations (`speaker_submission_co_speakers`, up to 3 co-speakers per submission) and a zero-counter-drift `co_speaker` participation type (`API-131..134` + additive `co_speakers` on `API-16`, `API-22..23`, `API-38..39`, and `API-105`), granting accepted co-speakers of approved sessions full QR ticket admission, online URL & shared slide access, speaker portfolio attribution, and self-review/self-rating conflict-of-interest guards without distorting `events.approved_speaker_count` or `events.registered_count`.

## Architecture & Design Rationale

1. **Zero-Drift `co_speaker` Participation Type (`ops_report` & `v1.10` Capacity Safe):**
   - `events.approved_speaker_count` remains strictly session/lead-speaker-scoped (`COUNT(p.id) FILTER (WHERE p.participation_type = 'speaker' AND p.status = 'approved')` in [ops.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/ops.rs#L251-L257) and [events.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/models/events.rs#L444-L458)), and `events.max_speakers` ([speaker_submissions.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/speaker_submissions.rs#L1005-L1013)) continues to cap the number of approved speaker *sessions* on an event.
   - Co-speakers materialize an `event_participations` row with `participation_type = 'co_speaker'`, `status IN ('approved', 'withdrawn', 'revoked')`, and `capacity_source = NULL`, preserving 100% zero drift on `approved_speaker_count_drift`, `registration_counter_drift`, and `v110_capacity_invariant_drift` ([events.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/models/events.rs#L646-L690)) while leveraging `uq_event_participations_active` ([m20261701_000001_waitlist_and_speaker_fallback.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/migration/src/m20261701_000001_waitlist_and_speaker_fallback.rs#L31-L35)) to enforce single-active-role-per-user-per-event invariants.
2. **Two-Party Consent & Materialization Lifecycle (`speaker_submission_co_speakers`):**
   - Lead speakers invite up to **3** co-speakers (`display_order BETWEEN 1 AND 3`) on their own `pending` or `approved` submission while `event.status == 'published'` (`API-131`), enqueuing a transactional `co_speaker.invited` (`co_speaker_invited`) email notification.
   - An `event_participations` (`co_speaker/approved`) row and its `event_tickets` QR admission ticket ([event_tickets.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/models/event_tickets.rs#L194-L202)) are materialized **only when BOTH conditions hold**:
     1. The invited user (`BL-06` owner-only via `API-134`) accepts (`status = 'accepted'`), **and**
     2. The parent `speaker_submissions` row is `approved` (`API-40`).
   - If the invitee already holds an `attendee` (`pending`/`waitlisted`/`registered`) participation on the same event when `co_speaker/approved` materializes, the transaction atomically transitions the `attendee` row to `status = 'cancelled'`, `cancelled_at = now()`, `cancellation_note = 'Chuyển sang vai trò đồng diễn giả (co-speaker)'`, decrements `general_registered_count` / `extra_registered_count` + `registered_count` (and releases any `event_extra_slot_allocations` row), and inserts the new `co_speaker/approved` participation + `event_tickets` row under the canonical lock order.
   - If the lead speaker removes a co-speaker (`API-132`) or revokes/withdraws the session (`API-24`, Wave 2 `API-93`), any linked `co_speaker/approved` participation transitions in place to `status = 'revoked'`, `cancelled_at = now()`. If the co-speaker withdraws after accepting (`API-134`), the linked participation transitions in place to `status = 'withdrawn'`, `cancelled_at = now()`.
3. **End-to-End Privilege & Conflict-of-Interest Parity:**
   - Materialized `co_speaker/approved` participants automatically receive `events.online_url` ([policies.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/authz/policies.rs#L60-L68)), unlocked shared program slides ([policies.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/authz/policies.rs#L312-L338)), QR/manual door check-in ([event_check_ins.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/models/event_check_ins.rs#L403-L415)), speaker portfolio attribution on `API-105` (`users.status = 'active'` per `Q45(b)`), and speaker certificates on Wave 4 `API-125`.
   - Every self-review, self-slide-approval, and self-session-rating conflict-of-interest check ([policies.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/authz/policies.rs#L103-L105), [policies.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/authz/policies.rs#L278-L282), [policies.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/authz/policies.rs#L367-L389)) blocks both `speaker_user_id` **and** any `invited`/`accepted` co-speaker (`!co_speaker_user_ids.contains(&actor.id)`).

## Tech Stack & Dependencies

- **Backend:** Existing Rust 1.95.0, Loco 1.3.1, Axum 0.8, SeaORM 2.0, PostgreSQL 17.
- **Frontend:** Existing React 19, TypeScript, Vite, Vitest, Testing Library, Lucide React icons, and CSS classes in [global.css](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/styles/global.css).
- **Dependencies added:** Zero new Rust crates, zero new npm packages, zero new background queues/workers (reuses existing outbox/mailer pipeline).

## Specification

Assigned contiguous API IDs: **`API-131..134`**, plus additive `co_speakers` arrays on **`API-16`**, **`API-22..23`**, **`API-38..39`**, and **`API-105`**.

| API ID | Method & Path | Auth | Success HTTP Code | Summary |
|---|---|---|---|---|
| `API-131` | `POST /api/v1/me/speaker-submissions/{id}/co-speakers` | `CurrentUser` (lead speaker owner) | `201 Created` | Invite an active verified user as co-speaker (`display_order` `1..=3`) |
| `API-132` | `POST /api/v1/me/speaker-submissions/{id}/co-speakers/{co_speaker_id}/remove` | `CurrentUser` (lead speaker owner) | `200 OK` | Remove an `invited` or `accepted` co-speaker (revoking linked `co_speaker` participation if materialized) |
| `API-133` | `GET /api/v1/me/co-speaker-invites` | `CurrentUser` | `200 OK` | List the caller's own co-speaker invitations across events (`BL-06` owner-only) |
| `API-134` | `POST /api/v1/me/co-speaker-invites/{invite_id}/respond` | `CurrentUser` (invitee owner) | `200 OK` | Respond to a co-speaker invitation (`accept`, `decline`, or `withdraw`) |
| `API-16` *(ext)* | `GET /api/v1/events/{event_id}/program` | `OptionalUser` | `200 OK` | Adds `co_speakers: Vec<PublicProgramSpeakerView>` (`accepted` + `users.status = 'active'`) to `PublicProgramItemView` |
| `API-22..23` *(ext)* | `GET /api/v1/me/speaker-submissions[/{id}]` | `CurrentUser` | `200 OK` | Adds `co_speakers: Vec<MySubmissionCoSpeakerView>` to lead speaker's submission views |
| `API-38..39` *(ext)* | `GET /api/v1/admin/speaker-submissions[/{id}]` | `RequireAdmin` / `StaffOrAdmin` | `200 OK` | Adds `co_speakers: Vec<AdminSubmissionCoSpeakerView>` to Admin review views |
| `API-105` *(ext)* | `GET /api/v1/speakers/{speaker_id}` | Public | `200 OK` | Includes approved sessions where the speaker is an `accepted` co-speaker (`role: "lead" \| "co_speaker"`) |

## Global Constraints

- Follow [AGENTS.md](file:///C:/cmd-folder/fcaj-sharing/web-source/AGENTS.md), [.claude/skills/loco/SKILL.md](file:///C:/cmd-folder/fcaj-sharing/web-source/.claude/skills/loco/SKILL.md), and [.claude/skills/loco/doctrine.md](file:///C:/cmd-folder/fcaj-sharing/web-source/.claude/skills/loco/doctrine.md).
- **“Generate, then edit.”** Generate scaffolding via `cargo loco generate migration add_speaker_submission_co_speakers`, register in `migration/src/lib.rs`, run `cargo loco db migrate` and `cargo loco db entities`, and wire routes in [src/app.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/app.rs). Never hand-edit `src/models/_entities/` or already-applied migrations.
- **PostgreSQL 17 `app_owner NOSUPERUSER` & Lock Safety:** Every migration starts with `SET LOCAL lock_timeout = '5s';` (no manual `BEGIN`/`COMMIT`), and every `ALTER TABLE ... ADD CONSTRAINT ... CHECK` on existing tables (`event_participations`, `outbox_events`, `email_notifications`) uses `NOT VALID` followed immediately by `VALIDATE CONSTRAINT`.
- **Append-Only / Soft-Retired `REVOKE DELETE` Hardening:** Add `REVOKE DELETE ON speaker_submission_co_speakers FROM app_runtime;` to [deploy/postgres/harden.sql](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/postgres/harden.sql) and `GRANT SELECT, INSERT, UPDATE ON speaker_submission_co_speakers TO app_runtime;` + sequence grants. Co-speaker rows transition status in place (`invited`, `accepted`, `declined`, `removed`, `withdrawn`) and are never physically deleted at runtime.
- **Child-First `App::truncate` Order:** In [src/app.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/app.rs#L176-L198), call `truncate_table(&ctx.db, speaker_submission_co_speakers::Entity).await?;` **before** `speaker_submissions::Entity`, `event_participations::Entity`, and `users::Entity`.
- **Strict CSP Compliance (`style-src 'self'`):** Per [config/production.yaml](file:///C:/cmd-folder/fcaj-sharing/web-source/config/production.yaml#L53-L56), write **zero** inline `style={{ ... }}` attributes in any new or modified `.tsx` file; all styling uses CSS classes in [global.css](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/styles/global.css).
- **Nginx & HTTP Caching Headers:** All `/api/v1/me/*` and `/api/v1/admin/*` endpoints inherit `deploy/nginx/api-headers.conf` (`X-Content-Type-Options: nosniff`, `Frame-Options: DENY`) and emit `Cache-Control: no-store`.
- **Integration Test Execution:** Run backend integration tests via `cargo test --test mod requests::<module>` and migration/role tests via `cargo test --test mod migration::<module>` and `cargo test --test mod queue::db_roles`.

---

## 1. Verified baseline and scope

Inspected on 2026-11-18 against live repository files. Recheck before implementation.

| Existing file | Verified current behavior |
|---|---|
| [m20261301_000001_event_participations.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/migration/src/m20261301_000001_event_participations.rs#L49-L93) | Defines `ck_event_participations_type CHECK (participation_type IN ('attendee','speaker'))` (line 49), `ck_event_participations_status` (lines 50–52), `ck_event_participations_cancel CHECK ((status IN ('cancelled','withdrawn')) = (cancelled_at IS NOT NULL))` (lines 53–54), and `speaker_submissions` bound 1:1 to a single `participation_id` via `uq_speaker_submissions_participation UNIQUE (participation_id)` (line 89) and `fk_speaker_submissions_participation` (lines 91–93). |
| [m20261701_000001_waitlist_and_speaker_fallback.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/migration/src/m20261701_000001_waitlist_and_speaker_fallback.rs#L24-L35) | Widens `ck_event_participations_status` for `'waitlisted'` (lines 24–28) and defines `uq_event_participations_active ON event_participations (event_id, user_id) WHERE status IN ('registered','pending','waitlisted','approved')` (lines 31–35). |
| [m20261901_000001_unified_capacity_priority_and_extra_slots.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/migration/src/m20261901_000001_unified_capacity_priority_and_extra_slots.rs#L77-L88) | Defines `ck_event_participations_capacity_source` requiring `(participation_type = 'speaker' AND capacity_source IS NULL) OR (participation_type = 'attendee' AND ...)`. |
| [m20261902_000001_extra_slot_and_stalled_alert_notifications.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/migration/src/m20261902_000001_extra_slot_and_stalled_alert_notifications.rs#L21-L76) | Defines the 13 allowed values in `ck_outbox_events_type`, `ck_outbox_events_fanout_bound`, and `ck_email_notifications_type`. |
| [ops.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/ops.rs#L113-L115) & [ops.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/ops.rs#L251-L257) & [events.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/models/events.rs#L444-L458) | Computes `approved_speaker_count_drift` by comparing `e.approved_speaker_count` against `COUNT(r.id) FILTER (WHERE r.participation_type = 'speaker' AND r.status = 'approved')`. |
| [speaker_submissions.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/speaker_submissions.rs#L1005-L1013) | Enforces `if event.approved_speaker_count >= max { return Err(AppError::SpeakerQuotaExceeded); }` and increments `approved_speaker_count` on `API-40` submission approval. |
| [views/speaker_submissions.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/views/speaker_submissions.rs#L545-L575) & [services/events.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/events.rs#L1518-L1532) & [controllers/events.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/controllers/events.rs#L148-L173) | `PublicProgramItemView` (lines 563–575) exposes only a single `speaker: PublicProgramSpeakerView` without `co_speakers`. |
| [policies.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/authz/policies.rs#L60-L68), [policies.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/authz/policies.rs#L103-L105), [policies.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/authz/policies.rs#L202-L231), [policies.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/authz/policies.rs#L278-L282), [policies.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/authz/policies.rs#L312-L338), [policies.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/authz/policies.rs#L367-L389) | Checks only `("attendee", "registered") \| ("speaker", "approved")` for `can_view_online_url` and `can_download_shared_program_slide`, and checks only a single `speaker_user_id` for `can_review_submission`, `can_approve_slide_sharing`, and `can_submit_session_feedback`. |
| [event_tickets.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/models/event_tickets.rs#L194-L202) & [event_check_ins.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/models/event_check_ins.rs#L403-L415) | `is_admissible_participation` allows only `("attendee", "registered") \| ("speaker", "approved")`, and `admit_with_receipt_at` locks detail rows only for `"attendee"` and `"speaker"`. |
| [app.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/app.rs#L176-L198) & [harden.sql](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/postgres/harden.sql#L1-L51) | Defines child-first `App::truncate` order and `REVOKE DELETE` statements for `app_runtime`. |
| [config/production.yaml](file:///C:/cmd-folder/fcaj-sharing/web-source/config/production.yaml#L53-L56) & [ProgramTab.tsx](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/components/events/ProgramTab.tsx#L152-L168) | Enforces `style-src 'self'` CSP and renders only single `item.speaker.name` / `item.speaker.bio`. |

---

## 2. Database contract

### 2.1. Forward-only migration (`add_speaker_submission_co_speakers`)

Create `migration/src/m20261903_000001_add_speaker_submission_co_speakers.rs` (registered in `migration/src/lib.rs`):

```sql
SET LOCAL lock_timeout = '5s';

-- 1. Expand event_participations CHECK constraints to support zero-drift 'co_speaker'
ALTER TABLE event_participations DROP CONSTRAINT ck_event_participations_type;
ALTER TABLE event_participations
  ADD CONSTRAINT ck_event_participations_type CHECK (
    participation_type IN ('attendee', 'speaker', 'co_speaker')
  ) NOT VALID;
ALTER TABLE event_participations VALIDATE CONSTRAINT ck_event_participations_type;

ALTER TABLE event_participations DROP CONSTRAINT ck_event_participations_status;
ALTER TABLE event_participations
  ADD CONSTRAINT ck_event_participations_status CHECK (
    (participation_type = 'attendee' AND status IN ('pending', 'waitlisted', 'registered', 'rejected', 'cancelled'))
    OR (participation_type = 'speaker' AND status IN ('pending', 'approved', 'rejected', 'withdrawn'))
    OR (participation_type = 'co_speaker' AND status IN ('approved', 'withdrawn', 'revoked'))
  ) NOT VALID;
ALTER TABLE event_participations VALIDATE CONSTRAINT ck_event_participations_status;

ALTER TABLE event_participations DROP CONSTRAINT ck_event_participations_cancel;
ALTER TABLE event_participations
  ADD CONSTRAINT ck_event_participations_cancel CHECK (
    (status IN ('cancelled', 'withdrawn', 'revoked')) = (cancelled_at IS NOT NULL)
  ) NOT VALID;
ALTER TABLE event_participations VALIDATE CONSTRAINT ck_event_participations_cancel;

ALTER TABLE event_participations DROP CONSTRAINT ck_event_participations_capacity_source;
ALTER TABLE event_participations
  ADD CONSTRAINT ck_event_participations_capacity_source CHECK (
    (participation_type IN ('speaker', 'co_speaker') AND capacity_source IS NULL)
    OR (
      participation_type = 'attendee'
      AND (
        (status = 'registered' AND capacity_source IN ('general', 'targeted_extra'))
        OR (status = 'cancelled' AND (capacity_source IS NULL OR capacity_source IN ('general', 'targeted_extra')))
        OR (status IN ('waitlisted', 'pending', 'rejected') AND capacity_source IS NULL)
      )
    )
  ) NOT VALID;
ALTER TABLE event_participations VALIDATE CONSTRAINT ck_event_participations_capacity_source;

-- 2. Create speaker_submission_co_speakers table (two-party consent + materialization link)
CREATE TABLE speaker_submission_co_speakers (
  id                BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
  pid               UUID NOT NULL,
  submission_id     BIGINT NOT NULL REFERENCES speaker_submissions(id) ON DELETE RESTRICT,
  user_id           BIGINT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  invited_by        BIGINT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  speaker_bio       TEXT NULL,
  display_order     INTEGER NOT NULL,
  status            VARCHAR(16) NOT NULL DEFAULT 'invited',
  participation_id  BIGINT NULL,
  participation_type VARCHAR(16) NULL,
  responded_at      TIMESTAMPTZ NULL,
  closed_at         TIMESTAMPTZ NULL,
  created_at        TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_at        TIMESTAMPTZ NOT NULL DEFAULT now(),
  CONSTRAINT uq_speaker_submission_co_speakers_pid UNIQUE (pid),
  CONSTRAINT ck_speaker_submission_co_speakers_order CHECK (display_order BETWEEN 1 AND 3),
  CONSTRAINT ck_speaker_submission_co_speakers_status CHECK (
    status IN ('invited', 'accepted', 'declined', 'removed', 'withdrawn')
  ),
  CONSTRAINT ck_speaker_submission_co_speakers_bio_len CHECK (
    speaker_bio IS NULL OR char_length(speaker_bio) <= 2000
  ),
  CONSTRAINT ck_speaker_submission_co_speakers_self_invite CHECK (user_id <> invited_by),
  CONSTRAINT ck_speaker_submission_co_speakers_participation_type CHECK (
    (participation_id IS NULL AND participation_type IS NULL)
    OR (participation_id IS NOT NULL AND participation_type = 'co_speaker')
  ),
  CONSTRAINT ck_speaker_submission_co_speakers_timestamps CHECK (
    (status IN ('accepted', 'declined', 'withdrawn')) = (responded_at IS NOT NULL)
    AND (status IN ('declined', 'removed', 'withdrawn')) = (closed_at IS NOT NULL)
  ),
  CONSTRAINT fk_speaker_submission_co_speakers_participation
    FOREIGN KEY (participation_id, participation_type)
    REFERENCES event_participations (id, participation_type) ON DELETE RESTRICT
);

-- At most one active ('invited' or 'accepted') co-speaker row per (submission_id, user_id)
CREATE UNIQUE INDEX uq_co_speakers_submission_user_active
  ON speaker_submission_co_speakers (submission_id, user_id)
  WHERE status IN ('invited', 'accepted');

-- At most one active ('invited' or 'accepted') co-speaker per display_order slot (1..3) on a submission
CREATE UNIQUE INDEX uq_co_speakers_submission_order_active
  ON speaker_submission_co_speakers (submission_id, display_order)
  WHERE status IN ('invited', 'accepted');

-- At most one co-speaker row linked to a given event_participations row
CREATE UNIQUE INDEX uq_co_speakers_participation
  ON speaker_submission_co_speakers (participation_id)
  WHERE participation_id IS NOT NULL;

-- Fast lookup by submission (API-16, API-22..23, API-38..39)
CREATE INDEX ix_co_speakers_submission_order
  ON speaker_submission_co_speakers (submission_id, display_order ASC, id ASC);

-- Fast lookup for invitee inbox (API-133) and Speaker Portfolio (API-105)
CREATE INDEX ix_co_speakers_user_status
  ON speaker_submission_co_speakers (user_id, status, created_at DESC, id DESC);

-- FK B-tree index for invited_by ON DELETE RESTRICT checks
CREATE INDEX ix_co_speakers_invited_by
  ON speaker_submission_co_speakers (invited_by);

-- 3. Expand outbox_events and email_notifications CHECK constraints (14 types total)
ALTER TABLE outbox_events DROP CONSTRAINT ck_outbox_events_type;
ALTER TABLE outbox_events
  ADD CONSTRAINT ck_outbox_events_type CHECK (
    event_type IN (
      'event.published',
      'event.cancelled',
      'event.schedule_changed',
      'event.reminder_24h',
      'attendee_application.received',
      'attendee_application.reviewed',
      'waitlist.joined',
      'waitlist.promoted',
      'speaker_fallback.unavailable',
      'speaker_submission.received',
      'speaker_submission.reviewed',
      'extra_slot.allocated',
      'admin.stalled_pending_alert',
      'co_speaker.invited'
    )
  ) NOT VALID;
ALTER TABLE outbox_events VALIDATE CONSTRAINT ck_outbox_events_type;

ALTER TABLE email_notifications DROP CONSTRAINT ck_email_notifications_type;
ALTER TABLE email_notifications
  ADD CONSTRAINT ck_email_notifications_type CHECK (
    notification_type IN (
      'event_published',
      'event_cancelled',
      'event_schedule_changed',
      'event_reminder_24h',
      'attendee_application_received',
      'attendee_application_reviewed',
      'waitlist_joined',
      'waitlist_promoted',
      'speaker_fallback_unavailable',
      'speaker_submission_received',
      'speaker_submission_reviewed',
      'extra_slot_allocated',
      'admin_stalled_pending_alert',
      'co_speaker_invited'
    )
  ) NOT VALID;
ALTER TABLE email_notifications VALIDATE CONSTRAINT ck_email_notifications_type;
```

### 2.2. Companion database hardening, truncation & `ops_report` invariant

1. **[deploy/postgres/harden.sql](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/postgres/harden.sql):**
   ```sql
   -- Wave 5 (Finding 31): co-speaker invitations transition state in place and are never physically deleted.
   GRANT SELECT, INSERT, UPDATE ON speaker_submission_co_speakers TO app_runtime;
   REVOKE DELETE ON speaker_submission_co_speakers FROM app_runtime;
   GRANT USAGE, SELECT ON SEQUENCE speaker_submission_co_speakers_id_seq TO app_runtime;
   ```
2. **[src/app.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/app.rs#L176-L198) (`App::truncate`):**
   Truncate `speaker_submission_co_speakers::Entity` immediately **before** `speaker_submissions::Entity` (and before `event_participations::Entity` and `users::Entity`).
3. **[src/services/ops.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/ops.rs#L113-L115) (`co_speaker_invariant_drift`):**
   Add `co_speaker_invariant_drift: i64` (`"co_speaker_invariant_drift_gt_0"` in `threshold_breaches`) verifying:
   - Every `event_participations` row with `participation_type = 'co_speaker'` is referenced by a `speaker_submission_co_speakers` row on the same `event_id`.
   - Every `event_participations` row with `participation_type = 'co_speaker' AND status = 'approved'` links to an `accepted` co-speaker row whose parent `speaker_submissions` participation has `status = 'approved'`.

### 2.3. Canonical global lock order

```mermaid
flowchart LR
    E["1. events FOR UPDATE"] --> P["2. event_participations FOR UPDATE (id ASC)"]
    P --> S["3. speaker_submissions FOR UPDATE"]
    S --> C["4. speaker_submission_co_speakers FOR UPDATE (id ASC)"]
    C --> U["5. users FOR SHARE (id ASC, deduplicated)"]
    U --> L["6. Leaf writes (event_tickets / event_check_ins / outbox_events)"]
```

Every write path (`API-131` invite, `API-132` remove, `API-134` accept/decline/withdraw, `API-40` admin approve submission, `API-24` speaker withdraw, `API-71` door check-in) acquires locks strictly left-to-right along this DAG.

---

## 3. API contract

All `API-131..134` endpoints emit `Cache-Control: no-store`.

### 3.1. `API-131` — `POST /api/v1/me/speaker-submissions/{id}/co-speakers`

- **Auth:** `CurrentUser` (must be the active lead speaker owner of `speaker_submissions.pid == id`).
- **Preconditions:**
  - `event.status == 'published'` (`409 invalid_state_transition` otherwise).
  - Lead speaker's participation status is `'pending'` or `'approved'` (`409 invalid_state_transition` otherwise).
  - Active (`'invited'` or `'accepted'`) co-speaker count on this submission is `< 3` (`409 co_speaker_limit_reached` with `errors.limit = 3` otherwise).
  - Target user (looked up by case-insensitive `email`) exists (`404 user_not_found`), has `status == 'active'` and `email_verified_at IS NOT NULL` (`409 co_speaker_ineligible` with `errors.reason = "not_active" | "email_not_verified"`), is not the lead speaker (`409 cannot_invite_self_as_co_speaker`), does not already hold an active `speaker` or `co_speaker` participation on the same event (`409 co_speaker_already_participating_on_event`), and does not already have an active invite on this submission (`409 co_speaker_already_invited`).
- **Request JSON (`ValidJson<InviteCoSpeakerParams>`, `#[serde(deny_unknown_fields)]`):**
  ```json
  {
    "email": "cospeaker@dut.udn.vn",
    "speaker_bio": "Chuyên gia Kubernetes & Cloud Native tại Đà Nẵng.",
    "display_order": 1
  }
  ```
  *(If `display_order` is `null`/omitted, auto-assigns the lowest free slot in `1..=3`.)*
- **Response `201 Created` (`MySubmissionCoSpeakerView`):**
  ```json
  {
    "id": "018f0000-0000-7000-8000-000000000301",
    "submission_id": "018f0000-0000-7000-8000-000000000201",
    "user": {
      "id": "8a100000-0000-4000-8000-000000000045",
      "name": "Lê Hoàng Nam"
    },
    "speaker_bio": "Chuyên gia Kubernetes & Cloud Native tại Đà Nẵng.",
    "display_order": 1,
    "status": "invited",
    "participation_status": null,
    "responded_at": null,
    "created_at": "2026-11-18T03:00:00Z"
  }
  ```
  *(Privacy guard: `MySubmissionCoSpeakerView` never echoes the invitee's email address back to the lead speaker.)*

### 3.2. `API-132` — `POST /api/v1/me/speaker-submissions/{id}/co-speakers/{co_speaker_id}/remove`

- **Auth:** `CurrentUser` (lead speaker owner of `submission_id`).
- **Preconditions:** `event.status == 'published'` (`409 invalid_state_transition` on `completed`/`cancelled`).
- **Request JSON:** Empty / `{}`.
- **Behavior & Response `200 OK` (`MySubmissionCoSpeakerView`):**
  - If `status` is `'invited'` or `'accepted'`, transitions `speaker_submission_co_speakers.status = 'removed'`, `closed_at = now()`, `updated_at = now()`.
  - If `participation_id` is non-null and the linked `event_participations` row has `status = 'approved'`, transitions the `event_participations` row in place to `status = 'revoked'`, `cancelled_at = now()`, `updated_at = now()` (immediately invalidating the co-speaker's QR ticket on `API-70`/`API-71`).
  - Idempotent `200 OK` if already `'removed'`.

### 3.3. `API-133` — `GET /api/v1/me/co-speaker-invites`

- **Auth:** `CurrentUser` (`BL-06` owner-only: returns rows where `speaker_submission_co_speakers.user_id == actor.id` and `event.status <> 'draft'`).
- **Query (`ValidQuery<MyCoSpeakerInvitesQuery>`):** `status: Option<String>` (`all` default | `invited` | `accepted` | `declined` | `withdrawn` | `removed`), `page: PageParams`.
- **Response `200 OK` (`ListResponse<MyCoSpeakerInviteView>`):**
  ```json
  {
    "data": [
      {
        "id": "018f0000-0000-7000-8000-000000000301",
        "status": "invited",
        "display_order": 1,
        "speaker_bio": "Chuyên gia Kubernetes & Cloud Native tại Đà Nẵng.",
        "submission": {
          "id": "018f0000-0000-7000-8000-000000000201",
          "topic_title": "Xây dựng Multi-Cluster Service Mesh thực chiến",
          "topic_description": "Hands-on lab...",
          "tags": ["kubernetes", "cloud"],
          "estimated_duration_minutes": 60,
          "submission_status": "pending",
          "lead_speaker": {
            "id": "11111111-1111-4111-8111-111111111111",
            "name": "Nguyễn Văn An"
          }
        },
        "event": {
          "id": "3f2e0000-0000-4000-8000-000000000001",
          "title": "FCAJ Cloud Native Day 2026",
          "starts_at": "2026-12-15T01:30:00Z",
          "ends_at": "2026-12-15T09:00:00Z",
          "status": "published",
          "location_type": "in_person",
          "venue_name": "Hội trường F, ĐH Bách Khoa Đà Nẵng"
        },
        "participation_id": null,
        "participation_status": null,
        "responded_at": null,
        "created_at": "2026-11-18T03:00:00Z"
      }
    ],
    "meta": { "page": 1, "page_size": 20, "total_pages": 1, "total_items": 1 }
  }
  ```
  *(Security invariant: `event` summary in `API-133` never includes `online_url`; once materialized as `co_speaker/approved`, the user accesses `online_url` via `API-15` and their QR ticket via `API-19`/`API-70`.)*

### 3.4. `API-134` — `POST /api/v1/me/co-speaker-invites/{invite_id}/respond`

- **Auth:** `CurrentUser` (`BL-06` owner-only: `invite.user_id == actor.id`; returns `404 not_found` if not owned by caller).
- **Request JSON (`ValidJson<RespondCoSpeakerInviteParams>`, `#[serde(deny_unknown_fields)]`):**
  ```json
  {
    "action": "accept",
    "speaker_bio": "Cập nhật tiểu sử đồng diễn giả tại sự kiện."
  }
  ```
  *(`action` in `"accept" | "decline" | "withdraw"`, optional `speaker_bio` `<= 2000` chars updated on `"accept"`).*
- **State Machine & Materialization Rules:**
  - **`action == "accept"`** (valid when `invite.status == 'invited'`, `event.status == 'published'`, and lead submission is `'pending'` or `'approved'`):
    - Verify caller has no other active `speaker` or `co_speaker` participation on `event.id` (`409 co_speaker_already_participating_on_event`).
    - Update `invite.status = 'accepted'`, `responded_at = now()`, `speaker_bio = COALESCE(params.speaker_bio, invite.speaker_bio)`.
    - **If the parent `speaker_submissions` participation is already `'approved'`:** atomically materialize `co_speaker/approved` (cancelling any existing active `attendee` participation on `event.id` for `actor.id` with accurate counter/extra-slot release, inserting or reactivating the `event_participations` `(event_id, user_id, 'co_speaker', 'approved')` row, linking `invite.participation_id`, and issuing the `event_tickets` QR ticket).
  - **`action == "decline"`** (valid when `invite.status == 'invited'`):
    - Update `invite.status = 'declined'`, `responded_at = now()`, `closed_at = now()`.
  - **`action == "withdraw"`** (valid when `invite.status == 'accepted'` and `event.status == 'published'`):
    - Update `invite.status = 'withdrawn'`, `responded_at = COALESCE(responded_at, now())`, `closed_at = now()`.
    - If `invite.participation_id` is non-null, transition the linked `event_participations` row in place to `status = 'withdrawn'`, `cancelled_at = now()`.
- **Response:** `200 OK` (`MyCoSpeakerInviteView`).

### 3.5. Additive Extensions on `API-16`, `API-22..23`, `API-38..39`, `API-40`, `API-70..71`, and `API-105`

1. **`API-16` (`GET /api/v1/events/{event_id}/program`, [views/speaker_submissions.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/views/speaker_submissions.rs#L563-L575)):**
   - Add `pub co_speakers: Vec<PublicProgramSpeakerView>` to `PublicProgramItemView` (ordered by `display_order ASC, id ASC`, filtered to `co.status = 'accepted' AND u.status = 'active'`).
2. **`API-22..23` (`GET /api/v1/me/speaker-submissions[/{id}]`):**
   - Add `pub co_speakers: Vec<MySubmissionCoSpeakerView>` to `MySpeakerSubmissionView`.
3. **`API-38..39` (`GET /api/v1/admin/speaker-submissions[/{id}]`):**
   - Add `pub co_speakers: Vec<AdminSubmissionCoSpeakerView>` (includes `email` for Admin/Co-Organizer review visibility) to `AdminSpeakerSubmissionView`.
4. **`API-40` (`POST /api/v1/admin/speaker-submissions/{id}/approve`, [services/speaker_submissions.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/speaker_submissions.rs#L1005-L1013)):**
   - Enforce self-review guard against lead speaker **and** all `invited`/`accepted` co-speakers (`403 forbidden`).
   - Keep `events.max_speakers` and `events.approved_speaker_count += 1` strictly session-scoped (`1` per approved submission).
   - For every `speaker_submission_co_speakers` row on the submission with `status = 'accepted'` whose user is `active`, atomically materialize `co_speaker/approved` + `event_tickets` QR ticket inside the approval transaction.
5. **`API-70..71` (`event_tickets` & `event_check_ins`):**
   - Update `event_tickets::Model::is_admissible_participation` ([event_tickets.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/models/event_tickets.rs#L194-L202)) to match `("attendee", "registered") | ("speaker", "approved") | ("co_speaker", "approved")`.
   - Update `event_check_ins::Model::admit_with_receipt_at` ([event_check_ins.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/models/event_check_ins.rs#L403-L415)) to lock `speaker_submission_co_speakers` (`FOR UPDATE`) when `part.participation_type == "co_speaker"`.
6. **`API-105` (`GET /api/v1/speakers/{speaker_id}`, Wave 3 Speaker Portfolio):**
   - Include approved sessions on `published`/`completed` events where the speaker is either the lead speaker (`role: "lead"`) or an `accepted` co-speaker with `co_speaker/approved` participation (`role: "co_speaker"`), enforcing `users.status = 'active'` (`Q45(b)`).

---

## 4. UI contract

1. **Public Program Tab ([frontend/src/components/events/ProgramTab.tsx](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/components/events/ProgramTab.tsx#L152-L168)):**
   - Render lead speaker chip alongside any `item.co_speakers` chips (`Đồng diễn giả` badge) in `.program-speakers-row`, plus expandable or stacked bios in `.program-speaker-bio` when `co_speaker.bio` is present. Zero inline `style={{}}`.
2. **Lead Speaker Co-Speaker Manager (`frontend/src/components/speakers/CoSpeakerManager.tsx`, mounted in `MySpeakerSubmissionsPage.tsx` / `ApplyToSpeakPage.tsx`):**
   - Displays current co-speakers (`1..3` slots) with status badges (`Đang chờ phản hồi`, `Đã chấp nhận`, `Đã từ chối`, `Đã rút lui`, `Đã gỡ`).
   - Form to invite a co-speaker by email + optional speaker bio (`API-131`) and confirmation modal to remove an `invited`/`accepted` co-speaker (`API-132`).
3. **Co-Speaker Invitations Inbox (`frontend/src/components/speakers/MyCoSpeakerInvitesSection.tsx`, mounted in `MyParticipationsPage.tsx`):**
   - Loads `GET /api/v1/me/co-speaker-invites` (`API-133`).
   - For `'invited'` rows: editable `speaker_bio` textarea + **`"Chấp nhận đồng diễn giả"`** (`action: "accept"`) and **`"Từ chối"`** (`action: "decline"`) buttons (`API-134`), with a clear note if accepting will replace an existing attendee registration on the same event.
   - For `'accepted'` rows: shows materialization status (`Chờ duyệt phiên trình bày` vs `Đã cấp vé diễn giả` with direct link to QR ticket modal) and **`"Rút khỏi phiên trình bày"`** (`action: "withdraw"`).
4. **Admin Submission Review Drawer (`AdminSubmissionDetailPage.tsx` / `AdminReviewQueuePage.tsx`):**
   - Displays the `co_speakers` roster (`name`, `email`, `status`, `display_order`, `speaker_bio`) so Admins and Co-Organizers review the full panel/workshop team before approving (`API-40`).

---

## 5. File and interface map

| File | Planned change |
|---|---|
| `migration/src/m20261903_000001_add_speaker_submission_co_speakers.rs` & [migration/src/lib.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/migration/src/lib.rs) | Expand `event_participations` `CHECK`s (`co_speaker`), create `speaker_submission_co_speakers`, and expand `outbox_events` / `email_notifications` `CHECK`s (`co_speaker.invited` / `co_speaker_invited`). |
| [deploy/postgres/harden.sql](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/postgres/harden.sql) & `tests/queue/db_roles.rs` | Add `REVOKE DELETE ON speaker_submission_co_speakers FROM app_runtime;` + `GRANT SELECT, INSERT, UPDATE` and verify in `db_roles.rs`. |
| `src/models/_entities/*` & [src/app.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/app.rs#L176-L198) | Regenerate SeaORM entities; truncate `speaker_submission_co_speakers::Entity` before `speaker_submissions::Entity` in `App::truncate`; wire `API-131..134` routes. |
| `src/models/speaker_submission_co_speakers.rs` (new) & `src/models/mod.rs` | Implement `CoSpeakerStatus`, `Validatable`, active/ordered finders, `FOR UPDATE` locks, and materialization helpers. |
| [src/models/event_tickets.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/models/event_tickets.rs#L194-L202) & [src/models/event_check_ins.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/models/event_check_ins.rs#L403-L415) | Admit `("co_speaker", "approved")` in `is_admissible_participation` and lock `speaker_submission_co_speakers FOR UPDATE` on check-in. |
| [src/authz/policies.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/authz/policies.rs#L60-L389) | Grant `("co_speaker", "approved")` access in `can_view_online_url` and `can_download_shared_program_slide`; enforce co-speaker conflict-of-interest guards in `can_review_submission`, `can_approve_slide_sharing`, and `can_submit_session_feedback`. |
| [src/services/speaker_submissions.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/speaker_submissions.rs), [src/services/events.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/events.rs#L1518-L1676), [src/services/outbox.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/outbox.rs), & [src/services/email_notifications.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/email_notifications.rs) | Implement `invite_co_speaker` (`API-131`), `remove_co_speaker` (`API-132`), `list_my_co_speaker_invites` (`API-133`), `respond_co_speaker_invite` (`API-134`), two-party materialization on `API-40`/`API-134`, cascade revocation on `API-24`, batch-loading `co_speakers` for `API-16`/`API-22..23`/`API-38..39`, and `co_speaker_invited` email rendering. |
| [src/services/ops.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/ops.rs#L113-L257) | Add `co_speaker_invariant_drift` while keeping `approved_speaker_count_drift` strictly lead-speaker-scoped (`0` drift). |
| [src/views/speaker_submissions.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/views/speaker_submissions.rs#L545-L575) & [src/controllers/me_speaker_submissions.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/controllers/me_speaker_submissions.rs) & [src/controllers/events.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/controllers/events.rs#L148-L173) | Add `MySubmissionCoSpeakerView`, `AdminSubmissionCoSpeakerView`, `MyCoSpeakerInviteView`, `co_speakers` on `PublicProgramItemView`, and controller handlers for `API-131..134`. |
| `tests/migration/tc_mig_co_speakers.rs` & `tests/requests/co_speakers.rs` | Migration `CHECK`/unique index tests, two-party consent & attendee-to-co-speaker upgrade tests, QR check-in tests, conflict-of-interest `403` tests, and `ops_report` zero-drift tests. |
| `frontend/src/types/api.ts`, `frontend/src/lib/errors.ts`, [frontend/src/components/events/ProgramTab.tsx](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/components/events/ProgramTab.tsx), `frontend/src/components/speakers/{CoSpeakerManager,MyCoSpeakerInvitesSection}.tsx`, `frontend/src/pages/me/{MySpeakerSubmissionsPage,MyParticipationsPage}.tsx`, `frontend/src/pages/admin/AdminSubmissionDetailPage.tsx`, & [frontend/src/styles/global.css](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/styles/global.css) | Render multi-speaker program cards, lead-speaker co-speaker manager, invitee response inbox, and Admin review roster with Vitest coverage and zero inline styles. |

---

## 6. Implementation tasks

### Task 1: Schema Migration, `harden.sql`, `App::truncate`, `ops_report` Invariant, and Policy Helpers

**Files:**
- Create: `migration/src/m20261903_000001_add_speaker_submission_co_speakers.rs`, `src/models/speaker_submission_co_speakers.rs`, `tests/migration/tc_mig_co_speakers.rs`
- Modify: [migration/src/lib.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/migration/src/lib.rs), [deploy/postgres/harden.sql](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/postgres/harden.sql), `tests/queue/db_roles.rs`, `tests/migration/mod.rs`, `src/models/_entities/*`, `src/models/mod.rs`, [src/app.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/app.rs), [src/authz/policies.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/authz/policies.rs), [src/models/event_tickets.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/models/event_tickets.rs), [src/services/ops.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/ops.rs), `src/errors.rs`

- [ ] **Step 1: Write failing unit, migration, and DB-role tests** covering:
  - `tc_mig_co_speakers`: verifies `ck_event_participations_type` (`'co_speaker'`), `ck_event_participations_status` (`'approved' | 'withdrawn' | 'revoked'`), `ck_event_participations_cancel` requiring `cancelled_at IS NOT NULL` when `status = 'revoked'`, `ck_event_participations_capacity_source` requiring `capacity_source IS NULL` for `'co_speaker'`, `uq_co_speakers_submission_order_active` (`1..=3`), `uq_co_speakers_submission_user_active`, and `ck_outbox_events_type` / `ck_email_notifications_type` accepting `'co_speaker.invited'` / `'co_speaker_invited'`.
  - `db_roles`: verifies `app_runtime` is denied `DELETE FROM public.speaker_submission_co_speakers` while allowed `SELECT`, `INSERT`, and `UPDATE`.
  - `authz::policies` unit tests: verifies `("co_speaker", "approved")` grants `can_view_online_url` and `can_download_shared_program_slide`, while blocking self-review (`can_review_submission`), self-slide-approval (`can_approve_slide_sharing`), and self-session-rating (`can_submit_session_feedback`) when `actor.id` is a co-speaker.
- [ ] **Step 2: Generate migration & entities, update `harden.sql`, `App::truncate`, `event_tickets::Model::is_admissible_participation`, `ops::collect_snapshot`, and `policies.rs`.**
- [ ] **Step 3: Run `cargo test --lib authz`, `cargo test --test mod migration::tc_mig_co_speakers`, and `cargo test --test mod queue::db_roles`** and verify green.

### Task 2: Co-Speaker Invitation & Two-Party Consent Endpoints (`API-131..134`) + Materialization & Check-In (`API-40`, `API-70..71`)

**Files:**
- Create: `tests/requests/co_speakers.rs`
- Modify: [src/services/speaker_submissions.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/speaker_submissions.rs), [src/services/outbox.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/outbox.rs), [src/services/email_notifications.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/email_notifications.rs), [src/models/event_check_ins.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/models/event_check_ins.rs), [src/views/speaker_submissions.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/views/speaker_submissions.rs), [src/controllers/me_speaker_submissions.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/controllers/me_speaker_submissions.rs), [src/app.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/app.rs), `tests/requests/mod.rs`

- [ ] **Step 1: Write failing request integration tests (`tests/requests/co_speakers.rs`)** verifying:
  - `API-131` invites up to 3 active email-verified users (`201`), rejects 4th active co-speaker (`409 co_speaker_limit_reached`), rejects self-invite (`409`), rejects unverified/suspended users (`409 co_speaker_ineligible`), rejects non-owner callers (`404`), and enqueues `co_speaker.invited` outbox notification.
  - Two-party consent materialization order A (`accept` on `API-134` while submission is `pending` -> no `event_participations` row yet -> Admin approves on `API-40` -> materializes `co_speaker/approved` + `event_tickets` QR ticket while bumping `approved_speaker_count` by only `1`).
  - Two-party consent materialization order B (Admin approves on `API-40` first -> invitee calls `API-134` `accept` -> immediately materializes `co_speaker/approved` + `event_tickets` QR ticket).
  - Attendee-to-co-speaker atomic transition: when an invitee who holds `attendee/registered` (general or `targeted_extra`) on the same event materializes `co_speaker/approved`, their `attendee` participation is cancelled, `registered_count` / `general_registered_count` / `extra_registered_count` decrement with `0` drift in `ops::collect_snapshot` and `v110_capacity_reconciliation`, and their new `co_speaker/approved` ticket checks in cleanly at `API-71`.
  - Revocation & withdrawal: `API-132` (`remove`), `API-134` (`withdraw`), and `API-24` (lead speaker withdrawal) transition any materialized `co_speaker` participation to `'revoked'` / `'withdrawn'` with `cancelled_at IS NOT NULL`, blocking `API-70`/`API-71` and revoking `online_url` access.
  - Conflict-of-interest guards: an Admin who is an `invited` or `accepted` co-speaker on a submission receives `403 forbidden` when calling `API-40` (approve), `API-41` (reject), or `API-73` (approve slide sharing), and an accepted co-speaker cannot rate their own session on `API-80` (`403`).
- [ ] **Step 2: Implement `API-131..134`, two-party materialization, outbox/email rendering, and check-in locking.**
- [ ] **Step 3: Run `cargo test --test mod requests::co_speakers`, `cargo test --test mod requests::speaker_submissions`, `cargo test --test mod requests::admin_check_ins`, and `cargo test --test mod requests::feedback`** and verify green.

### Task 3: Additive `co_speakers` Views on `API-16`, `API-22..23`, `API-38..39`, and `API-105`

**Files:**
- Modify: [src/services/events.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/events.rs#L1518-L1676), [src/controllers/events.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/controllers/events.rs#L148-L173), [src/views/speaker_submissions.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/views/speaker_submissions.rs#L545-L575), [src/services/speaker_submissions.rs](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/speaker_submissions.rs), `tests/requests/co_speakers.rs`, `tests/requests/program_agenda_and_slides.rs`

- [ ] **Step 1: Write failing integration tests** verifying:
  - `API-16` (`GET /api/v1/events/{event_id}/program`) includes `co_speakers` ordered by `display_order ASC` containing only `accepted` co-speakers whose user account has `users.status = 'active'` (hiding `invited`, `declined`, `removed`, `withdrawn`, and suspended users, and never exposing emails).
  - `API-22..23` returns `co_speakers` without email addresses to the lead speaker; `API-38..39` returns `co_speakers` with email addresses and statuses to Admins.
- [ ] **Step 2: Implement batch co-speaker loading and DTO serialization on `API-16`, `API-22..23`, `API-38..39` (and `API-105` hook if present).**
- [ ] **Step 3: Run `cargo test --test mod requests::co_speakers` and `cargo test --test mod requests::program_agenda_and_slides`** and verify green.

### Task 4: Frontend Co-Speaker Management, Invitee Inbox, & Multi-Speaker Program Cards

**Files:**
- Create: `frontend/src/components/speakers/CoSpeakerManager.tsx`, `frontend/src/components/speakers/MyCoSpeakerInvitesSection.tsx`, `frontend/src/components/speakers/CoSpeakerManager.test.tsx`
- Modify: `frontend/src/types/api.ts`, `frontend/src/lib/errors.ts`, [frontend/src/components/events/ProgramTab.tsx](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/components/events/ProgramTab.tsx), `frontend/src/pages/me/{MySpeakerSubmissionsPage,MyParticipationsPage}.tsx`, `frontend/src/pages/admin/AdminSubmissionDetailPage.tsx`, [frontend/src/styles/global.css](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/styles/global.css)

- [ ] **Step 1: Consult `modern-web-guidance` skill first, then write failing Vitest tests** covering:
  - `ProgramTab`: renders lead speaker + `co_speakers` chips and bios with zero inline `style={{}}`.
  - `CoSpeakerManager`: invites co-speakers (`API-131`), enforces max-3 UI state, and removes co-speakers (`API-132`).
  - `MyCoSpeakerInvitesSection`: lists invites (`API-133`) and submits `accept` / `decline` / `withdraw` (`API-134`).
- [ ] **Step 2: Implement frontend components, error mappings, and CSS classes in `global.css`.**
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

1. **Up to 3 co-speakers per session (`display_order` `1..=3`, up to 4 speakers total including lead speaker):** Covers pair-programming workshops and 4-person panels while keeping `events.approved_speaker_count` and `events.max_speakers` strictly session-scoped (`0` counter drift).
2. **Two-party consent before ticket materialization:** Co-speakers receive an `event_participations` (`co_speaker/approved`) row and QR ticket only after **both** the invitee accepts (`API-134`) and an Admin approves the session (`API-40`), automatically releasing any prior `attendee` registration on the same event. Confirm?
3. **Lead-speaker ownership of slide files (`API-54..56`):** Slide uploads/deletions and speaker-side slide-sharing opt-in remain managed by the lead speaker (`owner_id`), while accepted co-speakers get automatic access to `events.online_url`, unlocked shared slides, door check-in, speaker portfolio attribution (`API-105`), and speaker certificates (`API-125`). Keep slide file management lead-only, or allow accepted co-speakers to upload slide files too?
