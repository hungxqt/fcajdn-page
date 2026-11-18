# Post-Event Feedback and Speaker Session Ratings Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.
>
> **Execution boundary:** This document is a plan only. Do not implement code, run migrations, install dependencies, commit, or deploy until the user reviews this plan and explicitly authorizes execution. Resolve available equivalents of the template's skill names when implementation is requested. Do not modify `docs/SYSTEM_DESIGN.md`, `install.ps1`, or `docs/superpowers/plans/2026-11-17-ticket-check-in.md` during planning.

**Goal:** Enable confirmed event attendees to rate and comment on overall events and individual approved speaker sessions after an event concludes, give speakers anonymized constructive feedback on their own talks, and give Admins full event and per-session feedback analytics.

**Architecture:** Introduce two dedicated tables (`event_feedbacks` and `speaker_session_feedbacks`) enforced by DB `UNIQUE` and `CHECK` constraints, `ON DELETE RESTRICT` foreign keys, and `REVOKE DELETE` runtime hardening. Gate feedback writes transactionally under global lock order (`events FOR SHARE` → `event_participations FOR SHARE` → `speaker_submissions FOR SHARE` → `users FOR SHARE` → upsert) to active `attendee/registered` participants within a configurable window `[event.ends_at, event.ends_at + feedback_window_days]` (unlocking immediately at `ends_at` even before the 10-minute `complete_past_events` cron runs). Strictly strip all attendee identity and exact timestamps from speaker-facing feedback responses while providing full attribution to Admins.

**Tech Stack:** Existing Rust 1.95.0, Loco 1.3.1, Axum 0.8, SeaORM 2.0, PostgreSQL 17, React 19, TypeScript, Vite, Vitest and Testing Library. Zero new Rust crates, zero new npm packages, zero new background workers or cron jobs.

**Spec:** Finding 5 in `docs/superpowers/2026-11-17-feature-recommendations.md` and sections 1–6 below. Baseline references: `docs/SYSTEM_DESIGN.md` §5.6 (global lock order), §6.12 & §11.15 (`ON DELETE RESTRICT` & `harden.sql`), §7.10 (`BL-06` owner-only `/me/*` isolation), `AGENTS.md`, `.claude/skills/loco/SKILL.md`, and `docs/UI_DESIGN/DESIGN.md`. All new contracts in this document are **Proposed / Pending review**.

---

## Global constraints

- Follow `AGENTS.md`, `.claude/skills/loco/SKILL.md`, and `.claude/skills/loco/doctrine.md`.
- **“Generate, then edit.”** Generate scaffolding with `cargo loco generate migration add_post_event_feedback` and `cargo loco generate controller feedbacks --api` (or dedicated user/admin controllers), append the migration at `// inject-above` in `migration/src/lib.rs`, run `cargo loco db migrate` and `cargo loco db entities`, and never hand-edit `src/models/_entities/`. Never edit already-applied migrations.
- **“Use the batteries.”** Reuse `CurrentUser`, `RequireAdmin`, `ValidJson`, `ValidQuery`, `PageParams`/`fetch_page`, `begin_locking_tx`, and typed YAML settings (`src/settings.rs`).
- **“Fat model, slim controller.”** Implement upsert, aggregation, distribution queries, and domain invariants on `src/models/event_feedbacks.rs` and `src/models/speaker_session_feedbacks.rs`, plus pure eligibility checks in `src/authz/policies.rs`; keep controllers thin.
- **Database hardening & test harness truncation:**
  1. Add `REVOKE DELETE ON event_feedbacks, speaker_session_feedbacks FROM app_runtime;` to `deploy/postgres/harden.sql` (verified by `tests/queue/db_roles.rs`).
  2. Add `truncate_table(&ctx.db, speaker_session_feedbacks::Entity).await?;` and `truncate_table(&ctx.db, event_feedbacks::Entity).await?;` at the **very top** of `App::truncate` in `src/app.rs` (child-before-parent FK order!).
