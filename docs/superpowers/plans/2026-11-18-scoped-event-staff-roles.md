# Scoped Event Staff Roles: Door Check-In Volunteers and Co-Organizers Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.
>
> **Execution boundary:** This document is a plan only. Do not implement code, run migrations, install dependencies, commit, or deploy until the user reviews this plan and explicitly authorizes execution. Resolve available equivalents of the template's skill names (and execute `modern-web-guidance` first before writing frontend HTML/CSS/TSX) when implementation is requested. Do not modify `docs/SYSTEM_DESIGN.md`, `docs/superpowers/2026-11-17-feature-recommendations.md`, `install.ps1`, or any other plan during planning.

**Goal:** Enable global Admins to delegate least-privilege, per-event staff capabilities—**Door Check-In Volunteers (`check_in_staff`)** and **Co-Organizers (`co_organizer`)**—without promoting volunteers or partner chapter leads to global `admin`, eliminating cross-event PII exposure and platform-wide blast radius (`OWASP API5`).

**Architecture:**
1. **Preserve `ADR-017` (`users.role` stays strictly `'user' | 'admin'`):** Add an `event_staff_assignments` table (`event_id BIGINT NULL REFERENCES events(id) ON DELETE SET NULL`, immutable `event_pid UUID NOT NULL`, `user_id REFERENCES users(id) ON DELETE RESTRICT`, `staff_role IN ('check_in_staff', 'co_organizer')`, `status IN ('active', 'revoked')`) with `CHECK ((event_id IS NOT NULL) OR (status = 'revoked'))`, partial unique index `uq_event_staff_active ON (event_id, user_id) WHERE status = 'active' AND event_id IS NOT NULL`, `REVOKE DELETE ON event_staff_assignments FROM app_runtime;` in `deploy/postgres/harden.sql`, pre-delete retirement in `events::delete` (`API-33`), and child-first truncation in `App::truncate`.
2. **Two-Tier Event-Scoped Capability Enforcement & Runtime Eligibility:** Require every assigned staff user to satisfy `users.status = 'active'` **and** `users.email_verified_at IS NOT NULL` (`users.role = 'user'`) both when granted (`API-114` -> `409 staff_user_ineligible`) and **at runtime on every scoped staff request** (extractor + locked DB recheck). Under the deadlock-free global lock order (`events FOR UPDATE` -> `event_participations FOR UPDATE` -> detail table -> `event_staff_assignments FOR SHARE` -> `users FOR SHARE`), `check_in_staff` receives **only** `API-116` (`GET /api/v1/me/staff-events`, zero `online_url`) and `API-71..72` check-in admission/history (plus Wave 4 Finding 30 `API-129..130`) on their assigned `event_id` (disallowing self-check-in of their own ticket). `co_organizer` adds event-scoped read/review of registrations (`API-36`, `API-50..53`, Wave 3 `API-111`), waitlist (`API-66..69`), speaker proposals/schedules (`API-38..42`, `API-73`, Wave 2 `API-92..94`), announcements (Wave 3 `API-102..103`), and feedback (`API-82..83`) strictly for their assigned `event_id` while preserving 100% of self-review/self-approve `403` guards (`actor.id != applicant_user_id`).
3. **Admin Roster Management (`API-113..115`) & Scoped Staff Portal UX (`API-116`, `API-15`):** Expose global-Admin staff management endpoints (`API-113` list active/historical, `API-114` assign/upgrade/downgrade with Wave 2 `admin_audit_logs` hook, `API-115` in-place revoke), `/api/v1/me/staff-events` (`API-116`), and additive `viewer.staff_role` on `API-15`. Gate `/admin/check-in` with `<RequireEventStaffOrAdmin>`, load events from `API-116` for scoped staff vs `API-30` for global Admins, surface `"Cổng Check-in / Đồng tổ chức"` in `AppShell.tsx` when `staffEventsCount > 0`, and add a global-Admin-only `"Nhân sự sự kiện"` tab on `AdminEventDetailPage.tsx`.

**Tech Stack:** Existing Rust 1.95.0, Loco 1.3.1, Axum 0.8, SeaORM 2.0, PostgreSQL 17, React 19, TypeScript, Vite, Vitest, and Testing Library. Zero new Rust crates, zero new npm packages, zero new background workers.

