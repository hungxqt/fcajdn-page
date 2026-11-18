# Event Agenda Scheduling and Opt-In Slide Sharing Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.
>
> **Execution boundary:** This document is a plan only. Do not implement code, run migrations, install dependencies, commit, or deploy until the user reviews this plan and explicitly authorizes execution. Resolve available equivalents of the template's skill names when implementation is requested. Do not modify `docs/SYSTEM_DESIGN.md` or `install.ps1` during planning.

**Goal:** Turn the flat approved-speaker list on public event pages into a structured, time-ordered session agenda with optional room/track labels, and let confirmed event participants securely download presentation slides after event start when **both** the speaker and an Admin have opted in.

**Architecture:** Extend `speaker_submissions` with nullable session schedule columns (`session_starts_at`, `session_ends_at`, `session_room`, `display_order`) and two-party slide-sharing flags (`speaker_share_slides`, `admin_share_slides_approved`). Enforce cross-table `[event.starts_at, event.ends_at]` bounds under `events FOR UPDATE` in both Admin session scheduling and `API-32` event updates. Reset `admin_share_slides_approved = false` atomically whenever a newly uploaded file supersedes the active file (`API-27`) to preserve `ADR-022` safety. Issue short-lived presigned GET URLs (`Cache-Control: no-store`) only to active confirmed participants (`attendee/registered`, `speaker/approved`, or `Admin`) once `now >= event.starts_at`.

**Tech Stack:** Existing Rust 1.95.0, Loco 1.3.1, Axum 0.8, SeaORM 2.0, PostgreSQL 17, OpenDAL (`storage_aws_s3`), React 19, TypeScript, Vite, Vitest and Testing Library. Zero new Rust crates, zero new npm packages, zero new background workers or cron jobs.

**Spec:** Finding 2 in `docs/superpowers/2026-11-17-feature-recommendations.md` and sections 1–6 below. Baseline references: `docs/SYSTEM_DESIGN.md` §4.5 (submission files & storage), §6.6 (`speaker_submissions`), §7.10 (authorization policies), §8.6.3 (`API-16` program), `Q37` & `ADR-021`/`ADR-022` (private slides & deferred malware scan), `AGENTS.md`, `.claude/skills/loco/SKILL.md`, and `docs/UI_DESIGN/DESIGN.md`. All new contracts in this document are **Proposed / Pending review**.

---

## Global constraints

- Follow `AGENTS.md`, `.claude/skills/loco/SKILL.md`, and `.claude/skills/loco/doctrine.md`.
- **“Generate, then edit.”** Generate the additive migration via `cargo loco generate migration event_agenda_and_slide_sharing` (appending at the end of `migration/src/lib.rs` after `m20261117_145934_event_tickets` and any preceding feature migration) and regenerate `src/models/_entities/*` with `cargo loco db entities` after migrating the dev DB; never hand-edit `_entities/`. Never edit any already-applied migration.
- **“Use the batteries.”** Reuse `ctx.storage.presign_get`, `SubmissionFilesSettings::download_url_ttl_seconds`, `OptionalUser`, `CurrentUser`, `RequireAdmin`, `ValidJson`, and `PageParams`. No new S3 client, proxy streaming endpoint, or frontend calendar library is needed for session cards.
- **“Fat model, slim controller.”** Place schedule validation, out-of-bounds checks, deterministic program ordering, and slide-sharing state helpers on `src/models/speaker_submissions.rs` and pure authorization functions in `src/authz/policies.rs`; keep controllers thin.
- **Raw SQL migration safety:** Start `MigrationTrait::up` with `SET LOCAL lock_timeout = '5s';` (no manual `BEGIN`/`COMMIT`) and add `CHECK` constraints with `NOT VALID` followed by `VALIDATE CONSTRAINT`.
- **Global lock order (`docs/SYSTEM_DESIGN.md` §5.6):** `events FOR UPDATE` → `event_participations` (`id ASC`) → `speaker_submissions FOR UPDATE` → `speaker_submission_files FOR UPDATE` → `users FOR SHARE` (`id ASC`). Storage `presign_get` **never** runs inside a DB transaction.
- **Two-party slide-sharing & `ADR-022` bait-and-switch defense:**
  1. Both `speaker_share_slides` and `admin_share_slides_approved` default to `false` (preserving `Q37` private-by-default semantics).
  2. An Admin cannot set `admin_share_slides_approved = true` on their **own** submission (`403 forbidden`, matching `Q41` self-review prevention) or when the submission currently has **no** `active` file (`409 slide_file_required`).
  3. Whenever `submission_files::complete_upload` (`API-27`) promotes a new `pending` file to `active` (superseding the previous file), it **must** reset `admin_share_slides_approved = false` in the same transaction so a replaced file cannot inherit prior Admin approval without re-inspection.
