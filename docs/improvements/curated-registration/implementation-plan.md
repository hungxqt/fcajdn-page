# Curated Registration, Admin Manual Add, and Independent Speaker/Attendee Applications Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.
>
> **Execution status (2026-11-22):** The user has authorized implementation, code changes, commits, and task PRs into `feature/Nguyentp_curated-registration`. Task 10 is active in draft PR #38. This original plan is now an execution tracker; do not pause for another authorization to complete its remaining code, migration, tests, and documentation. Production rollout remains a separate release step via the integration-to-`main` PR.

**Goal:** Replace the waiting-list/fallback registration model with a **curated** model for community events: every attendee application is accepted as `pending` regardless of event size, Admins hand-pick attendees (never blocked by capacity, only warned), attendees hear about rejection only when an Admin presses the finalize button, Admins can add or re-admit anyone manually (including people who were rejected), and a person can hold an attendee application and a speaker proposal at the same time (approving the speaker cancels the attendee seat and leaves a speaker QR as the only valid ticket). Applicants must complete a profile so Admins know who they are, and Admins get an admin-only tracking page of post-approval cancellations and no-shows.

**Architecture:**
1. **Replace, do not duplicate (two ordered phases in one plan, no mode flag):** The system holds test data only, so event-domain data is wiped inside the Phase 1 migration (accounts and `admin_audit_logs` are kept) and the old model is replaced directly. **Phase 1** changes behavior, relaxes the database constraints that encode the old capacity rules, and removes every call into the legacy waiting-list, fallback, extra-slot and hard-FIFO code paths (their routes return `404`). **Phase 2** deletes the now-unreferenced modules, tables, columns, settings, pages and tests. The branch is merged only after both phases; the running system never has two behaviors at once.
2. **Capacity is advisory, in the database too:** `events.capacity` becomes the public target `N`; `events.venue_capacity_limit` becomes a **required** room limit that also counts web-registered speakers. `M` is removed. The CHECK constraints that currently make over-capacity impossible (`ck_events_general_registered_range`, `ck_events_approved_speaker_count_range`, `ck_events_venue_capacity_limit`, `ck_event_participations_capacity_source`) are dropped or rewritten in the Phase 1 migration. Approval, manual add and speaker approval are never blocked by capacity: when a step would exceed `N`, the room limit or the speaker limit the API answers `409 confirmation_required` with the warnings and the client repeats the call with `confirm_over_limit = true`.
3. **Deferred rejection e-mails with a single masking helper:** Rejecting records `rejected` plus an internal note and **no e-mail**. Approvals e-mail immediately. The Admin **finalize** action (`Chốt và gửi kết quả`) stops new applications immediately, optionally rejects all remaining `pending` applications, and sends the rejection e-mails for every rejected application not yet notified; it can be pressed again later (`Gửi kết quả bổ sung`). Until the e-mail is sent, **every applicant-facing surface** (registration list/detail, status filter, apply, cancel, event detail viewer block, notifications fan-out) reports such an application as `pending` through one shared helper; the applicant never receives `review_note`.
4. **Two independent active participations per `(event_id, user_id)`:** Replace `uq_event_participations_active` with two partial unique indexes keyed by `participation_type`, map both index names in `errors.rs` (`CONSTRAINT_ERRORS`), and fix every `.one()` active-row lookup and every invariant query that assumed one active row per person.
5. **Atomic role transfer:** `admin_approve` (speaker) locks all `(event, user)` participation rows in ascending id order, cancels the person's live attendee row (`pending`: counters unchanged; `registered`: decrement the registered counter once), approves the speaker and issues the speaker ticket in one transaction. The old attendee ticket becomes inadmissible automatically because `event_tickets::is_admissible_participation` evaluates live status. An approved speaker can never hold a live attendee row (apply and manual add are refused; the idempotent re-approve path also cancels one). A person already checked in as attendee is blocked (`409 attendee_already_checked_in`).
6. **Required profile on `users` (nullable columns, app-level validation):** `occupation_status` (`student | working`), `school_name`, `cloud_experience_band` (`lt_1 | 1_3 | 3_5 | gt_5`), `job_title`, `company_name` (optional), `linkedin_url`, `facebook_url`; one profile shared by attendee and speaker roles, edited through the existing `PATCH /api/v1/me`. `speaker_profiles` is read-only for the app at runtime (`harden.sql`), so it is only ever read.

**Tech Stack:** Existing Rust 1.95.0, Loco 1.3.1, Axum 0.8, SeaORM 2.0, PostgreSQL 17, React 19, TypeScript, Vite, Vitest and Testing Library. Zero new Rust crates, zero new npm packages, zero new background workers (new scheduled jobs reuse the existing task/scheduler mechanism).

**Spec:** `C:\Users\LENOVO\Downloads\business-event-register.txt`, the business answers recorded in `docs/improvements/curated-registration/business-notes.md` sections 5–6.2, the review of `KE_HOACH_TRIEN_KHAI_KIEN_TRUC_DANG_KY_SU_KIEN_DAY_DU.docx`, an independent technical review of this plan against `main` (2026-11-20, findings folded into sections 1–6), and sections 1–7 below. Assigned API IDs: new **`API-213..219`** (profile uses the existing `PATCH /api/v1/me`, API-09) plus behavior changes on `API-14`, `API-15`, `API-17`, `API-18/19`, `API-20`, `API-21`, `API-24`, `API-30..32`, `API-36`, `API-40`, `API-41`, `API-50`, `API-51`, `API-52`; **removed** `API-65..69` (waitlist, including `promote-next` `API-68`), `API-84/85` (capacity PATCH/GET) and `API-86..88` (extra slots). Baseline references: `src/services/participation/{apply,cancel,review,queries}.rs`, `src/services/speaker_submissions/{proposals,admin_review,fallback}.rs`, `src/services/waitlist.rs`, `src/models/{events,event_participations,event_tickets,event_check_ins,attendee_applications}.rs`, `src/views/{events,registrations}.rs`, `src/errors.rs`, `deploy/postgres/harden.sql`, `migration/src/m20261119_000001_speaker_revocation_and_revision_controls.rs`, `AGENTS.md`, `.claude/skills/loco/SKILL.md`, and `.claude/skills/loco/doctrine.md`. All new contracts in this document are **Proposed / Pending review**.

---

## Global constraints

- Follow `AGENTS.md`, `.claude/skills/loco/SKILL.md`, and `.claude/skills/loco/doctrine.md`.
- **“Generate, then edit.”** Generate migrations with `cargo loco generate migration <name>` (Phase 1 schema + wipe, Phase 2 drops; use `m20261120_*`-style names and register at `// inject-above` in `migration/src/lib.rs`), run `cargo loco db migrate` and `cargo loco db entities`, and never hand-edit `src/models/_entities/` or already-applied migrations. Generate new controllers/tasks with `cargo loco generate` and wire them in `src/app.rs`.
- **Database roles:** the application runs as `app_runtime`, which `deploy/postgres/harden.sql` forbids from deleting most event-domain tables. **All destructive data work (the wipe, table/column drops) happens in migrations running as `app_owner`**, never in a Loco task. `deploy/postgres/harden.sql` and `App::truncate` (`src/app.rs`) change in the same release as the Phase 2 drop migration.
- **“Use the batteries.”** Reuse `RequireAdmin`, `CurrentUser`, `ValidJson`, `ValidQuery`, `begin_locking_tx`, the outbox (`outbox_events` / `email_notifications`) and the admin fan-out pattern in `src/services/outbox/published_fanout.rs`, the ticket/check-in models, `admin_audit_logs`, and the scheduler/task runner. Add no idempotency-key subsystem: idempotency comes from partial unique indexes and "return the existing row".
- **“Fat model, slim controller.”** Put validation, status predicates, counters, masking and row-lock finders on models; keep multi-row transaction orchestration in `src/services/**`; keep controllers to DTO parsing and rendering.
- **Hard invariants (must hold after every transaction):**
  1. `INV-01` An attendee `pending` row never holds a seat and never grants ticket rights; only `registered` attendee and `approved` speaker rows are ticket-admissible.
  2. `INV-02` `registered_count` equals the number of `registered` attendee rows for the event after every transaction (Phase 1: `general_registered_count` is kept equal as well).
  3. `INV-03` At most one active attendee row and one active speaker row per `(event, user)`; the active sets in the unique indexes equal the active sets in the service state machines (including `revision_requested`); a race-induced unique violation maps to a stable `409`.
  4. `INV-04` After a speaker row is `approved`, the same person has no `pending` or `registered` attendee row for that event, and no code path creates one (apply, manual add, re-approve).
  5. `INV-05` Rejecting a speaker never changes any attendee row.
  6. `INV-06` No code path creates `waitlisted` rows, auto-promotes, enforces `approval_priority_violation`, allocates extra slots, or activates a speaker fallback.
  7. `INV-07` Approval, manual add and the speaker-approval cascade are **never** rejected for capacity reasons, in code or by a database CHECK; over-limit situations require `confirm_over_limit = true` and are otherwise `409 confirmation_required`.
  8. `INV-08` A rejected application whose `rejection_notified_at IS NULL` is reported as `pending` on **every** applicant-facing endpoint, filter and e-mail fan-out through one masking helper; `review_note` is never returned to the applicant; only Admin endpoints see the real status.
  9. `INV-09` Cascade, counters, ticket issue and outbox rows commit in one transaction; SMTP stays outside it; repeating any operation never double-releases a seat or duplicates rows, tickets or outbox rows.
  10. `INV-10` Public payloads carry no count-bearing values: `registered_count`, `seats_remaining`, application counts and `venue_capacity_limit` are `null`/absent; Admin payloads show the real numbers. Public and admin views are built separately so nulling one never nulls the other.