**Spec:** Wave 4 Finding 23 (board `#64` Rank #1 / `#68`, addressing `docs/SYSTEM_DESIGN.md` §1.2 *"đồng tổ chức"*, `ADR-017`, `ADR-019`, `ADR-022`, and `OWASP API5`) and sections 1–6 below. Assigned API IDs: **`API-113..116`**, plus scoped authorization extensions on `API-71..72`, `API-36`, `API-38..42`, `API-50..53`, `API-66..69`, `API-73`, `API-82..83` (and hooks for `API-92..94`, `API-102..103`, `API-111`, `API-129..130`) and additive `viewer.staff_role` on `API-15`. Baseline references: `src/authz/{mod,policies}.rs`, `src/extractors/current_user.rs`, `src/controllers/{admin_check_ins,admin_events,admin_registrations,admin_waitlist,admin_speaker_submissions,admin_feedback,events}.rs`, `src/models/event_check_ins.rs`, `src/services/{events,participation,waitlist,speaker_submissions,submission_files,feedback}.rs`, `deploy/postgres/harden.sql`, `src/app.rs`, `AGENTS.md`, and `.claude/skills/loco/{SKILL,doctrine}.md`. All new contracts in this document are **Proposed / Pending review**.

---

## Global constraints

- Follow `AGENTS.md`, `.claude/skills/loco/SKILL.md`, and `.claude/skills/loco/doctrine.md`.
- **“Generate, then edit.”** Generate scaffolding via:
  - `cargo loco generate migration add_event_staff_assignments`
  - `cargo loco generate controller event_staff --api`
  Register the migration at `// inject-above` in `migration/src/lib.rs`, wire routes in `src/app.rs`, run `cargo loco db migrate` and `cargo loco db entities`, and never hand-edit `src/models/_entities/` or already-applied migrations.
- **“Use the batteries.”** Add zero Rust crates and zero npm packages. Reuse `RequireAdmin`, `CurrentUser`, `OptionalUser`, `ValidJson`, `OptionalValidJson`, `ValidQuery`, `PageParams`, `begin_locking_tx` (`SET LOCAL lock_timeout = '3s'`), `fetch_page`, `AppSettings`, `Modal`, `Card`, `Badge`, `Alert`, and `Pagination`.
- **“Fat model, slim controller.”** Place `EventStaffRole` / `StaffAssignmentStatus` parsing, `Validatable` / `before_save` invariants, active/historical roster queries, `FOR SHARE` / `FOR UPDATE` row lock finders, and `API-33` draft retirement SQL on `src/models/event_staff_assignments.rs`; keep multi-aggregate locking, cross-event filter validation, and audit orchestration in `src/services/event_staff.rs`; keep HTTP controllers thin.
- **Hard security, concurrency & domain invariants (CRITICAL):**
  1. **`ADR-017` binary global role preserved:** `users.role` (`src/authz/mod.rs::Role`) remains strictly `'user' | 'admin'`. Global `RequireAdmin` continues to gate event `create`/`update`/`delete`/`publish`/`cancel` (`API-30..35`), event staff management (`API-113..115`), user administration (`API-43..46`, `API-49`, `API-57`, `API-77`), email monitor/manual dispatch (`API-37`, `API-47..48`, `API-98..101`), global policies (`API-62..63`), system health (`API-96`), and Admin audit logs (`API-97`).
  2. **`REVOKE DELETE` & `API-33` draft-delete safety:** `deploy/postgres/harden.sql` enforces `REVOKE DELETE ON event_staff_assignments FROM app_runtime;`. Storing nullable `event_id BIGINT NULL REFERENCES events(id) ON DELETE SET NULL` alongside immutable `event_pid UUID NOT NULL` with `CHECK ((event_id IS NOT NULL) OR (status = 'revoked'))` allows `events::delete` (`API-33`) to transition any draft event's staff rows to `status = 'revoked'`, `event_id = NULL` before `DELETE FROM events` executes—requiring zero `DELETE` privilege on `event_staff_assignments` while preserving full `event_pid` audit provenance. `App::truncate` (`src/app.rs`) truncates `event_staff_assignments` before `events` and `users`.
  3. **Dual-stage staff eligibility (`active` + `email_verified_at IS NOT NULL`):**
     - **Assign time (`API-114`):** Target user must exist (`404 user_not_found`), have `role == 'user'`, `status == 'active'`, and `email_verified_at IS NOT NULL` (`409 staff_user_ineligible` with `errors.reason = "not_active" | "email_not_verified" | "already_global_admin"` otherwise).
     - **Runtime (every scoped request):** Both the `StaffOrAdmin` extractor and every service/model method re-verify `user.status == 'active'` **and** `user.email_verified_at.is_some()` alongside `event_staff_assignments.status == 'active'`. Suspending (`API-45`), deactivating (`API-90`), or revoking (`API-115`) a user immediately cuts off scoped staff access without requiring cascade edits on other tables.
  4. **Deadlock-free canonical global lock order (`docs/SYSTEM_DESIGN.md` §5.6):**
     `events FOR UPDATE` -> `event_participations FOR UPDATE` -> detail table (`attendee_applications` / `speaker_submissions` / `speaker_submission_fallbacks` / `speaker_submission_files`) -> `event_staff_assignments` (`FOR UPDATE` on staff mutations/draft delete; `FOR SHARE` on scoped staff writes) -> `users FOR SHARE` (`ORDER BY id ASC`, deduplicated) -> leaf inserts (`event_tickets`, `event_check_ins`, `outbox_events`, `admin_audit_logs`).
  5. **Strict cross-event isolation & single-item `event_id` resolution:**
     - Cross-event list endpoints without `{event_id}` in the path (`API-38`, `API-52`, `API-66`): if `actor.role != Role::Admin`, first verify the caller holds at least one active, eligible `co_organizer` assignment (`403 forbidden` otherwise, preserving all existing non-Admin `403` tests when `?event_id=` is omitted); then require `event_id` query parameter (`400 validation_failed` with code `event_id_required` if omitted) and verify active `co_organizer` assignment on that exact `event.id` (`403 forbidden` if unassigned; `404 not_found` if missing or `draft`). A `co_organizer` can **never** enumerate or list rows from unassigned events.
     - Single-item routes without `{event_id}` in the path (`API-50/51/53` `/admin/registrations/{registration_id}*`, `API-67/69` `/admin/waitlist/{registration_id}*`, `API-39..42/73` `/admin/speaker-submissions/{id}*`): first verify non-Admin caller holds at least one active `co_organizer` assignment (`403 forbidden` otherwise, preventing UUID probing by plain users or `check_in_staff`), resolve `event_id` from the target `event_participations` row (`404 not_found` if missing or `draft`), and enforce active `co_organizer` scope on `part.event_id` (`403 forbidden` if assigned only to a different event).
  6. **Two-party self-review & self-check-in prohibition:**
     - `co_organizer` inherits 100% of existing `actor.id != applicant_user_id` self-review/self-promote/self-slide-approval `403` guards across `API-40/41/73`, `API-50/51`, `API-67..69`, and Wave 3 `API-111`.
     - **Self-check-in disallowed for non-Admin staff (`API-71` & Wave 4 `API-130`):** When `actor.role != Role::Admin` and `actor.id == ticket_owner_id`, `event_check_ins::Model::admit` rejects admission with `403 cannot_check_in_own_ticket` so a volunteer or co-organizer holding an attendee/speaker ticket cannot self-certify door attendance (preserving verifiable attendance integrity for `API-77` no-show metrics and Wave 4 Finding 27 `API-125` certificates, while keeping solo global `Admin` behavior unchanged).
  7. **Zero `online_url` leakage & draft secrecy (`ADR-022`, `design §7.10`):**
     - `API-116` (`StaffEventSummaryView`) omits `online_url` at the Rust struct level (`StaffLocationView`).
     - `policies::can_view_online_url` stays unchanged (`is_admin || attendee/registered || speaker/approved`): neither `check_in_staff` nor `co_organizer` receives `events.online_url` by virtue of staff assignment alone.
     - `draft` events remain visible strictly to global Admins (`404 not_found` on `API-15` and excluded from `API-116` until published).
  8. **Strict CSP compliance (`style-src 'self'`):** Zero inline `style={{ ... }}` attributes in any new or modified `.tsx` file; all layout/badge/table rules live in CSS files (`frontend/src/styles/global.css` / `check-in.css`).
- Future verification commands before completion: `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `npm.cmd --prefix frontend run lint`, `npm.cmd --prefix frontend test`, and `npm.cmd --prefix frontend run build`.

---

## 1. Verified baseline and scope

Inspected on 2026-11-18. Recheck before implementation.

| Existing file | Verified current behavior |
|---|---|
| `src/authz/mod.rs` (lines 12–89) & `migration/src/m20261303_000001_transition_user_roles.rs` | Defines global `Role { User, Admin }` (`ck_users_role CHECK (role IN ('user', 'admin'))`) and `Actor { id, pid, role, status }`. |
| `src/authz/policies.rs` (lines 38–183, 225–234) | Hardcodes `Role::Admin` in `can_manage_events`, `can_view_attendees`, `can_review_submissions`, `can_review_submission`, `can_review_attendee_applications`, `can_review_attendee_application`, `can_manage_waitlist`, `can_promote_waitlist_entry`, `can_reject_waitlist_entry`, `can_download_submission_file`, and `can_approve_slide_sharing`. |
| `src/extractors/current_user.rs` (lines 18–86) | Defines `CurrentUser` (checks `tv == user.token_version` and `status != Suspended`, without checking `email_verified_at`), `OptionalUser`, and `RequireAdmin` (`actor.role == Role::Admin`). |
| `src/controllers/admin_check_ins.rs` (lines 122–181) & `src/models/event_check_ins.rs` (lines 358–596) | `API-71` (`create`) and `API-72` (`index`) require `RequireAdmin`; `admit_with_receipt_at` checks `actor.role != Role::Admin` (lines 371, 437) and locks `events FOR UPDATE` -> `event_participations FOR UPDATE` -> detail `FOR UPDATE` -> `users FOR SHARE`. |
| `src/controllers/admin_events.rs` (lines 376–468) & `src/services/events.rs` (lines 551–565, 850–953) | `events::delete` (`API-33`) hard-deletes `draft` events; `attendees` (`API-36`) and `promote_next` (`API-68`) require `RequireAdmin`; `get_for_viewer` (`API-15`) computes `EventWithContext` without `viewer_staff_role`. |
| `src/controllers/{admin_registrations,admin_waitlist,admin_speaker_submissions,admin_feedback}.rs` | Require `RequireAdmin` on `API-50..53`, `API-66..67, 69`, `API-38..42, 73`, and `API-82..83`. |
| `src/services/{participation,waitlist,speaker_submissions,submission_files,feedback}.rs` | `lock_application_for_review` (`participation.rs:518`), `admin_approve`/`admin_reject`/`admin_update_schedule_and_sharing` (`speaker_submissions.rs:920, 1073, 1855`), `presign_download_for_admin` (`submission_files.rs:1127`), and `admin_event_feedback_*` (`feedback.rs:623, 809`) enforce `Role::Admin`. |
| `src/views/events.rs` (lines 80–179) & `tests/requests/{events_read,registrations_read}.rs` | `ViewerView` has `{ participation, can_manage, can_join_waitlist }`; `events_read.rs:235-260` and `registrations_read.rs:838-870` assert exact `serde_json::json!` keys on `body["viewer"]`. |
| `deploy/postgres/harden.sql` & `tests/queue/db_roles.rs` & `src/app.rs` (lines 157–194) | Revokes `DELETE` on append-only/soft-retired tables for `app_runtime`, tests live Postgres 17 role isolation, and truncates child tables before `events` and `users`. |
| `frontend/src/{App,context/AuthContext,components/layout/Guards,components/layout/AppShell,pages/admin/AdminCheckInPage,pages/admin/AdminEventDetailPage}.tsx` | `/admin/check-in` is gated behind `<RequireAdmin>` and loads events exclusively from `API-30` (`/api/v1/admin/events`); `AppShell.tsx` has a minor legacy inline `style={{ minWidth: 0 }}` at line 179 and shows Admin nav only to `isAdmin`. |

### Complete Two-Tier Capability & Route Authorization Matrix

| Endpoint / Surface | Global `admin` | Event `co_organizer` (assigned `event_id`, non-draft) | Event `check_in_staff` (assigned `event_id`, non-draft) | Unassigned Staff / Plain `user` |
|---|---|---|---|---|
| `API-113..115` `/api/v1/admin/events/{event_id}/staff*` | **Allow** (all statuses incl. `draft` on `113`/`115`; `draft`/`published` on `114`) | `403 forbidden` | `403 forbidden` | `403 forbidden` |
| `API-116` `GET /api/v1/me/staff-events` | `200` (`data: []`) | **Allow** (active non-draft assignments, zero `online_url`) | **Allow** (active non-draft assignments, zero `online_url`, `null` queue counts) | `200` (`data: []`) |
| `API-15` `GET /api/v1/events/{event_id}` | **Allow** (`can_manage: true`, `staff_role: null`, `online_url` visible) | **Allow** non-draft (`can_manage: false`, `staff_role: "co_organizer"`, `online_url: null` unless confirmed participant) | **Allow** non-draft (`can_manage: false`, `staff_role: "check_in_staff"`, `online_url: null` unless confirmed participant) | Public non-draft (`staff_role: null`) |
| `API-71` `POST /api/v1/admin/events/{event_id}/check-ins` | **Allow** | **Allow** (`403 cannot_check_in_own_ticket` on own ticket) | **Allow** (`403 cannot_check_in_own_ticket` on own ticket) | `403 forbidden` |
| `API-72` `GET /api/v1/admin/events/{event_id}/check-ins` | **Allow** | **Allow** (zero emails in response) | **Allow** (zero emails in response) | `403 forbidden` |
| Wave 4 `API-129..130` `check-in-pack` & `check-ins/sync` *(hook)* | **Allow** | **Allow** (`403` on own ticket in sync) | **Allow** (`403` on own ticket in sync) | `403 forbidden` |
| `API-36` `GET /api/v1/admin/events/{event_id}/registrations` | **Allow** | **Allow** (includes attendee emails & check-in status) | `403 forbidden` | `403 forbidden` |
| `API-52` `GET /api/v1/admin/registrations` | **Allow** (`event_id` optional) | **Allow ONLY with `?event_id=<assigned>`** (`400 event_id_required` if omitted; `403` if other event) | `403 forbidden` | `403 forbidden` |
| `API-50, 51, 53` `/api/v1/admin/registrations/{registration_id}*` | **Allow** (`403` self-review on `50/51`) | **Allow** when `part.event_id == assigned` (`403` if other event or self-review) | `403 forbidden` | `403 forbidden` |
| `API-66` `GET /api/v1/admin/waitlist` | **Allow** (`event_id` optional) | **Allow ONLY with `?event_id=<assigned>`** (`400 event_id_required` if omitted; `403` if other event) | `403 forbidden` | `403 forbidden` |
| `API-67, 69` `/api/v1/admin/waitlist/{registration_id}/{promote,reject}` | **Allow** (`403` self-action) | **Allow** when `part.event_id == assigned` (`403` if other event or self-action) | `403 forbidden` | `403 forbidden` |
| `API-68` `POST /api/v1/admin/events/{event_id}/waitlist/promote-next` | **Allow** (`403` if self in batch) | **Allow** (`403` if other event or self in batch) | `403 forbidden` | `403 forbidden` |
| `API-38` `GET /api/v1/admin/speaker-submissions` | **Allow** (`event_id` optional) | **Allow ONLY with `?event_id=<assigned>`** (`400 event_id_required` if omitted; `403` if other event) | `403 forbidden` | `403 forbidden` |
| `API-39..42, 73` `/api/v1/admin/speaker-submissions/{id}*` | **Allow** (`403` self-review / self-slide-approve) | **Allow** when `part.event_id == assigned` (`403` if other event or self-review / self-slide-approve) | `403 forbidden` | `403 forbidden` |
| `API-82..83` `/api/v1/admin/events/{event_id}/feedback*` | **Allow** | **Allow** | `403 forbidden` | `403 forbidden` |
| Wave 2 `API-92..94` (`roster.csv`, speaker `revoke`/`request-changes`), Wave 3 `API-102..103` (`announcements`) & `API-111` (`batch-review`), Wave 4 `API-127` (`GET .../intake-questions`) *(hooks)* | **Allow** | **Allow** via `require_event_organizer_access[_in_tx]` (`403` self-review preserved; `PUT` `API-128` stays global `RequireAdmin`) | `403 forbidden` | `403 forbidden` |
| `API-30..35` (event list/create/edit/delete/publish/cancel), `API-37, 43..49, 57, 62..63, 77, 84..85, 91, 96..101` | **Allow** | `403 forbidden` | `403 forbidden` | `403 forbidden` |

### Proposed product defaults (for user review)

1. **API numbering (`API-113..116`):** Following `API-01..83` (live workspace), `API-84..101` (Wave 2 + Finding 14), and `API-102..112` (Wave 3 Plans 15–22), this plan allocates **`API-113..116`** with zero overlap.
2. **In-place role upgrade/downgrade (`API-114`) vs historical revocation (`API-115`):** Calling `API-114` for a user who already holds an `active` row on the same event updates `staff_role` and `granted_by` in place (`200 OK`, recording `previous_staff_role` in `admin_audit_logs`), whereas revoking (`API-115`) transitions `status = 'revoked'` in place and any future re-grant inserts a new `active` row (`201 Created`) so prior revocation history remains intact.
3. **Per-event active staff cap (`max_active_staff_per_event = 50`):** Prevents accidental unbounded staff table growth on a single event (`409 staff_limit_reached`, configurable in `settings.event_staff`).
4. **Two-person check-in rule for scoped staff (`403 cannot_check_in_own_ticket`):** Volunteers (`check_in_staff`) and `co_organizer`s who also hold an attendee/speaker ticket for the event must have their QR ticket scanned by another staff member or global Admin at the door so venue attendance records (`API-77` and Wave 4 `API-125` certificates) cannot be self-minted remotely.

---

## 2. Database, lock-ordering, and authorization contracts

### 2.1. Schema migration (`add_event_staff_assignments`)

Forward-only raw SQL migration (no manual `BEGIN`/`COMMIT`; `NOSUPERUSER` `app_owner` compatible):

```sql
SET LOCAL lock_timeout = '5s';

CREATE TABLE event_staff_assignments (
  id         BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
  pid        UUID NOT NULL,
  event_id   BIGINT NULL REFERENCES events(id) ON DELETE SET NULL,
  event_pid  UUID NOT NULL,
  user_id    BIGINT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  staff_role VARCHAR(24) NOT NULL,
  status     VARCHAR(16) NOT NULL,
  granted_by BIGINT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  revoked_by BIGINT NULL REFERENCES users(id) ON DELETE RESTRICT,
  revoked_at TIMESTAMPTZ NULL,
  created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  CONSTRAINT uq_event_staff_assignments_pid UNIQUE (pid),
  CONSTRAINT ck_event_staff_assignments_role CHECK (
    staff_role IN ('check_in_staff', 'co_organizer')
  ),
  CONSTRAINT ck_event_staff_assignments_status CHECK (
    status IN ('active', 'revoked')
  ),
  CONSTRAINT ck_event_staff_assignments_event_link CHECK (
    (event_id IS NOT NULL) OR (status = 'revoked')
  ),
  CONSTRAINT ck_event_staff_assignments_revoked_fields CHECK (
    (status = 'revoked') = (revoked_at IS NOT NULL)
    AND (status = 'revoked') = (revoked_by IS NOT NULL)
  )
);

-- At most one active assignment per (event_id, user_id); historical 'revoked' rows can coexist.
CREATE UNIQUE INDEX uq_event_staff_active
  ON event_staff_assignments (event_id, user_id)
  WHERE status = 'active' AND event_id IS NOT NULL;

-- Powers API-116 (/api/v1/me/staff-events) and fast runtime active-co_organizer existence checks.
CREATE INDEX ix_event_staff_user_active
  ON event_staff_assignments (user_id, created_at DESC, id DESC)
  WHERE status = 'active' AND event_id IS NOT NULL;

-- Powers API-113 (/api/v1/admin/events/{event_id}/staff) AND indexes ON DELETE SET NULL FK on events(id).
CREATE INDEX ix_event_staff_event_history
  ON event_staff_assignments (event_id, created_at DESC, id DESC)
  WHERE event_id IS NOT NULL;

-- Preserves fast event-history lookup by immutable UUID even after API-33 draft deletion.
CREATE INDEX ix_event_staff_event_pid
  ON event_staff_assignments (event_pid, created_at DESC, id DESC);

-- FK B-tree indexes for ON DELETE RESTRICT parent checks on users(id).
CREATE INDEX ix_event_staff_user_id
  ON event_staff_assignments (user_id);

CREATE INDEX ix_event_staff_granted_by
  ON event_staff_assignments (granted_by);

CREATE INDEX ix_event_staff_revoked_by
  ON event_staff_assignments (revoked_by)
  WHERE revoked_by IS NOT NULL;

-- Cross-plan integration: if Wave 2 Plan 11's admin_audit_logs table already exists,
-- add 'event.staff_assigned' and 'event.staff_revoked' (target_type = 'event') to its allowlists.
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
```

Dev-only `down` migration:
```sql
SET LOCAL lock_timeout = '5s';

DO $$
BEGIN
  IF to_regclass('public.admin_audit_logs') IS NOT NULL
     AND NOT EXISTS (
       SELECT 1 FROM admin_audit_logs
        WHERE action IN ('event.staff_assigned', 'event.staff_revoked')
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
        'waitlist.promoted',
        'policy.email_ownership_updated'
      )
    ) NOT VALID;
    ALTER TABLE admin_audit_logs VALIDATE CONSTRAINT ck_admin_audit_logs_action;

    ALTER TABLE admin_audit_logs DROP CONSTRAINT IF EXISTS ck_admin_audit_logs_action_target_pair;
    ALTER TABLE admin_audit_logs ADD CONSTRAINT ck_admin_audit_logs_action_target_pair CHECK (
      (action IN ('user.role_changed', 'user.suspended', 'user.reactivated', 'user.verified_by_admin') AND target_type = 'user')
      OR (action IN ('event.published', 'event.cancelled', 'event.draft_deleted') AND target_type = 'event')
      OR (action = 'waitlist.promoted' AND target_type = 'registration')
      OR (action = 'policy.email_ownership_updated' AND target_type = 'policy')
    ) NOT VALID;
    ALTER TABLE admin_audit_logs VALIDATE CONSTRAINT ck_admin_audit_logs_action_target_pair;
  END IF;