- **Strict speaker/public privacy & anti-de-anonymization:**
  1. Public endpoints (`API-14..16`) expose **zero** ratings or feedback comments (avoiding public shaming of volunteer community speakers).
  2. Speaker feedback summary (`API-81`, `/api/v1/me/speaker-submissions/{id}/feedback-summary`) enforces `BL-06` owner-only isolation (`can_view_own_participation` — non-owner gets `404`, even Admin!) and returns **only** aggregate counts/averages/distribution plus anonymized `{ rating, comment }` items ordered deterministically without `user_id`, `name`, `email`, `participation_id`, or exact `created_at` timestamps!
  3. Self-rating guard: `actor.id != speaker_user_id` (`403 cannot_rate_own_session`) is enforced under lock before upsert.
- Future verification commands before completion: `cargo fmt --all`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `npm.cmd --prefix frontend run lint`, `npm.cmd --prefix frontend test`, and `npm.cmd --prefix frontend run build`.

---

## 1. Verified baseline and scope

Inspected on 2026-11-17. Recheck before implementation.

| Existing file | Relevant current behavior |
|---|---|
| `src/app.rs` (`App::truncate`, lines 149–182) | Truncates child tables before parent tables (`speaker_submission_fallbacks` → ... → `users`). New feedback tables reference `speaker_submissions`, `event_participations`, `events`, and `users`, so they must be truncated first. |
| `deploy/postgres/harden.sql` & `tests/queue/db_roles.rs` | Revokes `DELETE` from `app_runtime` on non-deletable domain tables and tests `app_runtime` privileges on PostgreSQL 17. |
| `src/tasks/complete_past_events.rs` & `config/*.yaml` | Marks `published` events `completed` every 10 minutes after `ends_at`. Therefore, an event between `ends_at` and the next cron tick has `status == "published" && now >= ends_at`. |
| `src/authz/policies.rs` (`can_view_own_participation`, line 73) | Enforces strict owner-only access on `/me/*` routes (`BL-06` / `V43`). |
| `frontend/src/pages/public/EventDetailPage.tsx` & `frontend/src/pages/me/MyParticipationsPage.tsx` | Surfaces viewer's `attendee/registered` status on past/completed events; currently offers no post-event feedback action. |
| `frontend/src/pages/me/MySubmissionDetailPage.tsx` | Speaker's private detail view for their talk; shows status Banner when `effective === 'event_completed'`, with no attendee feedback section. |
| `frontend/src/pages/admin/AdminEventDetailPage.tsx` | Tabs currently cover `attendees`, `submissions`, and `notifications`; no `feedback` analytics tab yet. |

### Proposed product defaults (for user review)

1. **API numbering (`API-78..83`):** Following `API-01..69` (`main`), `API-70..72` (check-in), `API-73..75` (Plan 2), `API-76` (Plan 3), and `API-77` (Plan 4), this plan proposes **`API-78..83`**. Verify the live API registry immediately before implementation.
2. **Feedback open & close window:**
   - Opens immediately when `Utc::now() >= event.ends_at` on `published` or `completed` events (never on `draft` or `cancelled` events, and never before `ends_at` — no mid-talk premature ratings).
   - Closes at `event.ends_at + Duration::days(settings.feedback.window_days)` (`window_days: 30` in `config/*.yaml`). Within the open window, `PUT` (`API-79`, `API-80`) creates on first submit (`201 Created`) and updates in place on subsequent edits (`200 OK`). After the window closes, existing feedback remains readable forever, while mutations return `409 feedback_window_closed`.
3. **Who may submit feedback (`attendee/registered` + optional check-in gate):**
   - Requires an active user (`AccountStatus::Active`) holding an `attendee/registered` participation on `event.id` (`403 feedback_ineligible` for non-participants, `pending`, `waitlisted`, `rejected`, `cancelled`, or `speaker`-only participants so speakers cannot skew overall event averages).
   - Configurable check-in gate `settings.feedback.require_check_in_when_tracked: false` (boot-validated bool in `config/*.yaml`): when `false` (default, standalone without check-in), any `attendee/registered` participant can submit; when flipped to `true` after `event_check_ins` is live, if the event had ≥1 check-in and the attendee held an issued ticket, `(event_id, user_id)` must also exist in `event_check_ins` (`403 attendance_required_for_feedback`).