- **Global lock ordering (`docs/SYSTEM_DESIGN.md` §5.6, already followed by `admin_reject`):** `events FOR UPDATE` → all `(event, user)` `event_participations FOR UPDATE ORDER BY id ASC` → `speaker_submissions` → `attendee_applications` → `users FOR SHARE ORDER BY id ASC` → leaf inserts. Do not invent a new order. `admin_approve`, `admin_revoke` and `admin_request_changes` must all use the same all-rows lock (`find_all_for_update`).
- **Strict CSP:** no inline `style={{ ... }}` in new or modified `.tsx` files.
- **Test commands:** the integration tests are one binary (`tests/mod.rs`) plus `e2e`; run `cargo test --test mod <path>` (not `--test requests`/`--test services`) and `cargo test --workspace` as CI does. Future verification commands before completion: `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --workspace`, `npm.cmd --prefix frontend run lint`, `npm.cmd --prefix frontend test`, and `npm.cmd --prefix frontend run build`.

---

## 1. Verified baseline, decided rules and scope

Inspected on 2026-11-20 on `main` (HEAD `93a3249`, identical to `origin/main`, single worktree). The plan was then reviewed against the source by an independent reviewer; confirmed gaps are folded in below. Recheck before implementation (Task 0).

### 1.1. Verified current behavior

| Area | Verified current behavior |
|---|---|
| Active-row unique index | `m20261119_000001_speaker_revocation_and_revision_controls.rs`: `uq_event_participations_active ON event_participations (event_id, user_id) WHERE status IN ('registered','pending','waitlisted','revision_requested','approved')`; it ignores `participation_type`. `src/errors.rs:1101` maps `("23505","uq_event_participations_active")` to `ParticipationConflict`. |
| Capacity CHECKs | `ck_events_general_registered_range (general_registered_count <= capacity)` and `ck_events_venue_capacity_limit` (`m20261901_000001…`), `ck_events_approved_speaker_count_range (approved_speaker_count >= 0 AND (max_speakers IS NULL OR approved_speaker_count <= max_speakers))` (`m20261301_000001…`; `ck_events_registered_count_range` was already dropped in `m20261901`), and `ck_event_participations_capacity_source` (registered attendee needs `capacity_source IN ('general','targeted_extra')`; rejected/pending/waitlisted need `NULL`; a cancelled attendee row may be `NULL`, `'general'` or `'targeted_extra'`). `admin_approve` also hard-fails with `SpeakerQuotaExceeded`. |
| Attendee apply | `participation/apply.rs`: rejects `ParticipationConflict` for speaker `pending`/`approved`; rejects `EventFull` when `general_registered_count >= capacity` or the eligible waitlist is non-empty; `max_applications_per_event` (default `5`) counts every attendee row; a rejected user may re-apply today. |
| Speaker submit | `speaker_submissions/proposals.rs`: rejects when any active participation exists; `attendee_fallback_*` creates `speaker_submission_fallbacks`. |
| Speaker approve/reject | `admin_approve` locks the event and the single speaker participation row (not every `(event, user)` row); `admin_reject` locks all `(event, user)` rows and runs `activate_fallback`; `admin_revoke` and `admin_request_changes` (`lock_submission_for_admin_action`) lock one row. `admin_approve` is blocked from `starts_at`. |
| Cancel / reject side effects | `participation/cancel.rs` and `participation/review.rs::reject_in_tx_full` call auto-promotion; reject enqueues the `attendee_application.reviewed` outbox row immediately; cancelling a `rejected` row returns `RegistrationNotActive{status:"rejected"}`; a `registered` cancel enforces `cancellation_deadline`. |
| Owner views | `views/registrations.rs` returns `status`, `effective_status`, `registered_at`, `can_cancel_until`, `reviewed_at` and `review_note` to the applicant; `API-18` has a `status` filter (`controllers/registrations.rs`, `participation/queries.rs`). Event detail `viewer_participation` is loaded with `ACTIVE_STATUSES` and `.one()` (`events/queries.rs:381`, `:530`, `:660`); `submission_files/download.rs:265` does the same for shared-slide eligibility; `ViewerParticipationView` holds a single optional participation. |
| Public/admin views | `EventView.registered_count` and `seats_remaining` are non-optional `i32` (`views/events.rs:140`), `EventSummaryView` too (`:252`), and `AdminEventView` embeds `EventView::new`; `venue_capacity_limit` is not in public views; `waitlist_available`/`can_join_waitlist` exist. |
| Tickets and check-in | `event_tickets.participation_id` is `UNIQUE`; `event_check_ins` is `UNIQUE (event_id, user_id)`; `is_admissible_participation` is true only for `("attendee","registered")` or `("speaker","approved")` and is evaluated live. |
| Existing no-show | `event_check_ins::batch_user_attendance_summaries` counts attendee `registered` rows with a ticket, only on completed events with at least one check-in (cutover-safe); used by `API-77/44/50..53`. |
| Other CHECK allowlists | `attendee_applications.source_type` + `ck_attendee_applications_source_pair`; `ck_attendee_applications_reason` (10–1000 characters); `outbox_events`/`email_notifications` type allowlists (latest in `m20261119_000001…:46-90`); `ck_admin_audit_logs_action` and `ck_admin_audit_logs_action_target_pair`. |
| Roles and grants | `harden.sql`: `REVOKE DELETE` on `event_participations`, `attendee_applications`, `speaker_submissions`, `speaker_submission_files`, `speaker_submission_fallbacks`, `event_banners`, audit tables; `REVOKE UPDATE, DELETE ON admin_audit_logs`; `REVOKE INSERT, UPDATE, DELETE ON speaker_profiles`. Not revoked: `events`, `event_tickets`, `event_check_ins`, `outbox_events`, `email_notifications` (the app purges some of them). Tasks run as `app_runtime`; only migrations run as `app_owner`. The Loco queue table `pg_loco_queue` lives in schema `loco_queue`, owned by `app_queue`; `app_owner` has only `USAGE`/`SELECT` there (`deploy/postgres/roles.sql:41-43`) and `app_runtime` has no access. |
| Legacy callers beyond apply/cancel/review | `admin_users.rs` (`reconcile_user_waitlists_after_commit` on suspend/reactivate), `identity.rs:1591` (deactivation cleanup returns promoted ids), `events/lifecycle.rs` (extra-slot voiding, auto-FIFO on update), `outbox/published_fanout.rs:291` (`'waitlisted'` literal), `email_notifications/recheck.rs`, `admin_manual_emails.rs`, `controllers/registrations.rs:161` (`POST /events/{id}/waitlist`), and inside `admin_events.rs` the routes `/capacity`, `/extra-slots`, `/waitlist/promote-next`. |
| Invariant queries | `attendee_applications::reconcile_invariants` (lines 316-356, called from `ops.rs` and `tasks/check_registration_counters.rs`), `deploy/restore.sh`, `deploy/monitoring/queries.sql` all count `GROUP BY event_id,user_id HAVING count(*)>1` over active statuses without partitioning by type. |
| Alert and settings | `emit_stalled_pending_alerts` is called from `tasks/reconcile_waitlist.rs:138` **and** `tasks/ops_report.rs:34`; `WaitlistSettings` holds `pending_review_threshold_hours`, `stalled_alert_cooldown_hours`, `max_venue_capacity`, used outside the waitlist code; a `settings.waitlist` block exists in all `config/*.yaml`; scheduler entries exist in `development.yaml` and `production.yaml` only (not in `test.yaml` or `test_queue.yaml`). |
| Admin alert e-mails | One outbox row fanned out with lease and cursor (`fan_out_admin_stalled_alert_batch_in_tx`); render-time recheck skips mail types unless the event is `published`. |
| Profile | `users` has no occupation, school, experience, job title, company or link fields; `PATCH /api/v1/me` (`API-09`) takes only `name`; `speaker_profiles` has `headline`, `bio`, `expertise`, `links (jsonb)`; another plan (`2026-11-18-reusable-speaker-profiles-and-portfolio.md`) also adds `users.linkedin_url`. |
| E-mail templates | `speaker_submission_reviewed` never includes `review_note` (a test asserts it); the attendee rejection text says details are visible in the app; neither attendee e-mail contains a QR image. |
| Tests | `tests/support/mod.rs` builds events without `venue_capacity_limit`; many suites use it; suites tied to the legacy model exist under `tests/migration`, `tests/queue/db_roles.rs`, `tests/workers`, `tests/tasks/reconcile_waitlist.rs`, `tests_e2e/tier4_real_world`. |
| Legacy size | Task 0 inventory (`task0-report.md`, section 3): **249** distinct files under the main legacy search pattern across `src`, `migration`, `tests`, `tests_e2e`, `frontend`, `config`, `deploy` and runbooks (531 repo-wide including docs and plans). The earlier estimates of 5,200 lines and 182 files were not reproduced. |

### 1.2. Decided business rules (from the user's answers, 2026-11-20)

