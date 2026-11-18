# Custom Per-Event Registration Intake Questions and Workshop Prerequisites Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.
>
> **Execution boundary:** This document is a plan only. Do not implement code, run migrations, install dependencies, commit, or deploy until the user reviews this plan and explicitly authorizes execution. Resolve available equivalents of the template's skill names when implementation is requested. Do not modify `docs/SYSTEM_DESIGN.md`, `install.ps1`, or `docs/superpowers/plans/2026-11-17-ticket-check-in.md` during planning.

**Goal:** Enable organizers to configure up to 10 structured, per-event registration intake questions and mandatory workshop prerequisite checkboxes (`short_text`, `single_select`, `multi_select`, `boolean`), validate responses atomically across direct registration (`API-17`), waiting-list joins (`API-65`), and speaker attendee-fallback intents (`API-21/24` → `API-41`), and surface answers with zero N+1 queries across owner/Admin review views (`API-18/19`, `API-36`, `API-52/53`) and OWASP-hardened CSV exports (`API-92`).

**Architecture:**
1. **`REVOKE DELETE`-Safe & `API-33` Draft-Delete-Safe Relational Schema (`add_event_intake_questions` migration):**
   - `event_intake_questions` (`id`, `pid`, `event_id BIGINT NULL REFERENCES events(id) ON DELETE SET NULL`, `event_pid UUID NOT NULL`, `label`, `help_text`, `field_type`, `options TEXT[]`, `is_required`, `display_order`, `status IN ('active', 'archived')`) stores per-event question definitions without ever requiring `DELETE` privileges (`REVOKE DELETE ON event_intake_questions FROM app_runtime;`). `events::delete` (`API-33`) archives and detaches (`status = 'archived', event_id = NULL`) any draft questions inside the same transaction before `DELETE FROM events`, satisfying `(status = 'active' AND event_id IS NOT NULL) OR status = 'archived'`.
   - `attendee_application_answers` (`application_id REFERENCES attendee_applications(id) ON DELETE RESTRICT`, `question_id REFERENCES event_intake_questions(id) ON DELETE RESTRICT`, `answer_text`, `answer_options`, `answer_bool`, `UNIQUE (application_id, question_id)`) stores immutable, strongly typed responses (`REVOKE UPDATE, DELETE ON attendee_application_answers FROM app_runtime;`).
   - `speaker_submission_fallbacks.intake_answers` (`JSONB NOT NULL DEFAULT '[]'::jsonb`, `CHECK (jsonb_typeof(intake_answers) = 'array')`) holds validated speaker fallback responses until `API-41` (`admin_reject`) activates the fallback into an `attendee_applications` row and materializes `attendee_application_answers`—gracefully grandfathering mid-event question edits or archives so `API-41` never fails.
2. **Declarative Live-Safe Question Builder (`API-127..128`):**
   - `API-127` (`GET /api/v1/admin/events/{event_id}/intake-questions`) returns both `active` and `archived` questions with per-question `answer_count` and `can_change_type`.
   - `API-128` (`PUT /api/v1/admin/events/{event_id}/intake-questions`) declaratively upserts, reorders, and archives up to `10` active questions under `events FOR UPDATE` on `draft | published` events. Once a question has `>= 1` recorded answer (or pending speaker fallback answer), changing `field_type` automatically archives the old question row in place and mints a fresh `event_intake_questions` row (`pid`), keeping all historical answers 100% type-consistent.
3. **Serialized Intake Validation, 1-Query Batch Reads & Strict PII Isolation:**
   - `API-17` (`apply`), `API-65` (`join_waitlist`), and `API-21/24` (`submit_proposal` / `edit_pending_proposal`) validate submitted answers under the event lock: unknown/archived/foreign `question_id`s fail with `422 invalid_intake_questions` (triggering live question reload in the SPA while keeping typed input), while field rule violations (`required`, `prerequisite_required` requiring `answer_bool == true` on required `boolean` checkboxes, `length`, `invalid_option`, `invalid_type`, `contains_nul`) fail with `400 validation_failed`.
   - `API-15` (`EventView`) exposes only `active` `intake_questions` definitions; answers are batch-loaded in **1 SQL `JOIN` query** (`0` N+1 queries) exclusively for the owner (`API-18/19`, `API-21..25`) and event Admins/`co_organizer`s (`API-36`, `API-50..53`, `API-66`, `API-39..41`, and OWASP formula-sanitized dynamic columns in Wave 2 `API-92` `roster.csv`).

**Tech Stack:** Existing Rust 1.95.0, Loco 1.3.1, Axum 0.8, SeaORM 2.0, PostgreSQL 17, `validator` 0.20, React 19, TypeScript 5.9, Vite, Vitest and Testing Library. Zero new Cargo crates, zero new npm packages, zero new background workers or cron tasks.

**Spec:** Wave 4 Finding 29 (verified against live workspace on 2026-11-18; addresses the deferred per-event custom question item in `docs/SYSTEM_DESIGN.md` §1.2 line 492) and sections 1–7 below. Baseline references: `AGENTS.md`, `.claude/skills/loco/SKILL.md`, `.claude/skills/loco/doctrine.md`, `deploy/postgres/harden.sql`, `src/app.rs`, `docs/superpowers/plans/2026-11-17-event-cloning.md` (`API-91`), and `docs/superpowers/plans/2026-11-17-roster-csv-and-speaker-revocation.md` (`API-92`). All new contracts in this document are **Proposed / Pending review**.

---

## Global constraints

- Follow `AGENTS.md`, `.claude/skills/loco/SKILL.md`, and `.claude/skills/loco/doctrine.md`.
- **“Generate, then edit.”** Generate the additive migration via `cargo loco generate migration add_event_intake_questions` (wired at `// inject-above` in `migration/src/lib.rs`), run `cargo loco db migrate` and `cargo loco db entities` so `src/models/_entities/{event_intake_questions,attendee_application_answers,speaker_submission_fallbacks}.rs` are CLI-generated, and create domain wrappers `src/models/{event_intake_questions,attendee_application_answers}.rs` registered in `src/models/mod.rs`. Never hand-edit `src/models/_entities/` and never alter already-applied migrations.
- **“Use the batteries.”** Add zero Cargo crates and zero npm packages. Reuse `RequireAdmin`, `CurrentUser`, `OptionalUser`, `ValidJson`, `clean_single_line`, `single_line_nonempty_opt`, `begin_locking_tx`, `AppError`, and existing UI primitives (`Modal`, `Card`, `Badge`, `Alert`, `Button`, `TextInput`, `TextareaField`, `SelectField`).
- **“Fat model, slim controller.”** Place question validation, declarative diff/archive/upsert SQL, answer type/option validation, 1-query batch answer loading, draft-delete archiving, and event-clone question copying on `src/models/event_intake_questions.rs` and `src/models/attendee_application_answers.rs`; keep multi-table lock orchestration in `src/services/{events,participation,waitlist,speaker_submissions}.rs`; keep HTTP controllers thin.
- **Raw SQL migration & PostgreSQL `app_owner` / `app_runtime` hardening invariants:**
  1. Omit manual `BEGIN`/`COMMIT` inside `MigrationTrait::up`; begin with `SET LOCAL lock_timeout = '5s';`.
  2. Add the `CHECK` constraint on existing `speaker_submission_fallbacks` using `NOT VALID` followed immediately by `VALIDATE CONSTRAINT`.
  3. Prevent PostgreSQL `NULL` elements inside `TEXT[]` columns (`array_position(options, NULL) IS NULL` and `array_position(answer_options, NULL) IS NULL`) directly in DB `CHECK` constraints so SeaORM `Vec<String>` decoding can never fail at runtime.
  4. Enforce `REVOKE DELETE ON event_intake_questions FROM app_runtime;` and `REVOKE UPDATE, DELETE ON attendee_application_answers FROM app_runtime;` in `deploy/postgres/harden.sql` (verified in `tests/queue/db_roles.rs`), and register both new entities in child-first FK order inside `App::truncate` (`src/app.rs`: `attendee_application_answers` before `attendee_applications` and `event_intake_questions`; `event_intake_questions` before `events`).