4. **Minimum response threshold for speaker comments (`min_responses_for_speaker_comments`):**
   - `settings.feedback.min_responses_for_speaker_comments: 1` (configurable `1..=20` in `config/*.yaml`; set to `1` by default for small community sharing sessions, or e.g. `3` if stronger k-anonymity is desired before showing written comments to speakers). Aggregate star count and average are always shown once `rating_count >= 1`.

---

## 2. Database and domain contracts

### 2.1. Schema migration (`add_post_event_feedback`)

Additive raw SQL migration:

```sql
SET LOCAL lock_timeout = '5s';

CREATE TABLE event_feedbacks (
  id                BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
  pid               UUID NOT NULL,
  event_id          BIGINT NOT NULL REFERENCES events(id) ON DELETE RESTRICT,
  participation_id  BIGINT NOT NULL REFERENCES event_participations(id) ON DELETE RESTRICT,
  user_id           BIGINT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  overall_rating    SMALLINT NOT NULL,
  comment           TEXT,
  created_at        TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_at        TIMESTAMPTZ NOT NULL DEFAULT now(),
  CONSTRAINT uq_event_feedbacks_pid UNIQUE (pid),
  CONSTRAINT uq_event_feedbacks_event_user UNIQUE (event_id, user_id),
  CONSTRAINT uq_event_feedbacks_participation UNIQUE (participation_id),
  CONSTRAINT ck_event_feedbacks_rating CHECK (overall_rating BETWEEN 1 AND 5),
  CONSTRAINT ck_event_feedbacks_comment CHECK (
    comment IS NULL OR char_length(btrim(comment)) BETWEEN 1 AND 2000
  )
);

CREATE INDEX ix_event_feedbacks_event_created
  ON event_feedbacks (event_id, created_at DESC, id DESC);

CREATE TABLE speaker_session_feedbacks (
  id                         BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
  pid                        UUID NOT NULL,
  event_id                   BIGINT NOT NULL REFERENCES events(id) ON DELETE RESTRICT,
  submission_id              BIGINT NOT NULL REFERENCES speaker_submissions(id) ON DELETE RESTRICT,
  attendee_participation_id  BIGINT NOT NULL REFERENCES event_participations(id) ON DELETE RESTRICT,
  user_id                    BIGINT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  rating                     SMALLINT NOT NULL,
  comment                    TEXT,
  created_at                 TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_at                 TIMESTAMPTZ NOT NULL DEFAULT now(),
  CONSTRAINT uq_speaker_session_feedbacks_pid UNIQUE (pid),
  CONSTRAINT uq_speaker_session_feedbacks_sub_user UNIQUE (submission_id, user_id),
  CONSTRAINT ck_speaker_session_feedbacks_rating CHECK (rating BETWEEN 1 AND 5),
  CONSTRAINT ck_speaker_session_feedbacks_comment CHECK (
    comment IS NULL OR char_length(btrim(comment)) BETWEEN 1 AND 1000
  )
);

CREATE INDEX ix_speaker_session_feedbacks_sub_created
  ON speaker_session_feedbacks (submission_id, created_at DESC, id DESC);

CREATE INDEX ix_speaker_session_feedbacks_event_sub
  ON speaker_session_feedbacks (event_id, submission_id);
```

Hardening addition in `deploy/postgres/harden.sql`:
```sql
REVOKE DELETE ON event_feedbacks, speaker_session_feedbacks FROM app_runtime;
```

Configuration addition in `config/{development,test,test_queue,production}.yaml` and `src/settings.rs`:
```yaml
  feedback:
    window_days: 30                         # 1..=365
    event_comment_max_length: 2000          # 1..=2000
    session_comment_max_length: 1000        # 1..=1000
    min_responses_for_speaker_comments: 1   # 1..=20
    require_check_in_when_tracked: false
```

### 2.2. Transaction & locking algorithm (`API-79` & `API-80`)

1. Normalize input before opening a transaction:
   - `rating` / `overall_rating` in `1..=5` (`400 validation_failed` on field `overall_rating` / `rating`, code `out_of_range`).
   - Optional `comment`: trim whitespace, reject NUL characters, map empty/whitespace-only string to `None`, validate trimmed char length `<= max_length` (`400 validation_failed`).