| ID | Rule |
|---|---|
| `BR-01` | Event data may be wiped; only user accounts are preserved. Replace the old model directly. |
| `BR-02` | Every attendee application enters `pending`, even when `N` is reached. The public page shows only `N` and the registration window, never counts. |
| `BR-03` | Admin approval is manual; any Admin may approve; no roles are split. Approval e-mail is sent immediately. |
| `BR-04` | Rejection stores an internal note and changes status; the rejection e-mail (with a thank-you) is sent only when the Admin presses the finalize button. Until then the applicant sees "Đang chờ". |
| `BR-05` | Finalize stops new applications immediately, reports how many applications are still pending, lets the Admin reject all of them, and sends the deferred e-mails; it can be pressed again after manual additions. If the event starts without finalize, pending applications stay as they are. A reminder e-mail goes to **all Admins** when the registration deadline arrives and the event has not been finalized. |
| `BR-06` | One application per person per event; a rejected person cannot apply again. Withdrawing a pending application and re-applying is capped at 5 attempts per event. |
| `BR-07` | The reason field is required, with a descriptive hint; existing length limits stay. |
| `BR-08` | Someone who never applied and wants to attend after the deadline asks an Admin, who adds them manually. |
| `BR-09` | Manual add works for any existing account, including people previously rejected, sends the approval e-mail, and may exceed `N` and the room limit with a warning only. If the person already has a `pending` application the same action approves it; if already `registered`, nothing changes. The UI looks the person up first and shows the right action. |
| `BR-10` | Admins can cancel an approved attendee (internal reason; e-mail is sent). |
| `BR-11` | Profile is required (status student/working, school for students, cloud experience band, job title, Facebook link, LinkedIn link; company optional). One shared profile for attendee and speaker; existing test accounts complete it at the next apply/submit. Admins open the links themselves; the review list filters by experience and student status. |
| `BR-12` | Selection criteria per event (for example 10 students, 2–3 senior) are free text for reference only; the system does not count or warn per group. |
| `BR-13` | Speakers are counted separately from `N`. The speaker deadline is separate and must not be later than the attendee registration deadline. Exceeding the maximum speakers only warns. |
| `BR-14` | After Messenger, the Admin records free-text private notes. Rejecting a speaker e-mails them immediately with the written reason and a thank-you; rejecting an attendee never shows the reason to the applicant. |
| `BR-15` | Rejecting a speaker never touches the attendee application; approving a speaker cancels it and returns the seat. Revoking an approved speaker does not restore it. |
| `BR-16` | A person may cancel any time before the event starts; there is no cancellation deadline in this model (`cancellation_deadline` is no longer used). Cancelling a `pending` application is not tracked; cancelling after approval is logged in detail; a reason is optional. |
| `BR-17` | Admin-only tracking page: per person, cancellations after approval and approved-but-absent counts (attendees and web-registered speakers); badge in the review list; users never see it; no blocking button. |
| `BR-18` | Registration open/close times are editable date fields pre-filled from the start time (open `starts_at − 10 days`, close `starts_at − 4 days`); before the open time the public page says "Mở đăng ký ngày X". |
| `BR-19` | Guests without an account are out of this plan; their headcount is not counted against the room limit; the form says Admins subtract it manually. |

### 1.3. Technical decisions taken after the source review

These follow from verified code facts; they do not change a business rule. Items marked **(confirm)** are repeated in section 7.

- `T-01` Phase 1 migration drops `ck_events_general_registered_range` and `ck_events_approved_speaker_count_range`, replaces `ck_events_venue_capacity_limit` with `venue_capacity_limit >= capacity`, rewrites `ck_event_participations_capacity_source` (registered attendee: `NULL` or `'general'`; cancelled attendee: `NULL` or `'general'`; pending and rejected: `NULL`), and removes the `SpeakerQuotaExceeded` branch. It also restates the full outbox and e-mail type allowlists starting from `m20261119_000001` (registered last in `migration/src/lib.rs`, so its lists are the effective ones; `m20261902_000001` lacks the speaker revoke and revision types) plus the new types, and extends `ck_outbox_events_fanout_bound` for the new admin alert type. Phase 2 drops the `capacity_source` column, `CapacitySource` and `QueueCategory`.
- `T-02` Manual add stores `attendee_applications.reason` as the fixed text `Thêm thủ công bởi Ban tổ chức` (satisfies the 10–1000 rule) and keeps the Admin's note in `review_note`; `source_type = 'admin_added'` with a NULL speaker-submission id (`ck_attendee_applications_source_pair` is updated).
- `T-03` New audit actions `event.finalized`, `attendee.manually_added`, `attendee.revoked` are added to `ck_admin_audit_logs_action` and its target-pair check; legacy actions (for example `waitlist.promoted`) stay allowed in the CHECK because the table is append-only, and `AuditAction::from_str` tolerates them. Target types: `event.finalized` uses `event`; `attendee.manually_added` and `attendee.revoked` use `registration` (the target-pair check allows only `user`, `event`, `registration`, `policy`).
- `T-04` The wipe (full procedure in 2.10) keeps `users` and `admin_audit_logs`, deletes everything else in the event domain in dependency order inside the migration, and accepts that banner/slide objects already in object storage become orphans (test data only). Confirmed by the user.
- `T-05` `speaker_submissions.private_notes` (nullable text, max 4000) is added for `API-219`.
- `T-06` `cancelled_by` is `user | admin | system`; tracking counts the person's own cancellations after approval **and** admin revokes (confirmed by the user: counted as normal), with `admin_revoked` shown as a sub-count; the automatic cancellation caused by approving the person as a speaker (`system`) is a role transfer and is never counted.
- `T-07` Cancelling a masked-rejected application (applicant thinks it is pending) succeeds, moves the row to `cancelled`, suppresses its rejection e-mail, and is not tracked (confirmed by the user).
- `T-08` Finalize is only allowed while the event is `published`. Behaviour after the event is completed is deliberately out of scope (the reminder warns Admins in time; not finalizing is an Admin error, per the user). The e-mail recheck keeps its `published`-only rule.
- `T-09` Event-cancellation and schedule-change fan-out also includes masked-rejected applicants (they still believe they are pending) (confirmed by the user).
- `T-10` This plan owns the `users` profile columns; the unimplemented `reusable-speaker-profiles-and-portfolio` plan must be reconciled before it is implemented (column name and validation collide on `linkedin_url`). Decision: `users.linkedin_url` is `VARCHAR(512)` with the https check, compatible with that plan; its extra `headline`, `github_url` and `website_url` columns are not part of this plan, and it must drop its own `linkedin_url` definition. Columns are nullable and validated in the application only, so signup, `create_admin`, fixtures and tests keep working.
- `T-11` No-show reuses the existing cutover-safe rule (completed event with at least one check-in) and extends it to approved speakers, so Admins see one number everywhere.
- `T-12` `API-111` (batch review) is not implemented in code and stays outside this plan.
- `T-13` The e-mail for approvals (and for manual adds) links to the ticket page where the QR is shown; embedding a QR image in the e-mail is not planned. Confirmed by the user (option A).
- `T-14` A new error variant `confirmation_required` and its frontend mapping (`frontend/src/lib/errors.ts` or equivalent) are added; the existing `over_capacity_confirmation_required` disappears with `API-68`.

### Scope

**In scope:** everything above, the two-phase replacement, tests and documentation.

**Out of scope:** guests without accounts, automatic blacklisting, shortlist/defer workflow, versioned public API, idempotency-key infrastructure, batch review (`API-111`).

---

## 2. Domain contract

### 2.1. Events (`src/models/events.rs`)

- `capacity` is `N`. `venue_capacity_limit` becomes `NOT NULL`, with `CHECK (venue_capacity_limit >= capacity)`.
- New columns: `registration_opens_at` (nullable), `selection_criteria_note TEXT NULL` (max `2000`), `finalized_at`, `finalized_by`, `finalize_reminder_sent_at`.
- Time relations: `registration_opens_at < registration_closes_at <= starts_at`; when speakers are enabled and both are set, `speaker_application_closes_at <= registration_closes_at`. Violations return `400 validation_failed` with a specific code.
- Counters: Phase 1 keeps `general_registered_count` and `registered_count` equal; Phase 2 removes `general_registered_count`, `extra_registered_count`, `allocated_extra_count`, leaving `registered_count` (`INV-02`).
- Warnings (shared helper for approve, manual add and speaker approval): `over_target` (`registered_count + incoming > capacity`), `over_room` (`registered_count + incoming + approved_speaker_count + incoming_speakers > venue_capacity_limit`), `over_speaker_limit` (`approved_speaker_count + 1 > max_speakers`).

### 2.2. Unique indexes and error mapping (migration + `src/errors.rs`)

```sql
DROP INDEX uq_event_participations_active;
CREATE UNIQUE INDEX uq_ep_active_attendee_per_event_user
  ON event_participations (event_id, user_id)
  WHERE participation_type = 'attendee' AND status IN ('registered', 'pending');
CREATE UNIQUE INDEX uq_ep_active_speaker_per_event_user
  ON event_participations (event_id, user_id)
  WHERE participation_type = 'speaker'
    AND status IN ('pending', 'revision_requested', 'approved');
```