- **Zero storage-key / guest-URL leak:** `API-16` (`GET /api/v1/events/{event_id}/program`) never returns `object_key` or presigned URLs; presigned GET URLs are minted exclusively by authenticated `API-75` with `Cache-Control: no-store`.
- **Vietnamese timezone display rule (`docs/SYSTEM_DESIGN.md` §8.17):** Display session times in `Asia/Ho_Chi_Minh` (`DEFAULT_DISPLAY_TIME_ZONE` in `frontend/src/lib/format.ts`) without IANA labels in public UI, while Admin schedule inputs preserve the event's configured IANA `timezone` just like `AdminEventFormPage.tsx`.
- Future verification commands before completion: `cargo fmt --all`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `npm.cmd --prefix frontend run lint`, `npm.cmd --prefix frontend test`, and `npm.cmd --prefix frontend run build`.

---

## 1. Verified baseline and scope

Inspected on 2026-11-17. Recheck before implementation.

| Existing file | Relevant current behavior |
|---|---|
| `migration/src/lib.rs` | Lists applied migrations through `m20261702_000001_waitlist_fallback_notification_types` plus `m20261117_145934_event_tickets`. New migrations append at `// inject-above`. |
| `src/models/_entities/speaker_submissions.rs` & `src/models/speaker_submissions.rs` | Stores `topic_title`, `topic_description`, `speaker_bio`, `tags`, `estimated_duration_minutes`, `notes_to_admin`, `submitted_at`, `reviewed_by`, `reviewed_at`, `review_note`. Has no schedule or slide-sharing columns. |
| `src/services/events.rs` (`public_program`, lines 925–998) | Queries `approved` speaker submissions for non-draft events ordered by `(reviewed_at ASC NULLS LAST, id ASC)`. Does not inspect viewer identity or `speaker_submission_files`. |
| `src/services/events.rs` (`update`, lines 360–500) | Validates `max_speakers >= approved_speaker_count` under `events FOR UPDATE`; currently has no session time bounds to check when `starts_at`/`ends_at` change. |
| `src/services/submission_files.rs` (`complete_upload`, lines 937–1020; `delete_file`, lines 1025–1116; `presign_download_inner`, lines 1118–1190) | Promotes validated `PDF`/`PPTX` to `active` (superseding prior `active` file), soft-deletes files before `materials_deadline`, and issues 300s presigned GET URLs strictly for the author (`API-29`) or Admin (`API-42`). Also note `soft_delete_expired_retention` already keeps `active` files of `approved` submissions on `completed` events indefinitely (`BL-05`). |
| `src/authz/policies.rs` | Pure policy functions (`can_view_online_url`, `can_download_submission_file`, `can_review_submission`). |
| `src/controllers/events.rs` (`program`, lines 128–154) | `GET /api/v1/events/{event_id}/program` (`API-16`) currently does not extract `OptionalUser`. |
| `src/views/speaker_submissions.rs` | Defines `SpeakerSubmissionView`, `AdminSpeakerSubmissionView`, `AdminSpeakerSubmissionSummaryView`, and `PublicProgramItemView`. |
| `frontend/src/components/events/ProgramTab.tsx` & `frontend/src/pages/public/EventDetailPage.tsx` | Renders flat approved talk cards with title, speaker name, duration badge, description, bio, and tags. |
| `frontend/src/pages/me/MySubmissionDetailPage.tsx` & `frontend/src/pages/admin/AdminSubmissionDetailPage.tsx` | Speaker detail manages proposal edits and `SlideUploader`; Admin detail manages approve/reject and admin slide download (`API-42`). |

### Proposed product defaults (for user review)

1. **API numbering (`API-73..75`):** Since `API-01..69` are implemented on `main` and `docs/superpowers/plans/2026-11-17-ticket-check-in.md` proposes `API-70..72`, this plan proposes **`API-73..75`** (re-verifying the live API registry right before implementation).
2. **Parallel tracks allowed:** Multiple approved talks on the same event **may** have overlapping `[session_starts_at, session_ends_at)` intervals (supporting multi-track/multi-room events via `session_room` and `display_order`).
3. **Unscheduled talks remain valid:** Session times are optional. Approved talks without `session_starts_at` still appear in `API-16` after scheduled talks, ordered by `(display_order ASC, reviewed_at ASC NULLS LAST, id ASC)` — preserving 100% backward-compatible ordering when no schedule is set.
4. **Event window guard on `API-32` (`events::update`):** If an Admin changes an event's `starts_at` or `ends_at` such that any currently `approved` submission's `[session_starts_at, session_ends_at]` would fall outside `[new_starts_at, new_ends_at]`, `API-32` fails safely with `409 session_schedule_out_of_bounds` (`errors = { "out_of_bounds_count": N }`) instead of silently corrupting or deleting session times. (Withdrawn/rejected submissions do not block event edits.)
5. **Post-event speaker slide-sharing control:** Speakers can opt in or revoke `speaker_share_slides` at submission (`API-21`), during pending edit (`API-24`), and at any time while `pending` or `approved` on a `published` or `completed` event (`API-74`), so a speaker can immediately revoke attendee downloads even after an event finishes.
6. **Attendee slide download timing & audience:** Shared slides become downloadable via `API-75` once `now >= event.starts_at` on `published` or `completed` events (never on `draft` or `cancelled` events, and never before `event.starts_at`), exclusively for active `attendee/registered` participants, active `speaker/approved` participants of the same event, and active `Admin`s.