- **Canonical global lock order (`docs/SYSTEM_DESIGN.md` §5.6):**
  - `API-128` (`PUT /intake-questions`): `events FOR UPDATE` → `event_intake_questions FOR UPDATE` (`id ASC`) → `users FOR SHARE` (`actor.id`).
  - `API-33` (`DELETE /admin/events/{id}`): `events FOR UPDATE` → `users FOR SHARE` (`lock_and_guard`) → `archive_for_draft_delete` (`UPDATE event_intake_questions`) → `DELETE FROM events`.
  - `API-17` / `API-65` (`apply` / `join_waitlist`): `events FOR UPDATE` → read active `event_intake_questions` & validate `answers` → `event_participations FOR UPDATE` (`id ASC`) → insert `event_participations` → insert `attendee_applications` → insert `attendee_application_answers` → insert `outbox_events` (leaf).
  - `API-21` / `API-24` (`submit_proposal` / `edit_pending_proposal`): `API-21` holds `events FOR UPDATE` and `API-24` holds `events FOR SHARE` (which already blocks concurrent `API-128` `events FOR UPDATE`) → read active `event_intake_questions` & validate `attendee_fallback_answers` → `event_participations` → `speaker_submissions FOR UPDATE` → `speaker_submission_fallbacks FOR UPDATE`.
  - `API-41` (`admin_reject` + `activate_fallback`): `events FOR UPDATE` → `event_participations FOR UPDATE` (`id ASC`) → `speaker_submissions FOR UPDATE` → `speaker_submission_fallbacks FOR UPDATE` → `users FOR SHARE` (`id ASC`) → insert `event_participations` + `attendee_applications` + materialize `attendee_application_answers` → update `speaker_submission_fallbacks` → insert `outbox_events` (leaf).
- **Strict PII, email, CSP, & OWASP CSV safety invariants:**
  1. Never include `attendee_application_answers` or `intake_answers` in public endpoints (`API-14`, `API-15`, `API-16`, `API-76`), `outbox_events.payload`, email templates, or operational `tracing` logs.
  2. When Wave 2 `API-92` (`roster.csv`) is present, pass **both** dynamic intake question column headers and serialized answer cells through `format_csv_cell` (prefixing `'` before RFC 4180 quoting whenever raw or leading-ignorable-trimmed text starts with `=`, `+`, `-`, `@`, `\t`, or `\r`, stripping `\0`, and normalizing CR/LF to `' '`).
  3. Respect `config/production.yaml` CSP `style-src 'self'`: emit zero inline `style={{ ... }}` attributes across all new/updated React components; place any intake builder/form CSS classes in `frontend/src/styles/global.css`.
- **Concurrent workspace file note:** Re-read `migration/src/lib.rs`, `deploy/postgres/harden.sql`, `src/app.rs`, `src/models/mod.rs`, `src/services/{events,participation,waitlist,speaker_submissions}.rs`, `src/controllers/admin_events.rs`, `src/views/{events,registrations}.rs`, `frontend/src/types/api.ts`, and `frontend/src/pages/admin/{AdminEventDetailPage,AdminRegistrationDetailPage}.tsx` right before editing so `v1.10` capacity/extra-slot changes and any landed Wave 2/3/4 changes remain intact.
- Future verification commands before completion: `cargo fmt --all`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `npm.cmd --prefix frontend run lint`, `npm.cmd --prefix frontend test`, and `npm.cmd --prefix frontend run build`.

---

## 1. Verified baseline and scope

Inspected on 2026-11-18. Recheck before implementation.

| Existing file | Verified current behavior |
|---|---|
| `migration/src/m20261401_000001_attendee_applications.rs` & `src/models/attendee_applications.rs` (lines 13–124) | `attendee_applications` stores only single free-text `reason` (`10..=1000` chars); `Model::find_map_by_participation_ids` batch-loads applications by `participation_id`. |
| `migration/src/m20261701_000001_waitlist_and_speaker_fallback.rs` (lines 73–116) & `src/models/speaker_submission_fallbacks.rs` | `speaker_submission_fallbacks` stores `attendee_reason` (`10..=1000` chars) with `intent_status IN ('requested','cancelled','superseded_approved','activated','unavailable')` and no structured intake answers. |
| `deploy/postgres/harden.sql` (lines 7–29) & `src/app.rs` (lines 157–194) | `app_runtime` has `DELETE` revoked on domain tables (`events` draft delete + `outbox_events`/`email_notifications` purge are the only runtime `DELETE`s); `App::truncate` truncates child tables before parents. |
| `src/services/events.rs` (lines 555–565, 850–953) & `src/views/events.rs` (lines 89–179, 253–274) | `events::delete` (`API-33`) calls `Entity::delete_by_id(g.event.id)` on `draft` events; `get_for_viewer` (`API-15`) builds `EventWithContext` → `EventView` (flattened into `AdminEventView`). |
| `src/services/participation.rs` (lines 342–481, 1300–1436, 1523–1690, 1841–2031) & `src/services/waitlist.rs` (lines 521–653, 761–850) | `apply_in_tx_with_outbox` (`API-17`) and `waitlist::join_in_tx` (`API-65`) lock `events FOR UPDATE` then `event_participations FOR UPDATE`; `list_mine_with_applications` (`API-18`), `list_attendees_v14` (`API-36`), `admin_list_applications` (`API-52`), and `waitlist::admin_list` (`API-66`) batch-load applications without N+1 queries. |
| `src/services/speaker_submissions.rs` (lines 230–330, 399–760, 1073–1365) & `src/views/speaker_submissions.rs` (lines 147–227, 662–735) | `submit_proposal` (`API-21`) and `edit_pending_proposal` (`API-24`) manage `speaker_submission_fallbacks`; `admin_reject` (`API-41`) calls `activate_fallback` (`lines 1267–1365`) to insert `attendee_applications` without rechecking `registration_closes_at` (`ADR-034`). Note: `SpeakerSubmissionView` top-level keys are locked by unit test at line 697, while `AttendeeFallbackView` is nested under `attendee_fallback`. |
| `src/errors.rs` (lines 13–320, 449–688) & `src/extractors/valid_json.rs` (lines 208–316) | `AppError::ValidationFailed` maps to `400 validation_failed`; `clean_single_line` strips control chars, trims whitespace, and rejects `\0` with `NUL_MARKER`. |
| `frontend/src/components/events/RegistrationApplicationModal.tsx` & `frontend/src/pages/public/EventDetailPage.tsx` (lines 203–284) | Renders only `<TextareaField id="registration-reason" />`; on `409 event_full` (`waitlist_available: true`), switches `applyMode` in place from `'apply'` to `'waitlist'` keeping modal state. |
| `frontend/src/components/submissions/SubmissionForm.tsx` (lines 226–270), `ApplyToSpeakPage.tsx`, & `MySubmissionDetailPage.tsx` | Renders `attendee_fallback_requested` checkbox + `attendee_fallback_reason` textarea inside `"Dự phòng tham dự"`. |
| `frontend/src/pages/admin/{AdminEventDetailPage,AdminEventFormPage,AdminRegistrationDetailPage,AdminRegistrationsQueuePage}.tsx` | No intake question builder yet; `AdminRegistrationDetailPage.tsx` (lines 308–366) displays only `registration.application.reason`. |