2. Start `begin_locking_tx(&ctx.db)` and acquire locks in strict global lock order (`docs/SYSTEM_DESIGN.md` §5.6):
   - `events` by `event_pid` `FOR SHARE` (`404` if missing or `draft`; `409 feedback_unavailable { reason: "event_cancelled" }` if `cancelled`).
   - Check server time `now = Utc::now()`:
     - `now < event.ends_at` → `409 feedback_unavailable { reason: "event_not_ended" }`.
     - `now >= event.ends_at + Duration::days(window_days)` → `409 feedback_window_closed`.
   - Caller's `(event.id, actor.id)` `attendee/registered` participation `FOR SHARE` (`403 feedback_ineligible` if absent).
   - For `API-80` (session feedback): lock `speaker_submissions` + its `event_participations` (`FOR SHARE`), verify `speaker_part.event_id == event.id` and `speaker_part.status == "approved"` (`404` otherwise), and verify `speaker_part.user_id != actor.id` (`403 cannot_rate_own_session`).
   - Lock `users` (`actor.id`) `FOR SHARE` and verify `AccountStatus::Active`.
   - Optional check-in gate when `settings.feedback.require_check_in_when_tracked == true` (if `event_check_ins` is present).
3. Upsert via `INSERT ... ON CONFLICT (event_id, user_id)` (or `(submission_id, user_id)`) `DO UPDATE SET overall_rating = EXCLUDED.overall_rating, comment = EXCLUDED.comment, updated_at = now() RETURNING *, (xmax = 0) AS inserted` (or explicit select-under-lock + insert/update with `23505` constraint fallback) so concurrent double-submits from the same user never fail with `500` and accurately return `201 Created` on first write vs `200 OK` on update!

---

## 3. API contracts

| ID | Method & Path | Actor | Purpose |
|---|---|---|---|
| `API-78` | `GET /api/v1/events/{event_id}/my-feedback` | Active User (`CurrentUser`) | Returns feedback eligibility/window state, caller's own `event_feedback` (if any), and caller's own `session_feedbacks` map for that event (`Cache-Control: no-store`). |
| `API-79` | `PUT /api/v1/events/{event_id}/my-feedback` | Confirmed Attendee (`CurrentUser`) | Creates (`201`) or updates (`200`) caller's overall event rating (`1..=5`) + optional `comment`. |
| `API-80` | `PUT /api/v1/events/{event_id}/program/{submission_id}/my-feedback` | Confirmed Attendee (`CurrentUser`) | Creates (`201`) or updates (`200`) caller's rating (`1..=5`) + optional `comment` for an `approved` talk on `event_id`. |
| `API-81` | `GET /api/v1/me/speaker-submissions/{id}/feedback-summary` | Active Submission Owner (`CurrentUser`, `BL-06`) | Returns aggregate rating stats + anonymized comments for the owner's `approved` talk once `now >= event.ends_at` (`Cache-Control: no-store`). |
| `API-82` | `GET /api/v1/admin/events/{event_id}/feedback-summary` | Active Admin (`RequireAdmin`) | Returns overall event rating summary (`count`, `average`, `distribution [1..5]`) + per-approved-talk rating breakdown (`Cache-Control: no-store`). |
| `API-83` | `GET /api/v1/admin/events/{event_id}/feedback` | Active Admin (`RequireAdmin`) | Paginated feedback list (`scope=event\|sessions`, optional `submission_id`, optional `rating=1..5`), including attendee `{ id, name }` (`Cache-Control: no-store`). |

### Sample DTO shapes