---

## 2. Database and domain contracts

### 2.1. Schema migration (`event_agenda_and_slide_sharing`)

Additive raw SQL migration on `speaker_submissions`:

```sql
SET LOCAL lock_timeout = '5s';

ALTER TABLE speaker_submissions
  ADD COLUMN session_starts_at timestamptz,
  ADD COLUMN session_ends_at timestamptz,
  ADD COLUMN session_room varchar(120),
  ADD COLUMN display_order integer NOT NULL DEFAULT 0,
  ADD COLUMN speaker_share_slides boolean NOT NULL DEFAULT false,
  ADD COLUMN admin_share_slides_approved boolean NOT NULL DEFAULT false;

ALTER TABLE speaker_submissions
  ADD CONSTRAINT ck_speaker_submissions_session_bounds CHECK (
    (session_starts_at IS NULL) = (session_ends_at IS NULL)
    AND (session_starts_at IS NULL OR session_starts_at < session_ends_at)
  ) NOT VALID,
  ADD CONSTRAINT ck_speaker_submissions_session_room_len CHECK (
    session_room IS NULL OR char_length(btrim(session_room)) BETWEEN 1 AND 120
  ) NOT VALID,
  ADD CONSTRAINT ck_speaker_submissions_display_order_range CHECK (
    display_order BETWEEN 0 AND 10000
  ) NOT VALID;

ALTER TABLE speaker_submissions VALIDATE CONSTRAINT ck_speaker_submissions_session_bounds;
ALTER TABLE speaker_submissions VALIDATE CONSTRAINT ck_speaker_submissions_session_room_len;
ALTER TABLE speaker_submissions VALIDATE CONSTRAINT ck_speaker_submissions_display_order_range;

CREATE INDEX ix_speaker_submissions_agenda_order
  ON speaker_submissions (
    session_starts_at ASC NULLS LAST,
    display_order ASC,
    reviewed_at ASC NULLS LAST,
    id ASC
  );
```

### 2.2. State & lifecycle invariants

| Invariant | Enforcement layer | Exact rule |
|---|---|---|
| **Start/end pair & ordering** | DB (`ck_speaker_submissions_session_bounds`) + Model | `session_starts_at` and `session_ends_at` are either both `NULL` or both set with `session_starts_at < session_ends_at`. |
| **Session inside event window** | Service (`events FOR UPDATE`) | For every `approved` submission with non-null session times, `event.starts_at <= session_starts_at` and `session_ends_at <= event.ends_at`. Checked on `API-73` schedule write and on `API-32` event time update (`409 session_schedule_out_of_bounds`). |
| **Schedule edit eligibility** | Service (`API-73`) | Event must be `published` (`cancelled`/`completed` → `409 event_not_open_for_speaker_applications`, `draft` → `404`) and submission participation must be `speaker/approved` (else `409 submission_not_approved`). Any active Admin may edit session logistics (`session_starts_at`, `session_ends_at`, `session_room`, `display_order`). |
| **Two-party slide sharing (`ADR-022`)** | Service + Policy | Shared iff `part.status == 'approved'`, active file exists (`file.status == 'active'`), `sub.speaker_share_slides == true`, and `sub.admin_share_slides_approved == true`. |
| **No self-approval of slide sharing** | Policy + Service (`API-73`) | Setting `admin_share_slides_approved = true` requires `admin.id != part.user_id` (`403 forbidden`, checked under lock before idempotency) and an existing `active` file on `sub.id` (`409 slide_file_required`). Setting `admin_share_slides_approved = false` (revoking sharing) is allowed for any active Admin and when no file exists. |
| **Reset on file replacement / deletion** | Service (`API-27` & `API-28`) | In `submission_files::complete_upload` (`API-27`), when promoting a `pending` file to `active`, set `sub.admin_share_slides_approved = false` in the same TX. In `submission_files::delete_file` (`API-28`), when deleting an `active` file, also set `sub.admin_share_slides_approved = false`. |
| **Attendee download gate (`API-75`)** | Policy + Service | Requires active authenticated user, `event.status IN ('published', 'completed')`, `Utc::now() >= event.starts_at`, `part.status == 'approved'`, `file.status == 'active'`, `sub.speaker_share_slides && sub.admin_share_slides_approved`, and caller is active `Admin` or holds `attendee/registered` or `speaker/approved` on `event.id`. |

---

## 3. API contracts

### 3.1. Endpoint summary