END
$$;

DROP TABLE IF EXISTS event_staff_assignments;
```

Required companion updates:
1. **`deploy/postgres/harden.sql`:**
   ```sql
   -- Wave 4 (Finding 23): scoped event staff assignments are revoked in place, never physically deleted.
   REVOKE DELETE ON event_staff_assignments FROM app_runtime;
   ```
2. **`src/services/events.rs::delete` (`API-33`):**
   Acquire `FOR UPDATE` on any `event_staff_assignments` rows for `event.id` right after `events::Model::find_by_pid_for_update` (before `users FOR SHARE`), and after verifying `can_manage_events` + `g.status == EventStatus::Draft`, retire and unlink them before `events::Entity::delete_by_id`:
   ```sql
   UPDATE event_staff_assignments
      SET status = 'revoked',
          revoked_at = COALESCE(revoked_at, now()),
          revoked_by = COALESCE(revoked_by, $2::bigint),
          event_id = NULL,
          updated_at = now()
    WHERE event_id = $1::bigint
   ```
   Using `COALESCE` preserves original `revoked_at`/`revoked_by` on rows that were already revoked via `API-115` while cleanly revoking any still-`active` draft assignments so `ck_event_staff_assignments_event_link` holds when `event_id` becomes `NULL`.
3. **`src/app.rs` (`App::truncate`):**
   Call `truncate_table(&ctx.db, event_staff_assignments::Entity).await?;` **before** `events::Entity` and `users::Entity`.

### 2.2. Canonical global lock order & deadlock-freedom proof

```mermaid
flowchart LR
    E["1. events FOR UPDATE"] --> P["2. event_participations FOR UPDATE (id ASC)"]
    P --> D["3. Detail table FOR UPDATE (attendee_applications / speaker_submissions / fallbacks / files)"]
    D --> S["4. event_staff_assignments (FOR SHARE on scoped action; FOR UPDATE on grant/revoke/draft-delete)"]
    S --> U["5. users FOR SHARE (id ASC, deduplicated)"]
    U --> L["6. Leaf inserts (event_tickets / event_check_ins / outbox_events / admin_audit_logs)"]