### Proposed product defaults (for user review)

1. **Assigned API IDs (`API-127..128`):**
   - **`API-127`**: `GET /api/v1/admin/events/{event_id}/intake-questions`
   - **`API-128`**: `PUT /api/v1/admin/events/{event_id}/intake-questions`
   - Plus additive `intake_questions` on `API-15` (`EventView` / `AdminEventView`), additive `answers` on `API-17`, `API-65`, `API-18/19`, `API-36`, `API-50..53`, `API-66/67/69`, additive `attendee_fallback_answers` / `attendee_fallback.answers` on `API-21..25`, `API-39..41`, and cross-feature hooks for Wave 2 `API-91` (clone) and `API-92` (`roster.csv`).
2. **Existing free-text `reason` (`10..=1000` chars) stays intact alongside custom `intake_questions`:** Events with `0` active intake questions behave 100% identically to today; events with `1..=10` active intake questions collect both the core `reason` and structured `answers`.
3. **Workshop prerequisite semantics on `field_type = 'boolean'`:**
   - When `field_type == 'boolean'` and `is_required == true`, the field acts as a **mandatory prerequisite / acknowledgment checkbox** (like HTML `<input type="checkbox" required>`, e.g., *"Tôi xác nhận mang laptop cài sẵn Rust 1.95 & Docker"*): `value` **must** be `true` (`false`, `null`, or omitted fails with `400 validation_failed` `prerequisite_required`).
   - When `field_type == 'boolean'` and `is_required == false`, it is an optional checkbox (`true`, `false`, or omitted).
   - For mandatory two-way `"Có" | "Không"` questions where `"Không"` is an acceptable answer (e.g., *"Bạn có ăn chay không?"*), organizers use `single_select` with options `["Có", "Không"]` (guided directly by an inline hint in the Admin builder).
4. **Live-event `field_type` immutability via automatic archive-and-replace (`API-128`):** Updating `label`, `help_text`, `is_required`, `display_order`, or `options` on an existing active question updates it in place; changing `field_type` on a question that already has `>= 1` answer in `attendee_application_answers` (or `>= 1` `requested` speaker fallback answer) automatically archives the existing question row (`status = 'archived'`) and inserts a new active question row with a fresh `pid`, preserving 100% type consistency on historical answers.
5. **`422 invalid_intake_questions` vs `400 validation_failed` split:** Unknown, foreign, or newly archived `question_id`s return `422 Unprocessable Entity` (`invalid_intake_questions`) so the SPA can automatically re-fetch `EventView` and refresh the form schema without losing the user's typed `reason` and valid answers, while per-field value errors on active questions return standard `400 validation_failed` keyed under `answers.<question_pid>` (or `attendee_fallback_answers.<question_pid>`).

---

## 2. Database schema, privileges, and domain invariants

### 2.1. Additive migration (`add_event_intake_questions`)

Generate via `cargo loco generate migration add_event_intake_questions` (no manual `BEGIN`/`COMMIT`):

```sql
SET LOCAL lock_timeout = '5s';

-- 1. Per-event intake question definitions (archived in place, never physically deleted)
CREATE TABLE event_intake_questions (
  id            BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
  pid           UUID NOT NULL,
  event_id      BIGINT NULL REFERENCES events(id) ON DELETE SET NULL,
  event_pid     UUID NOT NULL,
  label         VARCHAR(200) NOT NULL,
  help_text     VARCHAR(300) NULL,
  field_type    VARCHAR(24) NOT NULL,
  options       TEXT[] NOT NULL DEFAULT '{}'::text[],
  is_required   BOOLEAN NOT NULL DEFAULT false,
  display_order SMALLINT NOT NULL DEFAULT 0,
  status        VARCHAR(16) NOT NULL DEFAULT 'active',
  created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
  CONSTRAINT uq_event_intake_questions_pid UNIQUE (pid),
  CONSTRAINT ck_event_intake_questions_label
    CHECK (char_length(btrim(label)) BETWEEN 1 AND 200),
  CONSTRAINT ck_event_intake_questions_help_text
    CHECK (help_text IS NULL OR char_length(btrim(help_text)) BETWEEN 1 AND 300),
  CONSTRAINT ck_event_intake_questions_field_type
    CHECK (field_type IN ('short_text', 'single_select', 'multi_select', 'boolean')),
  CONSTRAINT ck_event_intake_questions_status
    CHECK (status IN ('active', 'archived')),
  CONSTRAINT ck_event_intake_questions_event_status_pair
    CHECK ((status = 'active' AND event_id IS NOT NULL) OR status = 'archived'),
  CONSTRAINT ck_event_intake_questions_options
    CHECK (
      array_position(options, NULL) IS NULL
      AND (
        (field_type IN ('single_select', 'multi_select') AND cardinality(options) BETWEEN 2 AND 20)
        OR (field_type IN ('short_text', 'boolean') AND cardinality(options) = 0)
      )
    ),
  CONSTRAINT ck_event_intake_questions_display_order
    CHECK (display_order BETWEEN 0 AND 99)
);

-- Unpredicated leading `event_id` index serves both `API-15` / `API-127` reads AND PostgreSQL's
-- `ON DELETE SET NULL` RI trigger on `events` without sequential scans.
CREATE INDEX ix_event_intake_questions_event_order
  ON event_intake_questions (event_id, status, display_order ASC, id ASC);

CREATE INDEX ix_event_intake_questions_event_pid
  ON event_intake_questions (event_pid, id ASC);

-- 2. Immutable typed attendee application answers (1 row per answered question)
CREATE TABLE attendee_application_answers (
  id             BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
  application_id BIGINT NOT NULL REFERENCES attendee_applications(id) ON DELETE RESTRICT,
  question_id    BIGINT NOT NULL REFERENCES event_intake_questions(id) ON DELETE RESTRICT,
  answer_text    VARCHAR(500) NULL,
  answer_options TEXT[] NULL,
  answer_bool    BOOLEAN NULL,
  created_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
  CONSTRAINT uq_attendee_application_answers_app_question UNIQUE (application_id, question_id),
  CONSTRAINT ck_attendee_application_answers_value_shape CHECK (
    (
      answer_text IS NOT NULL
      AND char_length(btrim(answer_text)) BETWEEN 1 AND 500
      AND answer_options IS NULL
      AND answer_bool IS NULL
    )
    OR (
      answer_text IS NULL
      AND answer_options IS NOT NULL
      AND cardinality(answer_options) BETWEEN 1 AND 20
      AND array_position(answer_options, NULL) IS NULL
      AND answer_bool IS NULL
    )
    OR (
      answer_text IS NULL
      AND answer_options IS NULL
      AND answer_bool IS NOT NULL
    )
  )
);

CREATE INDEX ix_attendee_application_answers_question
  ON attendee_application_answers (question_id);

-- 3. Speaker attendee-fallback pre-validated answers (materialized into attendee_application_answers on API-41)
ALTER TABLE speaker_submission_fallbacks
  ADD COLUMN intake_answers JSONB NOT NULL DEFAULT '[]'::jsonb;

ALTER TABLE speaker_submission_fallbacks
  ADD CONSTRAINT ck_speaker_submission_fallbacks_intake_answers_array
    CHECK (jsonb_typeof(intake_answers) = 'array') NOT VALID;
ALTER TABLE speaker_submission_fallbacks
  VALIDATE CONSTRAINT ck_speaker_submission_fallbacks_intake_answers_array;
```