- A unit test asserts the predicates equal the active sets of the service state machines, partitioned by type.
- `CONSTRAINT_ERRORS` maps both new index names (attendee → `already_applied` with the existing row; speaker → the speaker-duplicate error).
- Every `.one()` lookup over `ACTIVE_STATUSES` is reviewed in Task 3: `events/queries.rs:381`, `:530`, `:660`; `submission_files/download.rs:265`; `event_participations::find_active_for_update`; `identity.rs` deactivation cleanup; `proposals.rs`. `ViewerParticipationView` and the frontend event page expose **both** an attendee and a speaker participation, and `can_view_online_url` is computed over both.
- Invariant queries are partitioned by `participation_type`: `attendee_applications::reconcile_invariants` (lines 316-356, called from `ops.rs` and `tasks/check_registration_counters.rs`), `deploy/restore.sh`, `deploy/monitoring/queries.sql`.

### 2.3. Attendee application (`API-17`)

Order of checks: authentication/account gate → event `published` → `registration_opens_at <= now < registration_closes_at` → profile complete (`409 profile_incomplete`) → the person has no `approved` speaker row (`INV-04`; `409 participation_conflict`) → duplicate rules (`BR-06`: a `registered` or `pending` row → `409 already_registered`/`already_applied` with the row; a `rejected` row, **masked or not**, answers `409 already_applied` with the row; more than 4 prior `cancelled` rows → `409 application_limit_reached`) → insert `pending` row + `attendee_applications` + `attendee_application.received` outbox row. No capacity check.

### 2.4. Approve, reject, revoke, manual add (attendee)

- **Approve (`API-50`):** self-review prevention, active admin/applicant, event not completed/cancelled and `now < starts_at`; compute warnings; if any and `confirm_over_limit != true` → `409 confirmation_required { warnings }`; else `pending → registered`, counters +1, `capacity_source = 'general'` (until Phase 2), issue ticket, immediate approval e-mail linking to the ticket page. No priority checks, no priority-audit writes, no extra slots.
- **Reject (`API-51`):** `pending → rejected` with mandatory internal note; **no outbox row**, no promotion; `rejection_notified_at = NULL`.
- **Revoke (`API-217`):** `registered → rejected` with internal note; counters −1; `capacity_source` cleared; `rejection_notified_at = now`; e-mail type `attendee_registration.revoked` with its own wording (after reviewing again, the organizers found the attendance not suitable; apology and thanks; exact Vietnamese text agreed at implementation, never reusing the rejection or approval templates); admin audit row; counted in the person's cancellation tracking as an admin revoke (`T-06`).
- **Manual add (`API-216`):** body `{ user_id, note?, confirm_over_limit? }`; the person must not hold an `approved` speaker row (`INV-04`); `pending` row → same transaction as approve; `registered` row → `409 already_registered` (UI shows "Đã tham dự"); `rejected`/`cancelled`/none → insert a new `registered` row with `source_type = 'admin_added'` (`T-02`), issue ticket, approval e-mail; any older `rejected` row of the same user gets `rejection_notified_at = now` so the stale rejection e-mail is never sent. An Admin cannot add themselves (`403`).
- **Lookup (`API-215`):** `GET /admin/events/{id}/people-lookup?q=` returns up to 20 users (name, e-mail, profile summary) with their status for this event (`none | pending | registered | rejected | cancelled | speaker_*`).

### 2.5. Masking surface (`INV-08`)

One helper on the model/view layer, used by: `MyRegistrationApplicationView` (`status`, `effective_status`, `registered_at`, `can_cancel_until`, `reviewed_at`; `review_note` never returned), the `API-18` `status` filter (the SQL filter treats masked rows as `pending`), `API-17` (2.3), `API-20` (`T-07`), the event-detail `viewer_participation` block (includes the masked row shown as `pending`), and the notification fan-out (`T-09`).

### 2.6. Finalize (`API-213`, `API-214`) and reminder

- `GET /admin/events/{id}/finalize-preview` → `{ pending_count, unnotified_rejected_count, already_finalized }`.
- `POST /admin/events/{id}/finalize` body `{ reject_all_pending: bool }`: in one transaction lock the event, set `registration_closes_at = LEAST(registration_closes_at, now)` and `speaker_application_closes_at = LEAST(speaker_application_closes_at, now)`, set `finalized_at/by` on first call, optionally mark every `pending` application `rejected` with the system note `Từ chối khi chốt danh sách`, then enqueue the rejection mails for every rejected application with `rejection_notified_at IS NULL` and set that timestamp; audit row `event.finalized`. Repeat calls only process not-yet-notified rows. A person re-admitted manually never receives a rejection e-mail. Allowed only while the event is `published` (`T-08`).
- **Speaker deadline:** speaker intake closes by itself at its configured `speaker_application_closes_at` (normally earlier than the attendee deadline); an Admin may extend it, but never beyond `registration_closes_at`. Finalize closes attendee intake and, if speaker intake is still open at that moment, closes it too.
- **Reopening:** an Admin edits `registration_closes_at` to a later time through the normal event update.
- **Reminder:** a new scheduled task (entries added to `config/development.yaml` and `config/production.yaml`) finds published events with `registration_closes_at <= now`, `finalized_at IS NULL`, at least one `pending` application and `finalize_reminder_sent_at IS NULL`, and enqueues **one outbox row** of a new admin-alert type that is fanned out to every active, verified Admin using the existing admin fan-out (`published_fanout.rs`) with lease and cursor; it needs new enum variants in `models/outbox_events.rs` and `models/email_notifications.rs`, the exhaustive matches in `recheck.rs` and `admin_manual_emails.rs`, a mail builder, and a template.

### 2.7. Cancel and tracking

- **Cancel (`API-20`):** allowed while `now < starts_at` (the `cancellation_deadline` check is removed). Record `cancelled_from_status`, `cancel_reason` (optional) and `cancelled_by` (`user | admin | system`) on the participation; `pending → cancelled` leaves counters alone; `registered → cancelled` decrements the counters once; no auto-promotion.
- **No-show:** the existing cutover-safe rule (`T-11`), extended to approved speakers.
- **Tracking (`API-218`):** `GET /admin/participation-tracking?search=&sort=` returns per user `{ cancelled_after_approval (own cancellations plus admin revokes), admin_revoked (sub-count), no_shows, last_events[] }`; review-list endpoints add the same counts per applicant.

### 2.8. Speaker and attendee independence

- **Submit (`API-21`):** remove the "any active participation" guard; keep the active-speaker duplicate guard; require a complete profile. With `apply_as_attendee = true` (hidden in the UI when the attendee window is closed or an active attendee row exists), create the attendee `pending` row in the same transaction; if one exists report `attendee_application_result = "already_exists"`; if the attendee window is closed and the flag is set return `409` before any insert.
- **Edit (`API-24`):** `attendee_fallback_*` fields are removed from the contract.
- **Approve (`API-40`):** lock all `(event, user)` rows; if the attendee row is `registered` and has a check-in → `409 attendee_already_checked_in`; compute `over_room`/`over_speaker_limit` warnings (net of the freed attendee seat) → `409 confirmation_required` unless `confirm_over_limit`; cancel the attendee row (`cancelled_by = 'system'`, reason `Chuyển sang diễn giả`), approve the speaker, issue the speaker ticket, enqueue the approval e-mail with `attendee_application_cancelled = true`. The idempotent "already approved" branch also cancels any live attendee row (`INV-04`).
- **Reject (`API-41`):** `review_note` is mandatory and **is included in the rejection e-mail to the speaker** (the template, its "never includes review_note" doc comment and the test asserting that are changed) with a thank-you; the attendee row is untouched. The attendee rejection e-mail text is corrected (no promise of details in the app).
- **Private notes (`API-219`):** `PATCH /admin/speaker-submissions/{id}/private-notes` (max `4000`, Admin only, never returned to the applicant).

### 2.9. Profile and public payload

- Validation on `users` (application level): `school_name` required when `occupation_status = 'student'`, `job_title` required when `working`, `cloud_experience_band` always required, both links `https://`, max `512` chars, owner-and-Admin visibility only, never logged. `PATCH /api/v1/me` accepts the new fields. `speaker_profiles` is only read.
- Public `API-14/15`: `registered_count` and `seats_remaining` become `Option<i32>` and are `null` for public views; public and admin views are built separately (`AdminEventView` no longer embeds the public `EventView`); `waitlist_available` and `can_join_waitlist` are removed; `registration_opens_at`, the open/closed state and the viewer's attendee and speaker participations are added. The JSON key set therefore **does change** (documented, with a snapshot test and a frontend type update in `frontend/src/types/api.ts`).

### 2.10. Data wipe procedure (Phase 1 migration, `T-04`)

