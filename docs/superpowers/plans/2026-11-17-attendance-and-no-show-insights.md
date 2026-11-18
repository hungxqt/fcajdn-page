# Admin Attendance History and No-Show Insights Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.
>
> **Execution boundary:** This document is a plan only. Do not implement code, run migrations, install dependencies, commit, or deploy until the user reviews this plan and explicitly authorizes execution. Resolve available equivalents of the template's skill names when implementation is requested. Do not modify `docs/SYSTEM_DESIGN.md`, `install.ps1`, or `docs/superpowers/plans/2026-11-17-ticket-check-in.md` during planning.

**Goal:** Surface cutover-safe, false-positive-free participant attendance and no-show history across Admin user inspection (`API-44`, `API-77`), event attendee rosters (`API-36`), attendee review queues (`API-52`, `API-53`), and waitlist curation (`API-66`), building cleanly on top of the `event_tickets` + `event_check_ins` (`API-70..72`) foundation.

**Architecture:** Treat `docs/superpowers/plans/2026-11-17-ticket-check-in.md` (`event_tickets`, `event_check_ins`, `API-70..72`) as the prerequisite Phase 1 check-in layer. Add a leading-`user_id` composite index (`ix_event_check_ins_user_time`) so per-user and batch-applicant attendance queries execute as index scans without N+1 queries. Compute `no_show_count` strictly over **check-in-tracked completed events** (where the participation stayed `attendee/registered`, held an issued `event_tickets` row, and the completed event recorded at least one `event_check_ins` admission) so pre-cutover historical events and unscanned/online events never falsely penalize attendees. Keep insights strictly informational and Admin-only (never exposed publicly, never auto-rejecting applicants).

**Tech Stack:** Existing Rust 1.95.0, Loco 1.3.1, Axum 0.8, SeaORM 2.0, PostgreSQL 17, React 19, TypeScript, Vite, Vitest and Testing Library. Zero new Rust crates, zero new npm packages, zero new background workers or cron jobs.

**Spec:** Finding 4 in `docs/superpowers/2026-11-17-feature-recommendations.md`, prerequisite `docs/superpowers/plans/2026-11-17-ticket-check-in.md`, and sections 1–6 below. Baseline references: `docs/SYSTEM_DESIGN.md` §7.10 (Admin authorization), §8.6.6 (`API-36`), §8.10 (`API-44`), §8.12 (`API-50..53`), §8.21 (`API-66`), `AGENTS.md`, `.claude/skills/loco/SKILL.md`, and `docs/UI_DESIGN/DESIGN.md`. All new contracts in this document are **Proposed / Pending review**.

---

## Global constraints

- **Prerequisite dependency:** Execute this plan **only after** `docs/superpowers/plans/2026-11-17-ticket-check-in.md` (`event_tickets`, `event_check_ins`, `API-70..72`) has been merged and verified on the target branch.
- Follow `AGENTS.md`, `.claude/skills/loco/SKILL.md`, and `.claude/skills/loco/doctrine.md`.
- **“Generate, then edit.”** Generate the index migration via `cargo loco generate migration add_event_check_ins_user_index`, appending at `// inject-above` in `migration/src/lib.rs`. Never edit already-applied migrations or hand-edit `src/models/_entities/`.
- **“Use the batteries.”** Reuse SeaORM `FromQueryResult` batch queries, `PageParams`/`fetch_page`, `RequireAdmin`, and `RepeatableRead` read-only snapshots (matching `src/services/admin_users.rs:309`).
- **“Fat model, slim controller.”** Place all attendance aggregation, batch-by-`user_id` summary queries, and per-user history queries on `src/models/event_check_ins.rs`; keep controllers thin.
- **Strict Admin-only privacy:** Attendance ratios, `no_show_count`, and cross-event attendance history are **strictly Admin-only** (`RequireAdmin` + service-level `require_admin` / `policies::can_view_attendees`). Never add `no_show_count` or other people's `checked_in_at` to public `EventView`, `PublicProgramItemView`, or owner DTOs (`API-70` already shows a user's own `checked_in_at` for their own ticket).
- **Informational curation, never automated punishment:** Attendance badges inform human Admin review on `pending` / `waitlisted` queues; they never alter `registered_count`, FIFO waitlist order, `max_applications_per_event`, or eligibility to apply.
- Future verification commands before completion: `cargo fmt --all`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `npm.cmd --prefix frontend run lint`, `npm.cmd --prefix frontend test`, and `npm.cmd --prefix frontend run build`.