| ID | Method & Path | Actor | Purpose |
|---|---|---|---|
| `API-16` *(extended)* | `GET /api/v1/events/{event_id}/program` | Public (`OptionalUser`) | Returns approved talks in agenda order (`session_starts_at ASC NULLS LAST, display_order ASC, reviewed_at ASC NULLS LAST, id ASC`) with schedule fields and gated `shared_slide` metadata. |
| `API-21` / `API-24` *(extended)* | `POST /api/v1/events/{event_id}/speaker-submissions` & `PATCH /api/v1/me/speaker-submissions/{id}` | Active User / Owner | Optional `speaker_share_slides: bool` (defaults to `false` on `API-21`; omitted = unchanged on `API-24`). |
| `API-73` *(new)* | `PATCH /api/v1/admin/speaker-submissions/{id}/schedule` | Active Admin (`RequireAdmin`) | Updates agenda slot (`session_starts_at`, `session_ends_at`, `session_room`, `display_order`) and/or `admin_share_slides_approved` on an `approved` submission. |
| `API-74` *(new)* | `PATCH /api/v1/me/speaker-submissions/{id}/slide-sharing` | Active Owner (`CurrentUser`) | Toggles `speaker_share_slides: bool` on own `pending` or `approved` submission (`published` or `completed` event). |
| `API-75` *(new)* | `GET /api/v1/events/{event_id}/program/{submission_id}/slides/download-url` | Confirmed Participant / Admin (`CurrentUser`) | Issues short-lived presigned GET URL (`Cache-Control: no-store`) for shared active slides once `now >= event.starts_at`. |

### 3.2. `API-16` extended `PublicProgramItemView`

```json
{
  "submission_id": "ed546770-27db-4a0d-b841-39a342c85291",
  "topic_title": "Zero-Downtime Migrations in PostgreSQL 17",
  "topic_description": "Patterns for NOT VALID constraints and lock timeouts.",
  "tags": ["rust", "postgresql"],
  "estimated_duration_minutes": 45,
  "session_starts_at": "2026-12-20T02:00:00Z",
  "session_ends_at": "2026-12-20T02:45:00Z",
  "session_room": "Hội trường A",
  "display_order": 10,
  "speaker": {
    "id": "5b166c36-f283-41c4-8fc2-7a034348c98d",
    "name": "Nguyễn An",
    "bio": "Backend Engineer"
  },
  "shared_slide": {
    "original_filename": "pg17-migrations.pdf",
    "file_kind": "pdf",
    "size_bytes": 2458112,
    "can_download": true
  }
}
```

- `shared_slide` is `null` whenever: no `active` file exists, `!(speaker_share_slides && admin_share_slides_approved)`, `event.status == 'cancelled'`, or `now < event.starts_at`.
- When `shared_slide` is non-null: `can_download` is `true` iff the `OptionalUser` caller is an `active` user who is an `Admin` or holds an `attendee/registered` or `speaker/approved` participation on `event_id` (`false` for guests, `pending`, `waitlisted`, `rejected`, `cancelled`).
- When `OptionalUser` is present on `API-16`, include `Vary: Authorization` and `Cache-Control: private, no-store` so a proxy/browser never caches `can_download: true` across accounts.

### 3.3. `API-73` (`PATCH /api/v1/admin/speaker-submissions/{id}/schedule`)

Request body (`#[serde(deny_unknown_fields)]`, at least one field required else `400 validation_failed` `at_least_one_field_required`):

```json
{
  "session_starts_at": "2026-12-20T02:00:00Z",
  "session_ends_at": "2026-12-20T02:45:00Z",
  "session_room": "Hội trường A",
  "display_order": 10,
  "admin_share_slides_approved": true
}
```

Patch semantics (matching `events::update` PATCH conventions):
- Omitted field = keep stored value; explicit `null` on `session_starts_at` + `session_ends_at` clears the scheduled time slot; explicit `null` on `session_room` clears the room.
- After merging with stored values:
  - If only one of `(session_starts_at, session_ends_at)` is non-null → `400 validation_failed` (`code: "session_time_pair_required"`).
  - If `session_starts_at >= session_ends_at` → `400 validation_failed` (`field: "session_ends_at"`, `code: "end_before_start"`).
  - If `session_starts_at < event.starts_at || session_ends_at > event.ends_at` → `400 validation_failed` (`field: "session_starts_at"`, `code: "outside_event_window"`).
  - `session_room`: single-line trimmed, `1..=120` chars (`""` after trim → `400 validation_failed`; use `null` to clear).
  - `display_order`: `0..=10000` (`out_of_range`).
  - `admin_share_slides_approved: true`: requires `admin.id != part.user_id` (`403 forbidden`), an `active` file on `sub.id` (`409 slide_file_required`), and returns updated `AdminSpeakerSubmissionView` (extended with schedule & slide-sharing fields).

### 3.4. `API-74` (`PATCH /api/v1/me/speaker-submissions/{id}/slide-sharing`)

- Request body (`#[serde(deny_unknown_fields)]`): `{ "speaker_share_slides": true }`.
- Access: `CurrentUser` owner (`can_view_own_participation` — non-owner returns `404`, even for Admin, preserving `BL-06` owner-only `/me/*` isolation!).
- Preconditions under lock (`events FOR SHARE` → `event_participations FOR SHARE` → `speaker_submissions FOR UPDATE`):
  - `part.status` in `("pending", "approved")` (else `409 submission_not_eligible_for_sharing`).
  - `event.status` in `("published", "completed")` (`draft` → `404`, `cancelled` → `409 event_not_open_for_speaker_applications`).