```

Every write path traverses this exact DAG left-to-right with zero backward edges:
1. **`API-114` (`assign_or_update_staff`)**: Pre-lookup `target_user.id` unlocked -> `events FOR UPDATE` -> `event_staff_assignments FOR UPDATE` (`WHERE event_id = $1 AND user_id = $2 AND status = 'active'`) -> `users FOR SHARE` (`sorted_unique_pair(admin.id, target_user.id)`) -> insert/update `event_staff_assignments` (parent `events` & `users` locks already held, so PostgreSQL `FOR KEY SHARE` FK checks acquire zero new table locks) -> optional `admin_audit_logs` insert.
2. **`API-115` (`revoke_staff`)**: `events FOR UPDATE` -> `event_staff_assignments FOR UPDATE` (`WHERE pid = $1 AND event_id = $2`) -> `users FOR SHARE` (`sorted_unique_pair(admin.id, assignment.user_id)`) -> update `event_staff_assignments` -> optional `admin_audit_logs` insert.
3. **`API-33` (`events::delete`)**: `events FOR UPDATE` -> `event_staff_assignments FOR UPDATE` (`WHERE event_id = $1 ORDER BY id ASC`) -> `users FOR SHARE` (`actor.id`) -> retire/unlink `event_staff_assignments` -> `DELETE FROM events`.
4. **`API-71` (`event_check_ins::Model::admit_with_receipt_at`)**:
   - Lock `events FOR UPDATE` (`404 NotFound` if missing, or if `event.status == 'draft'` and `actor.role != Role::Admin`).
   - Pre-read `Option<(ticket, part_pre)>` inside `tx` **without** returning `TicketNotFound` yet:
     - If `part_pre` is `Some`: lock `event_participations FOR UPDATE` -> detail row `FOR UPDATE` -> `event_staff_assignments FOR SHARE` (when `actor.role != Role::Admin`) -> `users FOR SHARE` (`sorted_unique_pair(actor.id, part.user_id)`).
     - If `part_pre` is `None`: lock `event_staff_assignments FOR SHARE` (when `actor.role != Role::Admin`) -> `users FOR SHARE` (`[actor.id]`).
     - Evaluate caller authorization (`401` / `403` `Forbidden`) **before** returning `404 TicketNotFound`: unassigned callers always receive `403 forbidden` (never `404 ticket_not_found`), eliminating cross-event ticket-existence oracle leaks while strictly maintaining `event_participations -> detail -> event_staff_assignments -> users` lock order.
     - Then, if `part_pre` was `None`, return `Err(AppError::TicketNotFound)`. Otherwise check `policies::can_admit_check_in` (`Err(AppError::CannotCheckInOwnTicket)` when `actor.role != Role::Admin && actor.id == part.user_id`).
5. **`API-50/51`, `API-67/68/69`, `API-40/41/73` (Co-Organizer write transactions)**:
   - Pre-read target `part_pre` / `sub_pre` -> lock `events FOR UPDATE` (`404` if missing or `draft` for non-Admin) -> lock `event_participations FOR UPDATE` -> lock detail table `FOR UPDATE` -> if `actor.role != Role::Admin`, lock active `event_staff_assignments` (`(event.id, actor.id)`) `FOR SHARE` -> lock `users FOR SHARE` (`id ASC`) -> verify `Role::Admin` OR (`actor_row.email_verified_at.is_some()` && `staff_row.role == CoOrganizer`) (`403 Forbidden` before any `409` state check!) -> enforce `actor.id != applicant_id` (`403 Forbidden`).
6. **`API-45` (`admin_users::suspend`)**: Acquires only `users FOR UPDATE` (`id ASC`) + `user_avatars` — never touches `events` or `event_staff_assignments`, so concurrent user suspension and event staff operations never deadlock.

### 2.3. Pure policy helpers (`src/authz/policies.rs`), extractor (`StaffOrAdmin`), & runtime verification

1. **`EventStaffRole` (`src/authz/mod.rs`):**
   ```rust
   #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
   #[serde(rename_all = "snake_case")]
   pub enum EventStaffRole {
       CheckInStaff,
       CoOrganizer,
   }
   ```
   `CheckInStaff < CoOrganizer` so capability checks express cleanly as `staff_role >= required_role` (`CheckInStaff` satisfies `CheckInStaff`; `CoOrganizer` satisfies both `CheckInStaff` and `CoOrganizer`).
2. **Extractor `StaffOrAdmin(pub CurrentUser)` (`src/extractors/current_user.rs`):**
   - Runs `CurrentUser::from_request_parts` (`401 unauthorized` on invalid/stale `tv`, `403 account_suspended` on suspended user).
   - Allows `Role::Admin` immediately.
   - For `Role::User`: requires `current.actor.status == AccountStatus::Active && current.user.email_verified_at.is_some()`; otherwise returns `Err(AppError::Forbidden.into())` (`403 forbidden`).
3. **Pure policy functions (`src/authz/policies.rs`, unit-tested over full truth tables):**
   - `can_access_event_as_staff(actor: &Actor, actor_email_verified: bool, staff_role: Option<EventStaffRole>, required: EventStaffRole) -> bool`
   - `can_admit_check_in(actor: &Actor, actor_email_verified: bool, staff_role: Option<EventStaffRole>, ticket_owner_id: i64) -> bool` (`true` for active `Role::Admin`; for `Role::User`, requires `Active`, `actor_email_verified`, `staff_role.is_some()`, and `actor.id != ticket_owner_id`)
   - `can_view_event_attendees(actor: &Actor, actor_email_verified: bool, staff_role: Option<EventStaffRole>) -> bool` (`Admin` or eligible `CoOrganizer`)
   - `can_review_attendee_application_for_event(actor: &Actor, actor_email_verified: bool, staff_role: Option<EventStaffRole>, applicant_id: i64) -> bool` (`actor.id != applicant_id` AND (`Admin` or eligible `CoOrganizer`))
   - `can_manage_waitlist_for_event(...)` / `can_promote_waitlist_entry_for_event(...)` / `can_reject_waitlist_entry_for_event(...)` (`actor.id != applicant_id` AND (`Admin` or eligible `CoOrganizer`))
   - `can_review_submission_for_event(...)` / `can_approve_slide_sharing_for_event(...)` (`actor.id != applicant_id` AND (`Admin` or eligible `CoOrganizer`))
   - `can_download_submission_file_for_event(...)` (`Active` AND (`Admin` OR owner OR eligible `CoOrganizer`) AND `file_submission_id == submission_id` AND `file_status == "active"`).

### 2.4. Single-item `event_id` resolution & cross-event list mandatory `event_id` guard

To guarantee zero cross-event leakage and preserve 100% of existing non-Admin `403` integration tests:
1. **Cross-event list routes (`API-38` `speaker_submissions::admin_list`, `API-52` `participation::admin_list_applications`, `API-66` `waitlist::admin_list`):**
   - If `actor.role == Role::Admin && actor.status == AccountStatus::Active`: existing behavior unchanged (`event_id` remains optional).
   - If `actor.role != Role::Admin`:
     - **Step A:** Call `event_staff_assignments::Model::has_any_active_eligible_role(&ctx.db, actor.id, EventStaffRole::CoOrganizer)` (joins `users` checking `u.status = 'active' AND u.email_verified_at IS NOT NULL` + `events` `e.status <> 'draft'`). If `false`, return **`403 forbidden`** immediately (so plain users and `check_in_staff` calling `GET /api/v1/admin/registrations` without `?event_id=` still receive `403 forbidden`, never `400`).
     - **Step B:** Require `event_id` filter (`Some(event_pid)`). If `None`, return **`400 validation_failed`** on field `"event_id"` with code `"event_id_required"` (*"Đồng tổ chức bắt buộc phải cung cấp tham số event_id của sự kiện được phân quyền."*).
     - **Step C:** Load `event` by `event_pid` (`404 not_found` if missing or `event.status == "draft"`), then call `event_staff_assignments::Model::verify_active_eligible_role(&ctx.db, event.id, actor.id, EventStaffRole::CoOrganizer)` (`403 forbidden` if caller is not `co_organizer` on that `event.id`).
2. **Single-item routes without `{event_id}` in URL (`API-50/51/53`, `API-67/69`, `API-39..42/73`):**
   - If `actor.role != Role::Admin`: run **Step A** first (`403 forbidden` if caller holds zero active `co_organizer` roles, blocking UUID enumeration by plain users or `check_in_staff`), then resolve `part.event_id` from the target `event_participations` / `speaker_submissions` row (`404 not_found` if row missing or `event.status == 'draft'`), and enforce active `co_organizer` assignment on `part.event_id` (`403 forbidden` if unassigned to that event).

---

## 3. HTTP API contracts (`API-113..116` + `API-15` extension + error codes)

All `API-113..116` responses emit `Cache-Control: no-store`.

### 3.1. `API-113` — `GET /api/v1/admin/events/{event_id}/staff`

- **Auth:** `RequireAdmin` (global Admin only).
- **Query (`ValidQuery<AdminEventStaffQuery>`):** `status: Option<String>` (`all` default | `active` | `revoked`; `400 invalid_status` otherwise), `page: PageParams` (`default page_size = 50`, `max = 100`).
- **Response `200 OK` (`AdminEventStaffListResponse`):**
  ```json
  {
    "data": [
      {
        "id": "018f0000-0000-7000-8000-000000000101",
        "event_id": "3f2e0000-0000-4000-8000-000000000001",
        "staff_role": "co_organizer",
        "status": "active",
        "is_currently_eligible": true,
        "ineligible_reason": null,
        "user": {
          "id": "8a100000-0000-4000-8000-000000000012",
          "name": "Trần Minh Khoa",
          "email": "khoa@dut.udn.vn",
          "status": "active",
          "email_verified": true,
          "avatar": null
        },
        "granted_by": {
          "id": "11111111-1111-4111-8111-111111111111",
          "name": "Quản trị viên A"
        },
        "revoked_by": null,
        "revoked_at": null,
        "created_at": "2026-11-18T02:00:00Z",
        "updated_at": "2026-11-18T02:00:00Z"
      }
    ],
    "meta": { "page": 1, "page_size": 50, "total_pages": 1, "total_items": 1 },
    "summary": { "active_check_in_staff": 0, "active_co_organizers": 1, "revoked": 0 }
  }
  ```

### 3.2. `API-114` — `POST /api/v1/admin/events/{event_id}/staff`

- **Auth:** `RequireAdmin` (global Admin only; allowed when `event.status IN ('draft', 'published')`, `409 invalid_state_transition` on `cancelled`/`completed`).
- **Request body (`ValidJson<AssignEventStaffParams>`, `#[serde(deny_unknown_fields)]`):**
  ```json
  {
    "user_id": null,
    "email": "volunteer@dut.udn.vn",
    "staff_role": "check_in_staff"
  }
  ```
  *(Exactly one of `user_id` or `email` must be provided; `400 validation_failed` on `"target"` with code `"exactly_one_identifier_required"` otherwise.)*