---

## 1. Verified baseline and scope

Inspected on 2026-11-17. Recheck before implementation once `2026-11-17-ticket-check-in.md` finishes landing.

| Existing / prerequisite file | Relevant behavior |
|---|---|
| `migration/src/m20261117_150421_add_event_tickets_and_check_ins.rs` | Creates `event_tickets(participation_id UNIQUE)` and `event_check_ins(ticket_id UNIQUE, event_id, user_id, checked_in_by, checked_in_at, method)` with `uq_event_check_ins_person (event_id, user_id)` and `ix_event_check_ins_event_time (event_id, checked_in_at DESC, id DESC)`. **Note:** Both existing indexes on `event_check_ins` lead with `event_id` — there is no leading-`user_id` index yet! |
| `docs/superpowers/plans/2026-11-17-ticket-check-in.md` | Reserves `API-70..72` and defines `backfill_event_tickets` to backfill **only** ongoing/upcoming events (`ends_at > now()`), leaving historical pre-cutover completed events without `event_tickets` rows. |
| `src/services/admin_users.rs` (`get_detail_with_pending`, lines 302–358) & `src/views/admin.rs` (`AdminUserDetailView`) | `API-44` (`GET /api/v1/admin/users/{id}`) runs inside a `REPEATABLE READ READ ONLY` transaction and returns `speaker_submission_count`, `registration_count`, `pending_application_count`, and verification/ownership audits, with zero attendance/check-in metrics. |
| `src/views/registrations.rs` (`AttendeeView`, `AttendeeSummary`, `AdminRegistrationView`) | Powers `API-36` (`/admin/events/{event_id}/attendees`), `API-50..53` (`/admin/registrations*`), and `API-66` (`/admin/waitlist` via `src/views/waitlist.rs`). Currently carries no `checked_in_at` on `AttendeeView` and no applicant attendance reliability brief on `AdminRegistrationView` / `AdminWaitlistItemView`. |
| `frontend/src/pages/admin/{AdminUserDetailPage.tsx, AdminRegistrationDetailPage.tsx, AdminRegistrationsQueuePage.tsx, AdminWaitlistPage.tsx, AdminEventDetailPage.tsx}` | Admin review and roster screens where curation decisions happen; currently show no attendance or no-show context. |

### Proposed product defaults (for user review)

1. **Cutover-safe & unscanned-event-safe `no_show` definition (Zero False Positives):**
   A past attendee registration (`ep`) is counted as a **tracked completed registration** (`tracked_completed_registered_count`) — and as a **`no_show`** if lacking an `event_check_ins` row — **if and only if all 4 conditions hold**:
   - `ep.participation_type = 'attendee' AND ep.status = 'registered'` (attendees who cancelled before `cancellation_deadline` freed their seat for the waitlist and are **never** counted as no-shows!).
   - `e.status = 'completed'` (published/upcoming, ongoing, and cancelled events are excluded).
   - `EXISTS (SELECT 1 FROM event_tickets t WHERE t.participation_id = ep.id)` (excludes all pre-cutover historical events completed before tickets existed!).
   - `EXISTS (SELECT 1 FROM event_check_ins ci_any WHERE ci_any.event_id = e.id)` (proves check-in was actually operated at that event — so an online webinar or an in-person meetup where staff never opened the scanner never falsely labels 100% of registrants as no-shows!).