- Returns `200 OK` with updated `SpeakerSubmissionView`.

### 3.5. `API-75` (`GET /api/v1/events/{event_id}/program/{submission_id}/slides/download-url`)

- Access: `CurrentUser` (`401` for guests; `403` if suspended).
- Lookup & checks (read-only DB queries, then `ctx.storage.presign_get` outside any TX):
  - `event` by `event_id` (`404` if missing or `draft`; `409 slides_not_available` with `reason = "event_cancelled"` if cancelled, or `reason = "event_not_started"` if `Utc::now() < event.starts_at`).
  - `submission` by `submission_id` belonging to `event.id` with `part.status == "approved"` (`404` otherwise — never leak unapproved/other-event submissions!).
  - Active file exists and `sub.speaker_share_slides && sub.admin_share_slides_approved` (`404` or `409 slides_not_shared` — return `409 slides_not_available { reason: "not_shared" }` for approved program talks without shared slides).
  - Viewer authorization (`can_download_shared_program_slide`): active `Admin`, OR viewer has `attendee/registered` or `speaker/approved` participation on `event.id` (`403 forbidden` for non-participants, `pending`, `waitlisted`, `rejected`, `cancelled`).
- Response: `200 OK` with `Cache-Control: no-store` and `DownloadUrlView { url, download_url, expires_at }`.

### 3.6. Owner & Admin DTO extensions (`SpeakerSubmissionView`, `AdminSpeakerSubmissionView`, `AdminSpeakerSubmissionSummaryView`)

Add to both `SpeakerSubmissionView` and `AdminSpeakerSubmissionView`:
- `session_starts_at: Option<String>`
- `session_ends_at: Option<String>`
- `session_room: Option<String>`
- `display_order: i32`
- `speaker_share_slides: bool`
- `admin_share_slides_approved: bool`
- `slides_shared_publicly: bool` (derived: `part.status == "approved" && file.is_some() && sub.speaker_share_slides && sub.admin_share_slides_approved`)

Add to `AdminSpeakerSubmissionSummaryView`:
- `session_starts_at: Option<String>`
- `session_room: Option<String>`
- `slides_shared_publicly: bool`

---

## 4. User interface

1. **Public & Participant Agenda (`frontend/src/components/events/ProgramTab.tsx` & `EventDetailPage.tsx`):**
   - Render scheduled talks as a structured timeline: show local time range (`HH:mm – HH:mm`, plus date when the event spans multiple calendar days in `Asia/Ho_Chi_Minh`) and `session_room` badge (`MapPin` / room chip) above the talk title. Unscheduled talks render in a clean `"Chưa xếp khung giờ"` section below scheduled slots (or seamlessly as standard cards when zero talks on the event have times).
   - When `item.shared_slide` is present:
     - If `item.shared_slide.can_download === true`: show an accessible `"Tải tài liệu ({{ PDF/PPTX }} · {{ size }})"` button that calls `API-75` and opens the presigned URL in a new tab (`noopener,noreferrer`) with in-flight disable + inline error alert.
     - If `item.shared_slide.can_download === false`: show a muted informational badge `"Tài liệu trình bày dành cho người tham dự đã xác nhận"` (prompting guests to log in or noting confirmed-attendee requirement without a broken button).
2. **Speaker Submission Forms & Detail (`SubmissionForm.tsx` & `MySubmissionDetailPage.tsx`):**
   - In `SubmissionForm.tsx`: add an unchecked-by-default checkbox `"Cho phép chia sẻ tệp slide với người tham dự đã xác nhận sau khi sự kiện bắt đầu (cần Quản trị viên duyệt tệp)"`.
   - In `MySubmissionDetailPage.tsx`:
     - Display assigned `session_starts_at`–`session_ends_at` and `session_room` when scheduled by Admin.
     - Add a `"Chia sẻ slide với người tham dự"` card showing both gates (`Diễn giả đồng ý` + `Quản trị viên phê duyệt tệp`), with a toggle button calling `API-74` whenever `status` is `pending` or `approved` on a `published`/`completed` event, and a clear note that uploading a new slide file resets Admin file approval.
3. **Admin Submission & Event Detail (`AdminSubmissionDetailPage.tsx` & `AdminEventDetailPage.tsx`):**
   - In `AdminSubmissionDetailPage.tsx`: when `submission.status === 'approved'`, show a `"Lịch trình phiên & Chia sẻ tài liệu"` management panel:
     - Start/end datetime inputs (interpreted in `event.timezone`, displaying event bounds for reference), optional `session_room` input, `display_order` numeric input, and `"Lưu lịch phiên"` + `"Xóa khung giờ"` actions calling `API-73`.
     - Slide-sharing approval control: displays whether the speaker opted in (`speaker_share_slides`), disables approval if no active file exists or if `isSelfSubmission` (`Q41`), and lets another active Admin approve/revoke `admin_share_slides_approved` via `API-73` after inspecting the file (`API-42`).
   - In `AdminEventDetailPage.tsx`: show scheduled time/room chips next to approved speaker submissions with quick links to edit each talk's schedule.