**`API-81` (`SpeakerOwnFeedbackSummaryView` — strictly anonymized):**
```json
{
  "submission_id": "ed546770-27db-4a0d-b841-39a342c85291",
  "available": true,
  "rating_count": 12,
  "average_rating": 4.67,
  "distribution": { "1": 0, "2": 0, "3": 1, "4": 2, "5": 9 },
  "comments_visible": true,
  "comments": [
    { "rating": 5, "comment": "Ví dụ thực tế về lock ordering rất dễ hiểu!" },
    { "rating": 4, "comment": "Mong có thêm phần demo EXPLAIN ANALYZE." }
  ]
}
```
Notice: **no** `id`, **no** `user`, **no** `created_at` on `comments` items (`ORDER BY sf.id ASC` so order does not leak arrival sequence vs. check-in order, or `id` hash order), and when `rating_count < min_responses_for_speaker_comments`, `comments_visible` is `false` and `comments` is `[]`!

**`API-82` (`AdminEventFeedbackSummaryView`):**
```json
{
  "event_id": "5b166c36-f283-41c4-8fc2-7a034348c98d",
  "registered_attendee_count": 40,
  "overall": {
    "rating_count": 18,
    "average_rating": 4.56,
    "distribution": { "1": 0, "2": 1, "3": 1, "4": 3, "5": 13 }
  },
  "sessions": [
    {
      "submission_id": "ed546770-27db-4a0d-b841-39a342c85291",
      "topic_title": "Zero-Downtime Migrations in PostgreSQL 17",
      "speaker_name": "Nguyễn An",
      "rating_count": 12,
      "average_rating": 4.67
    }
  ]
}
```

---

## 4. User interface

1. **Attendee Feedback Experience (`EventDetailPage.tsx` & `MyParticipationsPage.tsx`):**
   - On `EventDetailPage.tsx`: when the signed-in viewer holds `attendee/registered` and `now >= event.ends_at` (with `event.status` in `published` or `completed`), render a `"Đánh giá sự kiện & Phiên trình bày"` card (or dedicated tab) loading `API-78`:
     - Accessible 1–5 star selector implemented as a semantic `<fieldset>` radio group (`1 sao` .. `5 sao` with visible numeric label + `Star` icon, keyboard arrow-key operable, never hover/mouse-only!), optional `<TextareaField>` with character counter, and `"Gửi đánh giá"` / `"Cập nhật đánh giá"` button (`API-79`).
     - Below overall feedback, list each `approved` session from the event program with compact 1–5 star radio controls + optional comment box (`API-80`) and a clear privacy notice: *"Nhận xét cho từng bài nói được gửi ẩn danh tới diễn giả và hiển thị cho Ban tổ chức."*
   - On `MyParticipationsPage.tsx`: on past/completed `registered` attendee cards within the 30-day window, add a `"Đánh giá sự kiện"` link to `/events/:eventId?tab=feedback`.
2. **Speaker Feedback Summary (`MySubmissionDetailPage.tsx`):**
   - When `submission.status === 'approved'` and `now >= event.ends_at` (`event.status !== 'cancelled'`), load `API-81` and display a `"Phản hồi ẩn danh từ người tham dự"` card with average rating, total ratings, 1–5 horizontal distribution bars, and anonymized comment cards (or friendly empty state `"Chưa có đánh giá nào cho bài trình bày này"`).
3. **Admin Analytics & Moderation (`AdminEventDetailPage.tsx`):**
   - Add a 4th tab `"Đánh giá"` (`feedback`) alongside `attendees`, `submissions`, and `notifications`:
     - Summary header from `API-82` (response rate `overall.rating_count / registered_attendee_count`, overall average, 1–5 distribution, and per-talk table).
     - Paginated feedback list from `API-83` with `scope` switch (`Đánh giá chung sự kiện` / `Đánh giá từng phiên`), optional talk selector, and rating filter (`Tất cả`, `5 sao`..`1 sao`).

---

## 5. File and interface map

Paths below are planned changes, not edits made during planning.