Dev-only `down` begins with `SET LOCAL lock_timeout = '5s';` and drops `ck_speaker_submission_fallbacks_intake_answers_array`, `speaker_submission_fallbacks.intake_answers`, `attendee_application_answers`, and `event_intake_questions` in reverse dependency order.

### 2.2. `deploy/postgres/harden.sql`, `tests/queue/db_roles.rs`, & `App::truncate`

1. **`deploy/postgres/harden.sql`:**
   ```sql
   -- Wave 4 (Finding 29): per-event intake questions are archived in place, never deleted;
   -- submitted attendee application answers are immutable append-only records.
   GRANT SELECT, INSERT, UPDATE ON event_intake_questions TO app_runtime;
   REVOKE DELETE ON event_intake_questions FROM app_runtime;
   GRANT SELECT, INSERT ON attendee_application_answers TO app_runtime;
   REVOKE UPDATE, DELETE ON attendee_application_answers FROM app_runtime;
   GRANT USAGE, SELECT ON SEQUENCE event_intake_questions_id_seq, attendee_application_answers_id_seq TO app_runtime;
   ```
2. **`tests/queue/db_roles.rs`:** Assert `app_runtime` succeeds on `SELECT/INSERT/UPDATE event_intake_questions` and `SELECT/INSERT attendee_application_answers`, and fails with `permission denied` on `DELETE FROM event_intake_questions`, `UPDATE attendee_application_answers`, and `DELETE FROM attendee_application_answers`.
3. **`src/app.rs` (`App::truncate`):**
   - Place `truncate_table(&ctx.db, attendee_application_answers::Entity).await?;` immediately **before** `attendee_applications::Entity`.
   - Place `truncate_table(&ctx.db, event_intake_questions::Entity).await?;` immediately **before** `events::Entity` (and after `attendee_application_answers::Entity`).

### 2.3. `API-33` Draft-Delete Archival & `API-128` Live Editing Rules

1. **`API-33` (`services::events::delete`, `src/services/events.rs:555-565`):**
   - Because `ck_event_intake_questions_event_status_pair` requires `status = 'archived'` whenever `event_id IS NULL`, `DELETE FROM events` on a `draft` event that still has `status = 'active'` questions would trip `23514` if left solely to `ON DELETE SET NULL`.
   - Inside `events::delete`'s transaction after verifying `g.status == EventStatus::Draft` and **before** `Entity::delete_by_id(g.event.id).exec(&tx).await?`, call `models::event_intake_questions::Model::archive_for_draft_delete(&tx, g.event.id).await?`:
     ```sql
     UPDATE event_intake_questions
        SET status = 'archived',
            event_id = NULL,
            updated_at = now()
      WHERE event_id = $1::bigint
     ```
   - Zero `DELETE` statements execute against `event_intake_questions`, `event_pid` remains permanently recorded on the archived rows, and `DELETE FROM events` succeeds cleanly under `app_runtime`.

2. **`API-128` (`PUT /api/v1/admin/events/{event_id}/intake-questions`) declarative reconciliation:**
   - Maximum active questions per event: `MAX_ACTIVE_INTAKE_QUESTIONS: usize = 10`.
   - Option limits: `2..=20` options for `single_select` / `multi_select`, each `1..=120` single-line chars (`clean_single_line`), case-insensitively unique (`trimmed.to_lowercase()`); `0` options for `short_text` / `boolean`.
   - Response-count lock & check (`find_response_counts_for_questions`):
     - Compute `answer_count` from `attendee_application_answers WHERE question_id = ANY($ids) GROUP BY question_id` plus `pending_fallback_count` from `speaker_submission_fallbacks f JOIN speaker_submissions s ON s.id = f.submission_id JOIN event_participations p ON p.id = s.participation_id WHERE p.event_id = $event_id AND f.intent_status = 'requested'` inspecting `f.intake_answers`.
     - Let `has_responses = answer_count > 0 || pending_fallback_count > 0`.
   - For each submitted item at index `idx` (`display_order = idx as i16`):
     - `id: None` → `INSERT` new `active` `event_intake_questions` row (`pid = Uuid::new_v4()`, `event_id = Some(event.id)`, `event_pid = event.pid`).
     - `id: Some(pid)` matching an `active` row on `event.id`:
       - If `existing.field_type == item.field_type` **or** `!has_responses`: `UPDATE` `existing` in place (`label`, `help_text`, `field_type`, `options`, `is_required`, `display_order = idx`, `updated_at = now()`).
       - If `existing.field_type != item.field_type` **and** `has_responses`: `UPDATE existing SET status = 'archived', updated_at = now()` (keeping its original `field_type` and `options` untouched for historical answers), and `INSERT` a new `active` row with a fresh `pid` at `display_order = idx`!
     - `id: Some(pid)` not found among `active` rows of `event.id` → abort transaction with `422 invalid_intake_questions`.
   - Any previously `active` row on `event.id` not referenced (and not already archived above) → `UPDATE SET status = 'archived', updated_at = now()`.

### 2.4. Typed Answer Storage, Speaker Fallback Lifecycle (`API-21/24` → `API-41`), & Validation Mapping

| `field_type` | Accepted JSON `value` on input | Populated column in `attendee_application_answers` | Serialized JSON `value` in `ApplicationAnswerView` |
|---|---|---|---|
| `short_text` | `string` (`clean_single_line`, `1..=500` chars; `""`/`null`/absent allowed only if `!is_required`) | `answer_text = Some(cleaned)` | `"Đại học Bách Khoa TP.HCM"` |
| `single_select` | `string` (exact member of `question.options`; `""`/`null`/absent allowed only if `!is_required`) | `answer_options = Some(vec![selected])` | `"Intermediate"` |
| `multi_select` | `string[]` (`1..=20` exact members of `question.options`, deduplicated in `question.options` order; `[]`/`null`/absent allowed only if `!is_required`) | `answer_options = Some(selected_vec)` | `["Rust", "Docker"]` |
| `boolean` | `bool` (`true` required when `is_required == true`; `true`/`false`/`null`/absent allowed when `!is_required`) | `answer_bool = Some(b)` (omitted/`null` when `!is_required` inserts no row) | `true` / `false` |

Speaker fallback JSONB & `API-41` (`activate_fallback`) resilience contract:
1. On `API-21` (`submit_proposal`) and `API-24` (`edit_pending_proposal`):
   - Stored element shape in `speaker_submission_fallbacks.intake_answers`:
     ```rust
     #[derive(Debug, Clone, Serialize, Deserialize)]
     pub struct StoredFallbackAnswer {
         pub question_id: i64,
         pub question_pid: Uuid,
         pub field_type: String,
         pub answer_text: Option<String>,
         pub answer_options: Option<Vec<String>>,
         pub answer_bool: Option<bool>,
     }
     ```
   - When `attendee_fallback_requested` is `false` (or omitted on `API-21`): non-empty `attendee_fallback_answers` fails with `400 validation_failed` on `attendee_fallback_answers` (`not_allowed`).
   - When `attendee_fallback_requested == Some(true)` on `API-21` or when newly opting in on `API-24` (`existing` absent or `cancelled`): validate `attendee_fallback_answers.unwrap_or_default()` against active `event_intake_questions` (`attendee_fallback_answers.<question_pid>` field prefix).
   - When `existing` on `API-24` is already `intent_status == 'requested'`:
     - `attendee_fallback_answers == None` (key omitted in `PATCH`): keep `existing.intake_answers` unchanged without re-validating (so speakers editing `topic_title` or `speaker_bio` are never blocked if an Admin added new intake questions mid-event).
     - `attendee_fallback_answers == Some(list)`: validate `list` against current active `event_intake_questions` and replace `existing.intake_answers`.