---

## 5. File and interface map

Paths below are planned changes, not edits made during planning.

| Action | Path | Responsibility |
|---|---|---|
| Create | `migration/src/m20261802_000001_event_agenda_and_slide_sharing.rs` *(or generator timestamp)* | Additive columns, `CHECK` constraints (`NOT VALID` + `VALIDATE`), and `ix_speaker_submissions_agenda_order` index on `speaker_submissions`. |
| Modify | `migration/src/lib.rs`, `src/models/_entities/speaker_submissions.rs` | Register migration; regenerate `_entities` via `cargo loco db entities`. |
| Modify | `src/models/speaker_submissions.rs` | Constants (`SESSION_ROOM_MAX_LENGTH`, `MAX_DISPLAY_ORDER`), schedule validation helpers, and `count_out_of_bounds_approved_sessions` query. |
| Modify | `src/authz/policies.rs` | Pure `can_approve_slide_sharing` and `can_download_shared_program_slide` policies + exhaustive truth-table unit tests. |
| Modify | `src/errors.rs` | New `AppError` variants (`SubmissionNotApproved`, `SessionScheduleOutOfBounds { out_of_bounds_count }`, `SlideFileRequired`, `SlidesNotAvailable { reason }`) + constraint mappings. |
| Modify | `src/services/speaker_submissions.rs` | Extend `submit_proposal` (`API-21`) and `edit_pending_proposal` (`API-24`) with `speaker_share_slides`; add `update_owner_slide_sharing` (`API-74`) and `admin_update_schedule_and_sharing` (`API-73`). |
| Modify | `src/services/events.rs` | Add out-of-bounds session check in `events::update` (`API-32`); extend `events::public_program` (`API-16`) with agenda sort order, `OptionalUser` eligibility, and batch active-file lookup. |
| Modify | `src/services/submission_files.rs` | Reset `admin_share_slides_approved = false` on `complete_upload` (`API-27`) and `delete_file` (`API-28`); add `presign_shared_program_slide` (`API-75`). |
| Modify | `src/controllers/{events.rs, speaker_submissions.rs, admin_speaker_submissions.rs}`, `src/views/speaker_submissions.rs` | Wire `OptionalUser` + headers on `API-16`, add `API-73`, `API-74`, `API-75` handlers/routes, and extend DTOs. |
| Modify | `frontend/src/types/api.ts`, `frontend/src/lib/submissionFilesApi.ts`, `frontend/src/components/events/ProgramTab.tsx`, `frontend/src/components/submissions/SubmissionForm.tsx`, `frontend/src/pages/me/MySubmissionDetailPage.tsx`, `frontend/src/pages/admin/{AdminSubmissionDetailPage.tsx, AdminEventDetailPage.tsx}` | Timeline agenda UI, attendee slide download button, speaker opt-in toggle, and Admin schedule + slide-approval editor. |
| Create / Extend | `tests/migration/tc_mig_agenda_sharing.rs`, `tests/requests/{program_agenda_and_slides.rs, speaker_submissions.rs, submission_files.rs, events_write.rs}`, `frontend/src/components/__tests__/AgendaAndSlideSharing.test.tsx` | End-to-end DB, policy, storage/MinIO, race, and UI test coverage. |

---

## 6. Implementation tasks

Each task is a self-contained red/green vertical slice. Do not execute until authorized.

### Task 1: Schema migration, entity regeneration, and model/policy invariants

**Files:** Create `migration/src/m20261802_000001_event_agenda_and_slide_sharing.rs`, `tests/migration/tc_mig_agenda_sharing.rs`. Modify `migration/src/lib.rs`, `src/models/_entities/speaker_submissions.rs` (via `cargo loco db entities`), `src/models/speaker_submissions.rs`, `src/authz/policies.rs`, `src/errors.rs`, `tests/migration/mod.rs`.

- [ ] Generate/create the additive migration implementing §2.1, register it at `// inject-above` in `migration/src/lib.rs`, apply `cargo loco db migrate`, and run `cargo loco db entities`.
- [ ] Write failing PostgreSQL migration tests in `tests/migration/tc_mig_agenda_sharing.rs` proving:
  - Existing `speaker_submissions` rows default to `session_starts_at = NULL`, `session_ends_at = NULL`, `session_room = NULL`, `display_order = 0`, `speaker_share_slides = false`, `admin_share_slides_approved = false`.
  - `ck_speaker_submissions_session_bounds` rejects half-null pairs and `session_starts_at >= session_ends_at`, and accepts both `NULL` or `session_starts_at < session_ends_at`.
  - `ck_speaker_submissions_session_room_len` rejects `""` / `"   "` and >120 chars; `ck_speaker_submissions_display_order_range` rejects `-1` and `10001`.