2. **Re-registration / role-switch edge case:** Because `event_check_ins` enforces `UNIQUE (event_id, user_id)`, if a user checked in at `event_id` (even via an earlier ticket or as an approved speaker), `(event_id, user_id)` has a check-in row and is **never** counted as a no-show for that event.
3. **API numbering (`API-77`):** Following `API-70..72` (check-in), `API-73..75` (Plan 2), and `API-76` (Plan 3), the paginated Admin per-user attendance history endpoint is allocated **`API-77`** (`GET /api/v1/admin/users/{id}/attendance`). Verify the live API registry before implementation.

---

## 2. Database & query contracts

### 2.1. Index migration (`add_event_check_ins_user_index`)

```sql
SET LOCAL lock_timeout = '5s';

CREATE INDEX ix_event_check_ins_user_time
  ON event_check_ins (user_id, checked_in_at DESC, id DESC);
```

Why this single index suffices:
- `event_tickets(participation_id)` already has a `UNIQUE` B-tree index.
- `event_check_ins(event_id, user_id)` (`uq_event_check_ins_person`) already covers event-scoped joins (`API-36`) and `EXISTS (SELECT 1 FROM event_check_ins WHERE event_id = e.id)` in `O(log N)` index-only probe time!
- Adding `ix_event_check_ins_user_time (user_id, checked_in_at DESC, id DESC)` makes per-user summary (`API-44`), batch queue lookups (`WHERE user_id = ANY($1)` for `API-52`/`API-66`), and paginated user check-in/attendance history (`API-77`) fast index scans.

### 2.2. Exact SQL semantics (`src/models/event_check_ins.rs`)

Batch summary query for `user_ids: &[i64]` (used by `API-44` for `[user.id]` and by `API-52`, `API-53`, `API-66` for up to 100 applicants in **one round-trip**):

```sql
WITH target_users AS (
  SELECT unnest($1::bigint[]) AS user_id
),
tracked_events AS (
  SELECT DISTINCT ci.event_id
    FROM event_check_ins ci
    JOIN events e ON e.id = ci.event_id
   WHERE e.status = 'completed'
),
reg_outcomes AS (
  SELECT ep.user_id,
         COUNT(*)::bigint AS tracked_completed_registered_count,
         COUNT(*) FILTER (WHERE ci.id IS NULL)::bigint AS no_show_count
    FROM event_participations ep
    JOIN tracked_events te ON te.event_id = ep.event_id
    JOIN event_tickets t ON t.participation_id = ep.id
    LEFT JOIN event_check_ins ci
           ON ci.event_id = ep.event_id AND ci.user_id = ep.user_id
   WHERE ep.user_id = ANY($1::bigint[])
     AND ep.participation_type = 'attendee'
     AND ep.status = 'registered'
   GROUP BY ep.user_id
),
checkin_totals AS (
  SELECT ci.user_id,
         COUNT(*) FILTER (WHERE ep.participation_type = 'attendee')::bigint AS checked_in_attendee_count,
         COUNT(*) FILTER (WHERE ep.participation_type = 'speaker')::bigint  AS checked_in_speaker_count,
         MAX(ci.checked_in_at) AS last_checked_in_at
    FROM event_check_ins ci
    JOIN event_tickets t ON t.id = ci.ticket_id
    JOIN event_participations ep ON ep.id = t.participation_id
   WHERE ci.user_id = ANY($1::bigint[])
   GROUP BY ci.user_id
)
SELECT tu.user_id,
       COALESCE(ct.checked_in_attendee_count, 0)          AS checked_in_attendee_count,
       COALESCE(ct.checked_in_speaker_count, 0)           AS checked_in_speaker_count,
       COALESCE(ro.tracked_completed_registered_count, 0) AS tracked_completed_registered_count,
       COALESCE(ro.no_show_count, 0)                      AS no_show_count,
       ct.last_checked_in_at                              AS last_checked_in_at
  FROM target_users tu
  LEFT JOIN checkin_totals ct ON ct.user_id = tu.user_id
  LEFT JOIN reg_outcomes ro   ON ro.user_id = tu.user_id
```

