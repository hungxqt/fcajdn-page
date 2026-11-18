# In-App Live Event & Session Audience Q&A with Upvoting & Moderation Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.
>
> **Execution boundary:** This document is a plan only. Do not implement code, run migrations, install dependencies, commit, or deploy until the user reviews this plan and explicitly authorizes execution. Resolve available equivalents of the template's skill names (and execute `modern-web-guidance` first before writing frontend HTML/CSS/TSX) when implementation is requested. Do not modify `docs/SYSTEM_DESIGN.md`, `docs/superpowers/2026-11-17-feature-recommendations.md`, `install.ps1`, or any other plan during planning.

**Goal:** Let confirmed participants (attendees and speakers) submit, upvote, and browse audience questions during live events and individual sessions, while giving session speakers pin/answered controls and event Admins/Co-Organizers full moderation (hide/unhide), eliminating the need for third-party Q&A tools that break identity gating and CSP, and providing a static archive of questions on completed events.

**Architecture:**
1. **Zero-Redis, zero-WebSocket, `ADR-009`-compliant Q&A:** Add `qa_enabled BOOLEAN NOT NULL DEFAULT true` and `qa_require_check_in BOOLEAN NOT NULL DEFAULT false` on `events` (cloned by `API-91`), plus two new tables—`event_questions` (the questions themselves) and `event_question_upvotes` (one toggle per user per question)—both under `ON DELETE RESTRICT`, `REVOKE DELETE` in [`deploy/postgres/harden.sql`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/postgres/harden.sql), child-first `App::truncate`, and `question_upvote_counter_drift` in `ops::collect_snapshot`.
2. **Confirmed-participant gating with accountable anonymity:** Asking and upvoting require an `active` user holding `attendee/registered` or `speaker/approved` (or Wave 5 `co_speaker/approved`) participation on the event, plus a verified `event_check_ins` row when `qa_require_check_in = true` ([`src/models/event_check_ins.rs:403-415`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/models/event_check_ins.rs#L403-L415)). Public/participant DTOs omit `author_name` when `is_anonymous = true`, while event Admins/Wave 4 `co_organizer`s see the display name in moderation view (never `email`, never exposed to speakers). Wave 4 `http_rate_limits` throttle question creation.
3. **Session-speaker controls & Admin/Co-Organizer moderation:** Session speakers can `pin`/`unpin` (≤ 3 pinned per event) and mark `answered` on questions targeting their own `submission_id`. Admins and Wave 4 `co_organizer`s can moderate any question (`status = 'hidden'`), pin/unpin, and mark answered. Authors can withdraw their own questions.
4. **CSP-clean live tab with foreground polling:** Surfaces a `"Hỏi & Đáp (Q&A)"` tab on `EventDetailPage.tsx` with visibility-gated 15s foreground polling (`document.visibilityState === 'visible'`) during the live window `[starts_at − 2h, ends_at)` (matching [`CHECK_IN_EARLY_HOURS = 2`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/models/event_tickets.rs#L29)) and static archive view on `completed` events. Zero inline `style={{}}` attributes per `config/production.yaml:53-56` CSP `style-src 'self'`.
5. **`API-33` draft-delete safety:** Because question posting opens only on `published` events during the live window, `events::delete` ([`src/services/events.rs:827-836`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/events.rs#L827-L836)) is 100% unaffected: draft events can never accumulate questions. `ON DELETE RESTRICT` FKs serve as a safety net.

**Tech Stack:** Existing Rust 1.95.0, Loco 1.3.1, Axum 0.8, SeaORM 2.0, PostgreSQL 17, React 19, TypeScript, Vite, Vitest, and Testing Library. Zero new Rust crates, zero new npm packages, zero new background workers.

**Spec:** Wave 5 Finding 32 (board `#107` Rank #2, addressing dead interaction window on `EventDetailPage.tsx`, third-party Q&A CSP breakage, and confirmed-attendee identity gating) and sections 1–6 below. Assigned API IDs: **`API-135..139`**. Baseline references: [`src/authz/policies.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/authz/policies.rs) (lines [344-360](file:///C:/cmd-folder/fcaj-sharing/web-source/src/authz/policies.rs#L344-L360) for `can_submit_event_feedback`, lines [103-105](file:///C:/cmd-folder/fcaj-sharing/web-source/src/authz/policies.rs#L103-L105) for self-review guards), [`src/models/event_tickets.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/models/event_tickets.rs) (line [29](file:///C:/cmd-folder/fcaj-sharing/web-source/src/models/event_tickets.rs#L29) `CHECK_IN_EARLY_HOURS = 2`), [`src/models/event_check_ins.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/models/event_check_ins.rs) (lines [403-415](file:///C:/cmd-folder/fcaj-sharing/web-source/src/models/event_check_ins.rs#L403-L415)), [`src/services/events.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/events.rs) (lines [827-836](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/events.rs#L827-L836) `API-33` draft deletion), [`src/controllers/events.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/controllers/events.rs) (lines [148-173](file:///C:/cmd-folder/fcaj-sharing/web-source/src/controllers/events.rs#L148-L173) `public_program`), [`src/app.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/app.rs) (lines [165-198](file:///C:/cmd-folder/fcaj-sharing/web-source/src/app.rs#L165-L198) `App::truncate`), [`deploy/postgres/harden.sql`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/postgres/harden.sql), [`deploy/nginx/nginx.conf.template`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/nginx/nginx.conf.template), [`config/production.yaml`](file:///C:/cmd-folder/fcaj-sharing/web-source/config/production.yaml) (lines [53-56](file:///C:/cmd-folder/fcaj-sharing/web-source/config/production.yaml#L53-L56) CSP), [`migration/src/m20261220_000001_events.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/migration/src/m20261220_000001_events.rs) (lines [15-58](file:///C:/cmd-folder/fcaj-sharing/web-source/migration/src/m20261220_000001_events.rs#L15-L58) events schema), [`migration/src/m20261902_000001_extra_slot_and_stalled_alert_notifications.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/migration/src/m20261902_000001_extra_slot_and_stalled_alert_notifications.rs) (CHECK type patterns), `AGENTS.md`, and `.claude/skills/loco/{SKILL,doctrine}.md`. All new contracts in this document are **Proposed / Pending review**.

---

## Global constraints

- Follow `AGENTS.md`, `.claude/skills/loco/SKILL.md`, and `.claude/skills/loco/doctrine.md`.
- **"Generate, then edit."** Generate scaffolding via:
  - `cargo loco generate migration add_event_questions`
  - `cargo loco generate controller event_questions --api`
  Register the migration at `// inject-above` in `migration/src/lib.rs`, wire routes in `src/app.rs`, run `cargo loco db migrate` and `cargo loco db entities`, and never hand-edit `src/models/_entities/` or already-applied migrations.
- **"Use the batteries."** Add zero Rust crates and zero npm packages. Reuse `RequireAdmin`, `CurrentUser`, `OptionalUser`, `ValidJson`, `OptionalValidJson`, `ValidQuery`, `PageParams`, `begin_locking_tx` (`SET LOCAL lock_timeout = '3s'`), `fetch_page`, `AppSettings`, `Modal`, `Card`, `Badge`, `Alert`, and `Pagination`.
- **"Fat model, slim controller."** Place `QuestionStatus` parsing, `Validatable` / `before_save` invariants, upvote counter drift checks, `FOR UPDATE`/`FOR SHARE` row lock finders, and live-window checks on `src/models/event_questions.rs`; keep multi-aggregate locking and moderation orchestration in `src/services/event_questions.rs`; keep HTTP controllers thin.
- **Hard security, concurrency & domain invariants (CRITICAL):**
  1. **`REVOKE DELETE` & `API-33` draft-delete safety:** [`deploy/postgres/harden.sql`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/postgres/harden.sql) enforces `REVOKE DELETE ON event_questions, event_question_upvotes FROM app_runtime;`. Because questions can only be created on `published` events during the live window (`[starts_at − 2h, ends_at)`), draft events (`API-33` [`src/services/events.rs:827-836`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/events.rs#L827-L836)) can never have questions, so `ON DELETE RESTRICT` FKs are a 100% safe no-row-affected net. `App::truncate` ([`src/app.rs:165-198`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/app.rs#L165-L198)) truncates `event_question_upvotes` before `event_questions` before `events` and `users`.
  2. **Confirmed-participant gating (accountable anonymity):** Every question submission (`API-136`) and upvote toggle (`API-137`) require: (a) `CurrentUser` with `actor.status == AccountStatus::Active`, (b) an `event_participations` row with `(participation_type IN ('attendee', 'speaker', 'co_speaker') AND status IN ('registered', 'approved'))` on the target `event_id`, and (c) when `events.qa_require_check_in = true`, an `event_check_ins` row for `(event_id, ticket.id)` matching verification logic at [`src/models/event_check_ins.rs:403-415`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/models/event_check_ins.rs#L403-L415). `is_anonymous = true` suppresses `author_name` in public DTOs; Admins/`co_organizer`s see `author_name` but **never** `email`.
  3. **Live-window enforcement:** Questions may only be created when `event.status == 'published'` and `now ∈ [event.starts_at − 2h, event.ends_at)` (reusing [`CHECK_IN_EARLY_HOURS = 2`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/models/event_tickets.rs#L29)). Upvoting is allowed during `[starts_at − 2h, ends_at + 24h)` to give late-comers time, while completed events show Q&A in read-only archive.
  4. **Per-user question cap:** ≤ 10 active (non-withdrawn) questions per `(author_user_id, event_id)` enforced inside the transaction. `409 question_limit_reached` with `errors.limit = 10` if exceeded.
  5. **Atomic upvote with counter drift safety:** `event_question_upvotes` uses `UNIQUE (question_id, user_id)` + `active BOOLEAN`. Toggling acquires `event_questions FOR UPDATE` on the target row before `INSERT ... ON CONFLICT ... DO UPDATE SET active = NOT active` and `UPDATE event_questions SET upvote_count = (SELECT COUNT(*) ...)`. An `upvote_count_drift` check in `ops::collect_snapshot` detects any divergence.
  6. **Pinned question cap:** ≤ 3 `is_pinned = true` questions per `event_id`. `409 pin_limit_reached` if exceeded.
  7. **Deadlock-free canonical global lock order (`docs/SYSTEM_DESIGN.md` §5.6):**
     `events FOR UPDATE` → `event_participations FOR SHARE` (verify participant) → `event_questions FOR UPDATE` (target question, `ORDER BY id ASC` on batch) → `event_question_upvotes` insert/update (leaf) → `users FOR SHARE` (`ORDER BY id ASC`, deduplicated).
  8. **Self-review guards on moderation:** Session speakers can pin/unpin and mark `answered` only on questions targeting their own `submission_id` (verified via `speaker_submissions.participation_id → event_participations.user_id == actor.id`). They cannot `hide` questions. Admins and `co_organizer`s (Wave 4) can moderate any question.
  9. **Strict CSP compliance (`style-src 'self'`):** Zero inline `style={{ ... }}` attributes in any new or modified `.tsx` file; all Q&A layout rules live in CSS files (`frontend/src/styles/global.css`).
- Future verification commands before completion: `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `npm.cmd --prefix frontend run lint`, `npm.cmd --prefix frontend test`, and `npm.cmd --prefix frontend run build`.

---

## 1. Verified baseline and scope

Inspected on 2026-11-18. Recheck before implementation.

| Existing file | Verified current behavior |
|---|---|
| [`migration/src/m20261220_000001_events.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/migration/src/m20261220_000001_events.rs#L15-L58) | Defines `events` table with `status IN ('draft','published','cancelled','completed')`, `starts_at`, `ends_at`, `capacity`, `registered_count`, and timestamp constraints. No `qa_enabled` or `qa_require_check_in` columns. |
| [`src/authz/policies.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/authz/policies.rs#L344-L360) | `can_submit_event_feedback` gates strictly on `now >= event_ends_at` and `matches!(viewer_participation, Some(("attendee", "registered")))`. Q&A requires a **different** time window (`[starts_at − 2h, ends_at)`) and a **broader** participant set (attendee/registered, speaker/approved, co_speaker/approved). |
| [`src/authz/policies.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/authz/policies.rs#L103-L105) | `can_review_submission` enforces `actor.role == Role::Admin && actor.id != applicant_id`. Pattern reused for self-review/self-moderation guards on speaker moderation of their own questions (must be blocked). |
| [`src/models/event_tickets.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/models/event_tickets.rs#L29) | `CHECK_IN_EARLY_HOURS: i64 = 2`. Q&A live window reuses this constant: `starts_at − 2h`. |
| [`src/models/event_check_ins.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/models/event_check_ins.rs#L403-L415) | Check-in verification locks `event_participations FOR UPDATE` → detail row `FOR UPDATE` → `users FOR SHARE`. Reuse verification helpers for `qa_require_check_in` gating. |
| [`src/services/events.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/events.rs#L827-L836) | `events::delete` hard-deletes drafts. Questions can only exist on `published` events during the live window, so drafts never have questions and `ON DELETE RESTRICT` is safe. |
| [`src/controllers/events.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/controllers/events.rs#L148-L173) | `public_program` builds `PublicProgramItemView` with single `speaker: PublicProgramSpeakerView`. Q&A questions optionally reference a `submission_id` to scope to a session. |
| [`src/app.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/app.rs#L165-L198) | `App::truncate` deletes child-first; `event_question_upvotes` and `event_questions` must precede `events` and `users`. |
| [`deploy/postgres/harden.sql`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/postgres/harden.sql) | Revokes `DELETE` on append-only/soft-retired tables for `app_runtime`. Will add `REVOKE DELETE ON event_questions, event_question_upvotes`. |
| [`deploy/nginx/nginx.conf.template`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/nginx/nginx.conf.template) | Rate-limits API at `zone=api` (300 r/min) and auth at `zone=auth` (10 r/min). Question creation uses `zone=api`. |
| [`config/production.yaml`](file:///C:/cmd-folder/fcaj-sharing/web-source/config/production.yaml#L53-L56) | CSP: `style-src 'self'`; `X-Frame-Options: "DENY"`. Zero inline styles allowed; zero frame embedding. |
| [`migration/src/m20261902_000001_extra_slot_and_stalled_alert_notifications.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/migration/src/m20261902_000001_extra_slot_and_stalled_alert_notifications.rs) | CHECK constraint expansion pattern: `DROP CONSTRAINT` → `ADD CONSTRAINT ... NOT VALID` → `VALIDATE CONSTRAINT` across `outbox_events` and `email_notifications` for 13 notification types. No Q&A types yet. |

### Q&A Participant Eligibility & Capability Matrix

| Capability | Global `admin` | `co_organizer` (Wave 4, assigned event) | Session `speaker` / `co_speaker` (approved, own submission) | `attendee/registered` | Unauthenticated / non-participant |
|---|---|---|---|---|---|
| `API-135` List questions | **Allow** (all, incl. hidden + author names) | **Allow** (all, incl. hidden + author names, assigned event only) | **Allow** (visible + own hidden; anonymous author names hidden) | **Allow** (visible only; anonymous author names hidden) | **Allow** (visible only; anonymous author names hidden) on `published`/`completed` events |
| `API-136` Ask question | Participant-gated (must also hold participation) | Participant-gated (must also hold participation) | **Allow** (live window) | **Allow** (live window) | `403 forbidden` |
| `API-137` Upvote toggle | Participant-gated | Participant-gated | **Allow** (upvote window) | **Allow** (upvote window) | `403 forbidden` |
| `API-138` Withdraw own question | **Allow** (own questions only) | **Allow** (own questions only) | **Allow** (own questions only) | **Allow** (own questions only) | `403 forbidden` |
| `API-139` Moderate (hide/unhide/pin/unpin/mark answered) | **Allow** (any question on any event) | **Allow** (any question on assigned event) | **Allow** pin/unpin/answered on own `submission_id` questions only; `403` on hide/unhide | `403 forbidden` | `403 forbidden` |

### Proposed product defaults (for user review)

1. **API numbering (`API-135..139`):** Following `API-01..130` (live workspace + Waves 2–4) and `API-131..134` (Wave 5 Finding 31), this plan allocates **`API-135..139`** with zero overlap.
2. **Live window for asking:** `[event.starts_at − 2h, event.ends_at)` matches `CHECK_IN_EARLY_HOURS = 2`. Questions cannot be asked after `ends_at`.
3. **Upvote window:** `[event.starts_at − 2h, event.ends_at + 24h)` to allow post-event upvoting while the Q&A is still contextually relevant.
4. **Per-user question cap:** 10 active (non-withdrawn) questions per user per event. Prevents flooding.
5. **Pinned question cap:** 3 per event. Prevents pin clutter.
6. **Question body length:** 5–500 characters. Short enough for real-time display, long enough for meaningful questions.
7. **`qa_enabled` default:** `true` (opt-out model: organizers disable Q&A explicitly).
8. **`qa_require_check_in` default:** `false` (online/hybrid attendees who haven't physically checked in can still ask questions; organizers enable for in-person-only Q&A integrity).
9. **Anonymous questions:** `is_anonymous` is per-question (chosen at creation time, immutable). Admins/`co_organizer`s always see `author_name` for moderation accountability.
10. **Polling interval:** 15 seconds with `document.visibilityState === 'visible'` guard. Zero polling when tab is backgrounded.

---

## 2. Database, lock-ordering, and authorization contracts

### 2.1. Schema migration (`add_event_questions`)

Forward-only raw SQL migration (no manual `BEGIN`/`COMMIT`; `NOSUPERUSER` `app_owner` compatible):

```sql
SET LOCAL lock_timeout = '5s';

-- Add Q&A config columns to events
ALTER TABLE events ADD COLUMN qa_enabled BOOLEAN NOT NULL DEFAULT true;
ALTER TABLE events ADD COLUMN qa_require_check_in BOOLEAN NOT NULL DEFAULT false;

-- Questions table
CREATE TABLE event_questions (
  id                 BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
  pid                UUID NOT NULL,
  event_id           BIGINT NOT NULL REFERENCES events(id) ON DELETE RESTRICT,
  submission_id      BIGINT NULL REFERENCES speaker_submissions(id) ON DELETE RESTRICT,
  author_user_id     BIGINT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  body               TEXT NOT NULL,
  is_anonymous       BOOLEAN NOT NULL DEFAULT false,
  status             VARCHAR(16) NOT NULL DEFAULT 'visible',
  is_pinned          BOOLEAN NOT NULL DEFAULT false,
  upvote_count       INTEGER NOT NULL DEFAULT 0,
  created_at         TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_at         TIMESTAMPTZ NOT NULL DEFAULT now(),
  CONSTRAINT uq_event_questions_pid UNIQUE (pid),
  CONSTRAINT ck_event_questions_status CHECK (
    status IN ('visible', 'answered', 'hidden', 'withdrawn')
  ),
  CONSTRAINT ck_event_questions_body_length CHECK (
    char_length(body) BETWEEN 5 AND 500
  ),
  CONSTRAINT ck_event_questions_upvote_count CHECK (upvote_count >= 0),
  CONSTRAINT ck_event_questions_pinned_visible CHECK (
    NOT is_pinned OR status IN ('visible', 'answered')
  )
);

-- Question upvotes (one per user per question, toggleable)
CREATE TABLE event_question_upvotes (
  id            BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
  question_id   BIGINT NOT NULL REFERENCES event_questions(id) ON DELETE RESTRICT,
  user_id       BIGINT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  active        BOOLEAN NOT NULL DEFAULT true,
  created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
  CONSTRAINT uq_event_question_upvotes_user UNIQUE (question_id, user_id)
);

-- Indexes for event_questions
CREATE INDEX ix_event_questions_event_status
  ON event_questions (event_id, status, is_pinned DESC, upvote_count DESC, created_at DESC);

CREATE INDEX ix_event_questions_event_submission
  ON event_questions (event_id, submission_id, status)
  WHERE submission_id IS NOT NULL;

CREATE INDEX ix_event_questions_author
  ON event_questions (author_user_id, event_id);

-- FK B-tree indexes for ON DELETE RESTRICT parent checks
CREATE INDEX ix_event_questions_submission_id
  ON event_questions (submission_id)
  WHERE submission_id IS NOT NULL;

CREATE INDEX ix_event_question_upvotes_user_id
  ON event_question_upvotes (user_id);
```

Dev-only `down` migration:
```sql
SET LOCAL lock_timeout = '5s';
DROP TABLE IF EXISTS event_question_upvotes;
DROP TABLE IF EXISTS event_questions;
ALTER TABLE events DROP COLUMN IF EXISTS qa_require_check_in;
ALTER TABLE events DROP COLUMN IF EXISTS qa_enabled;
```

Required companion updates:
1. **[`deploy/postgres/harden.sql`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/postgres/harden.sql):**
   ```sql
   -- Wave 5 (Finding 32): Q&A questions and upvotes are updated in place (hidden/withdrawn/toggled), never physically deleted.
   REVOKE DELETE ON event_questions, event_question_upvotes FROM app_runtime;
   ```
2. **[`src/app.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/app.rs#L165-L198) (`App::truncate`):**
   Call `truncate_table(&ctx.db, event_question_upvotes::Entity).await?;` and `truncate_table(&ctx.db, event_questions::Entity).await?;` **before** `event_check_ins::Entity` (which precedes `event_tickets` → `event_participations` → `events` → `users`).
3. **`API-91` event clone:** Copy `qa_enabled` and `qa_require_check_in` from source event to cloned event (additive on existing clone logic).
4. **`ops::collect_snapshot` ([`src/services/ops.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/ops.rs#L20-L52)):** Add `pub question_upvote_counter_drift: i64` to `OpsSnapshot` (pushing `"question_upvote_counter_drift"` in `OpsSnapshot::breaches()` when `> 0`) and compute it in `collect_snapshot`:
   ```sql
   SELECT COUNT(*) AS question_upvote_counter_drift
   FROM event_questions q
   WHERE q.upvote_count <> (
     SELECT COUNT(*)
     FROM event_question_upvotes u
     WHERE u.question_id = q.id AND u.active = true
   )
   ```

### 2.2. Canonical global lock order & deadlock-freedom proof

```mermaid
flowchart LR
    E["1. events FOR UPDATE"] --> P["2. event_participations FOR SHARE (verify participant)"]
    P --> S["3. speaker_submissions / event_staff_assignments FOR SHARE (when scoped)"]
    S --> Q["4. event_questions FOR UPDATE (target question, id ASC)"]
    Q --> US["5. users FOR SHARE (id ASC, deduplicated)"]
    US --> L["6. Leaf inserts/updates (event_questions INSERT / event_question_upvotes UPSERT)"]
```

Every write path traverses this exact DAG left-to-right with zero backward edges (holding parent `events`, `speaker_submissions`, `event_questions`, and `users` locks before any child `INSERT`/`UPDATE` so PostgreSQL `FOR KEY SHARE` FK checks acquire zero new table locks):
1. **`API-136` (`submit_question`)**: `events FOR UPDATE` (`404` if missing; `403`/`409` if not `published` or outside live window) → `event_participations FOR SHARE` (verify confirmed participant; `403` if not eligible) → optional `event_check_ins` existence check (when `qa_require_check_in`) → optional `speaker_submissions FOR SHARE` (validate `submission_id` belongs to `event_id` and is `approved`; `400` otherwise) → `users FOR SHARE` (`actor.id`, verifying `status = 'active'`) → count active questions for `(author_user_id, event_id)` (`409 question_limit_reached` if ≥ 10) → leaf insert `event_questions`.
2. **`API-137` (`toggle_upvote`)**: `events FOR UPDATE` → `event_participations FOR SHARE` (verify participant) → `event_questions FOR UPDATE` (`WHERE pid = $1 AND event_id = $2 AND status IN ('visible', 'answered')`) → `users FOR SHARE` (`actor.id`) → leaf `INSERT INTO event_question_upvotes ... ON CONFLICT (question_id, user_id) DO UPDATE SET active = NOT active, updated_at = now()` → `UPDATE event_questions SET upvote_count = (SELECT COUNT(*) ... WHERE active = true)`.
3. **`API-138` (`withdraw_question`)**: `events FOR UPDATE` → `event_questions FOR UPDATE` (`WHERE pid = $1 AND author_user_id = actor.id`) → `users FOR SHARE` (`actor.id`) → if `status == 'withdrawn'` return idempotent `200 OK`; if `status == 'hidden'` return `409 invalid_state_transition`; else `UPDATE event_questions SET status = 'withdrawn', is_pinned = false`.
4. **`API-139` (`moderate_question`)**: `events FOR UPDATE` → optional ` speaker_submissions FOR SHARE` + `event_participations FOR SHARE` (when session speaker verifying ownership) → optional `event_staff_assignments FOR SHARE` (when Wave 4 `co_organizer`) → `event_questions FOR UPDATE` → `users FOR SHARE` (`actor.id`) → update `status`/`is_pinned`/`updated_at`.

### 2.3. Pure policy helpers (`src/authz/policies.rs`)

New pure functions (unit-tested over full truth tables):

1. **`can_ask_question(actor, event_status, now, starts_at, ends_at, qa_enabled, viewer_participation, checked_in) -> bool`:**
   - `actor.status == AccountStatus::Active`
   - `qa_enabled == true`
   - `event_status == EventStatus::Published`
   - `now >= starts_at − 2h && now < ends_at`
   - `viewer_participation` matches `Some(("attendee", "registered"))` or `Some(("speaker", "approved"))` or `Some(("co_speaker", "approved"))`
   - When `qa_require_check_in`: `checked_in == true`

2. **`can_upvote_question(actor, event_status, now, starts_at, ends_at, qa_enabled, viewer_participation, checked_in) -> bool`:**
   Same as `can_ask_question` except upvote window extends to `now < ends_at + 24h` and also allows `event_status == EventStatus::Completed` within window.

3. **`can_moderate_question(actor, actor_email_verified, staff_role, speaker_owns_submission) -> ModerationLevel`:**
   Returns `Full` (hide/unhide/pin/unpin/answered) for `Role::Admin` or eligible `co_organizer`; `SpeakerLimited` (pin/unpin/answered only) when `speaker_owns_submission == true`; `None` otherwise.

4. **`can_view_question_author(actor, staff_role) -> bool`:**
   `true` for `Role::Admin` or eligible `co_organizer`; `false` for all others (speakers, attendees, public).

---

## 3. HTTP API contracts (`API-135..139` + error codes)

All `API-135..139` responses emit `Cache-Control: no-store`.

### 3.1. `API-135` — `GET /api/v1/events/{event_id}/questions`

- **Auth:** `OptionalUser` (public read on `published`/`completed` events; `CurrentUser` for extended visibility).
- **Query (`ValidQuery<EventQuestionsQuery>`):** `submission_id: Option<String>` (filter by session `pid`), `status: Option<String>` (`all` for Admins/co_organizers showing hidden; default `visible` for participants), `sort: Option<String>` (`-upvote_count` default | `-created_at` | `created_at`), `page: PageParams` (default `page_size = 30`, max `100`).
- **Behavior:**
  - `404 not_found` when event missing, `draft`, or `cancelled`.
  - Public/participant view: returns only `status IN ('visible', 'answered')` questions. Omits `author_name` when `is_anonymous = true`. Each question includes `viewer_has_upvoted: bool` (requires `CurrentUser`; `false` for anonymous).
  - Admin/co_organizer view: returns all statuses including `hidden`, always shows `author_name` (never `email`).
  - Pinned questions sort first regardless of `sort` parameter.
- **Response `200 OK` (`ListResponse<EventQuestionView>`):**
  ```json
  {
    "data": [
      {
        "id": "018f0000-0000-7000-8000-000000000201",
        "event_id": "3f2e0000-0000-4000-8000-000000000001",
        "submission_id": null,
        "author": {
          "id": "8a100000-0000-4000-8000-000000000012",
          "name": "Nguyễn Văn A"
        },
        "body": "Phần demo có thể áp dụng cho dự án thực tế không?",
        "is_anonymous": false,
        "status": "visible",
        "is_pinned": true,
        "upvote_count": 12,
        "viewer_has_upvoted": true,
        "created_at": "2026-11-18T02:30:00Z",
        "updated_at": "2026-11-18T02:35:00Z"
      }
    ],
    "meta": { "page": 1, "page_size": 30, "total_pages": 1, "total_items": 1 },
    "summary": {
      "total_visible": 8,
      "total_answered": 3,
      "total_pinned": 1
    }
  }
  ```
  *When `is_anonymous = true` and viewer is not Admin/co_organizer: `author` is `null`.*

### 3.2. `API-136` — `POST /api/v1/events/{event_id}/questions`

- **Auth:** `CurrentUser` (confirmed participant with active status).
- **Request body (`ValidJson<AskQuestionParams>`, `#[serde(deny_unknown_fields)]`):**
  ```json
  {
    "body": "Phần demo có thể áp dụng cho dự án thực tế không?",
    "submission_id": null,
    "is_anonymous": false
  }
  ```
  - `body`: `5..=500` chars (trimmed, `400 validation_failed` otherwise).
  - `submission_id`: optional session `pid` (UUID). `400 validation_failed` if provided but not an `approved` submission on this event.
  - `is_anonymous`: optional, defaults to `false`.
- **Responses:**
  - `201 Created` (`EventQuestionView`) on success.
  - `403 forbidden` when not a confirmed participant, event not `published`, or outside live window.
  - `403 qa_disabled` when `events.qa_enabled = false`.
  - `403 check_in_required` when `qa_require_check_in = true` and caller has no `event_check_ins` row.
  - `409 question_limit_reached` (`errors.limit = 10`) when ≥ 10 active questions exist for this user on this event.

### 3.3. `API-137` — `PUT /api/v1/events/{event_id}/questions/{question_id}/upvote`

- **Auth:** `CurrentUser` (confirmed participant with active status).
- **Request body:** Empty / `{}`.
- **Behavior:** Idempotent toggle. If no `event_question_upvotes` row exists, inserts with `active = true`. If a row exists, flips `active`. Atomically recomputes `event_questions.upvote_count`.
- **Responses:**
  - `200 OK` with `{ "upvoted": true|false, "upvote_count": N }`.
  - `403 forbidden` when not a confirmed participant or outside upvote window.
  - `404 not_found` when question missing, `hidden`, or `withdrawn`.

### 3.4. `API-138` — `POST /api/v1/me/questions/{question_id}/withdraw`

- **Auth:** `CurrentUser` (question author only).
- **Request body:** Empty / `{}`.
- **Behavior:** Transitions `status = 'withdrawn'`, `is_pinned = false`, `updated_at = now()`. Idempotent (`200 OK` if already withdrawn).
- **Responses:**
  - `200 OK` (`EventQuestionView`).
  - `403 forbidden` when `actor.id != question.author_user_id`.
  - `404 not_found` when question missing.

### 3.5. `API-139` — `PATCH /api/v1/events/{event_id}/questions/{question_id}/moderation`

- **Auth:** `CurrentUser` (Admin, `co_organizer` on assigned event, or session speaker on own submission's questions).
- **Request body (`ValidJson<ModerateQuestionParams>`, `#[serde(deny_unknown_fields)]`):**
  ```json
  {
    "status": "hidden",
    "is_pinned": null
  }
  ```
  - `status`: optional, `"visible"` | `"answered"` | `"hidden"` (speakers cannot set `"hidden"`/`"visible"` restore; `403 forbidden`).
  - `is_pinned`: optional, `true` | `false`. `409 pin_limit_reached` when setting `true` with 3 already pinned on event. Automatically set to `false` when status transitions to `hidden` or `withdrawn`.
- **Responses:**
  - `200 OK` (`EventQuestionView`).
  - `403 forbidden` when caller lacks moderation capability for this action.
  - `404 not_found` when question missing or `withdrawn` (withdrawn questions cannot be moderated).
  - `409 pin_limit_reached` (`errors.limit = 3`).

### 3.6. New `AppError` Variants

- `QaDisabled` → `403 qa_disabled` (*"Tính năng Hỏi & Đáp chưa được bật cho sự kiện này."*)
- `CheckInRequired` → `403 check_in_required` (*"Bạn cần check-in tại sự kiện để sử dụng tính năng Hỏi & Đáp."*)
- `QuestionLimitReached { limit: usize }` → `409 question_limit_reached` (`errors: { "limit": limit }`, *"Bạn đã đạt giới hạn số câu hỏi cho sự kiện này."*)
- `PinLimitReached { limit: usize }` → `409 pin_limit_reached` (`errors: { "limit": limit }`, *"Sự kiện đã đạt giới hạn số câu hỏi được ghim."*)
- `QuestionOutsideLiveWindow` → `403 question_outside_live_window` (*"Tính năng Hỏi & Đáp chỉ hoạt động trong thời gian diễn ra sự kiện."*)

---

## 4. Frontend UX contract

1. **Q&A Tab on `EventDetailPage.tsx` (`frontend/src/pages/public/EventDetailPage.tsx`):**
   - Render `"Hỏi & Đáp (Q&A)"` tab when `event.qa_enabled === true` and `event.status` is `'published'` or `'completed'`.
   - **Live mode** (during `[starts_at − 2h, ends_at)`): 15s foreground polling using `setInterval` + `document.visibilityState === 'visible'` guard. Shows ask-question form for confirmed participants, upvote buttons, and sort controls (`Nhiều lượt bình chọn nhất` / `Mới nhất`).
   - **Archive mode** (after `ends_at` or on `completed` events): static list load on mount, no polling, read-only display with upvote counts. `"Phiên Hỏi & Đáp đã kết thúc"` banner.
   - **Anonymous toggle:** Checkbox `"Gửi ẩn danh"` on the ask form. Immutable after submission.
   - **Session filter:** When program has sessions, render a session dropdown (`"Tất cả"` / session titles) filtering by `submission_id`.
   - **Pinned questions:** Rendered at top with `📌` badge, visually distinct via CSS class.
2. **Moderation Panel (Admin/Co-Organizer):**
   - Inline on `AdminEventDetailPage.tsx` as a `"Hỏi & Đáp"` tab (visible to Admin and `co_organizer`).
   - Shows all questions including `hidden` with status badges (`Hiển thị` / `Đã trả lời` / `Đã ẩn` / `Đã rút`).
   - Always shows `author_name` regardless of `is_anonymous` (with `"Ẩn danh"` label).
   - Action buttons: `Ẩn` / `Hiện` (hide/unhide), `📌 Ghim` / `Bỏ ghim` (pin/unpin), `✓ Đã trả lời` (mark answered).
3. **Speaker Moderation (Session speakers):**
   - On `EventDetailPage.tsx` Q&A tab, session speakers see `📌 Ghim` / `Bỏ ghim` and `✓ Đã trả lời` buttons only on questions targeting their `submission_id`. No hide/unhide capability.
4. **Error Messages (`frontend/src/lib/errors.ts`):**
   - Map `qa_disabled`, `check_in_required`, `question_limit_reached`, `pin_limit_reached`, and `question_outside_live_window` to Vietnamese error copy.
5. **CSP Compliance:** Zero inline `style={{}}` attributes. All Q&A styling via CSS classes in `frontend/src/styles/global.css` (`.qa-tab`, `.qa-question`, `.qa-pinned`, `.qa-upvote`, `.qa-anonymous-badge`, `.qa-moderation-badge`).

---

## 5. File and interface map

| File | Planned change |
|---|---|
| `migration/src/m20261118_*_add_event_questions.rs` & `migration/src/lib.rs` | Create `events.{qa_enabled, qa_require_check_in}`, `event_questions`, `event_question_upvotes`, `CHECK` constraints, and indexes; register in `Migrator`. |
| [`deploy/postgres/harden.sql`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/postgres/harden.sql) & `tests/queue/db_roles.rs` | Add `REVOKE DELETE ON event_questions, event_question_upvotes FROM app_runtime;`; assert static + live Postgres 17 `DELETE` denial and `SELECT`/`INSERT`/`UPDATE` allowance. |
| `src/models/_entities/{event_questions,event_question_upvotes,events,prelude,mod}.rs` & [`src/app.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/app.rs) | Regenerate SeaORM entities; add `event_question_upvotes::Entity` and `event_questions::Entity` before `event_check_ins::Entity` in `App::truncate`; wire `controllers::event_questions` routes. |
| [`src/authz/policies.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/authz/policies.rs) | Add `can_ask_question`, `can_upvote_question`, `can_moderate_question`, `can_view_question_author` pure policy functions + exhaustive truth-table unit tests. |
| [`src/errors.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/errors.rs) | Add `QaDisabled`, `CheckInRequired`, `QuestionLimitReached`, `PinLimitReached`, `QuestionOutsideLiveWindow`. |
| `src/settings.rs` & `config/{development,test,production}.yaml` | Add `EventQaSettings { max_questions_per_user_per_event: 10, max_pinned_per_event: 3, upvote_window_hours_after_end: 24 }` (boot-validated). |
| `src/models/event_questions.rs` (new, exported in `src/models/mod.rs`) | Implement `QuestionStatus`, `before_save`, `find_by_pid_for_update`, `count_active_for_user_event`, `count_pinned_for_event`, `list_for_event`, `find_active_upvote`, and `recount_upvotes`. |
| `src/services/event_questions.rs` (new, exported in `src/services/mod.rs`) | Implement `list_questions` (`API-135`), `submit_question` (`API-136`), `toggle_upvote` (`API-137`), `withdraw_question` (`API-138`), `moderate_question` (`API-139`), and participant verification helpers. |
| `src/views/event_questions.rs` (new, exported in `src/views/mod.rs`) | Define `EventQuestionView`, `EventQuestionAuthorView`, `EventQuestionsListResponse`, `UpvoteResponse`, `QuestionsSummaryView`. |
| `src/controllers/event_questions.rs` (new, exported in `src/controllers/mod.rs`) | Mount `GET /api/v1/events/{event_id}/questions` (`API-135`), `POST .../questions` (`API-136`), `PUT .../questions/{question_id}/upvote` (`API-137`), `POST /api/v1/me/questions/{question_id}/withdraw` (`API-138`), `PATCH .../questions/{question_id}/moderation` (`API-139`). |
| [`src/services/events.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/events.rs) | Add `qa_enabled` and `qa_require_check_in` to event create/update/clone paths; include in `API-15` event detail response. |
| [`src/services/ops.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/ops.rs) | Add `question_upvote_counter_drift` check in `collect_snapshot`. |
| `tests/migration/tc_mig_event_questions.rs`, `tests/requests/event_questions.rs`, & `tests/requests/events_read.rs` | Migration + `CHECK`/unique-constraint tests, `db_roles` hardening test, end-to-end `API-135..139` + full capability/live-window/anonymity/pinning/upvote-counter/moderation matrix tests, and `qa_enabled`/`qa_require_check_in` on event detail JSON assertions. |
| `frontend/src/{types/api.ts,lib/errors.ts,context/AuthContext.tsx,App.tsx}` | Add TypeScript Q&A types, error messages, and optionally Q&A state helpers. |
| `frontend/src/pages/{public/EventDetailPage,admin/AdminEventDetailPage}.tsx`, `frontend/src/components/events/QaTab.tsx` (new), `frontend/src/components/events/QaTab.test.tsx` (new), & `frontend/src/styles/global.css` | Implement `"Hỏi & Đáp (Q&A)"` tab with live polling, ask form, upvote buttons, session filter, anonymous toggle, speaker moderation controls, Admin/co-organizer moderation panel, and Vitest suites with zero inline `style={{}}`. |

---

## 6. Implementation tasks

### Task 1: Schema migration, `harden.sql`, `App::truncate`, Q&A settings, and policies

**Files:**
- Create: `migration/src/m20261118_*_add_event_questions.rs`, `src/models/event_questions.rs`, `tests/migration/tc_mig_event_questions.rs`
- Modify: `migration/src/lib.rs`, `deploy/postgres/harden.sql`, `tests/queue/db_roles.rs`, `tests/migration/mod.rs`, `src/models/_entities/*`, `src/models/mod.rs`, `src/app.rs`, `src/settings.rs`, `config/{development,test,production}.yaml`, `src/authz/policies.rs`, `src/errors.rs`

- [ ] **Step 1: Write failing unit, migration, and DB-role tests** covering:
  - `can_ask_question` truth table: blocks outside live window, blocks non-participants, blocks when `qa_enabled = false`, blocks suspended users, allows `attendee/registered` + `speaker/approved` + `co_speaker/approved` during live window, enforces `qa_require_check_in`.
  - `can_upvote_question` truth table: same as ask but extended upvote window (`ends_at + 24h`), allows on `completed` events within window.
  - `can_moderate_question` truth table: `Full` for Admin and `co_organizer`, `SpeakerLimited` for session speaker on own submission, `None` for all others.
  - `tc_mig_event_questions`: verifies `ck_event_questions_status`, `ck_event_questions_body_length` (rejects < 5 or > 500), `ck_event_questions_upvote_count` (rejects negative), `ck_event_questions_pinned_visible` (rejects pinned + hidden/withdrawn), `uq_event_question_upvotes_user` (one upvote row per user per question), and `ON DELETE RESTRICT` FKs (cannot delete events/users/submissions with questions).
  - `db_roles`: verifies `app_runtime` is denied `DELETE FROM event_questions` and `DELETE FROM event_question_upvotes` while permitted `SELECT`, `INSERT`, and `UPDATE`.
- [ ] **Step 2: Generate migration & entities, update `harden.sql`, `App::truncate`, `EventQaSettings`, and `policies.rs`.** Run `cargo loco generate migration add_event_questions`, edit to raw SQL per §2.1, register at `// inject-above` in `migration/src/lib.rs`, run `cargo loco db migrate` and `cargo loco db entities`.
- [ ] **Step 3: Run `cargo test --lib authz`, `cargo test --test mod migration::tc_mig_event_questions`, `cargo test --test mod queue::db_roles`** and verify green.

### Task 2: Question Model, Service, Views & Controller (`API-135..137`)

**Files:**
- Create: `src/services/event_questions.rs`, `src/views/event_questions.rs`, `src/controllers/event_questions.rs`, `tests/requests/event_questions.rs`
- Modify: `src/services/mod.rs`, `src/views/mod.rs`, `src/controllers/mod.rs`, `src/app.rs`, `src/services/events.rs`, `tests/requests/mod.rs`

- [ ] **Step 1: Write failing request integration tests (`tests/requests/event_questions.rs`)** verifying:
  - `API-135` returns visible/answered questions on `published`/`completed` events, sorted by pinned-first + `-upvote_count`; hides `author` when `is_anonymous = true` for non-Admin callers; shows `author_name` to Admins/co_organizers; includes `viewer_has_upvoted` for authenticated callers; supports `submission_id` session filter; returns `hidden` questions only to Admin/co_organizer; returns `404` on `draft`/`cancelled` events.
  - `API-136` creates question with `201`, enforces `5..=500` body length (`400`), blocks non-participants (`403`), blocks outside live window (`403 question_outside_live_window`), blocks when `qa_enabled = false` (`403 qa_disabled`), blocks when `qa_require_check_in = true` and not checked in (`403 check_in_required`), enforces ≤ 10 active questions per user per event (`409 question_limit_reached`), validates `submission_id` belongs to event and is approved (`400`).
  - `API-137` toggles upvote (`200` with `upvoted: true/false` and updated `upvote_count`), atomically recomputes counter, blocks non-participants (`403`), blocks outside upvote window (`403`), returns `404` on hidden/withdrawn questions.
- [ ] **Step 2: Implement `models::event_questions`, `services::event_questions`, `views::event_questions`, `controllers::event_questions`, and wire routes in `src/app.rs`.** Add `qa_enabled` and `qa_require_check_in` to event create/update/clone in `src/services/events.rs`. Add `qa_enabled` and `qa_require_check_in` fields to event detail views.
- [ ] **Step 3: Run `cargo test --test mod requests::event_questions` and `cargo test --test mod requests::events_read`** and verify green.

### Task 3: Withdraw (`API-138`) & Moderation (`API-139`)

**Files:**
- Modify: `src/services/event_questions.rs`, `src/controllers/event_questions.rs`, `tests/requests/event_questions.rs`

- [ ] **Step 1: Write failing integration tests** verifying:
  - `API-138` author withdraws own question (`200`, `status = 'withdrawn'`, `is_pinned = false`), idempotent on repeat, blocks non-author (`403`), returns `404` on missing question.
  - `API-139` Admin can hide/unhide/pin/unpin/mark-answered any question (`200`); `co_organizer` can moderate on assigned event (`200`) but `403` on other events; session speaker can pin/unpin/mark-answered on own submission's questions (`200`) but `403` on hide/unhide and on other speakers' submissions; plain participant/attendee receives `403` on all moderation actions; pinning when 3 already pinned returns `409 pin_limit_reached`; hiding auto-clears `is_pinned`; withdrawn questions cannot be moderated (`404`).
- [ ] **Step 2: Implement `withdraw_question` and `moderate_question` in service and controller.**
- [ ] **Step 3: Run `cargo test --test mod requests::event_questions`** and verify green.

### Task 4: Counter drift check in `ops::collect_snapshot`

**Files:**
- Modify: `src/services/ops.rs`, `tests/requests/ops.rs`

- [ ] **Step 1: Write failing test** verifying `question_upvote_counter_drift` detects intentionally corrupted `upvote_count` values (manually set counter to wrong value, assert `ops_report` flags drift `> 0`).
- [ ] **Step 2: Implement `question_upvote_counter_drift` SQL query in `collect_snapshot`** per §2.1 companion update #4.
- [ ] **Step 3: Run `cargo test --test mod requests::ops`** and verify green.

### Task 5: Frontend Q&A Tab, Moderation Panel & Error Handling

**Files:**
- Create: `frontend/src/components/events/QaTab.tsx`, `frontend/src/components/events/QaTab.test.tsx`
- Modify: `frontend/src/types/api.ts`, `frontend/src/lib/errors.ts`, `frontend/src/pages/public/EventDetailPage.tsx`, `frontend/src/pages/admin/AdminEventDetailPage.tsx`, `frontend/src/styles/global.css` (+ corresponding `.test.tsx` suites)

- [ ] **Step 1: Consult `modern-web-guidance` skill first, then write failing Vitest tests** covering:
  - `QaTab` renders `"Hỏi & Đáp (Q&A)"` tab label; shows ask form with body input, anonymous checkbox, and optional session selector for confirmed participants during live window; hides ask form outside live window and on `completed` events; renders `"Phiên Hỏi & Đáp đã kết thúc"` banner in archive mode.
  - Live polling: starts 15s `setInterval` on mount during live window with `document.visibilityState === 'visible'` guard; stops on unmount and outside live window.
  - Upvote button toggles `upvoted` state and updates count; disabled for non-participants and outside upvote window.
  - Pinned questions render at top with `📌` badge and `.qa-pinned` CSS class.
  - Anonymous questions show `"Ẩn danh"` instead of author name for non-Admin viewers.
  - Speaker moderation: session speakers see pin/answered buttons on their session questions only; no hide button.
  - Admin/co-organizer moderation panel on `AdminEventDetailPage.tsx`: shows all statuses with hide/unhide/pin/unpin/answered action buttons, always displays author names.
  - Vietnamese error messages surface for `qa_disabled`, `check_in_required`, `question_limit_reached`, `pin_limit_reached`, `question_outside_live_window`.
  - Zero `style={{}}` attributes in any new component (enforced by test grep or lint rule).
- [ ] **Step 2: Implement `QaTab` component, integrate into `EventDetailPage.tsx` and `AdminEventDetailPage.tsx`, add TypeScript types, error mappings, and CSS classes.**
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

1. **Live window for asking questions:** Questions can be asked during `[event.starts_at − 2h, event.ends_at)`, matching the check-in early window. Upvoting extends 24h after `ends_at`. Does this window feel right, or should asking extend past `ends_at` too?
2. **Per-user question cap (10 per event):** Prevents flooding while allowing active participants to ask multiple questions. Adjust?
3. **Pinned question cap (3 per event):** Keeps pinned section focused. Adjust?
4. **`qa_enabled` default `true` (opt-out):** New events have Q&A enabled by default; organizers toggle it off explicitly. Should this be opt-in (`false`) instead?
5. **`qa_require_check_in` default `false`:** Online/hybrid attendees who haven't physically checked in can still participate in Q&A. Organizers enable this for in-person-only Q&A integrity. Keep?
6. **Accountable anonymity:** Anonymous questions hide author from participants and speakers but are visible to Admins/co_organizers for moderation accountability. This prevents abuse while protecting questioners from social pressure. Acceptable?
7. **Session-scoped Q&A:** Questions can optionally target a specific speaker session (`submission_id`). Session speakers can pin/mark-answered only on their own session's questions, not hide them. Admins/co_organizers retain full moderation. Keep this two-tier model?