- **Responses:**
  - `201 Created` (`AdminEventStaffView`) when a new `active` assignment row is inserted.
  - `200 OK` (`AdminEventStaffView`) when upgrading/downgrading an existing `active` row or repeating an identical `staff_role` idempotently.
  - `404 not_found` (unknown `event_id`) or `404 user_not_found` (no user matches `user_id`/`email`).
  - `409 staff_user_ineligible` (`errors.reason`: `"not_active"` | `"email_not_verified"` | `"already_global_admin"`).
  - `409 staff_limit_reached` (`errors.limit = 50`).
- **Wave 2 `admin_audit_logs` hook (`to_regclass`-safe / compile-time modular):** When `admin_audit_logs` exists and a state change occurred (`201` or role change), inserts `action = "event.staff_assigned"`, `target_type = "event"`, `target_pid = event.pid`, `metadata = { "staff_assignment_id": row.pid, "staff_user_id": target.pid, "staff_role": new_role, "previous_staff_role": old_role }` (zero email/PII in `metadata`).

### 3.3. `API-115` — `POST /api/v1/admin/events/{event_id}/staff/{staff_id}/revoke`

- **Auth:** `RequireAdmin` (global Admin only; allowed across all 4 event statuses).
- **Request body:** Empty / `{}` (`OptionalValidJson<RevokeEventStaffParams>`).
- **Behavior & Response `200 OK` (`AdminEventStaffView`):** Updates `status = 'revoked'`, `revoked_at = now()`, `revoked_by = admin.id`, `updated_at = now()` in place (idempotent `200 OK` if already `revoked`), recording `event.staff_revoked` in `admin_audit_logs` on transition.

### 3.4. `API-116` — `GET /api/v1/me/staff-events`

- **Auth:** `CurrentUser`.
- **Query (`ValidQuery<MyStaffEventsQuery>`):** `status: Option<String>` (`all` default | `published` | `completed` | `cancelled`), `staff_role: Option<String>` (`check_in_staff` | `co_organizer`), `q: Option<String>` (`2..=100` chars), `sort: Option<String>` (`-starts_at` default | `starts_at`), `page: PageParams`.
- **Response `200 OK` (`ListResponse<StaffEventSummaryView>`):**
  - Uses `StaffLocationView { type, venue_name, venue_address }` (**`online_url` field does not exist on `StaffLocationView`**—guaranteed zero `online_url` exposure).
  - Includes `staff_role: "check_in_staff" | "co_organizer"`, `assigned_at: String`, and (`co_organizer` only, `null` for `check_in_staff`) `pending_application_count: Option<i64>` + `waitlisted_count: Option<i64>`.