Notice every invariant satisfied by this single query:
- Zero row multiplication between `event_check_ins` and `event_participations` (aggregated in separate CTEs before joining 1:1 to `target_users`).
- `no_show_count <= tracked_completed_registered_count` always holds!
- Users with zero participations still return `(0, 0, 0, 0, None)`.

---

## 3. API contracts

### 3.1. Additive DTO extensions on existing Admin endpoints

1. **`API-44` (`GET /api/v1/admin/users/{id}` — `AdminUserDetailView` in `src/views/admin.rs`):**
   Add `attendance_summary: UserAttendanceSummaryView` (computed inside the existing `REPEATABLE READ READ ONLY` snapshot in `admin_users::get_detail_with_pending`):
   ```json
   "attendance_summary": {
     "checked_in_attendee_count": 4,
     "checked_in_speaker_count": 1,
     "tracked_completed_registered_count": 5,
     "no_show_count": 1,
     "last_checked_in_at": "2026-11-10T12:15:00Z"
   }
   ```
2. **`API-50..53` (`AdminRegistrationView`) & `API-66` (`AdminWaitlistItemView`):**
   Add `applicant_attendance: ApplicantAttendanceBriefView` inside `applicant` (or top-level on `AdminRegistrationView` / `AdminWaitlistItemView` as `applicant_attendance` so shared `ApplicantBrief` shapes stay untouched):
   ```json
   "applicant_attendance": {
     "checked_in_count": 5,
     "tracked_completed_registered_count": 6,
     "no_show_count": 1
   }
   ```
   (`checked_in_count = checked_in_attendee_count + checked_in_speaker_count`.)
3. **`API-36` (`GET /api/v1/admin/events/{event_id}/attendees` — `AttendeeView` & `AttendeeSummary` in `src/views/registrations.rs`):**
   - Add `checked_in_at: Option<String>` and `check_in_method: Option<String>` (`"qr"` | `"manual"` | `null`) to each `AttendeeView` item (batch-loaded by `(event_id, user_id)`).
   - Add `checked_in: i64` to `AttendeeSummary` (count of `attendee` check-ins on that event).

### 3.2. New `API-77`: `GET /api/v1/admin/users/{id}/attendance`

- **Access:** `RequireAdmin` (`401` unauthenticated, `403` non-admin/suspended, `404` malformed/unknown `user_id`).
- **Query parameters:**
  - `outcome`: optional filter `all` (default) | `checked_in` | `no_show` (`400 validation_failed` on field `outcome`, code `invalid_outcome` for unknown values).
  - `page`, `page_size` (default `20`, max `100` via existing `PageParams`).
- **Scope of rows returned:** Confirmed participations (`attendee/registered` or `speaker/approved`) on non-draft events where the user either checked in (`ci.id IS NOT NULL`) or held a tracked completed attendee registration (`e.status = 'completed'` + ticket issued + event had ≥1 check-in), ordered by `(COALESCE(ci.checked_in_at, e.starts_at) DESC, ep.id DESC)`.
- **Response (`200 OK`, `Cache-Control: no-store`):**
  ```json
  {
    "data": [
      {
        "participation_id": "ed546770-27db-4a0d-b841-39a342c85291",
        "participation_type": "attendee",
        "participation_status": "registered",
        "outcome": "no_show",
        "checked_in_at": null,
        "check_in_method": null,
        "event": {
          "id": "5b166c36-f283-41c4-8fc2-7a034348c98d",
          "title": "Rust Systems Night #4",
          "status": "completed",
          "starts_at": "2026-11-10T12:00:00Z",
          "ends_at": "2026-11-10T15:00:00Z"
        }
      }
    ],
    "meta": { "page": 1, "page_size": 20, "total_pages": 1, "total_items": 1 }
  }
  ```
  (`outcome` is `"checked_in"` when `ci.id IS NOT NULL`, `"no_show"` when `e.status == "completed"` and tracked without check-in.)

---

## 4. User interface