| Action | Path | Responsibility |
|---|---|---|
| Create | `migration/src/m20261805_000001_add_post_event_feedback.rs` *(or generator timestamp)* | Create `event_feedbacks` and `speaker_session_feedbacks` with `UNIQUE`, `CHECK`, and indexes. |
| Modify | `migration/src/lib.rs`, `deploy/postgres/harden.sql`, `src/app.rs`, `src/models/_entities/*` | Register migration, add `REVOKE DELETE`, prepend both tables to `App::truncate`, regenerate `_entities`. |
| Create | `src/models/{event_feedbacks.rs, speaker_session_feedbacks.rs}` (wired in `src/models/mod.rs`) | Upsert helpers, aggregate distribution queries, anonymized speaker comment queries, and Admin paginated finders. |
| Modify | `src/authz/policies.rs`, `src/errors.rs`, `src/settings.rs`, `config/*.yaml` | Pure `can_submit_event_feedback` / `can_submit_session_feedback` policies, `FeedbackSettings`, and `AppError` variants (`FeedbackUnavailable`, `FeedbackWindowClosed`, `FeedbackIneligible`, `CannotRateOwnSession`). |
| Create | `src/services/feedback.rs`, `src/controllers/{feedback.rs, admin_feedback.rs}`, `src/views/feedback.rs` (wired in `mod.rs` + `src/app.rs`) | Implement `API-78..83` transactional writes, owner/admin reads, and strict privacy DTOs. |
| Create / Modify | `frontend/src/components/feedback/{StarRatingInput.tsx, EventFeedbackPanel.tsx, SpeakerFeedbackSummaryCard.tsx, AdminEventFeedbackTab.tsx}`, `frontend/src/pages/{public/EventDetailPage.tsx, me/MyParticipationsPage.tsx, me/MySubmissionDetailPage.tsx, admin/AdminEventDetailPage.tsx}`, `frontend/src/types/api.ts` | Accessible radio-group star rating, attendee feedback form, speaker anonymized view, and Admin analytics tab. |
| Create | `tests/migration/tc_mig_feedback.rs`, `tests/requests/feedback.rs`, `tests/services/feedback_concurrency.rs`, `frontend/src/components/__tests__/PostEventFeedback.test.tsx` | DB constraint/role tests, privacy/BL-06/self-rating HTTP tests, concurrent upsert tests, and Vitest accessibility/flow tests. |

---

## 6. Implementation tasks

Each task is a self-contained red/green vertical slice. Do not execute until authorized.

### Task 1: Schema migration, `harden.sql`, `App::truncate`, settings, and policies

**Files:** Create `migration/src/m20261805_000001_add_post_event_feedback.rs`, `src/models/{event_feedbacks.rs, speaker_session_feedbacks.rs}`, `tests/migration/tc_mig_feedback.rs`; modify `migration/src/lib.rs`, `deploy/postgres/harden.sql`, `src/app.rs`, `src/models/_entities/*`, `src/models/mod.rs`, `src/authz/policies.rs`, `src/errors.rs`, `src/settings.rs`, `config/*.yaml`, `tests/migration/mod.rs`.

- [ ] Generate/create the migration in §2.1, wire it in `migration/src/lib.rs`, apply `cargo loco db migrate`, run `cargo loco db entities`, add `REVOKE DELETE ON event_feedbacks, speaker_session_feedbacks FROM app_runtime;` to `deploy/postgres/harden.sql`, and add both tables at the very top of `App::truncate` in `src/app.rs`.
- [ ] Add `FeedbackSettings` to `src/settings.rs` and all 4 `config/*.yaml` files with boot-time validation.
- [ ] Write failing PostgreSQL migration & privilege tests in `tests/migration/tc_mig_feedback.rs` proving:
  - Rating `0` and `6` are rejected by `ck_event_feedbacks_rating` / `ck_speaker_session_feedbacks_rating`; `1..=5` succeed.
  - Empty/whitespace comments `""` / `"   "` and oversized comments (`>2000` / `>1000`) are rejected by `CHECK`; `NULL` and valid comments succeed.
  - Duplicate `(event_id, user_id)` and duplicate `(submission_id, user_id)` are rejected by `UNIQUE`.
  - `tests/queue/db_roles.rs` confirms `app_runtime` cannot `DELETE` from `event_feedbacks` or `speaker_session_feedbacks`.
- [ ] Write exhaustive truth-table unit tests in `src/authz/policies.rs` for `can_submit_event_feedback` and `can_submit_session_feedback` (verifying `attendee/registered` requirement, `now >= ends_at`, `now < ends_at + window`, non-cancelled/non-draft event, and `actor.id != speaker_user_id`). Run `cargo test tc_mig_feedback`, `cargo test db_roles`, and `cargo test --lib`.