### 3.5. `API-15` Additive Field & New `AppError` Variants

1. **`ViewerView` (`src/views/events.rs`):** Add `pub staff_role: Option<EventStaffRole>` (`"check_in_staff" | "co_organizer" | null`—serialized explicitly as `null` when absent per `EventView`'s `absent values are null` contract).
2. **`AppError` (`src/errors.rs`):**
   - `UserNotFound` -> `404 user_not_found` (*"Không tìm thấy người dùng phù hợp với thông tin đã nhập."*)
   - `StaffUserIneligible { reason: &'static str }` -> `409 staff_user_ineligible` (`errors: { "reason": reason }`, *"Người dùng này chưa đủ điều kiện để phân quyền nhân sự sự kiện."*)
   - `StaffLimitReached { limit: usize }` -> `409 staff_limit_reached` (`errors: { "limit": limit }`, *"Sự kiện đã đạt giới hạn số lượng nhân sự đang hoạt động."*)
   - `CannotCheckInOwnTicket` -> `403 cannot_check_in_own_ticket` (*"Nhân sự sự kiện không thể tự check-in vé của chính mình. Vui lòng nhờ quản trị viên hoặc nhân sự khác quét vé."*)

---

## 4. Frontend UX contract

1. **Session Staff State (`frontend/src/context/AuthContext.tsx`):**
   - When `user && user.role === 'user' && user.status === 'active' && user.email_verified`, fetch `GET /api/v1/me/staff-events?page=1&page_size=50` (`API-116`) with `AbortController` + epoch guard, exposing `staffEvents`, `staffEventsCount` (`meta.total_items`), `staffLoading`, `isEventStaff` (`staffEventsCount > 0`), `isCoOrganizer`, and `refreshStaffEvents` on `AuthContextValue`. Clear immediately on `logout()` / `logoutAll()` / `401`.
2. **Route Guards (`frontend/src/components/layout/Guards.tsx` & `frontend/src/App.tsx`):**
   - `<RequireEventStaffOrAdmin>` guards `/admin/check-in` (`isAdmin || isEventStaff`, waiting on `loading || staffLoading`).
   - `<RequireCoOrganizerOrAdmin>` guards `/admin/events/:eventId`, `/admin/registrations`, `/admin/registrations/:registrationId`, `/admin/waitlist`, `/admin/review`, and `/admin/submissions/:submissionId` (`isAdmin || isCoOrganizer`), keeping `/admin/events`, `/admin/events/new`, `/admin/events/:eventId/edit`, `/admin/users*`, `/admin/notifications`, and `/admin/settings` strictly behind `<RequireAdmin>`.
3. **Header & Scoped Navigation (`frontend/src/components/layout/AppShell.tsx`):**
   - When `!isAdmin && staffEventsCount > 0`, render header `<NavLink to="/admin/check-in">` labeled **`"Cổng Check-in / Đồng tổ chức"`** (`QrCode` icon).
   - Replace legacy inline `style={{ minWidth: 0 }}` at `AppShell.tsx:179` with `.admin-content` in `global.css`.
   - In `/admin/*`: global Admins see the full `Quản trị hệ thống` sidebar; `co_organizer`s see a scoped `Đồng tổ chức sự kiện` sidebar (`Check-in`, `Chi tiết sự kiện`, `Duyệt tham dự`, `Danh sách chờ`, `Duyệt diễn giả` scoped to their assigned `event_id`); `check_in_staff`-only volunteers get a clean full-width Check-In view with zero Admin sidebar clutter.
4. **Check-In Portal (`frontend/src/pages/admin/AdminCheckInPage.tsx`):**
   - Global Admins load events from `API-30` (`/api/v1/admin/events`, with `draft` filter option); non-Admin staff load from `API-116` (`/api/v1/me/staff-events`, omitting `draft` option and displaying `Nhân sự Check-in` / `Đồng tổ chức` badges).
   - Auto-selects the event when `!selectedEventId` and `API-116` returns a single `published` event.
   - Routes the selected-event header link to `/admin/events/${id}` for `isAdmin || staff_role === 'co_organizer'` and to `/events/${id}` for `check_in_staff`. Maps `cannot_check_in_own_ticket` in `frontend/src/lib/errors.ts`.
5. **Global-Admin `"Nhân sự sự kiện"` Tab & Co-Organizer Views (`EventStaffTab.tsx`, `AdminEventDetailPage.tsx`, Queue Pages, `EventDetailPage.tsx`):**
   - `AdminEventDetailPage.tsx`:
     - Render tab **`"Nhân sự sự kiện"`** (`EventStaffTab.tsx`) **strictly when `isAdmin === true`**, and gate global-Admin lifecycle controls (`Chỉnh sửa`, `Công bố`, `Hủy sự kiện`, `Xóa nháp`) plus `Thông báo email` behind `isAdmin`.
     - **Global-Admin-only fetches gated on `isAdmin === true`:** `loadCapacityBreakdown` (`/api/v1/admin/events/${eventId}/capacity`), `loadExtraSlots` (`/api/v1/admin/events/${eventId}/extra-slots`), and `/api/v1/admin/events/${eventId}/notification-summary` (`API-37`) execute **only** when `isAdmin === true` (preventing spurious `403` `capacityError` / `extraSlotsError` banners when a `co_organizer` opens the page).
     - **Deferred `co_organizer` event-scope verification before secondary fetches:** When `!isAdmin`, `AdminEventDetailPage.tsx` waits for `loadEvent` (`API-15` `GET /api/v1/events/${eventId}`) first and checks `event.viewer?.staff_role === 'co_organizer'`. If the caller is not a `co_organizer` on that specific event (e.g., `co_organizer` on a *different* event or `check_in_staff`), it renders an access-denied `<Alert tone="destructive">` with a link back to `/admin/check-in` **without** firing `API-36` (`loadAttendees`), `API-38` (`loadEventSubmissions`), or `API-82..83` (`AdminEventFeedbackTab`); `loadAttendees` and `loadEventSubmissions` execute **only once** `isAdmin || event?.viewer?.staff_role === 'co_organizer'` is confirmed.
   - `EventStaffTab.tsx`: summary badges, email/user picker + role selector (`Nhân sự Check-in` vs `Đồng tổ chức`) calling `API-114`, status filter (`Tất cả` / `Đang hoạt động` / `Đã thu hồi`) calling `API-113`, one-click role switch (`API-114`), and confirmation modal for `Thu hồi quyền` (`API-115`)—100% CSS classes, zero inline `style={{}}`.
   - `AdminRegistrationsQueuePage.tsx`, `AdminWaitlistPage.tsx`, `AdminReviewQueuePage.tsx`: when `!isAdmin && isCoOrganizer`, render an assigned-event selector populated from `co_organizer` `staffEvents` and auto-apply `?event_id=` when absent; remove inline `style={{}}` in `AdminReviewQueuePage.tsx:73, 87, 100`.
   - `EventDetailPage.tsx`: when `event.viewer?.staff_role` is non-null, show a compact staff callout badge with a direct button to `/admin/check-in?event_id=${event.id}` (plus `/admin/events/${event.id}` when `co_organizer`).

---

## 5. File and interface map

| File | Planned change |
|---|---|
| `migration/src/m20261118_*_add_event_staff_assignments.rs` & `migration/src/lib.rs` | Create `event_staff_assignments` table, `CHECK` constraints, partial unique + FK indexes, and `to_regclass`-guarded `admin_audit_logs` constraint update; register in `Migrator`. |
| `deploy/postgres/harden.sql` & `tests/queue/db_roles.rs` | Add `REVOKE DELETE ON event_staff_assignments FROM app_runtime;`; assert static + live Postgres 17 `DELETE` denial and `SELECT`/`INSERT`/`UPDATE` allowance. |
| `src/models/_entities/{event_staff_assignments,events,users,prelude,mod}.rs` & `src/app.rs` | Regenerate SeaORM entities; add `event_staff_assignments::Entity` before `events::Entity` and `users::Entity` in `App::truncate`; wire `controllers::event_staff` routes. |
| `src/authz/mod.rs` & `src/authz/policies.rs` | Add `EventStaffRole` (`CheckInStaff`, `CoOrganizer`) and pure event-scoped policy functions + exhaustive truth-table unit tests. |
| `src/extractors/current_user.rs` & `src/errors.rs` | Add `StaffOrAdmin` extractor (`Admin` or active + email-verified `User`); add `UserNotFound`, `StaffUserIneligible`, `StaffLimitReached`, and `CannotCheckInOwnTicket`. |
| `src/settings.rs` & `config/{development,test,production}.yaml` | Add `EventStaffSettings { max_active_per_event: 50 }` (`1..=200` boot-validated). |
| `src/models/event_staff_assignments.rs` (new, exported in `src/models/mod.rs`) | Implement `StaffAssignmentStatus`, `before_save`, `find_active_for_update`, `find_active_for_share`, `has_any_active_eligible_role`, `verify_active_eligible_role`, `retire_all_for_draft_delete_in_tx`, `list_for_event_snapshot`, and `list_active_events_for_user`. |
| `src/services/event_staff.rs` (new, exported in `src/services/mod.rs`) | Implement `list_event_staff` (`API-113`), `assign_or_update_staff` (`API-114` + `to_regclass`-safe `admin_audit_logs` hook), `revoke_staff` (`API-115`), `list_my_staff_events` (`API-116`), and reusable `require_event_check_in_access[_in_tx]` / `require_event_organizer_access[_in_tx]`. |
| `src/views/event_staff.rs` (new, exported in `src/views/mod.rs`) & `src/views/events.rs` | Define `AdminEventStaffView`, `AdminEventStaffListResponse`, `StaffLocationView` (zero `online_url`), `StaffEventSummaryView`, and add `staff_role: Option<EventStaffRole>` to `ViewerView` (`API-15`). |
| `src/controllers/event_staff.rs` (new, exported in `src/controllers/mod.rs`) | Mount `GET/POST /api/v1/admin/events/{event_id}/staff` (`API-113..114`), `POST .../staff/{staff_id}/revoke` (`API-115`), and `GET /api/v1/me/staff-events` (`API-116`). |
| `src/models/event_check_ins.rs` & `src/controllers/admin_check_ins.rs` | Switch `API-71..72` to `StaffOrAdmin`; enforce `event_staff_assignments FOR SHARE` before `TicketNotFound` and disallow self-check-in (`403 cannot_check_in_own_ticket`) for non-Admin staff. |
| `src/services/{events,participation,waitlist,speaker_submissions,submission_files,feedback}.rs` & `src/controllers/{admin_events,admin_registrations,admin_waitlist,admin_speaker_submissions,admin_feedback}.rs` | Retire draft staff rows in `events::delete` (`API-33`), populate `viewer.staff_role` in `events::get_for_viewer` (`API-15`), and wire `StaffOrAdmin` + `co_organizer` event-scoped auth (mandatory `event_id` on `API-38/52/66`; `part.event_id` resolution on `API-39..42/50..53/67/69/73`; event scope on `API-36/68/82..83`). |
| `tests/migration/tc_mig_event_staff.rs`, `tests/requests/event_staff.rs`, & `tests/requests/{events_read,registrations_read}.rs` | Migration + `CHECK`/partial-unique index tests, `db_roles` hardening test, end-to-end `API-113..116` + full capability/isolation/self-review/self-check-in/concurrency matrix tests, and `viewer.staff_role: null` JSON shape updates in `events_read.rs` & `registrations_read.rs`. |
| `frontend/src/{types/api.ts,lib/errors.ts,context/AuthContext.tsx,App.tsx}` | Add TypeScript staff types, `cannot_check_in_own_ticket` & `staff_user_ineligible` error messages, `AuthContext` staff state, and `<RequireEventStaffOrAdmin>` / `<RequireCoOrganizerOrAdmin>` route guards. |
| `frontend/src/components/{layout/Guards.tsx,layout/AppShell.tsx,admin/EventStaffTab.tsx}`, `frontend/src/pages/{admin/AdminCheckInPage,admin/AdminEventDetailPage,admin/AdminRegistrationsQueuePage,admin/AdminWaitlistPage,admin/AdminReviewQueuePage,public/EventDetailPage}.tsx`, & `frontend/src/styles/global.css` | Implement `"Cổng Check-in / Đồng tổ chức"` header nav, scoped co-organizer sidebar, `API-116` check-in loader, global-Admin `"Nhân sự sự kiện"` tab, co-organizer queue event pickers, and Vitest suites with zero inline `style={{}}`. |

---

## 6. Implementation tasks

### Task 1: Schema migration, `harden.sql`, `App::truncate`, `API-33` draft-delete retirement, and `EventStaffRole` policies

**Files:**
- Create: `migration/src/m20261118_*_add_event_staff_assignments.rs`, `src/models/event_staff_assignments.rs`, `tests/migration/tc_mig_event_staff.rs`
- Modify: `migration/src/lib.rs`, `deploy/postgres/harden.sql`, `tests/queue/db_roles.rs`, `tests/migration/mod.rs`, `src/models/_entities/*`, `src/models/mod.rs`, `src/app.rs`, `src/settings.rs`, `config/{development,test,production}.yaml`, `src/authz/{mod,policies}.rs`, `src/extractors/current_user.rs`, `src/errors.rs`, `src/services/events.rs`

- [ ] **Step 1: Write failing unit, migration, and DB-role tests** covering:
  - `EventStaffRole` ordering/serde and exhaustive truth tables in `src/authz/policies.rs` (`can_admit_check_in` blocking own-ticket for `CheckInStaff`/`CoOrganizer` while allowing `Admin`, self-review blocks on `CoOrganizer`, `can_view_online_url` unchanged).
  - `tc_mig_event_staff`: verifies `uq_event_staff_active` (allows multiple `revoked` rows + 1 `active` row per `(event_id, user_id)`), `ck_event_staff_assignments_event_link` (rejects `event_id IS NULL` when `status = 'active'`, allows `event_id IS NULL` when `status = 'revoked'`), `ck_event_staff_assignments_revoked_fields`, and `API-33` `events::delete` retiring both `active` and previously `revoked` draft staff rows (`event_id = NULL`, `event_pid` preserved).
  - `db_roles`: verifies `app_runtime` is denied `DELETE FROM public.event_staff_assignments` while permitted `SELECT`, `INSERT`, and `UPDATE`.
- [ ] **Step 2: Generate migration & entities, update `harden.sql`, `App::truncate`, `events::delete`, `EventStaffSettings`, `StaffOrAdmin`, and `policies.rs`.**
- [ ] **Step 3: Run `cargo test --lib authz`, `cargo test --test mod migration::tc_mig_event_staff`, `cargo test --test mod queue::db_roles`, and `cargo test --test mod requests::events_write`** and verify green.

### Task 2: Staff Management Endpoints (`API-113..115`), `/me/staff-events` (`API-116`), and `API-15` `viewer.staff_role`

**Files:**
- Create: `src/services/event_staff.rs`, `src/views/event_staff.rs`, `src/controllers/event_staff.rs`, `tests/requests/event_staff.rs`
- Modify: `src/services/{mod,events}.rs`, `src/views/{mod,events}.rs`, `src/controllers/mod.rs`, `src/app.rs`, `tests/requests/{mod,events_read,registrations_read}.rs`

- [ ] **Step 1: Write failing request integration tests (`tests/requests/event_staff.rs`)** verifying:
  - `API-114` assigns by `user_id` or normalized case-insensitive `email` (`201`), upgrades/downgrades `check_in_staff <-> co_organizer` in place (`200`), is idempotent on repeat (`200`), rejects unverified / suspended / global-Admin targets (`409 staff_user_ineligible` with exact `errors.reason`), rejects `cancelled`/`completed` events (`409`), rejects non-Admin callers including `co_organizer`s (`403`), and records `admin_audit_logs` when `to_regclass('public.admin_audit_logs')` is present.
  - `API-115` revokes in place (`status = 'revoked'`, `revoked_by`, `revoked_at`), is idempotent on repeat, and allows subsequent re-assignment (`201`) while `API-113` preserves both historical `revoked` and current `active` rows with accurate `is_currently_eligible` flags.
  - `API-116` returns only active non-draft assignments for active verified callers (`data: []` once revoked, suspended, or while event is `draft`) and **never** contains `"online_url"` anywhere in the JSON payload even on `online`/`hybrid` events.
  - `API-15` exposes `viewer.staff_role` (`"check_in_staff"` | `"co_organizer"` | `null`) while keeping `viewer.can_manage == false` and `location.online_url == null` for non-participant staff; update exact `body["viewer"]` JSON assertions in `tests/requests/{events_read,registrations_read}.rs`.
- [ ] **Step 2: Implement `models::event_staff_assignments`, `services::event_staff`, `views::event_staff`, `controllers::event_staff`, and `API-15` `viewer.staff_role`.**
- [ ] **Step 3: Run `cargo test --test mod requests::event_staff`, `cargo test --test mod requests::events_read`, and `cargo test --test mod requests::registrations_read`** and verify green.

### Task 3: Scoped Check-In (`API-71..72`) & Self-Check-In Guard (`403 cannot_check_in_own_ticket`)

**Files:**
- Modify: `src/controllers/admin_check_ins.rs`, `src/models/event_check_ins.rs`, `tests/requests/admin_check_ins.rs`, `tests/requests/event_staff.rs`

- [ ] **Step 1: Write failing integration tests** verifying:
  - Assigned `check_in_staff` and `co_organizer` can admit QR/manual tickets (`API-71` `201`/`200`) and read attendance history (`API-72` `200`, zero emails) on their assigned `event_id`.
  - Unassigned `check_in_staff`/`co_organizer` calling `API-71` or `API-72` on another event receives **`403 forbidden`** (never `404 ticket_not_found`, even when presenting a bogus ticket code).
  - Revoking (`API-115`), suspending (`API-45`), or clearing `email_verified_at` immediately blocks `API-71..72` (`403`).
  - Non-Admin `check_in_staff` or `co_organizer` attempting to check in their **own** `attendee/registered` or `speaker/approved` ticket receives `403 cannot_check_in_own_ticket`, whereas another volunteer or global `Admin` can check them in (`201`).
- [ ] **Step 2: Update `admin_check_ins.rs` (`StaffOrAdmin`) and `event_check_ins::Model::{admit_with_receipt_at, list_for_event}`** using canonical lock order (`events FOR UPDATE` -> `event_participations` -> detail -> `event_staff_assignments FOR SHARE` -> `users FOR SHARE`).
- [ ] **Step 3: Run `cargo test --test mod requests::admin_check_ins` and `cargo test --test mod requests::event_staff`** and verify green.

### Task 4: Event-Scoped `co_organizer` Authorization Across Registrations, Waitlist, Speakers & Feedback

**Files:**
- Modify: `src/controllers/{admin_events,admin_registrations,admin_waitlist,admin_speaker_submissions,admin_feedback}.rs`, `src/services/{participation,waitlist,speaker_submissions,submission_files,feedback}.rs`, `tests/requests/event_staff.rs`

- [ ] **Step 1: Write failing integration tests** across the full capability & negative-boundary matrix:
  - `check_in_staff` receives `403 forbidden` on **every** organizer endpoint (`API-36`, `API-50..53`, `API-66..69`, `API-38..42`, `API-73`, `API-82..83`).
  - Plain `Role::User` (zero staff roles) omitting `?event_id=` on `API-38`, `API-52`, `API-66` still receives `403 forbidden`.
  - Assigned `co_organizer` on Event A:
    - Omitting `?event_id=` on `API-38`, `API-52`, or `API-66` receives `400 validation_failed` (`event_id_required`); passing `?event_id=<Event B>` receives `403 forbidden`; passing `?event_id=<Event A>` succeeds (`200`).
    - Calling single-item routes `API-50/51/53`, `API-67/69`, `API-39..42`, `API-73` on rows belonging to Event A succeeds (`200`), while calling them on rows belonging to Event B returns **`403 forbidden`**.
    - Calling `API-36`, `API-68`, `API-82..83` on Event A succeeds (`200`), while Event B returns `403 forbidden`.
    - Attempting self-approve/self-reject/self-promote/self-slide-approve (`actor.id == applicant_id`) on Event A returns **`403 forbidden`** across `API-50/51`, `API-67..69`, `API-40/41`, and `API-73`.
    - Calling global-Admin-only mutations (`API-31..35` event create/edit/delete/publish/cancel, `API-113..115` staff management, `API-43..49` users, `API-62..63` settings) returns `403 forbidden`.
- [ ] **Step 2: Implement `co_organizer` authorization across controllers and services** using `require_event_organizer_access[_in_tx]` and `policies::*_for_event`.
- [ ] **Step 3: Run `cargo test --test mod requests::event_staff`, `cargo test --test mod requests::admin_registrations`, `cargo test --test mod requests::waitlist`, `cargo test --test mod requests::speaker_submissions`, `cargo test --test mod requests::submission_files`, `cargo test --test mod requests::program_agenda_and_slides`, and `cargo test --test mod requests::feedback`** and verify green.

### Task 5: Frontend Staff Guards, Check-In Loader (`API-116`), Header Entry, & Admin `"Nhân sự sự kiện"` Tab

**Files:**
- Create: `frontend/src/components/admin/EventStaffTab.tsx`, `frontend/src/components/admin/EventStaffTab.test.tsx`
- Modify: `frontend/src/types/api.ts`, `frontend/src/lib/errors.ts`, `frontend/src/context/AuthContext.tsx`, `frontend/src/components/layout/{Guards,AppShell}.tsx`, `frontend/src/App.tsx`, `frontend/src/pages/admin/{AdminCheckInPage,AdminEventDetailPage,AdminRegistrationsQueuePage,AdminWaitlistPage,AdminReviewQueuePage}.tsx`, `frontend/src/pages/public/EventDetailPage.tsx`, `frontend/src/styles/global.css` (+ corresponding `.test.tsx` suites)

- [ ] **Step 1: Consult `modern-web-guidance` skill first, then write failing Vitest tests** covering:
  - `AppShell` & `Guards`: renders `"Cổng Check-in / Đồng tổ chức"` when `staffEventsCount > 0` (`!isAdmin`), allows `check_in_staff` onto `/admin/check-in` (blocking `/admin/registrations` and `/admin/events`), allows `co_organizer` onto scoped review queues while blocking `/admin/users` and `/admin/settings`.
  - `AdminCheckInPage`: calls `API-116` (`/api/v1/me/staff-events`) for non-Admin staff (hiding `draft` status filter, rendering role badge, linking `check_in_staff` back to `/events/:id`) vs `API-30` (`/api/v1/admin/events`) for global Admins, and surfaces Vietnamese error copy on `403 cannot_check_in_own_ticket`.
  - `EventStaffTab` & `AdminEventDetailPage`:
    - Renders `"Nhân sự sự kiện"` tab **only** when `isAdmin === true` (hidden for `co_organizer`), assigns/switches roles (`API-114`), filters active/revoked history (`API-113`), and revokes via confirmation modal (`API-115`) with **zero** `style={{}}` attributes.
    - When `isAdmin === false`, never calls `/capacity`, `/extra-slots`, or `/notification-summary` (`API-37`); waits for `loadEvent` (`API-15`) and renders an access-denied `<Alert tone="destructive">` **without** calling `API-36` (`loadAttendees`) or `API-38` (`loadEventSubmissions`) when `event.viewer?.staff_role !== 'co_organizer'` (e.g., `co_organizer` on a different event), and runs `loadAttendees` / `loadEventSubmissions` once `event.viewer?.staff_role === 'co_organizer'` is confirmed.
- [ ] **Step 2: Implement `AuthContext` staff state, guards, `AppShell`, `AdminCheckInPage` dual loader, `EventStaffTab`, co-organizer queue event selectors, and CSS classes.**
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

1. **Two-tier scoped model (`API-113..116`) preserving `ADR-017` (`users.role` stays `'user' | 'admin'`):** `check_in_staff` gets strictly QR/manual check-in + attendance history (`API-71..72` + `API-116`, zero attendee emails, zero `online_url`), while `co_organizer` adds single-event review of registrations, waitlist, speaker proposals/schedules, and feedback (`403` on all other events, global settings, user admin, and event publish/cancel/delete).
2. **Two-person door check-in rule for scoped staff (`403 cannot_check_in_own_ticket`):** Non-Admin `check_in_staff` and `co_organizer`s who also hold a participant ticket on the event must have another staff member or global Admin scan their QR ticket so attendance records (`API-77`) and certificates (`API-125`) remain independently verified. Keep this rule?
3. **Draft secrecy preserved (`design §7.10`):** Global Admins can pre-assign staff while an event is still `draft` (`API-113..115`), and those assignments become visible to the assigned staff in `/api/v1/me/staff-events` (`API-116`) as soon as the event is published (`API-34`). Confirm?