1. **Admin User Detail Page (`frontend/src/pages/admin/AdminUserDetailPage.tsx`):**
   - Add a `"Lịch sử điểm danh & Mức độ tham dự"` card showing `attendance_summary` metrics:
     - `Đã check-in (Người tham dự)`: `checked_in_attendee_count`
     - `Đã check-in (Diễn giả)`: `checked_in_speaker_count`
     - `Vắng mặt không hủy (No-show)`: `no_show_count / tracked_completed_registered_count` (with tooltip/caption explaining: *"Chỉ tính các sự kiện đã hoàn tất có tổ chức quét vé check-in và người dùng giữ suất đã duyệt mà không hủy trước hạn"*).
   - Render a paginated table backed by `API-77` with an `outcome` filter (`Tất cả`, `Đã check-in`, `Vắng mặt (No-show)`) and links to `/admin/events/:eventId`.
2. **Admin Review & Waitlist Curation (`AdminRegistrationDetailPage.tsx`, `AdminRegistrationsQueuePage.tsx`, `AdminWaitlistPage.tsx`):**
   - Display a concise, accessible reliability badge next to the applicant:
     - When `tracked_completed_registered_count === 0 && checked_in_count === 0`: `"Chưa có lịch sử điểm danh"` (neutral tone).
     - When `no_show_count === 0`: `"Điểm danh: X lần · 0 vắng mặt"` (`ink` / positive neutral badge).
     - When `no_show_count > 0`: `"Điểm danh: X lần · Vắng mặt: Y/${tracked} sự kiện"` (`warning` badge, never color-only — clear text + icon, linking to `/admin/users/:applicantId` for full context).
3. **Admin Event Attendee Roster (`AdminEventDetailPage.tsx`):**
   - Add a `"Điểm danh"` column to the event attendees table (`API-36`) showing `"Đã check-in (HH:mm DD/MM)"` or `"Chưa check-in"`, and surface `summary.checked_in` alongside `summary.registered` in the roster header.

---

## 5. File and interface map

Paths below are planned changes, not edits made during planning.

| Action | Path | Responsibility |
|---|---|---|
| Create | `migration/src/m20261804_000001_add_event_check_ins_user_index.rs` *(or generator timestamp)* | Add `ix_event_check_ins_user_time (user_id, checked_in_at DESC, id DESC)`. |
| Modify | `migration/src/lib.rs`, `src/models/event_check_ins.rs` | Wire migration; add `UserAttendanceSummary`, `batch_user_attendance_summaries`, `event_attendee_check_ins_map`, and `find_user_attendance_page` on `event_check_ins::Model`. |
| Modify | `src/services/admin_users.rs`, `src/controllers/admin_users.rs`, `src/views/admin.rs` | Attach `attendance_summary` in `API-44` (`REPEATABLE READ` snapshot) and add `API-77` (`GET /api/v1/admin/users/{id}/attendance`). |
| Modify | `src/services/{participation.rs, waitlist.rs}`, `src/controllers/{admin_events.rs, admin_registrations.rs, admin_waitlist.rs}`, `src/views/{registrations.rs, waitlist.rs}` | Batch-load `applicant_attendance` on `API-50..53` and `API-66`; attach `checked_in_at` / `check_in_method` and `summary.checked_in` on `API-36`. |
| Modify | `frontend/src/types/api.ts`, `frontend/src/pages/admin/{AdminUserDetailPage.tsx, AdminRegistrationDetailPage.tsx, AdminRegistrationsQueuePage.tsx, AdminWaitlistPage.tsx, AdminEventDetailPage.tsx}` | Render attendance summary card, paginated `API-77` history table, applicant reliability badges, and roster check-in column. |
| Create / Extend | `tests/models/attendance_insights.rs`, `tests/requests/{admin_user_attendance.rs, admin_users.rs, admin_registrations.rs, waitlist.rs}`, `frontend/src/components/__tests__/AdminAttendanceInsights.test.tsx` | Cutover/unscanned-event edge cases, `EXPLAIN` index verification, batch-query tests, authz tests, and UI tests. |

---

## 6. Implementation tasks