2. On `API-41` (`admin_reject` → `activate_fallback`, `src/services/speaker_submissions.rs:1334-1364`):
   - When `activate_fallback` creates an `attendee_applications` row (`CreatedPending` or `CreatedWaitlisted`), call `attendee_application_answers::Model::materialize_from_fallback(&tx, application.id, event.pid, &fallback.intake_answers).await?`:
     - Parses `Vec<StoredFallbackAnswer>` from `fallback.intake_answers` (if empty, `0` queries).
     - Loads matching `event_intake_questions` rows `WHERE id = ANY($q_ids) AND event_pid = $event_pid` (**both `active` and `archived`**!).
     - Inserts every answer whose `question_id` exists on `event_pid` and matches the value shape (`ON CONFLICT (application_id, question_id) DO NOTHING`), **even if the Admin archived that question or added new `is_required` questions after `API-21`** (grandfathering `is_required` identically to `ADR-034`'s `registration_closes_at` grandfathering). `API-41` rejection **never** fails due to mid-event question edits!

### 2.5. Cross-Feature Hooks (`API-91`, `API-92`, & Wave 4 Finding 23 `co_organizer`)

1. **Wave 2 Plan 9 — Event Cloning (`API-91`):**
   - Implement `event_intake_questions::Model::clone_active_for_event(tx: &DatabaseTransaction, source_event_id: i64, target_event_id: i64, target_event_pid: Uuid) -> Result<usize, AppError>`: copies only `status = 'active'` rows ordered by `(display_order ASC, id ASC)` with fresh `Uuid::new_v4()` `pid`s, `event_id = Some(target_event_id)`, `event_pid = target_event_pid`, and `status = 'active'` (copying `0` archived questions and `0` answers).
   - Wire directly into `services::events::clone_event` inside the same `begin_locking_tx` transaction if `API-91` has landed; otherwise unit/DB-test `clone_active_for_event` so `API-91` invokes it in one line on merge.
2. **Wave 2 Plan 10 — Venue Security CSV Roster Export (`API-92`):**
   - Implement OWASP-hardened CSV cell/header helper `format_intake_csv_columns` (reusing `views::roster_csv::format_csv_cell` when `API-92` is present, or providing `format_csv_cell` in `src/views/intake_questions.rs`):
     - Appends up to `10` dynamic columns to `roster.csv` for the event's `active` `event_intake_questions` (`display_order ASC, id ASC`), batch-loading `attendee_application_answers` for all roster `application_id`s in **1 query**.
     - Disambiguates identical active labels (`"<label> (#2)"`) and passes **every dynamic header cell and every answer cell** (`short_text` string, `single_select` option, `multi_select` `"; "`-joined string, `boolean` `"true"`/`"false"`, speaker/unanswered `""`) through OWASP formula-injection escaping (`'` prefix before RFC 4180 quoting on raw or leading-ignorable-trimmed `=`, `+`, `-`, `@`, `\t`, `\r`; `\0` stripped; CR/LF normalized to `' '`).
3. **Wave 4 Finding 23 — Scoped Event Staff (`co_organizer`):**
   - Isolate authorization checks behind `policies::can_view_event_intake_questions` (`API-127`: global `Admin`, plus event-scoped `co_organizer` when `event_staff_assignments` is present; denies `check_in_staff`) and `policies::can_manage_events` (`API-128`: global active `Admin` only).

---

## 3. HTTP API contracts (`API-127..128` + additive extensions)

### 3.1. Endpoint summary

| ID | Method & Path | Auth | Request Body | Success Response | Error Responses |
|---|---|---|---|---|---|
| **`API-127`** | `GET /api/v1/admin/events/{event_id}/intake-questions` | `RequireAdmin` (+ `co_organizer` when Finding 23 present) | — | `200 OK` (`Cache-Control: no-store`) `{ event_id, max_active_questions: 10, active: [AdminIntakeQuestionView], archived: [AdminIntakeQuestionView] }` | `401`, `403`, `404 not_found` |
| **`API-128`** | `PUT /api/v1/admin/events/{event_id}/intake-questions` | `RequireAdmin` | `ValidJson<PutIntakeQuestionsParams>` (`{ questions: [UpsertIntakeQuestionItem] }`, `0..=10` items) | `200 OK` (`Cache-Control: no-store`) `{ event_id, max_active_questions: 10, active, archived }` | `400 invalid_request`, `400 validation_failed` (`too_many_questions`, `label`, `help_text`, `invalid_field_type`, `options`, `duplicate_option`, `duplicate_question_id`, `contains_nul`), `401`, `403`, `404 not_found`, `409 invalid_state_transition` (`completed`/`cancelled`), `422 invalid_intake_questions`, `503` (`55P03`) |

### 3.2. `API-127` & `API-128` Wire Shapes

- **`API-128` Request (`PUT /api/v1/admin/events/{event_id}/intake-questions`):**
  ```json
  {
    "questions": [
      {
        "id": "3f2e0000-0000-4000-8000-000000000010",
        "label": "Trình độ Rust hiện tại của bạn",
        "help_text": "Giúp giảng viên điều chỉnh tốc độ phần thực hành Tokio.",
        "field_type": "single_select",
        "options": ["Beginner", "Intermediate", "Advanced"],
        "is_required": true
      },
      {
        "id": null,
        "label": "Tôi xác nhận mang theo laptop đã cài sẵn Rust 1.95 & Docker",
        "help_text": "Phòng lab không có máy dự phòng.",
        "field_type": "boolean",
        "options": [],
        "is_required": true
      }
    ]
  }
  ```
- **`API-127` & `API-128` Response (`200 OK`):**
  ```json
  {
    "event_id": "3f2e0000-0000-4000-8000-000000000001",
    "max_active_questions": 10,
    "active": [
      {
        "id": "3f2e0000-0000-4000-8000-000000000010",
        "label": "Trình độ Rust hiện tại của bạn",
        "help_text": "Giúp giảng viên điều chỉnh tốc độ phần thực hành Tokio.",
        "field_type": "single_select",
        "options": ["Beginner", "Intermediate", "Advanced"],
        "is_required": true,
        "display_order": 0,
        "status": "active",
        "answer_count": 14,
        "can_change_type": false,
        "created_at": "2026-11-18T02:00:00Z",
        "updated_at": "2026-11-18T02:05:00Z"
      }
    ],
    "archived": []
  }
  ```

### 3.3. Additive Extensions to Existing Endpoints & Error Contract

1. **`API-15` (`EventView` & `AdminEventView` on `API-31/32/34/35/91`):**
   - Adds `"intake_questions": [ { "id", "label", "help_text", "field_type", "options", "is_required", "display_order" } ]` (`active` questions ordered by `display_order ASC, id ASC`; defaults to `[]` via `.with_intake_questions(...)` builder on `EventView` & `AdminEventView` so existing `EventView::new` / `AdminEventView::new` callers and unit tests remain backward-compatible). `EventSummaryView` (`API-14`, `API-30`) is unchanged.
2. **`API-17` (`POST /events/{event_id}/registrations`) & `API-65` (`POST /events/{event_id}/waitlist`):**
   - Adds optional `"answers": [ { "question_id": "<uuid>", "value": <string | string[] | boolean | null> } ]` (defaults to `[]` when omitted).
3. **`API-21` (`POST /events/{event_id}/speaker-submissions`) & `API-24` (`PATCH /me/speaker-submissions/{id}`):**
   - Adds optional `"attendee_fallback_answers": [ { "question_id": "<uuid>", "value": ... } ]` (`Vec<IntakeAnswerInput>` on `API-21` defaulting to `[]`; `Option<Vec<IntakeAnswerInput>>` on `API-24` where `None` preserves existing `requested` fallback answers).
   - `AttendeeFallbackView` (`API-21..25`, `API-39..41`) gains `"answers": [ApplicationAnswerView]` (`AttendeeFallbackSummaryView` on `API-38` stays summary-only without private answers).
4. **`API-17/18/19/20` (`RegistrationView`), `API-36` (`AttendeeView`), `API-50..53` & `API-67/69` (`AdminRegistrationView`), `API-66` (`WaitlistItemView`):**
   - `MyRegistrationApplicationView`, `AdminApplicationDetailView`, and `WaitlistItemView` gain `"answers": [ { "question_id", "label", "field_type", "is_required", "status", "value" } ]`, batch-loaded in **1 SQL query** across all `application_id`s on paginated/row-based endpoints (`API-18`, `API-19`, `API-36`, `API-52`, `API-53`, `API-65` re-read, `API-66`, `API-67`, `API-69`) and `[]` when none.
   - Direct view constructors that bypass `MyApplicationRow` / `AdminApplicationRow`—specifically `controllers::registrations::register` (`API-17`, line 99) and `controllers::registrations::cancel` (`API-20`, line 148) calling `RegistrationView::new(...)`, plus `controllers::admin_registrations::{approve, reject}` (`API-50/51`, lines 97 & 123) calling `AdminRegistrationView::from_outcome(...)`—must load `application.answers` via `attendee_application_answers::Model::find_views_by_application_ids(&ctx.db, &[app.id])` and attach them (e.g. `.with_answers(answers)`) so `201` apply and `200` cancel/approve/reject responses never drop submitted intake answers.
5. **`AppError::InvalidIntakeQuestions` (`422 Unprocessable Entity`):**
   - Added to `src/errors.rs`:
     - `status()` → `StatusCode::UNPROCESSABLE_ENTITY` (`422`)
     - `code()` → `"invalid_intake_questions"`
     - `description()` → `"Bộ câu hỏi đăng ký không hợp lệ hoặc vừa được cập nhật. Vui lòng kiểm tra lại biểu mẫu."`
     - `errors` → `{ "question_ids": ["<uuid>", ...] }`

---

## 4. Frontend UX contract

1. **Shared Dynamic Intake Components (`frontend/src/components/events/`):**
   - **`IntakeQuestionsFields.tsx`**:
     - Renders `short_text` (`<TextInput maxLength={500}>`), `single_select` (`<SelectField>` with `"-- Chọn một phương án --"`), `multi_select` (`<fieldset>` + `<legend>` checkbox group), and `boolean` (checkbox row with `*` indicator when `is_required`), wiring `aria-invalid`, `aria-describedby`, and `role="alert"` error messages under `${errorKeyPrefix}${q.id}`.
   - **`ApplicationAnswersList.tsx`**:
     - Renders `ApplicationAnswerView[]` cleanly with badges for `boolean` (`"Đã xác nhận"` / `"Không"`), `single_select`, and `multi_select` pills, wrapped text for `short_text`, and a subtle `"Câu hỏi đã lưu trữ"` badge when `ans.status === 'archived'`.
2. **Attendee Registration & Waitlist Modal (`RegistrationApplicationModal.tsx` & `EventDetailPage.tsx`):**
   - Renders `<IntakeQuestionsFields questions={event.intake_questions ?? []} errorKeyPrefix="answers." />` below `registration-reason`.
   - Preserves both `reason` and `answers` across `409 event_full` ↔ `409 event_not_full` mode switches (`apply` ↔ `waitlist`).
   - On `422 invalid_intake_questions`: calls `loadEvent()` in `EventDetailPage.tsx`, keeps the modal open with `reason` and matching `answers` intact, and displays an `<Alert tone="warning">` prompting the user to review the refreshed questions.
3. **Speaker Attendee Fallback (`SubmissionForm.tsx`, `ApplyToSpeakPage.tsx`, `MySubmissionDetailPage.tsx`, `FallbackStatus.tsx`):**
   - Inside `"Dự phòng tham dự"`, when `fallbackRequested` is checked and `(intakeQuestions?.length ?? 0) > 0`, renders `<IntakeQuestionsFields errorKeyPrefix="attendee_fallback_answers." />`.
   - On `MySubmissionDetailPage.tsx` (`API-24`), pre-fills initial values from `submission.attendee_fallback?.answers` and omits `attendee_fallback_answers` from the `PATCH` body unless fallback answers were edited or `fallbackRequested` was newly enabled.
   - `FallbackStatus.tsx` renders `<ApplicationAnswersList>` when `fallback.answers?.length > 0`.
4. **Admin Question Builder & Review Surfaces (`EventIntakeQuestionsCard.tsx`, `AdminEventDetailPage.tsx`, `AdminEventFormPage.tsx`, `AdminRegistrationDetailPage.tsx`, `AdminRegistrationsQueuePage.tsx`):**
   - **`EventIntakeQuestionsCard.tsx`** (rendered in a new `"Câu hỏi đăng ký"` tab on `AdminEventDetailPage.tsx`, auto-activated via `?tab=intake-questions`, with a shortcut link on `AdminEventFormPage.tsx` in edit mode):
     - Supports adding up to `10` active questions (`N / 10`), 1-click workshop preset templates (*Xác nhận laptop/môi trường*, *Trình độ kinh nghiệm*, *Trường học / Công ty*), option list editing (`2..=20` items), Move Up / Move Down reordering, `is_required` toggle (explaining prerequisite `true` enforcement for `boolean`), inline notice when changing `field_type` on a question with `answer_count > 0` (archive old + create new), collapsible `"Câu hỏi đã lưu trữ"` list, and atomic save via `API-128`.
   - **`AdminRegistrationDetailPage.tsx`**: renders `<ApplicationAnswersList>` inside a `"Câu trả lời câu hỏi đăng ký"` section right below `Lý do tham gia sự kiện`.
   - **`AdminEventDetailPage.tsx` (`attendees` table) & `AdminRegistrationsQueuePage.tsx`**: shows a compact `Badge` (`"+N câu trả lời"`) beneath the truncated `reason` preview when `application.answers.length > 0`; `MyParticipationsPage.tsx` (`registrations` tab) renders the owner's submitted answers beneath `Lý do tham gia`.

---

## 5. File and interface map

| File | Planned change |
|---|---|
| `migration/src/m20261118_*_add_event_intake_questions.rs` (generated) & `migration/src/lib.rs` | Create `event_intake_questions` and `attendee_application_answers` tables + indexes + `CHECK` constraints; add `speaker_submission_fallbacks.intake_answers` JSONB column + array `CHECK`. |
| `deploy/postgres/harden.sql` & `tests/queue/db_roles.rs` | Grant `SELECT, INSERT, UPDATE` (revoke `DELETE`) on `event_intake_questions` and `SELECT, INSERT` (revoke `UPDATE, DELETE`) on `attendee_application_answers` for `app_runtime`; add live role tests. |
| `src/app.rs` & `src/models/mod.rs` | Register `event_intake_questions` and `attendee_application_answers` models; add child-first `truncate_table` calls in `App::truncate`. |
| `src/models/_entities/{event_intake_questions,attendee_application_answers,speaker_submission_fallbacks}.rs` | Regenerate via `cargo loco db entities`. |
| `src/models/event_intake_questions.rs` (new) | `IntakeFieldType`, `IntakeQuestionStatus`, `UpsertIntakeQuestionInput`, `Model::find_active_for_event`, `Model::list_for_admin_builder`, `Model::replace_for_event_in_tx` (`API-128` declarative upsert/reorder/archive + live `field_type` archive-and-replace), `Model::archive_for_draft_delete` (`API-33`), `Model::clone_active_for_event` (`API-91`), and `validate_submission_answers`. |
| `src/models/attendee_application_answers.rs` (new) | `IntakeAnswerInput`, `ValidatedAnswer`, `StoredFallbackAnswer`, `AnswerWithQuestionRow`, `Model::insert_batch_in_tx`, `Model::materialize_from_fallback` (`API-41`), and `Model::find_views_by_application_ids` (1-query `JOIN` batch loader). |
| `src/errors.rs` | Add `AppError::InvalidIntakeQuestions { question_ids: Vec<Uuid> }` (`422 invalid_intake_questions`) + constraint mappings + unit test. |
| `src/views/intake_questions.rs` (new, exported in `src/views/mod.rs`) | `IntakeQuestionView`, `AdminIntakeQuestionView`, `AdminIntakeQuestionsResponse`, `ApplicationAnswerView`, and OWASP CSV cell/header formatter (`format_intake_csv_columns`) for `API-92`. |
| `src/views/{events,registrations,waitlist,speaker_submissions}.rs` | Add `intake_questions` to `EventView`/`AdminEventView`; add `answers` to `MyRegistrationApplicationView`, `AdminApplicationDetailView`, `WaitlistItemView`, and `AttendeeFallbackView`. |
| `src/services/{events,participation,waitlist,speaker_submissions}.rs` | Wire `archive_for_draft_delete` in `events::delete` (`API-33`), `get_intake_questions` / `put_intake_questions` (`API-127..128`), `intake_questions` load in `get_for_viewer` (`API-15`), `clone_active_for_event` in `clone_event` (`API-91` hook), answer validation + insert in `apply` (`API-17`), `join` (`API-65`), `submit_proposal` (`API-21`), `edit_pending_proposal` (`API-24`), fallback materialization in `activate_fallback` (`API-41`), and 1-query batch answer loading in `API-18/19/36/50..53/66/67/69`. |
| `src/controllers/{admin_events,events,registrations,speaker_submissions,admin_registrations,admin_waitlist}.rs` | Add `GET /{event_id}/intake-questions` (`API-127`) and `PUT /{event_id}/intake-questions` (`API-128`) in `admin_events`; wire `answers` / `attendee_fallback_answers` DTO fields, including hydrating `answers` on direct `RegistrationView::new(...)` callers (`API-17` `register`, `API-20` `cancel`) and `AdminRegistrationView::from_outcome(...)` callers (`API-50` `approve`, `API-51` `reject`). |
| `tests/requests/event_intake_questions.rs` & `tests/requests/mod.rs` | End-to-end integration tests for `API-127..128`, `API-15`, `API-17`, `API-20`, `API-65`, `API-21/24` → `API-41`, `API-33` draft delete, `API-18/19/36/50..53` zero-N+1 batch reads, `422` vs `400` validation, privacy checks, and `API-91`/`API-92` hooks. |
| `frontend/src/types/api.ts`, `frontend/src/lib/{errors,validation}.ts`, `frontend/src/styles/global.css` | Add TypeScript interfaces (`IntakeFieldType`, `IntakeQuestionView`, `AdminIntakeQuestionView`, `IntakeAnswerPayload`, `ApplicationAnswerView`), `invalid_intake_questions` error message, `validateIntakeAnswers`, and CSP-safe intake builder/form CSS classes in `global.css`. |
| `frontend/src/components/events/{IntakeQuestionsFields,ApplicationAnswersList,RegistrationApplicationModal}.tsx` & `frontend/src/components/submissions/{SubmissionForm,FallbackStatus}.tsx` | Dynamic form controls, answer badges/lists, modal `event_full` state preservation, and speaker fallback answer inputs. |
| `frontend/src/components/admin/EventIntakeQuestionsCard.tsx` & `frontend/src/pages/{public/EventDetailPage,me/ApplyToSpeakPage,me/MySubmissionDetailPage,me/MyParticipationsPage,admin/AdminEventDetailPage,admin/AdminEventFormPage,admin/AdminRegistrationDetailPage,admin/AdminRegistrationsQueuePage}.tsx` | Admin question builder UI + presets, `422` live schema reload, and answer display across owner and Admin pages + Vitest tests. |

---

## 6. Implementation tasks

### Task 1: Schema migration, PostgreSQL `harden.sql` privileges, `App::truncate`, and core models

**Files:**
- Create: `migration/src/m20261118_*_add_event_intake_questions.rs`, `src/models/event_intake_questions.rs`, `src/models/attendee_application_answers.rs`, `src/views/intake_questions.rs`
- Modify: `migration/src/lib.rs`, `deploy/postgres/harden.sql`, `tests/queue/db_roles.rs`, `src/app.rs`, `src/models/mod.rs`, `src/views/mod.rs`, `src/errors.rs`

- [ ] **Step 1: Generate migration & entities** via `cargo loco generate migration add_event_intake_questions`, write the raw SQL schema from §2.1, apply `cargo loco db migrate` and `cargo loco db entities`, and update `deploy/postgres/harden.sql` + `App::truncate`.
- [ ] **Step 2: Write failing unit & DB role tests** covering:
  - DB `CHECK` constraints (`ck_event_intake_questions_event_status_pair`, `ck_event_intake_questions_options` rejecting `< 2` / `> 20` select options, non-empty options on `short_text`/`boolean`, and `NULL` array elements; `ck_attendee_application_answers_value_shape`; `ck_speaker_submission_fallbacks_intake_answers_array`).
  - `tests/queue/db_roles.rs`: `app_runtime` blocked from `DELETE` on `event_intake_questions` and `UPDATE`/`DELETE` on `attendee_application_answers`.
  - Unit tests for `validate_submission_answers` (`short_text` `1..=500` + `\0` rejection, `single_select` / `multi_select` option membership & deduplication, `boolean` `is_required == true` requiring `true` vs optional `false`, `422` on unknown/archived `question_id`s) and `format_intake_csv_columns` against OWASP formula-injection payloads (`=1+1`, `  +cmd|...`, `\t@SUM`, `\r-2`, embedded `\r\n`, `\0`, duplicate headers).
- [ ] **Step 3: Implement `event_intake_questions`, `attendee_application_answers`, `AppError::InvalidIntakeQuestions` (`422`), and `views::intake_questions`.**
- [ ] **Step 4: Run `cargo test --lib` and `cargo test --test mod queue::db_roles`** and verify green.

### Task 2: Admin Question Builder endpoints (`API-127..128`), `API-15` public view, `API-33` draft-delete archival, & `API-91`/`API-92` hooks

**Files:**
- Modify: `src/services/events.rs`, `src/controllers/admin_events.rs`, `src/controllers/events.rs`, `src/views/events.rs` (plus `src/views/roster_csv.rs` if `API-92` is present)
- Create: `tests/requests/event_intake_questions.rs` (registered in `tests/requests/mod.rs`)

- [ ] **Step 1: Write failing integration tests** in `tests/requests/event_intake_questions.rs`:
  1. **Authz & precedence:** unauthenticated → `401`, regular user → `403`, unknown `event_id` → `404` on `API-127..128`; `completed`/`cancelled` event on `API-128` → `409 invalid_state_transition`.
  2. **Declarative CRUD & limits (`API-127..128`):** create up to `10` questions across all 4 `field_type`s (`11`th rejected with `400 too_many_questions`), reorder via array position, omit a question to archive it (`status = "archived"`), and verify `API-15` (`EventView`) exposes only `active` questions in `display_order` without `answer_count`.
  3. **Live-event `field_type` immutability:** once a question has an answer, changing `label`/`help_text`/`options`/`is_required` preserves its `pid`, whereas changing `field_type` archives the old `pid` (`can_change_type: false`) and mints a new active `pid`.
  4. **`API-33` draft deletion safety:** creating + archiving questions on a `draft` event and calling `DELETE /api/v1/admin/events/{id}` returns `204 No Content`, detaching all questions cleanly to `(status = 'archived', event_id = NULL, event_pid = <draft_pid>)`.
  5. **Clone (`API-91`) & CSV (`API-92`) compatibility:** verify `clone_active_for_event` copies only `active` questions with fresh `pid`s and zero answers (and test via `POST /clone` / `GET /roster.csv` if Wave 2 endpoints are present).
- [ ] **Step 2: Implement `API-127..128`, `API-15` `intake_questions`, `API-33` `archive_for_draft_delete`, and `API-91`/`API-92` hooks.**
- [ ] **Step 3: Run `cargo test --test mod requests::event_intake_questions` and `cargo test --test mod requests::events_write`** and verify green.

### Task 3: Intake validation on `API-17`, `API-65`, `API-21/24`, fallback materialization on `API-41`, & 1-query batch reads on `API-17..20/36/50..53/66`

**Files:**
- Modify: `src/services/{participation,waitlist,speaker_submissions}.rs`, `src/controllers/{registrations,speaker_submissions,admin_registrations,admin_waitlist,admin_events}.rs`, `src/views/{registrations,waitlist,speaker_submissions}.rs`, `tests/requests/event_intake_questions.rs`

- [ ] **Step 1: Write failing integration tests** covering:
  1. **`API-17` (`apply`), `API-20` (`cancel`), & `API-65` (`join_waitlist`):**
     - Events without questions still accept `{ "reason": "..." }` with `"answers"` omitted.
     - Required `short_text`, `single_select`, `multi_select`, and `boolean` (`true` required!) enforce `400 validation_failed` (`answers.<question_pid>`), invalid select options fail with `400`, and unknown/archived/other-event `question_id`s fail with `422 invalid_intake_questions`.
     - Direct `RegistrationView::new(...)` responses on `API-17` (`201 Created`) and `API-20` (`200 OK` cancel) include `application.answers` (never dropping submitted intake answers).
     - Draft `event_id` with bogus `question_id` still returns `404 not_found` (zero draft existence leak).
  2. **Speaker fallback (`API-21` / `API-24` → `API-41`):**
     - Opting into `attendee_fallback_requested: true` validates `attendee_fallback_answers`; `PATCH` (`API-24`) editing `topic_title` with `attendee_fallback_answers` omitted preserves stored fallback answers even after an Admin adds a new required question.
     - Rejecting the talk via `API-41` (`admin_reject`) activates the fallback (`pending` or `waitlisted`) and materializes `attendee_application_answers`—and **still succeeds (`200 OK`)** even when an Admin archived a question or added a new required question between `API-21` and `API-41`!
  3. **Batch loading & strict privacy:**
     - `API-18`, `API-19`, `API-36`, `API-50..53`, and `API-66` return structured `answers` (including historical `"status": "archived"` questions); non-owners calling `API-19` get `404`; `API-15`, `API-16`, `outbox_events.payload`, and delivered emails contain **zero** answer strings.
- [ ] **Step 2: Implement validation, persistence, fallback materialization, and 1-query batch answer hydration across services, views, and controllers.**
- [ ] **Step 3: Run `cargo test --test mod requests::`** and verify all existing and new request suites pass.

### Task 4: Frontend Question Builder, Dynamic Intake Forms, & Answer Review Views

**Files:**
- Create: `frontend/src/components/events/IntakeQuestionsFields.tsx`, `frontend/src/components/events/ApplicationAnswersList.tsx`, `frontend/src/components/admin/EventIntakeQuestionsCard.tsx` (+ `.test.tsx` suites)
- Modify: `frontend/src/types/api.ts`, `frontend/src/lib/{errors,validation}.ts`, `frontend/src/styles/global.css`, `frontend/src/components/events/RegistrationApplicationModal.tsx`, `frontend/src/components/submissions/{SubmissionForm,FallbackStatus}.tsx`, `frontend/src/pages/{public/EventDetailPage,me/ApplyToSpeakPage,me/MySubmissionDetailPage,me/MyParticipationsPage,admin/AdminEventDetailPage,admin/AdminEventFormPage,admin/AdminRegistrationDetailPage,admin/AdminRegistrationsQueuePage}.tsx`

- [ ] **Step 1: Write failing Vitest tests** covering:
  1. `IntakeQuestionsFields` & `RegistrationApplicationModal`: renders all 4 `field_type`s, blocks unchecked required `boolean` prerequisites client-side, submits `{ reason, answers }`, preserves typed `answers` across `409 event_full` mode-switching to waitlist, and reloads questions on `422 invalid_intake_questions`.
  2. `SubmissionForm` & `MySubmissionDetailPage`: validates `attendee_fallback_answers` when fallback is checked, pre-fills existing fallback answers on edit, and omits `attendee_fallback_answers` on `PATCH` when untouched.
  3. `EventIntakeQuestionsCard` & `AdminRegistrationDetailPage`: adds/reorders/archives questions up to `10`, applies workshop presets, surfaces the archive-and-replace notice when changing `field_type` on answered questions, and renders `ApplicationAnswersList` (including archived-question badges) on registration detail.
- [ ] **Step 2: Implement TypeScript types, validators, `global.css` rules, intake components, Admin builder tab, and review answer views.**
- [ ] **Step 3: Run full backend & frontend verification gates:**
  - `cargo fmt --all -- --check`
  - `cargo clippy --all-targets -- -D warnings`
  - `cargo test`
  - `npm.cmd --prefix frontend run lint`
  - `npm.cmd --prefix frontend test`
  - `npm.cmd --prefix frontend run build`

---

## 7. Completion criteria & review questions for user

Before authorizing implementation, please confirm if these defaults look right:

1. **Mandatory prerequisite checkbox behavior (`field_type = 'boolean'` + `is_required = true`):** Requires `value === true` (`false` is rejected with `prerequisite_required`), making workshop prerequisites like *"Tôi xác nhận mang laptop cài sẵn Rust & Docker"* directly enforceable, while mandatory `"Có" | "Không"` survey questions where `"Không"` is valid use `single_select` (`["Có", "Không"]`). Confirm?
2. **Live-event `field_type` archive-and-replace (`API-128`) & speaker fallback grandfathering (`API-41`):** Changing `field_type` on an already-answered question archives the old question (`pid`) and creates a new question (`pid`), and `API-41` speaker rejection never fails even if Admins edited or archived intake questions after the speaker submitted their talk. Confirm?
3. **Cap of `10` active intake questions per event (`options` `2..=20` for select types, `500` chars max for `short_text`):** Keeps registration forms fast on mobile and `roster.csv` spreadsheets clean. Keep these bounds?