### Task 2: Transactional feedback submission (`API-78..80`) & concurrency tests

**Files:** Create `src/services/feedback.rs`, `src/controllers/feedback.rs`, `src/views/feedback.rs`, `tests/services/feedback_concurrency.rs`; modify `src/models/{event_feedbacks.rs, speaker_session_feedbacks.rs}`, `src/services/mod.rs`, `src/controllers/mod.rs`, `src/views/mod.rs`, `src/app.rs`, `tests/services/mod.rs`.

- [ ] Write failing request & concurrency tests asserting:
  1. Before `event.ends_at`: `API-79` and `API-80` reject with `409 feedback_unavailable` (`reason: "event_not_ended"`).
  2. Immediately after `event.ends_at` — **even while `event.status` is still `"published"` before `complete_past_events` runs**, as well as when `event.status == "completed"`:
     - Confirmed `attendee/registered` receives `201 Created` on first `PUT` (`API-79` & `API-80`), and `200 OK` when updating their rating/comment (preserving 1 DB row and updating `updated_at`).
     - `API-78` returns the caller's own event feedback, session feedback map, `can_submit: true`, and `closes_at`.
  3. After `event.ends_at + window_days`: `API-78` still returns saved feedback with `can_submit: false`, and `API-79`/`API-80` return `409 feedback_window_closed`.
  4. Ineligible callers (`guest` → `401`; `pending`, `waitlisted`, `rejected`, `cancelled`, non-participant, or `speaker`-only → `403 feedback_ineligible`; `cancelled` event → `409`; unapproved/wrong-event `submission_id` → `404`; self-rating own talk → `403 cannot_rate_own_session`).
  5. **Concurrency (`Barrier` test in `tests/services/feedback_concurrency.rs`):** 10 parallel `PUT` requests from the same `attendee/registered` user for the same event/session never `500` on `23505` and leave exactly 1 row in `event_feedbacks` / `speaker_session_feedbacks`.
- [ ] Implement `API-78..80` model upserts, service locks, thin controllers, and DTOs. Run `cargo test feedback` until green.

### Task 3: Anonymized speaker summary (`API-81`) & Admin analytics (`API-82..83`)

**Files:** Create `src/controllers/admin_feedback.rs`, `tests/requests/feedback.rs`; modify `src/models/{event_feedbacks.rs, speaker_session_feedbacks.rs}`, `src/services/feedback.rs`, `src/controllers/{speaker_submissions.rs, mod.rs}`, `src/views/feedback.rs`, `src/app.rs`, `tests/requests/mod.rs`.

- [ ] Write failing HTTP request & privacy tests in `tests/requests/feedback.rs` asserting:
  1. `API-81` (`GET /api/v1/me/speaker-submissions/{id}/feedback-summary`):
     - Non-owner — **including an active Admin** (`BL-06`!) — receives `404`.
     - Before `event.ends_at`, returns `available: false`, `rating_count: 0`, `comments: []`.
     - After `event.ends_at` on an `approved` talk: returns exact `rating_count`, `average_rating`, `distribution`, and `comments` containing **only** `{ "rating", "comment" }` keys — asserting raw JSON contains **no** attendee `id`, `pid`, `name`, `email`, `participation_id`, or `created_at`!
     - Respects `min_responses_for_speaker_comments`: when `rating_count < threshold`, `comments_visible == false` and `comments == []` while aggregate rating stats still display.
  2. `API-82` & `API-83` (Admin event summary & paginated list):
     - Rejects guests (`401`) and non-admins (`403`).
     - `API-82` returns accurate `registered_attendee_count`, overall `average_rating`/`distribution`, and per-session averages for all `approved` talks on the event (including `0`-response talks with `average_rating: null`).
     - `API-83` supports `scope=event` and `scope=sessions`, filters by `submission_id` and `rating=1..5`, validates bad params (`400`), and paginates deterministically.
  3. Public endpoints (`API-14..16`) contain zero feedback fields.
- [ ] Implement the aggregation queries, `API-81` owner route, and `API-82..83` admin routes. Run `cargo test feedback` and `cargo loco routes`.