- [ ] Write exhaustive truth-table unit tests in `src/authz/policies.rs` for:
  - `can_approve_slide_sharing(admin, speaker_user_id)` (active Admin, `admin.id != speaker_user_id`).
  - `can_download_shared_program_slide(...)` across every combination of role (`User`/`Admin`), account status (`Active`/`Suspended`), event status (`Draft`/`Published`/`Cancelled`/`Completed`), `now < starts_at` vs `now >= starts_at`, viewer participation (`None`, `attendee/pending`, `attendee/waitlisted`, `attendee/registered`, `attendee/rejected`, `attendee/cancelled`, `speaker/pending`, `speaker/approved`, `speaker/withdrawn`), `speaker_share_slides`, `admin_share_slides_approved`, and `file_status`.
- [ ] Implement the model helpers, error variants (`src/errors.rs`), and policy functions until `cargo test tc_mig_agenda_sharing` and `cargo test --lib` pass.

### Task 2: Admin session scheduling (`API-73`), `API-32` bounds protection, and file-swap reset

**Files:** Modify `src/services/{speaker_submissions.rs, events.rs, submission_files.rs}`, `src/controllers/{admin_speaker_submissions.rs, speaker_submissions.rs}`, `src/views/speaker_submissions.rs`. Extend `tests/requests/{speaker_submissions.rs, submission_files.rs, events_write.rs}`.

- [ ] Write failing request/integration tests asserting:
  1. `API-73` sets and updates `session_starts_at`, `session_ends_at`, `session_room`, and `display_order` on an `approved` submission within `[event.starts_at, event.ends_at]`; clears slot when both timestamps are `null`; rejects `pending`/`rejected`/`withdrawn` submissions (`409 submission_not_approved`), half-set times (`400`), reversed times (`400`), and times outside `[event.starts_at, event.ends_at]` (`400 outside_event_window`).
  2. `API-32` (`PATCH /api/v1/admin/events/{id}`): narrowing or shifting `starts_at`/`ends_at` so an `approved` talk's scheduled slot falls outside the new window returns `409 session_schedule_out_of_bounds` (`out_of_bounds_count: 1`) without mutating the event; shifting `starts_at`/`ends_at` while keeping scheduled talks inside the window succeeds (`200`).
  3. `API-74` (`PATCH /api/v1/me/speaker-submissions/{id}/slide-sharing`): owner can toggle `speaker_share_slides` on `pending` and `approved` talks (`published` and `completed` events); non-owner (including an Admin!) receives `404` (`BL-06`).
  4. `API-73` slide-sharing approval: rejects self-approval (`403 forbidden`), rejects when no `active` file exists (`409 slide_file_required`), succeeds when another active Admin approves an existing `active` file, and allows any active Admin to revoke (`admin_share_slides_approved = false`).
  5. **Bait-and-switch defense (`ADR-022`):** after both `speaker_share_slides = true` and `admin_share_slides_approved = true` are set on an active file, uploading and completing a replacement file (`API-26` + `API-27`) or deleting the file (`API-28`) atomically resets `admin_share_slides_approved = false`!
- [ ] Implement the service transitions, `API-32` check under `events FOR UPDATE`, `API-27`/`API-28` reset, controller routes, and owner/admin view fields. Run targeted request suites until green.

### Task 3: Agenda-ordered `API-16` program & protected attendee slide download (`API-75`)

**Files:** Modify `src/services/{events.rs, submission_files.rs}`, `src/controllers/events.rs`, `src/views/speaker_submissions.rs`; create `tests/requests/program_agenda_and_slides.rs` and wire into `tests/requests/mod.rs`.

- [ ] Write failing request & storage integration tests in `tests/requests/program_agenda_and_slides.rs`:
  1. `API-16` returns approved talks ordered by `(session_starts_at ASC NULLS LAST, display_order ASC, reviewed_at ASC NULLS LAST, id ASC)`, preserving legacy order when all talks are unscheduled.
  2. Before `event.starts_at`: `API-16` returns `shared_slide: null` for everyone, and `API-75` returns `409 slides_not_available` (`reason: "event_not_started"`).
  3. At or after `event.starts_at` (`published` and `completed` events):
     - If either `speaker_share_slides` or `admin_share_slides_approved` is `false` (or file was deleted/replaced without re-approval): `shared_slide` is `null` and `API-75` returns `409 slides_not_available` (`reason: "not_shared"`).
     - If both flags are `true` and an `active` file exists:
       - Guest on `API-16` sees `shared_slide.can_download == false` and receives `401` on `API-75`.
       - `pending`, `waitlisted`, `rejected`, or `cancelled` user sees `can_download == false` and receives `403` on `API-75` (`Vary: Authorization`, `Cache-Control: private, no-store` verified on authenticated `API-16`).
       - Confirmed `attendee/registered`, `speaker/approved` on the same event, and active `Admin` see `can_download == true` and receive `200` with `Cache-Control: no-store` + valid presigned GET URL on `API-75` (never exposing raw `object_key` in `API-16`).
  4. Cancelled event returns `shared_slide: null` on `API-16` and `409` (`reason: "event_cancelled"`) on `API-75`.