Each task is a self-contained red/green vertical slice (to be run after `2026-11-17-ticket-check-in.md` is merged). Do not execute until authorized.

### Task 1: Index migration & cutover-safe model aggregation queries

**Files:** Create `migration/src/m20261804_000001_add_event_check_ins_user_index.rs`, `tests/models/attendance_insights.rs`; modify `migration/src/lib.rs`, `src/models/event_check_ins.rs`, `tests/models/mod.rs`.

- [ ] Generate/create the index migration, wire it at `// inject-above` in `migration/src/lib.rs`, and apply `cargo loco db migrate`.
- [ ] Write failing PostgreSQL model tests in `tests/models/attendance_insights.rs` covering every edge case:
  1. **Pre-cutover completed event** (`status = 'completed'`, `attendee/registered`, **no** `event_tickets` row, even if another row has a synthetic check-in): `tracked_completed_registered_count == 0` and `no_show_count == 0`.
  2. **Unscanned / online completed event** (`status = 'completed'`, `attendee/registered` **with** `event_tickets` row, **zero** `event_check_ins` rows on the entire event): `tracked_completed_registered_count == 0` and `no_show_count == 0`.
  3. **Tracked completed event with check-in operated** (User A checked in, User B stayed `registered` without checking in, User C `cancelled` before event, User D stayed `pending`/`waitlisted`, User E checked in as `speaker/approved`):
     - User A: `checked_in_attendee_count = 1, tracked_completed = 1, no_show = 0`.
     - User B: `checked_in_attendee_count = 0, tracked_completed = 1, no_show = 1`.
     - User C (`cancelled`): `tracked_completed = 0, no_show = 0`.
     - User D (`pending`/`waitlisted`): `tracked_completed = 0, no_show = 0`.
     - User E (`speaker/approved` checked in): `checked_in_speaker_count = 1, no_show = 0`.
  4. **Ongoing `published` event** where User A already checked in and User B has not arrived yet: User B still has `no_show = 0` because `e.status != 'completed'`.
  5. **Batch query accuracy:** calling `batch_user_attendance_summaries` with `[A, B, C, D, E, brand_new_user]` returns exact counts for all 6 users in a single SQL query.
- [ ] Implement `batch_user_attendance_summaries`, `event_attendee_check_ins_map`, and `find_user_attendance_page` in `src/models/event_check_ins.rs`. Run `cargo test attendance_insights` until green.

### Task 2: `API-44` user detail summary & `API-77` user attendance history endpoint

**Files:** Modify `src/services/admin_users.rs`, `src/controllers/admin_users.rs`, `src/views/admin.rs`; create `tests/requests/admin_user_attendance.rs` and extend `tests/requests/admin_users.rs`, `tests/requests/mod.rs`.

- [ ] Write failing request tests asserting:
  - `GET /api/v1/admin/users/{id}` (`API-44`) includes `attendance_summary` with exact counts from the same `REPEATABLE READ` snapshot.
  - `GET /api/v1/admin/users/{id}/attendance` (`API-77`):
    - Rejects guests (`401`) and regular users (`403`); returns `404` for unknown/malformed UUIDs.
    - Sets `Cache-Control: no-store`.
    - Filters accurately by `outcome=all`, `outcome=checked_in`, and `outcome=no_show`; returns `400 validation_failed` on `outcome=invalid`.
    - Paginates deterministically without leaking numeric IDs or ticket codes.
- [ ] Implement `API-44` extension and `API-77` route/handler/DTOs. Run `cargo test admin_user_attendance` and `cargo test admin_users`.

### Task 3: Roster check-in status (`API-36`) & batch applicant reliability on review/waitlist (`API-50..53`, `API-66`)

**Files:** Modify `src/services/{participation.rs, waitlist.rs}`, `src/controllers/{admin_events.rs, admin_registrations.rs, admin_waitlist.rs}`, `src/views/{registrations.rs, waitlist.rs}`; extend `tests/requests/{admin_registrations.rs, waitlist.rs}`.