### Task 4: Accessible star rating UI, attendee form, speaker summary, and Admin tab

**Files:** Create `frontend/src/components/feedback/{StarRatingInput.tsx, EventFeedbackPanel.tsx, SpeakerFeedbackSummaryCard.tsx, AdminEventFeedbackTab.tsx}`, `frontend/src/components/__tests__/PostEventFeedback.test.tsx`; modify `frontend/src/types/api.ts`, `frontend/src/lib/errors.ts`, `frontend/src/pages/{public/EventDetailPage.tsx, me/MyParticipationsPage.tsx, me/MySubmissionDetailPage.tsx, admin/AdminEventDetailPage.tsx}`.

- [ ] Write failing Vitest tests in `PostEventFeedback.test.tsx` verifying:
  - `StarRatingInput`: renders a `<fieldset>` + `<legend>` radio group with accessible labels (`1 sao`..`5 sao`), keyboard selection, and visible numeric selection text (not color-only).
  - `EventDetailPage`: shows `EventFeedbackPanel` only for `attendee/registered` viewers once `now >= ends_at` (and hides for guests, `pending`, `waitlisted`, or upcoming events); submits `API-79` and `API-80` with double-submit protection; displays read-only state once `can_submit === false`.
  - `MySubmissionDetailPage`: renders `SpeakerFeedbackSummaryCard` (`API-81`) for `approved` talks after `ends_at` with anonymized comments and distribution bars.
  - `AdminEventDetailPage`: renders the `"Đánh giá"` tab (`API-82` + `API-83`) with scope/session/rating filters and pagination.
- [ ] Implement the frontend components and page integrations using existing CSS tokens (`docs/UI_DESIGN/DESIGN.md`). Run `npm.cmd --prefix frontend test -- PostEventFeedback`, `npm.cmd --prefix frontend run lint`, and `npm.cmd --prefix frontend run build`.

### Task 5: Reconciliation queries, documentation sync, and full verification

**Files:** Modify `deploy/monitoring/queries.sql`, `docs/SYSTEM_DESIGN.md` (only when implementation is authorized), `docs/UI_DESIGN/DESIGN.md`.

- [ ] Add a reconciliation query to `deploy/monitoring/queries.sql` asserting zero `event_feedbacks` rows belong to non-`attendee/registered` participations and zero `speaker_session_feedbacks` rows belong to non-`speaker/approved` submissions or self-ratings (`sf.user_id = speaker_part.user_id`).
- [ ] Update `docs/SYSTEM_DESIGN.md` and `docs/UI_DESIGN/DESIGN.md` with `API-78..83`, feedback schema, and speaker anonymization guarantees.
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
- [ ] Confirmed `attendee/registered` participants can submit and edit 1–5 ratings and optional comments for the overall event (`API-79`) and each approved talk (`API-80`) within `[ends_at, ends_at + 30 days]`.
- [ ] Speakers cannot rate the overall event (unless `attendee/registered`) or their own talk (`403`), and non-owners (including Admins) get `404` on `/me/speaker-submissions/{id}/feedback-summary` (`BL-06`).
- [ ] Speaker feedback summaries (`API-81`) strip all attendee identifiers and timestamps, while Admins get full summary + attributed paginated feedback (`API-82`, `API-83`).
- [ ] Both new tables enforce `ON DELETE RESTRICT`, `REVOKE DELETE` in `harden.sql`, and clean truncation in `App::truncate`.

### Design choices to confirm during your review
1. **Private vs. public star ratings:** Keep star averages visible **only** to Admins and to each speaker for their own talk (proposed above so volunteer community speakers aren't publicly ranked on event pages), or also show aggregate talk ratings publicly on `EventDetailPage`?
2. **Speaker comment anonymity threshold (`min_responses_for_speaker_comments`):** Default to `1` (speakers see anonymized written comments immediately even for small meetups) or `3` (k-anonymity threshold before written comments appear to the speaker, while Admins always see all comments)?
3. **Feedback window (`30 days`):** Is 30 days after `event.ends_at` the right window for attendees to submit/edit feedback?