- [ ] Implement `OptionalUser` extraction + caching headers on `API-16`, batch active-file lookup in `events::public_program`, and `submission_files::presign_shared_program_slide` (`API-75`). Run `cargo test program_agenda_and_slides` and `cargo test events_read`.

### Task 4: Frontend agenda timeline, speaker sharing controls, and Admin schedule editor

**Files:** Modify `frontend/src/types/api.ts`, `frontend/src/lib/submissionFilesApi.ts`, `frontend/src/lib/format.ts`, `frontend/src/components/events/ProgramTab.tsx`, `frontend/src/pages/public/EventDetailPage.tsx`, `frontend/src/components/submissions/SubmissionForm.tsx`, `frontend/src/pages/me/MySubmissionDetailPage.tsx`, `frontend/src/pages/admin/{AdminSubmissionDetailPage.tsx, AdminEventDetailPage.tsx}`; create `frontend/src/components/__tests__/AgendaAndSlideSharing.test.tsx`.

- [ ] Write failing Vitest tests in `frontend/src/components/__tests__/AgendaAndSlideSharing.test.tsx` covering:
  - `ProgramTab`: renders formatted `Asia/Ho_Chi_Minh` session start–end times and `session_room` badges for scheduled talks, groups/labels unscheduled talks cleanly, triggers `API-75` download when `can_download === true` (with double-click guard), and renders the confirmed-attendee notice when `can_download === false`.
  - `SubmissionForm` & `MySubmissionDetailPage`: opt-in checkbox defaults to `false`; owner detail displays schedule slot and toggles `speaker_share_slides` via `API-74`, showing dual-gate status (`Diễn giả` + `Quản trị viên`).
  - `AdminSubmissionDetailPage`: renders schedule form and slide-approval toggle for `approved` submissions, blocks self-approval when `user.id === submission.applicant.id`, disables slide approval when `submission.file === null`, and submits `API-73` updates cleanly.
- [ ] Implement the TypeScript interfaces, API helpers, and accessible React UI components using existing design tokens (`docs/UI_DESIGN/DESIGN.md`).
- [ ] Run `npm.cmd --prefix frontend test -- AgendaAndSlideSharing`, `npm.cmd --prefix frontend run lint`, and `npm.cmd --prefix frontend run build`.

### Task 5: Reconciliation queries, documentation sync, and full verification

**Files:** Modify `deploy/monitoring/queries.sql`, `docs/SYSTEM_DESIGN.md` (only when implementation is authorized), `docs/UI_DESIGN/DESIGN.md`.

- [ ] Add a reconciliation query to `deploy/monitoring/queries.sql` asserting zero `approved` `speaker_submissions` have session times outside their parent event's `[starts_at, ends_at]` or have `admin_share_slides_approved = true` without an `active` `speaker_submission_files` row.
- [ ] Update `docs/SYSTEM_DESIGN.md` and `docs/UI_DESIGN/DESIGN.md` with the session-schedule invariants, two-party `Q37`/`ADR-022` slide-sharing contract, and `API-73..75`.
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
- [ ] Approved talks can be assigned optional `[session_starts_at, session_ends_at]`, `session_room`, and `display_order` within `[event.starts_at, event.ends_at]`, and `API-16` renders them in deterministic agenda order without breaking unscheduled events.
- [ ] `API-32` prevents shifting event `starts_at`/`ends_at` past existing approved session bounds (`409 session_schedule_out_of_bounds`).
- [ ] Slide sharing is strictly opt-in by **both** speaker (`speaker_share_slides`) and a different active Admin (`admin_share_slides_approved`), and replacing or deleting a slide file (`API-27`/`API-28`) automatically resets `admin_share_slides_approved = false`.
- [ ] Confirmed participants (`attendee/registered`, `speaker/approved`, `Admin`) can download shared slides via `API-75` once `now >= event.starts_at`, while guests, `pending`, `waitlisted`, `rejected`, and `cancelled` users cannot obtain presigned URLs.

### Design choices to confirm during your review
1. **Two-party slide-sharing gate (`ADR-022`):** Do you agree with requiring **both** the speaker's opt-in (`speaker_share_slides = true`) **and** an Admin's explicit approval (`admin_share_slides_approved = true`, auto-reset if the speaker uploads a new file) before confirmed attendees can download slides?
2. **Unlock timing (`now >= event.starts_at`):** Should shared slides unlock for confirmed attendees as soon as the event starts (`now >= event.starts_at`, proposed above so attendees can follow along live), or only after the event ends (`now >= event.ends_at` / `completed`)?
3. **Parallel tracks:** Keep overlapping session times allowed across talks (for multi-room / multi-track events), or enforce non-overlapping times when `session_room` matches?