- [ ] Write failing request tests verifying:
  - `API-36` (`/api/v1/admin/events/{id}/attendees`) populates `checked_in_at`, `check_in_method`, and `summary.checked_in` accurately while keeping owner/public endpoints (`API-14..20`) free of attendance summary fields.
  - `API-52` (queue), `API-53` (detail), `API-50`/`51` (approve/reject responses), and `API-66` (`/api/v1/admin/waitlist`) include `applicant_attendance { checked_in_count, tracked_completed_registered_count, no_show_count }` batch-loaded for the page.
- [ ] Implement the batch map lookups and view wiring. Run `cargo test admin_registrations` and `cargo test waitlist` until green.

### Task 4: Admin UI panels and reliability badges

**Files:** Modify `frontend/src/types/api.ts`, `frontend/src/pages/admin/{AdminUserDetailPage.tsx, AdminRegistrationDetailPage.tsx, AdminRegistrationsQueuePage.tsx, AdminWaitlistPage.tsx, AdminEventDetailPage.tsx}`; create `frontend/src/components/__tests__/AdminAttendanceInsights.test.tsx`.

- [ ] Write failing Vitest tests in `AdminAttendanceInsights.test.tsx` covering:
  - `AdminUserDetailPage`: renders `attendance_summary` counters, explains the cutover/tracked-event rule, loads `API-77`, and switches `outcome` filter (`all` / `checked_in` / `no_show`) resetting pagination to page 1.
  - `AdminRegistrationDetailPage`, `AdminRegistrationsQueuePage`, and `AdminWaitlistPage`: render neutral `"Chưa có lịch sử điểm danh"`, positive `"0 vắng mặt"`, and warning `"Vắng mặt: Y/Z sự kiện"` badges with accessible text labels (not color alone) and link to `/admin/users/:id`.
  - `AdminEventDetailPage`: displays `"Đã check-in"` timestamp / method in the attendee roster and `summary.checked_in` count.
- [ ] Implement the TypeScript interfaces and Admin UI components. Run `npm.cmd --prefix frontend test -- AdminAttendanceInsights`, `npm.cmd --prefix frontend run lint`, and `npm.cmd --prefix frontend run build`.

### Task 5: Documentation sync & full verification

**Files:** Modify `docs/SYSTEM_DESIGN.md` (only when implementation is authorized), `docs/UI_DESIGN/DESIGN.md`, `docs/runbooks/ticket-check-in.md`.

- [ ] Document `API-77`, the `API-36`/`44`/`52`/`53`/`66` DTO extensions, and the exact 4-condition `no_show` definition in `docs/SYSTEM_DESIGN.md` and `docs/runbooks/ticket-check-in.md`.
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

## 7. Completion criteria & review questions for user

### Completion checklist (for future implementation)
- [ ] `ix_event_check_ins_user_time` supports fast per-user and batch-applicant attendance queries with zero N+1 queries on Admin queue pages.
- [ ] Historical pre-cutover completed events and unscanned/online events (`0` check-ins recorded on the event) never produce false-positive `no_show_count` increments.
- [ ] Admins see attendance summaries and paginated history on `AdminUserDetailPage` (`API-44`, `API-77`), applicant reliability badges on `AdminRegistrationsQueuePage` / `AdminRegistrationDetailPage` / `AdminWaitlistPage`, and per-attendee check-in status on `AdminEventDetailPage` (`API-36`).
- [ ] Public and non-admin endpoints expose zero cross-user attendance or no-show data, and insights remain informational without auto-blocking applicants.

### Design choices to confirm during your review
1. **Unscanned / online event rule:** Do you agree with counting a completed event toward `no_show_count` **only** when at least one check-in was recorded at that event (so online webinars or meetups where staff didn't scan tickets at the door never falsely mark everyone as a no-show)?
2. **Informational vs. policy enforcement:** Keep `no_show_count` purely informational for human Admin review on `pending` / `waitlisted` queues (proposed above), or would you eventually want an optional warning confirmation dialog when approving an applicant with e.g. ≥3 past no-shows?