**Why:** the new rules change the schema in ways old rows cannot satisfy (required `venue_capacity_limit`, per-type unique index, dropped legacy tables and constraints, `waitlisted` and fallback rows, a person's speaker and attendee rows sharing one index). The system holds test data only, so the wipe replaces a data migration.

**Kept:** `users`, `user_avatars`, `account_verification_audits`, `email_ownership_policies` and `email_ownership_policy_audits`, `notification_preferences`, `admin_audit_logs` (append-only), `speaker_profiles` and `speaker_applications` (legacy, read-only for the app), `seaql_migrations`.

**Deleted (event domain, in dependency order, each table listed explicitly; no blanket `TRUNCATE ... CASCADE` on `users`):** `event_check_ins` → `event_tickets` → `speaker_session_feedbacks`, `event_feedbacks` → `attendee_approval_priority_audits`, `event_extra_slot_allocations`, `event_capacity_audits` → `attendee_applications` → `speaker_submission_files` → `speaker_submission_fallbacks` → `speaker_submissions` → `event_participations` → `event_banners` → `email_notifications` → `outbox_events` → `events`. `attendee_applications` must go before `speaker_submissions`, because `attendee_applications.source_speaker_submission_id` references it with `ON DELETE RESTRICT` (Task 0 finding B1). Task 0 checked that all 25 application tables are classified, none is unlisted, and no kept table references a deleted one (`task0-report.md` section 4). Task 0 re-derives the list from the live schema (foreign keys, tables added after this plan) and records any table that references `events`, `event_participations` or `users` and is not in either list. **Queued jobs:** the migration does not touch the Loco job queue (`loco_queue.pg_loco_queue` belongs to `app_queue` and `app_owner` has no `DELETE` there; Task 0 finding B2). Instead: (1) the release stops the worker before the migration, (2) leftover `OutboxDispatchWorker` and `SendEmailNotificationWorker` rows are purged as `app_queue` with a documented `psql` command in the runbook, and (3) a test proves both workers treat a missing outbox or notification row as a no-op. The queue table may not exist yet on a cold deploy (it is created at first boot), so the runbook step must tolerate its absence. Whether the production `migrate` service runs as `app_owner` is **not yet verified** (`deploy/docker-compose.prod.yml` was not read in Task 0); Task 1 verifies it.

**Guards:**
1. The migration runs as `app_owner` (the only role allowed to delete from these tables; `app_runtime` cannot, see `harden.sql`).
2. The wipe step aborts with a clear error unless the environment variable `EVENT_DATA_WIPE_CONFIRM=yes` is set, so it can never run by accident against a database that holds real events.
3. Before running, take a `pg_dump` (or the existing `deploy/backup.sh`) and record its path in the release notes; rollback of the wipe is restore-from-backup, never a down-migration.

**Object storage:** banner and slide objects referenced by the deleted rows are **not** deleted. Task 1 exports the list of their storage keys (from `event_banners` and `speaker_submission_files`) to a file before the wipe so they can be removed manually or by a bucket lifecycle rule; leaving them is acceptable for test data.

**Verification after the wipe (part of the migration test and of the staging rehearsal):** every deleted table has `count(*) = 0`; `users` and `admin_audit_logs` row counts are unchanged; no kept table has a foreign key to a deleted row; the new unique indexes and `NOT NULL` constraints apply cleanly; the application boots and `/_readiness` is healthy.

---

## 3. API contract

| API | Method / path | Change |
|---|---|---|
| `API-09` | `PATCH /me` | Accepts the profile fields (2.9). |
| `API-14/15` | `GET /events`, `GET /events/{id}` | Per 2.9; viewer block with attendee and speaker participations. |
| `API-17` | `POST /events/{id}/registrations` | Per 2.3. |
| `API-18/19` | `GET /me/registrations...` | Masking per 2.5; `review_note` removed. |
| `API-20` | `POST /me/registrations/{id}/cancel` | Optional `reason`; per 2.7 and `T-07`. |
| `API-21`/`24` | speaker submissions | `apply_as_attendee`, `attendee_reason`; response `attendee_application_result`; fallback fields removed. |
| `API-30..32` | `/admin/events` | `capacity` = N, required `venue_capacity_limit`, `registration_opens_at`, `selection_criteria_note`; relations validated; no capacity-adjust endpoint. |
| `API-36`/`52` | admin registrations | Profile fields, links, `cancelled_after_approval`, `admin_revoked`, `no_shows`; filters `occupation_status`, `cloud_experience_band`, `has_links`; ordering "links first, then `registered_at ASC, id ASC`". |
| `API-40/41/50/51` | approve/reject | Per 2.4 and 2.8 (`confirm_over_limit`, `409 confirmation_required`). `override_priority` and `override_reason` are removed from the `API-50` body (`controllers/admin_registrations.rs`, `frontend/src/types/api.ts`). |
| **`API-213`** | `GET /api/v1/admin/events/{id}/finalize-preview` | Per 2.6. |
| **`API-214`** | `POST /api/v1/admin/events/{id}/finalize` | Per 2.6. |
| **`API-215`** | `GET /api/v1/admin/events/{id}/people-lookup` | Per 2.4. |
| **`API-216`** | `POST /api/v1/admin/events/{id}/attendees` | Manual add per 2.4. |
| **`API-217`** | `POST /api/v1/admin/registrations/{id}/revoke` | Per 2.4. |
| **`API-218`** | `GET /api/v1/admin/participation-tracking` | Per 2.7. |
| **`API-219`** | `PATCH /api/v1/admin/speaker-submissions/{id}/private-notes` | Per 2.8. |
| Removed | `API-65..69`, `API-84..88`, `POST /events/{id}/waitlist` | `404`; deleted in Phase 2. |

---

## 4. Frontend UX contract

1. **Event page:** target `N`, registration window, label "Đang nhận đăng ký" / "Đã đóng đăng ký" / "Mở đăng ký ngày X"; no counters, no waiting-list button; the viewer block can show both an attendee and a speaker state.
2. **Profile page:** status (sinh viên/đi làm), trường (sinh viên), số năm kinh nghiệm cloud (dưới 1 năm, 1–3, 3–5, trên 5), chức danh, công ty (tùy chọn), link Facebook, link LinkedIn; "apply" and "submit proposal" buttons redirect here when `profile_incomplete`.
3. **Attendee form:** reason field with a descriptive hint ("Bạn quan tâm chủ đề nào? Bạn mong học được gì? Bạn đã làm gì với cloud?"); length limits unchanged.
4. **Speaker form:** checkbox "Đồng thời đăng ký tham dự" (hidden under 2.8 conditions) with helper text that the two applications are independent.
5. **My registrations:** two cards (attendee, speaker), statuses "Đang chờ kết quả", "Đã xác nhận", "Không được chọn" (only after notification), "Đã hủy"; "Đã chuyển sang diễn giả" when applicable; cancel dialog with an optional reason; no review note is ever shown.
6. **Admin event form:** `N`, required room limit with the hint "Chưa tính khách mời không có tài khoản", date pickers for open/close times pre-filled from `starts_at` (`−10d`/`−4d`) and editable, speaker deadline (validated), selection-criteria note, max speakers; no cancellation-deadline field.
7. **Admin review list:** profile links (`rel="noopener noreferrer"`), experience and student badges, filters, `cancelled_after_approval`/`no_shows` badge, live numbers (registered/N, speakers, room usage/limit), over-limit confirmation dialog, and the finalize button labelled **"Chốt và gửi kết quả"** the first time and **"Gửi kết quả bổ sung"** afterwards; the dialog shows "Còn X đơn đang chờ duyệt" with the choice to reject all of them.
8. **Add attendee dialog:** search box → shows the person's status → the matching action ("Thêm vào sự kiện", "Duyệt đơn đang chờ", or "Đã tham dự").
9. **Admin tracking page** "Theo dõi tham gia": sortable list with counts; read-only.
10. Accessibility and CSP rules as in Global constraints; times in the event timezone; `frontend/src/types/api.ts` is hand-written, update it by hand.

---

## 5. File and interface map

The authoritative Phase 2 file inventory is `docs/improvements/curated-registration/task0-report.md`, section 3 (249 files); the table below is a summary. Files the first draft left out include `src/authz/policies.rs` (the waitlist policies), `src/services/outbox/single_recipient.rs`, `src/workers/outbox_dispatch.rs`, `src/tasks/ops_report.rs`, the orphan generated entity `src/models/_entities/event_registrations.rs` (delete in Phase 2), and the dead `CONSTRAINT_ERRORS` entries `uq_event_registrations_event_user` and `ck_events_registered_count_range` with their tests in `src/errors.rs`.

| File | Planned change |
|---|---|
| Phase 1 migration + `migration/src/lib.rs` | Event columns, user profile columns, participation cancel-log columns, `attendee_applications.rejection_notified_at`, `speaker_submissions.private_notes`; constraint changes `T-01`/`T-02`/`T-03`; type allowlists (new mail types, `admin_added`); index swap; the **wipe** (as `app_owner`, ordered, keeping `users` and `admin_audit_logs`). |
| `src/models/{events,users,event_participations,attendee_applications,admin_audit_logs,outbox_events,email_notifications}.rs` | Validation, active sets, warnings, masking helper, audit actions, new enum variants. |
| `src/errors.rs` | Index-name mapping, `confirmation_required`, new codes; removal of waitlist/extra-slot variants in Phase 2. |
| `src/services/participation/{apply,cancel,review,queries}.rs` | New rules; remove waitlist/priority/extra-slot branches; masking; finalize, manual add, revoke, lookup, tracking (new services). |
| `src/services/speaker_submissions/{proposals,admin_review}.rs` | Independence, `apply_as_attendee`, approval cascade with all-rows lock (also in revoke/request-changes), rejection e-mail with reason, private notes; remove `fallback` usage. |
| `src/services/{admin_users,identity}.rs`, `events/{lifecycle,queries,validation}.rs`, `outbox/published_fanout.rs`, `email_notifications/recheck.rs`, `admin_manual_emails.rs`, `submission_files/download.rs` | Remove legacy calls; type-aware active lookups; masked fan-out; recheck of new mail types for `published` and `completed`. |
| `src/services/ops.rs`, `tasks/*`, `src/settings/*`, `config/*.yaml` | Move the stalled-pending alert into its own task before deleting `reconcile_waitlist`; replace `settings.waitlist` with a smaller section (`pending_review_threshold_hours`, `stalled_alert_cooldown_hours`, `max_venue_capacity`) in all four config files; reminder task and scheduler entries (dev and prod); partitioned invariant queries; counter reconciliation for `registered_count`. |
| `deploy/restore.sh`, `deploy/monitoring/queries.sql`, `deploy/postgres/harden.sql` | Partition duplicate-active checks by type; remove grants for dropped tables (Phase 2). |
| `src/mailers/event_notifications.rs` (+ templates) | Admin reminder, revoked, speaker-approved variant, speaker rejection with reason (and its test), attendee rejection text. |
| `src/views/{events,registrations}.rs`, `src/controllers/**` | Separate public/admin views, `Option` counters, masking, DTOs and routes per section 3. |
| `tests/support/mod.rs` and ~20 suites using `event_insert_sql`/`valid_event_body` | Provide `venue_capacity_limit`; new suites `tests/requests/curated_registration.rs`, `independent_speaker.rs`, `tests/services/curated_concurrency.rs`. Phase 2 deletes or rewrites `tests/migration/tc_mig*.rs` legacy assertions, `tests/queue/db_roles.rs`, `tests/workers/*waitlist*`, `*extra_slot*`, `tests/tasks/reconcile_waitlist.rs`, `tests_e2e/tier4_real_world/scenarios.rs`. |
| `frontend/src/**` | Pages/components per section 4. |
| Phase 2 migration + deletions | Drop `speaker_submission_fallbacks`, `event_extra_slot_allocations`, `attendee_approval_priority_audits`, `event_capacity_audits`, legacy `attendee_applications` columns, `capacity_source`, the two extra counters, `cancellation_deadline`; delete `waitlist.rs`, `fallback.rs`, `event_extra_slot_allocations.rs`, `speaker_submission_fallbacks.rs`, `attendee_approval_priority_audits.rs`, `admin_waitlist.rs`, `admin_extra_slots.rs`, `reconcile_waitlist.rs`, `AdminWaitlistPage.tsx`, related views, e-mail types in code (database allowlists keep historical values). |
| Documentation | `docs/runbooks/{release,go-live-checklist,db-restore,stuck-outbox,failed-emails,ticket-check-in}.md`, `docs/SYSTEM_DESIGN.md`. |

---

## 6. Implementation tasks

Effort figures are **estimates** for one engineer who knows the repo, not commitments.

### Task 0: Baseline verification and inventory (read-only, ~1 day)

**Status: done on 2026-11-20.** Report: `docs/improvements/curated-registration/task0-report.md` (produced by a read-only pass; the blockers and the main majors were re-verified by hand against the code). The findings are folded into sections 1.1, 1.3, 2.10 and 5 above.

**Step 4 baseline (Windows 11, Rancher Desktop with dockerd, Rust 1.95.0 MSVC, 4 GB WSL2 cap):** `cargo build --workspace --tests` passed (7 minutes, no warnings). `cargo test --workspace` passed 203 unit tests (1 ignored), 2 binary tests and 315 e2e tests, and **676 of 677** integration tests (the integration suite took about 11.5 minutes). The one failure, `queue::db_roles::compose_and_roles_sql_enforce_least_privilege_wiring` (`tests/queue/db_roles.rs:154`), is an environment issue and not a code defect: with `core.autocrlf=true` the working copy of `deploy/docker-compose.prod.yml` has CRLF line endings, and the test splits the file on `"
  api:
"`. `.gitattributes` forces LF only for `*.sh`, `*.conf`, `Dockerfile` and `*.sql`. CI on Linux passes. A small separate fix (add `*.yml text eol=lf` and `*.yaml text eol=lf` to `.gitattributes`, or normalise line endings in the test) would make the suite green on Windows; it is not part of this plan. The frontend baseline (`npm test`: 47 files, 245 tests) passed earlier on `main`.

- [ ] **Step 1:** Record commit SHA, `git status`, and the applied migration list; confirm the section 1.1 rows still hold (especially every CHECK name and grant).
- [ ] **Step 2:** Produce the exact legacy inventory for Phase 2 (files, routes, tables, columns, settings, config keys, e-mail types, frontend pages, tests, e2e specs, runbooks). Use the "Legacy callers", "Invariant queries" and "Alert and settings" rows of section 1.1 as the **minimum** list.
- [ ] **Step 3:** Confirm how the existing admin fan-out, scheduler entries and e-mail recheck work for a new admin alert type; locate `frontend/src/lib/errors.ts` (or the real file) for the error mapping.
- [ ] **Step 4:** Run the baseline (`cargo test --workspace`, `npm.cmd --prefix frontend test`) and save the result. Stop and update the plan if reality differs.

### Task 1: Phase 1 migration (schema, constraints, wipe) and model validation (~4 days)

- [ ] **Step 1: Failing model tests:** event time relations, `venue_capacity_limit >= capacity`, profile validation matrix, URL validation, warnings helper, masking helper, index-predicate equality test, `AuditAction::from_str` tolerance of legacy actions.
- [ ] **Step 2:** Export the storage keys of banners and slide files, take the database backup, then write the migration (2.1, 2.2, 2.10, `T-01..T-05`, cancel-log and notification columns, wipe as `app_owner` behind `EVENT_DATA_WIPE_CONFIRM=yes`); update `tests/support/mod.rs`; run `cargo loco db migrate` and `cargo loco db entities`.
- [ ] **Step 2b (from the Task 0 report):** verify the production compose `migrate` service runs as `app_owner` and that `harden.sql` runs after it; add the new audit actions and target pairs to `ck_admin_audit_logs_action_target_pair`; add `CONSTRAINT_ERRORS` entries for every CHECK this migration changes; remove the dead `CONSTRAINT_ERRORS` entries and their tests.
- [ ] **Step 3:** Implement model code; run `cargo test --lib` and the model/migration suites; add migration tests for the wipe (guard refuses without the variable; kept tables untouched; deleted tables empty; foreign keys intact); assert an over-capacity approval and an over-speaker-limit approval are no longer rejected by the database.

**Task 1 implementation notes (deviations from the text above, recorded during implementation):**
- **Wipe guard refinement:** the wipe aborts only when it would delete at least one row **and** `EVENT_DATA_WIPE_CONFIRM` is not exactly `yes`. Empty event domains (fresh dev, test and CI databases) migrate without the variable. The production compose `migrate` service now passes `EVENT_DATA_WIPE_CONFIRM` through (default empty).
- **Storage keys:** instead of a file, the migration logs every `event_banners.object_key` and `speaker_submission_files.object_key` with `tracing` target `event_data_wipe` before deleting (documented in the migration header; capture with `grep event_data_wipe`).
- **Down:** the migration is forward-only (`down` returns an error); existing round-trip migration suites stop at the pre-curated tip through `harness::migrate_to_pre_curated`.
- **Extra constraints kept:** `ck_events_general_registered_nonneg` and `ck_events_registered_count_nonneg` replace the non-negativity half of the dropped range checks; `ck_events_approved_speaker_count_range` is replaced by `ck_events_approved_speaker_count_nonneg`; `ck_events_venue_capacity_limit` (`>= capacity`) is split from `ck_events_venue_capacity_limit_range` (`BETWEEN 1 AND 100000`).
- **New time CHECKs:** `ck_events_registration_window` (`opens < closes`) and `ck_events_speaker_deadline_order` (speaker deadline `<= registration_closes_at` while speakers are enabled); `ck_events_deadlines` already covers `closes <= starts_at`.
- **Profile columns:** `VARCHAR(200)` for `school_name`, `job_title`, `company_name`; `VARCHAR(512)` links; value-set CHECKs and an `https://` CHECK on the links (NULL allowed); completeness is validated only in `models::users::validate_profile`.
- **Cancel log:** `cancelled_from_status IN ('pending','registered')`, `cancelled_by IN ('user','admin','system')`, `cancel_reason` 1 to 500 characters, and all three must be NULL unless the row is a cancelled attendee (`ck_event_participations_cancel_log_status`).
- **Active attendee set** is `registered, pending` (`waitlisted` stays in the status CHECK until Phase 2 but no longer holds the active slot).
- **Production compose (Step 2b):** `migrate` runs as `app_owner` (`DATABASE_URL` uses `app_owner`), and `db-grants` (`harden.sql`, also as `app_owner`) `depends_on: migrate: service_completed_successfully`; `release.sh` runs `compose run --rm migrate` and replays `harden.sql` afterwards.

### Task 2: Profile (~2 days)

- [ ] **Step 1: Failing tests:** `PATCH /me` validation, `409 profile_incomplete` on `API-17` and `API-21` with the missing-field list, visibility (other users never see links), fixtures/signup/`create_admin` still work with nullable columns.
- [ ] **Step 2:** Implement endpoint changes and gating; frontend profile page and redirects.
- [ ] **Step 3:** Run request and Vitest suites.

### Task 3: Attendee flow, masking, active-row lookups and legacy call-site removal (Phase 1, ~7 days)

- [ ] **Step 1: Failing request tests:** CR-A1 apply at any size → `pending`; CR-A2 apply outside the window → `409`; CR-A3 second application after rejection (masked or not) or while pending → `409 already_applied`; CR-A4 withdraw/re-apply cap; CR-A5 approve out of order; CR-A6 approve beyond `N`/room limit → `409 confirmation_required`, then success with `confirm_over_limit`; CR-A7 reject stores the note, enqueues no e-mail, and every applicant-facing endpoint (list, detail, `status=pending` filter, event detail viewer block, cancel) still shows `pending` and never returns `review_note`; CR-A8 cancel `registered` frees one seat, promotes nobody, logs `cancelled_from_status`; CR-A9 cancel `pending` leaves no tracking trace; CR-A10 cancelling a masked-rejected row succeeds and suppresses its e-mail; CR-A11 two active rows (speaker + attendee) give correct event detail, program, online-URL and shared-slide download results; CR-A12 a race-induced unique violation maps to the stable `409`; CR-A13 waitlist/capacity/extra-slot routes return `404`; CR-A14 suspend/reactivate/deactivate no longer promote anyone.
- [ ] **Step 2:** Implement per 2.2–2.5 and 2.7; remove calls into `waitlist`, `fallback`, priority and extra-slot code in every file of the "Legacy callers" row; replace the `.one()` lookups; add the error-index mapping.
- [ ] **Step 3:** Run `cargo test --test mod requests::` and `cargo test --test mod services::` (existing waitlist suites are retired here or in Phase 2 as listed in section 5).

### Task 4: Finalize and reminder (~3 days)

- [ ] **Step 1: Failing tests:** `finalize-preview` counts; first finalize closes intake immediately, rejects pending when requested, sends one e-mail per un-notified rejected row; finalize on a `completed` event is refused; second finalize only sends new ones; manually re-admitted people never get the rejection e-mail; speaker deadline clamp; reminder task fires once per event and reaches every active verified Admin through one fan-out row; event started without finalize leaves pending rows unchanged.
- [ ] **Step 2:** Implement `API-213/214`, the reminder task with its scheduler entries, the mail type, builder, template, enum variants and recheck branches.
- [ ] **Step 3:** Run the suites.

### Task 5: Manual add, lookup, admin revoke (~3 days)

- [ ] **Step 1: Failing tests:** lookup statuses; add with no row, with `pending` (approves it), with `registered` (`409`), with `rejected` (new row and stale-notification suppression), with `cancelled`; refusal when an `approved` speaker row exists; admin cannot add self; warnings and `confirm_over_limit`; the 10-character `reason` rule is satisfied by the fixed text; revoke frees the seat, clears `capacity_source`, invalidates the QR, e-mails once, is idempotent; audit actions are accepted by the CHECK.
- [ ] **Step 2:** Implement `API-215/216/217` and the audit rows.
- [ ] **Step 3:** Run the suites.

### Task 6: Speaker independence and atomic transfer (Phase 1, ~5 days, highest risk)

- [ ] **Step 1: Failing tests:** CR-S1 checkbox creates both rows in one transaction; CR-S2 retry or existing attendee row → `already_exists`; CR-S3 attendee window closed with the flag → `409` and nothing created; CR-S4 reject speaker leaves the attendee row untouched, no fallback artifacts, e-mail contains the reason; CR-S5 approve with attendee `pending` → cancelled, counters unchanged, one speaker ticket; CR-S6 approve with attendee `registered` → seat released once, old QR inadmissible, speaker QR admissible; CR-S7 checked-in attendee → `409 attendee_already_checked_in`; CR-S8 revoke does not restore the attendee row; CR-S9 speaker deadline later than the attendee deadline → `400`; CR-S10 private notes never appear in applicant payloads; CR-S11 an approved speaker cannot apply as attendee; re-approving an already approved speaker cancels any live attendee row; CR-S12 over the speaker limit → `confirmation_required`, never a database error.
- [ ] **Step 2:** Implement per 2.8 with the all-rows lock in approve, revoke and request-changes.
- [ ] **Step 3: Concurrency tests (repeat 20×):** speaker approve vs attendee approve; speaker approve vs attendee cancel; speaker approve vs speaker reject; two Admins approving near the limits; finalize vs manual add. Expected: no deadlock, no double release, `INV-02` and `INV-04` hold.

### Task 7: Admin event form and public payload (~3 days)

- [ ] **Step 1: Failing tests:** `API-30..32` validation (required room limit, windows, speaker relation), public `API-14/15` snapshot (counts and room limit `null`, no waitlist fields, `registration_opens_at` present, pre-open state), admin view still shows real numbers.
- [ ] **Step 2:** Implement separate public/admin views and DTO/service changes; update `frontend/src/types/api.ts`.
- [ ] **Step 3:** Run the suites.

### Task 8: Tracking and operational invariants (~3 days)

- [ ] **Step 1: Failing tests:** `API-218` counts (a user cancellation after approval and an admin revoke count; pending withdrawal and the system cascade do not; no-show follows the cutover-safe rule and includes approved speakers), badge fields on review lists, Admin-only access; invariant queries partitioned by type (`reconcile_invariants`, ops, counters task, `restore.sh`, `queries.sql`).
- [ ] **Step 2:** Implement queries, the endpoint, and the invariant changes; move the stalled-pending alert into its own task and settings section; update both callers (`tasks/reconcile_waitlist.rs`, which Phase 2 deletes, and `tasks/ops_report.rs`, which keeps the call).
- [ ] **Step 3:** Run the suites and the `deploy` shell checks that exist.

### Task 9: Frontend (adapted to the UI imported from `main`)

The UI refactor from `main` (`bf21388`, PR #36) was brought into the Task 9 branch and adapted to the curated-registration API and the current integration-branch backend. Preserve that UI as the baseline; do not reintroduce the old waitlist/fallback actions just because their components still exist pending Task 10.

- **Implemented:** profile completion/edit flow and `profile_incomplete` redirects; independent attendee and speaker application controls; public status/count masking; attendee application at target capacity; event registration-open/selection-criteria presentation; admin event form fields; manual attendee add with explicit over-limit confirmation; finalize preview/confirmation; admin participation-tracking route; removal of fallback activation on speaker rejection.
- **Verification (2026-11-22):** `npm run lint` passed; `npm run build` passed; full `npm test` passed (60 files, 307 tests passed, 2 legacy suites / 20 tests skipped). The 2 skipped suites are explicitly legacy waitlist/fallback behavior and must be deleted in Task 10. Targeted curated-control and attendee-flow tests also passed. `cargo fmt --all -- --check`, `cargo check --all-targets`, and `cargo clippy --workspace --all-targets -- -D warnings` passed after removing invisible soft-hyphen characters from two legacy error-message files. `cargo test --workspace --lib` passed (235 passed, 1 ignored; migration crate 1 passed).
- **Known follow-up:** old waitlist/fallback admin components and related frontend tests remain as disconnected legacy code until Task 10 removes their routes, modules and tests. The desktop and 375 px browser review is not recorded as complete.

### Task 10: Phase 2, delete the dead legacy code (~5 days)

**Status:** In progress on `feature/Nguyentp_curated-task10`. Removed the public admin route, event sub-navigation entry and waitlist admin page/components; deleted legacy waitlist/fallback frontend suites and the unmounted waitlist/extra-slot admin controller and view modules; removed the obsolete no-op `reconcile_waitlist` task and removed fallback/waitlist/two-ledger checks from `check_registration_counters` (keeping curated attendee and registered-counter invariants). The unreachable backend `services::waitlist` implementation and its test-only fixture helper are now deleted. Public event and attendee DTOs no longer include waitlist availability, positions, or counts; `RegistrationStatus` no longer accepts `waitlisted`; obsolete waitlist and extra-slot authorization policies have been removed. All four config files and backend callers now use `settings.participation` for the pending-review threshold and venue-capacity limit; waitlist promotion/extra-slot settings were removed, and the alert uses a fixed scan batch size. Also removed the obsolete fallback snapshot loader and account-deactivation fallback mutation. The admin health contract and page no longer query, serialize, or display waitlist/fallback invariant metrics. The curated capacity warnings, explicit over-limit retry, speaker/attendee independence, and English non-email messages remain in place. Backend legacy models/readers, manual-email and recheck branches, deploy SQL, and migration cleanup remain; the Phase 2 migration has not been added. Verification for the current continuation: `cargo fmt --all`, `cargo check --all-targets`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace --lib` (233 passed, 1 ignored; migration crate 1 passed), `npm run lint`, full Vitest (59 files, 302 passed), and `npm run build` passed.

**Continuation:** The active admin attendee queue no longer reads extra-slot allocations for ranking, filtering, or row hydration. Operational pending-age and duplicate-active queries now use curated submission time/statuses without the old promotion timestamp, waitlisted status, or extra-slot table. The remaining legacy queue response fields and models must still be removed before the Phase 2 migration. `cargo fmt --all` and `cargo check --all-targets` passed after both changes.

**Execution tracker (PR #38, draft until every local gate below passes):** Work through these gates in order. A green compile or unit suite is evidence for that gate only; it does not close Task 10. Record each completed gate, its commit, and its command result here before moving the PR to ready. Use Task 0 report section 3 as the file inventory; check *reachable callers* separately from historical migrations, retained audit action strings, search-folding tests, and `api_fallback_routes()` (the JSON 404 handler). The latter are not reasons to keep obsolete runtime behavior.

- [ ] **10.A — Active request and DTO cleanup.** Remove `QueueCategory`, capacity-source, waitlist/promotion, extra-slot, fallback-source, priority-override and two-ledger fields from the admin attendee queue/detail, event/admin event views, speaker views, and hand-written `frontend/src/types/api.ts`. Remove obsolete query filters and error codes; preserve curated `pending`, warnings, masking and independent speaker/attendee flows. Prove the retired API-65..69 and API-84..88 routes return 404 and that current public/admin payloads contain no retired keys. *Current state:* routes/pages and several public fields are gone; the admin registration DTO no longer exposes an extra-slot allocation or two-ledger event counts and derives remaining target seats from `registered_count`. Backend queue/detail and frontend type definitions still contain other legacy fields. Rust all-target check and frontend build passed after this DTO cut.
- [ ] **10.B — Email/outbox cleanup.** Remove live waitlist, fallback and extra-slot event/notification variants and templates from `src/models/{outbox_events,email_notifications}.rs`, `src/services/{outbox,admin_manual_emails,email_notifications/recheck}.rs`, `src/workers/outbox_dispatch.rs`, `src/mailers/event_notifications.rs`, and frontend manual-email catalog/formatters. Keep historical DB allowlist values only where migration compatibility requires them; never send those emails for new curated operations. Preserve Vietnamese text in recipient emails that remain supported. Verify current approval/rejection/finalize/admin-alert email and retry behavior.
- [ ] **10.C — Model and event-write cleanup.** Remove legacy methods and callers in `src/models/{attendee_applications,event_participations,events,speaker_submission_fallbacks,event_extra_slot_allocations,attendee_approval_priority_audits,event_capacity_audits}.rs` and `src/services/events/{lifecycle,queries,validation}.rs`. Event edit keeps `capacity` and required `venue_capacity_limit` as advisory targets without writing removed audit tables. Preserve registered-counter, ticket, tracking and lock-order invariants. Confirm no reachable Rust SQL references the tables/columns listed in 10.D before generating the drop migration.
- [ ] **10.D — Phase 2 migration and deployment SQL (one coherent schema cut).** Generate a new migration after the existing curated migrations; drop `speaker_submission_fallbacks`, `event_extra_slot_allocations`, `attendee_approval_priority_audits`, `event_capacity_audits`; remove old attendee application source/waitlist/promotion/priority columns, participation `capacity_source`, event `general_registered_count`, `extra_registered_count`, `allocated_extra_count`, `cancellation_deadline`, and obsolete checks/indexes; restate status CHECKs without `waitlisted` while preserving historical email/outbox allowlists. Update `App::truncate`, `deploy/postgres/harden.sql`, `deploy/restore.sh`, `deploy/monitoring/queries.sql`, and DB-role expectations in the same commit. Regenerate `_entities` from the migrated schema; do not hand-edit generated entity files or old applied migrations. Migration is forward-only, with backup/restore pairing documented.
- [ ] **10.E — Test and fixture contraction.** Delete or rewrite legacy unit/request/service/worker/migration/e2e cases and fixtures named in Task 0 section 3; retain meaningful historical migration coverage. Add/adjust Phase 2 assertions for dropped objects and current constraints, and verify the curated invariants on a fresh migrated database. Fix the Windows `tests/queue/db_roles.rs` CRLF-sensitive assertion while updating its dropped-table grants. No test may silently expect an obsolete waitlist/extra-slot email or response.
- [ ] **10.F — Verification and PR gate.** Run Rust format, all-target Clippy, workspace unit and request/service/migration/queue suites; frontend lint, full Vitest, TypeScript/build; `cargo loco routes` and scheduler inspection; schema and source searches for *reachable* legacy callers; and `git diff --check`. Run the relevant concurrency suites repeatedly as required by the global criteria. Respect the branch CI policy: E2E is reserved for the eventual PR into `main`; document any staging-only gate separately. Fix failures locally, push to PR #38, wait for all required CI checks to pass, then mark it ready and squash-merge into `feature/Nguyentp_curated-registration`. Do not merge Task 10 while 10.A–10.E remain open.

### Task 11: Rollout and documentation (~2 days)

**Status:** Documentation updates started on `feature/Nguyentp_curated-task10`: the six release/operations runbooks now describe the curated flow and its forward-only restore pairing; `business-notes.md` records the business behavior; the reusable speaker profile plan records the shared `users.linkedin_url` ownership. Staging migration rehearsal and production deployment are intentionally not recorded as complete: no staging database access has been verified, and production deployment requires the integration work to be merged through the user's release path.

- [ ] **11.A — Documentation reconciliation.** After 10.D, update the model/index/flow and API-213..219/removed-API sections of `docs/SYSTEM_DESIGN.md`; reconcile all six runbooks, `business-notes.md`, and the reusable speaker profile plan against the *final* schema. Remove stale claims that Task 10/12 or staging is complete until evidence exists.
- [ ] **11.B — Local release rehearsal.** Run the 10.F gates on the final tree, migrate a disposable database from the prior schema through Phase 1 and Phase 2, inspect dropped objects and curated invariants, and record exact commands/results in the release checklist. Include the forward-only backup/restore pairing.
- [ ] **11.C — Staging rehearsal.** Use a staging copy and the release runbook to run both migrations, exercise applicant masking/finalize mail, manual add, speaker role transfer and QR check-in, and run monitoring queries. Record environment, migration IDs, counts and results. If staging access is unavailable, leave this gate explicitly open; local success does not substitute for it.
- [ ] **11.D — Release handoff.** After Task 10/12 PRs are merged into the integration branch and staging gates pass, prepare the integration-to-`main` PR for the user-controlled production release. Stop conditions: counter mismatch, approved speaker with active attendee row, inadmissible ticket accepted, public counts/room limit leaked, early rejected status or `review_note` visible, deadlocks or lock timeouts. Use forward fixes and verified restore only; do not run production down-migrations or mark production deployed from this task branch.

### Task 12: English codebase copy (recipient emails remain Vietnamese)

**Status:** In progress. `AppError::description` now returns a stable English description instead of mojibake; auth registration/resend/reset and profile email-change acknowledgement strings are English. Non-email validation/errors were translated in event, participation, feedback, event-banner, admin-event, admin-notification, admin-registration, admin-check-in, audit-log, listing, JSON-extractor, avatar-image, submission-file, account, speaker-submission, manual-email operations, and ICS code. Event cloning now labels copies in English. Recipient email templates and the Vietnamese test-email safety banner remain Vietnamese and were not edited. Frontend FAQ now uses curated-registration policy. The source scan outside tests finds no Vietnamese prose in active frontend runtime files. The legacy `services/waitlist.rs` file has been deleted. The remaining known Unicode matches outside email content are Vietnamese search-folding implementation/tests and a user-profile fixture; repeat the final source scan after Task 10 cleanup. Frontend lint/build and all frontend tests pass (59 files, 302 tests); backend formatting and `cargo test --workspace --lib` pass (234 passed, 1 ignored); `cargo clippy --workspace --all-targets -- -D warnings` passes. Final locale verification follows the remaining Task 10 cleanup. Do not translate identifiers, API error codes, protocol values, database literals, proper nouns, or user-provided content. Keep the English UI and Vietnamese recipient email language explicit in tests. This task must not change email meaning or transactional behavior.

- [ ] **Step 1:** Inventory non-email Vietnamese text and encoding damage in `src`, `frontend/src`, `migration/src`, `tests`, `config` and scripts; classify every email template as intentionally Vietnamese.
- [ ] **Step 2:** Translate non-email text to English; preserve Vietnamese email templates and add/adjust locale assertions for representative user emails and English non-email surfaces.
- [ ] **Step 3:** Run frontend lint/tests/build, Rust fmt/clippy/unit/integration suites, and verify the source scan has no Vietnamese outside the explicitly allowlisted email templates and user-authored fixtures.

**Total estimate: about 42–48 working days** for one engineer (up from the first estimate because the source review added the constraint changes, the full masking surface, the legacy call-site cleanup, the settings/alert relocation and the test-helper rework). This is an estimate, not a measurement.

---

## 7. Completion criteria & items to confirm

Completion is defined by: Task 0 evidence recorded, every `INV-*` covered by an automated test, concurrency suites green when repeated, public payloads leaking nothing, no legacy code left after Phase 2, Task 11 runbooks/design reconciled, Task 12 locale policy met, and the verification commands in Global constraints passing.

Confirmed by the user (2026-11-20): `T-04` (wipe, procedure in 2.10), `T-13` (approval e-mail links to the ticket page), `T-07` (cancelling a masked rejection succeeds silently), `T-08` (finalize only while `published`; later behaviour ignored), `T-09` (cancellation/schedule e-mails also reach silently rejected applicants), `T-06` (admin revoke counts as normal; the speaker-approval cascade does not).

Also confirmed by the user (2026-11-20): profile links are required (company optional); cancelling is allowed until the event starts; finalize closes speaker intake if it is still open (speaker intake normally closes earlier by itself); a rejected applicant cannot apply again and the cap of 5 counts only withdrawn/cancelled attempts; admin revoke turns a `registered` attendee into `rejected` and sends its own dedicated e-mail; the profile is a single source of truth on `users`.

Also confirmed by the user (2026-11-20): **both phases ship in one release** (implemented in order, merged and deployed together).

No open questions remain in this plan; anything discovered in Task 0 that contradicts section 1.1 must be raised with the user before implementation.
