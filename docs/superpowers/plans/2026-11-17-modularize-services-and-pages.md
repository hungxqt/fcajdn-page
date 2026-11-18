# Modularize Large Service and Frontend Page Files Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.
>
> **Execution boundary:** This document is a plan only. Do not implement code, run migrations, install dependencies, commit, or deploy until the user reviews this plan and explicitly authorizes execution. Resolve available equivalents of the template's skill names when implementation is requested. Do not modify `docs/SYSTEM_DESIGN.md`, `install.ps1`, or `docs/superpowers/plans/2026-11-17-ticket-check-in.md` during planning.

**Goal:** Decompose the repository's 700–2,106 line backend service/settings modules and React page/editor files into focused, single-responsibility submodules and model methods aligned with Loco's "fat model, slim controller" doctrine—with 100% behavior preservation and zero API, schema, or DOM regressions.

**Architecture:**
1. **Model-Centric Domain Boundary ("Fat Model, Slim Controller"):** Move single-table finders, row creation helpers, tag/reason/note normalization tied to model constants, guarded single-table counter updates, and consuming `impl ActiveModel` state transitions onto `src/models/<table_name>.rs`. Keep multi-aggregate locking transactions (enforcing `docs/SYSTEM_DESIGN.md` §5.6 lock order), outside-transaction S3/OpenDAL object I/O, bounded CPU/semaphore image decoding, outbox/SMTP lease state machines, and post-commit worker enqueueing inside focused `src/services/<domain>/` directory modules.
2. **Zero-Churn Façade Re-Exports & Conflict-Minimizing Vertical Slices:** Replace monolithic `src/services/<domain>.rs` (and `src/settings.rs`) files one slice at a time with `src/services/<domain>/mod.rs` façades that `pub use` (and `pub(crate) use` / `#[doc(hidden)] pub use`) every existing public symbol so controllers, workers, tasks, and integration tests compile without churn. On the frontend, extract cohesive presentational and tab subcomponents under `frontend/src/components/{admin,events,participations,account}/` while preserving exact ARIA landmarks, focus restoration, request-sequence guards, and URL query synchronization.

**Tech Stack:** Existing Rust 1.95.0, Loco 1.3.1, Axum 0.8, SeaORM 2.0, PostgreSQL 17, `image` 0.25.10, `moxcms` 0.8.1, `opendal` 0.58.2 (S3/MinIO), React 19.3, TypeScript 5.9, Vite 8.3, Vitest 5.1, and Testing Library. Zero new Rust crates, zero new npm packages, zero database migrations, zero new API endpoints.

**Spec:** Finding 13 in `docs/superpowers/2026-11-17-feature-recommendations.md` and sections 1–6 below. Baseline references: `AGENTS.md`, `.claude/skills/loco/SKILL.md`, `.claude/skills/loco/doctrine.md`, `docs/SYSTEM_DESIGN.md` (§5.5 layered architecture, §5.6 global lock ordering), `src/services/*.rs`, `src/models/*.rs`, `src/settings.rs`, and `frontend/src/{pages,components}/**`. All structural changes in this document are **Proposed / Pending review**.

---

## Global constraints

- Follow `AGENTS.md`, `.claude/skills/loco/SKILL.md`, and `.claude/skills/loco/doctrine.md`.
- **100% behavior-preserving structural refactor (Assigned API IDs: None):**
  1. **Zero schema or role changes:** Do not create or edit any file in `migration/`, `deploy/postgres/harden.sql`, `deploy/postgres/roles.sql`, `src/models/_entities/`, or `App::truncate` in `src/app.rs`.
  2. **Zero wire-format or HTTP contract changes:** Request/response JSON shapes, query parameters, HTTP status codes, headers (`ETag`, `If-Match`, `Upload-Attempt-ID`, `Retry-After`, `Cache-Control`), error codes, Vietnamese validation messages, and structured `tracing` field names must remain byte-for-byte identical.
  3. **Zero generator calls needed:** No new routes, models, workers, tasks, or mailers are introduced; converting `src/services/<foo>.rs` → `src/services/<foo>/mod.rs` keeps `pub mod <foo>;` in `src/services/mod.rs` untouched.
- **“Use the batteries.”** Add zero crates to `Cargo.toml` and zero packages to `frontend/package.json`.
- **“Fat model, slim controller” (`.claude/skills/loco/doctrine.md` §§1–2 & P2/P3):**
  1. Single-table `Entity::find()` queries and single-row inserts belong on `impl Model` in `src/models/<name>.rs`.
  2. Row-level state transitions belong on `impl ActiveModel` in `src/models/<name>.rs`, consuming `self` and returning the persisted `Model` (`ModelResult<Model>` or `Result<Model, AppError>`).
  3. Multi-aggregate transactions (`events` → `event_participations` → child tables → `users` → `outbox_events`), outside-TX S3/OpenDAL calls, CPU semaphore image codecs, and worker queue dispatch stay in focused `src/services/<domain>/` submodules; controllers remain thin HTTP translators.
- **Global lock order (`docs/SYSTEM_DESIGN.md` §5.6) & outside-TX I/O hard invariants:**
  1. Never reorder row locks when extracting model helpers: `events` → `event_participations` (`id ASC`) → `speaker_submissions` / `speaker_submission_fallbacks` / `speaker_submission_files` / `attendee_applications` → `users` (`id ASC`) → `outbox_events` (leaf) — and `users FOR UPDATE` → `user_avatars` (`id ASC FOR UPDATE`) for avatar mutations.
  2. Storage I/O (`presign_put`, `presign_get`, `stat`, `read_magic_prefix`, `put_webp`, `get_bytes`, `delete_object`, `list_prefix`) and SMTP `deliver_now` must **never** move inside an open DB transaction.
- **Zero-churn façade & test-seam preservation:**
  1. Re-export every existing `pub`, `pub(crate)`, and `#[doc(hidden)] pub` item from `src/services/<domain>/mod.rs` (and `src/settings/mod.rs`), including `src/services/registrations.rs` (`pub use super::participation::*;`), `waitlist.rs` crate-internal imports from `participation`, `avatars.rs` imports from `submission_files`, and worker integration test seams (`fan_out_batch_in_tx`, `create_single_recipient_in_tx`).
  2. **Zero test deletions:** Every existing `#[cfg(test)] mod tests` test and every `tests/**/*.rs` / Vitest test must remain intact and green; move unit tests into the submodule that owns the tested symbol and add targeted unit tests for newly extracted `Model`/`ActiveModel` transitions and React subcomponents.
- **Frontend extraction & lint hygiene:**
  1. Preserve exact DOM hierarchy, text copy, `role`, `aria-*` attributes, keyboard focus traps (`Escape`, `Tab`, `Shift+Tab`), focus restoration (`verifyTriggerRef` / `headingRef`), request-cancellation/race guards (`AbortController`, `reqSeqRef`, `mutationSeqRef`, `regsReqIdRef`, `subsReqIdRef`, `loadReqIdRef`), and `URL.revokeObjectURL` cleanup. If any future follow-up alters HTML/CSS/DOM behavior rather than pure extraction, consult `.agents/skills/modern-web-guidance/SKILL.md` first.
  2. Move pure non-component helpers out of `.tsx` files into `.ts` modules so `eslint-plugin-react-refresh` (`react-refresh/only-export-components`) passes with zero new lint suppressions.
- **Concurrent workspace file note:** Re-read `src/services/participation.rs`, `src/services/speaker_submissions.rs`, `frontend/src/pages/me/MyParticipationsPage.tsx`, and `frontend/src/pages/admin/AdminEventDetailPage.tsx` immediately before editing so concurrent check-in (`API-70..72`, `event_tickets::Model::issue_in_tx`, `/admin/check-in`, `/me/participations/:id/ticket`) changes are preserved cleanly.
- **Build gotcha on this Windows host:** If `CC` points to MSYS2 `gcc.exe`, unset `CC` in the shell invocation before running `cargo` so `aws-lc-sys` links cleanly with MSVC.
- **Mandatory verification gates after EVERY single task (Tasks 1–6):**
  - `cargo fmt --all --check`
  - `cargo clippy --all-targets -- -D warnings`
  - `cargo test`
  - `npm.cmd --prefix frontend run lint`
  - `npm.cmd --prefix frontend test`
  - `npm.cmd --prefix frontend run build`

---

## 1. Verified baseline and scope

Inspected directly on 2026-11-17. Recheck line numbers immediately before executing each slice.

### 1.1. Backend baseline files

| Existing file | Lines | Current responsibilities & inline tests |
|---|---:|---|
| `src/services/submission_files.rs` | 2,106 | Filename/MIME/size/magic-byte validation (`112–249`), materials window check (`250–285`), OpenDAL/IO error classification & `SubmissionStorage` `RawS3`/`Loco` wrapper (`287–551`), upload init/complete/reject/delete (`553–1116`), author/admin presigned GET (`1118–1210`), S3 capability probe & cleanup (`1212–1369`), `#[cfg(test)] mod tests` (`1371–2106`, incl. `MockDriver` & `spawn_mock_s3_server`). |
| `src/services/participation.rs` | 1,991 | Reason/review-note normalizers & `bump_counter`/`drop_counter`/`guarded_transition_attendee` (`44–272`), conflict check & `apply`/`apply_in_tx_with_outbox` (`278–480`), review locking + `approve*` + `reject*` (`482–941`), `cancel*` (`943–1152`), `/me/registrations` & admin attendee/queue queries (`1158–1991`). Re-exported in full by `src/services/registrations.rs` (`1–3`) and partially `pub(crate)`-imported by `src/services/{waitlist,speaker_submissions}.rs`. |
| `src/services/avatars.rs` | 1,819 | `AvatarError`, `avatar_etag`, `If-Match` & `Upload-Attempt-ID` parsers (`50–208`), `AvatarStorage` `RawS3`/`Loco` (`210–313`), user/attempt locking, version bumping, retirement builder & `upload_avatar`/`finalize_avatar_tx`/`remove_avatar`/`fetch_avatar_bytes`/`abandon_upload`/`get_upload_status` (`315–1295`), 10-min cleanup & daily S3 inventory sweep (`1297–1698`), `#[cfg(test)] mod tests` (`1700–1819`). |
| `src/services/speaker_submissions.rs` | 1,701 | `sanitize_tags`, DTO inputs, fallback validation/patch/snapshot/resolution helpers, `bump_speaker_counter`/`drop_speaker_counter` (`54–358`), `submit_proposal`, `edit_pending_proposal`, `withdraw_proposal` (`360–829`), `admin_approve`, `admin_reject`, `activate_fallback` (`831–1303`), `get_mine`, `list_mine`, `admin_list`, `admin_get`, `load_active_file*` (`1305–1701`). |
| `src/settings.rs` | 1,505 | `AppSettings`, `MailSettings`, `AuthSettings`, `AuthEmailSettings`, `Secret`, `NotificationSettings` (`23–252`), `SubmissionFilesSettings` + origin/endpoint parsers (`254–430`), `RegistrationSettings` + `WaitlistSettings` (`432–533`), `AvatarsSettings` + `AccountVerificationSettings` (`535–686`), `production_findings` + `production_storage_findings` + `enforce_production` (`688–884`), `#[cfg(test)] mod tests` (`886–1505`). |
| `src/services/avatar_codec.rs` | 1,459 | `decode_semaphore` & types (`45–132`), streaming `read_single_avatar_part` (`134–211`), PNG/WebP/JPEG framing & animation rejection (`213–658`), pre-decode limits & EXIF orientation (`660–734`), `moxcms` 8-bit/16-bit ICC → sRGB (`736–951`), resize + lossless WebP + SHA-256 (`953–1079`), `#[cfg(test)] mod tests` (`1081–1459`). |
| `src/services/email_notifications.rs` | 1,110 | `write`/`write_with`, `mask_email`, `error_code`, `unique_key`, `defer`, `claim` (`50–209`), `recheck_and_render` + application/fallback recheck helpers (`215–651`), `revalidate`, `send`, `mark_sent`, `skip`, `fail_transient`, `fail_permanent` (`657–849`), `sweep`, `enqueue`, `sweep_and_enqueue`, `admin_retry` (`855–1005`), `#[cfg(test)] mod tests` (`1007–1110`). |
| `src/services/outbox.rs` | 1,036 | Types, `error_code`, `claim`, `renew_lease` (`44–188`), `fan_out_batch_in_tx`, `fan_out_batch`, `fan_out_event_published`, `classify_fan_out_error` (`194–404`), `complete`, `fail_transient`, `fail_permanent`, `sweep*`, `enqueue*` (`410–607`), 5 `insert_*` helpers (`609–768`), `create_single_recipient*`, `dispatch_attendee_application`, `is_known_event_type` (`774–1014`), `#[cfg(test)] mod tests` (`1016–1036`). |
| `src/services/events.rs` | 998 | `LocationInput`, `NewEvent`, `EventPatch`, `FieldErrors`, `check_times`, `check_location`, `lock_and_guard*` (`39–248`), `create`, `update`, `delete`, `publish*`, `cancel` (`254–653`), `list_public`, `list_admin*`, `get_for_viewer`, `public_program` (`659–998`). |
| `src/models/{speaker_submissions,outbox_events,attendee_applications,user_avatars,speaker_submission_fallbacks,email_notifications,speaker_submission_files,events,event_participations}.rs` | 77–649 | `speaker_submissions.rs` is only 77 lines (4 finders) while `services/speaker_submissions.rs` is 1,701 lines; multiple single-row inserts, counter updates, and `ActiveModel` transitions currently sit inline inside `src/services/*.rs`. |

### 1.2. Frontend baseline files

| Existing file | Lines | Current responsibilities & cross-file coupling |
|---|---:|---|
| `frontend/src/pages/admin/AdminUserDetailPage.tsx` | 1,002 | Exports 6 verification helper functions (`isAccountVerified`, `getVerificationTimestamp`, `getVerificationMethod`, `formatVerificationMethodLabel`, `formatAuditSourceLabel`, `validateVerifyReason`—each carrying `// eslint-disable-next-line react-refresh/only-export-components`), `VERIFY_REASON_MAX`, `VERIFY_ACCOUNT_NOTICE`, `VerifyAccountModal` (`105–247`, imported by `AdminUsersPage.tsx:31–38`), private `AuditDetails` (`249–303`), and `AdminUserDetailPage` (`305–1002`). |
| `frontend/src/components/account/AvatarEditor.tsx` | 817 | Client file validation + blob preview helpers (`25–80`), 2-loop `reconcileAttempt` state machine + `executeUploadAttempt` + abandon/remove handlers (`82–621`), status/alert/progress/form JSX (`623–817`). Imported by `AccountPage.tsx:3`. |
| `frontend/src/pages/me/MyParticipationsPage.tsx` | 792 | Manages dual-tab state (`?tab=registrations\|submissions`, `?event_id=`), attendee registration filters/cards/cancel modal (`230–532`, `748–789`), and speaker submission filters/cards (`534–746`). Preserves `/me/participations/:id/ticket` links. |
| `frontend/src/pages/public/EventDetailPage.tsx` | 773 | Loads event + closed registration + program (`65–148`), attendee apply/waitlist/cancel handlers (`149–268`), hero card + overview/program tabs (`368–448`), 245-line viewer participation sidebar (`450–695`), and 3 modals (`697–771`). |
| `frontend/src/pages/admin/AdminEventDetailPage.tsx` | 704 | Loads event + notification summary + attendees + submissions (`72–171`), publish/cancel/delete handlers (`172–235`), header + 5 stat cards + `/admin/check-in` action (`259–367`), 3 inline tab panels (`399–636`), and 3 lifecycle modals (`638–702`). |

### 1.3. Strategic task ordering relative to Wave 1 & Wave 2 plans

| Task | Refactored target | Unlocks cleanly with minimal merge conflicts |
|---|---|---|
| **Task 1** | `services/outbox/` + `services/email_notifications/` + `models::{outbox_events,email_notifications}` | **Wave 1 Plan 1** (speaker & event lifecycle emails) and **Wave 1 Plan 3** (`enqueue_event_reminders` 24h fan-out) |
| **Task 2** | `services/submission_files/` + `models::speaker_submission_files` | **Wave 1 Plan 2** (`API-75` attendee slide download & `ADR-022` approval reset) and **Wave 2 Plan 12** (`V26` `etag` pinning) |
| **Task 3** | `services/speaker_submissions/` + `models::{speaker_submissions,speaker_submission_fallbacks}` | **Wave 1 Plan 2** (`API-73..74` session schedule & slide opt-in) and **Wave 2 Plan 10** (`API-93..95` speaker revoke/request-changes/resubmit) |
| **Task 4** | `services/participation/` + `services/events/` + `models::{event_participations,attendee_applications,events}` | **Wave 1 Plan 4** (`API-77` attendance insights), **Wave 2 Plan 8** (deactivation participation cleanup), **Plan 9** (`API-91` event clone), **Plan 10** (`API-92` CSV roster), **Plan 11** (`V53` audit hooks) |
| **Task 5** | `services/avatars/` + `services/avatar_codec/` + `src/settings/` + `models::user_avatars` | **Wave 2 Plan 7** (`API-84..86` `event_banners` rectangular codec & `EventBannersSettings`) |
| **Task 6** | Frontend pages (`AdminUserDetailPage`, `EventDetailPage`, `MyParticipationsPage`, `AdminEventDetailPage`) + `AvatarEditor` | UI slots for **Wave 1 Plans 2–5** and **Wave 2 Plans 7, 9, 10, 11** |

---

## 2. Fat-model vs. service boundary contracts

Per `.claude/skills/loco/doctrine.md` (§§1–2, P2, P3), pure entity queries, single-row creations, model-constant field normalizers, single-table atomic counter expressions, and consuming `impl ActiveModel` transitions move onto `src/models/<table_name>.rs`, while multi-table locking workflows and external I/O remain in `src/services/<domain>/`.

### 2.1. Domain methods moving onto `src/models/`

| Model file | New `Model` / `ActiveModel` / module items (extracted from `src/services/`) | Current source lines |
|---|---|---|
| `src/models/outbox_events.rs` | `Model::insert_event_published(db, event_id, event_pid)` (from `services/events.rs:602–616`), `Model::insert_attendee_application_received(db, application_id)`, `Model::insert_attendee_application_reviewed(db, application_id, decision)`, `Model::insert_waitlist_joined(db, application_id, source_type)`, `Model::insert_waitlist_promoted(db, application_id, promoted_mode)`, `Model::insert_speaker_fallback_unavailable(db, fallback_id, outcome_reason)` | `services/outbox.rs:609–768`, `services/events.rs:602–616` |
| `src/models/email_notifications.rs` | `Model::reset_failed_for_admin_retry(db, pid) -> Result<Self, AppError>` (`UPDATE ... WHERE pid = $1 AND status = 'failed' RETURNING *` + `find_by_pid` `NotFound` vs `InvalidStateTransition` distinction; worker `enqueue` stays in `services/email_notifications`) | `services/email_notifications.rs:974–995` |
| `src/models/speaker_submission_files.rs` | `NewPendingFileParams` + `Model::insert_pending(tx, params)`, `ActiveModel::mark_rejected(self, tx, reason, actual_size, now)`, `ActiveModel::mark_superseded(self, tx, now)`, `ActiveModel::mark_active(self, tx, size_bytes, now)`, `ActiveModel::mark_deleted(self, tx, now)` | `services/submission_files.rs:597–607`, `725–743`, `988–1003`, `1095–1100` |
| `src/models/speaker_submissions.rs` | `sanitize_tags(input: Vec<String>) -> Result<Vec<String>, AppError>`, `NewSubmissionRow` + `Model::insert_proposal(tx, params)`, `ProposalContentPatch` + `ActiveModel::apply_content_patch(self, tx, patch, now)`, `ActiveModel::record_review(self, tx, reviewer_id, review_note, now)`, `ActiveModel::touch_updated_at(self, tx, now)` | `services/speaker_submissions.rs:60–88`, `468–484`, `595–616`, `975–982`, `1147–1152`; `services/submission_files.rs:1005–1007`, `1102–1104` |
| `src/models/speaker_submission_fallbacks.rs` | `Model::insert_requested(tx, submission_id, reason)`, `ActiveModel::resolve_with_outcome(self, tx, outcome, activated_participation_id)`, `Model::resolve_if_requested(tx, fallback, outcome)`, `ActiveModel::update_reason(self, tx, reason)`, `ActiveModel::reactivate_cancelled(self, tx, reason)` | `services/speaker_submissions.rs:274–324`, `680–704` |
| `src/models/event_participations.rs` | `Model::find_by_id<C>(db, id)`, `Model::find_by_id_for_share(tx, id)`, `Model::find_by_id_for_update(tx, id)`, `Model::insert_pending_speaker(tx, event_id, user_id, now)`, `Model::insert_attendee(tx, event_id, user_id, status, now)`, `Model::guarded_transition_attendee(tx, id, from, to, cancelled_at, now)`, `Model::attendee_status_counts_for_event(db, event_id)`, `ActiveModel::mark_speaker_approved(self, tx, now)`, `ActiveModel::mark_speaker_rejected(self, tx, now)`, `ActiveModel::mark_speaker_withdrawn(self, tx, now)` | `services/participation.rs:235–272`, `412–422`, `1621–1647`; `services/speaker_submissions.rs:456–466`, `807–811`, `970–973`, `1142–1145`, `1260–1271` |
| `src/models/attendee_applications.rs` | `NewAttendeeApplicationRow` + `Model::insert_application(tx, params)`, `ActiveModel::record_review(self, tx, reviewer_id, review_note, now)` | `services/participation.rs:424–435`, `692–697`, `869–874`; `services/speaker_submissions.rs:1272–1287` |
| `src/models/events.rs` | `Model::find_by_pid<C>(db, pid)`, `Model::bump_registered_count(tx, event_id)`, `Model::drop_registered_count(tx, event_id)` (guarded `> 0`), `Model::bump_approved_speaker_count(tx, event_id)`, `Model::drop_approved_speaker_count(tx, event_id)` (guarded `> 0`), `ActiveModel::mark_published(self, tx, now)`, `ActiveModel::mark_cancelled(self, tx, reason, now)` | `services/participation.rs:202–233`; `services/speaker_submissions.rs:327–358`; `services/events.rs:597–600`, `645–649` |
| `src/models/user_avatars.rs` | `Model::lock_non_retired_and_attempt_ordered(tx, user_id, attempt_id)`, `Model::insert_pending_attempt(tx, ...)`, `Model::insert_abandoned_tombstone(tx, user_id, attempt_id, base_version, now, purge_after)`, `Model::find_purge_candidates(db, limit, now)`, `Model::cleanup_metrics(db, now)`, `ActiveModel::mark_retired(self, tx, reason, now, purge_after)`, `ActiveModel::mark_active(self, tx, now)`, `ActiveModel::mark_object_deleted(self, tx, deleted_ts)`, `ActiveModel::record_cleanup_failure(self, tx, new_attempts, next_at)` | `services/avatars.rs:357–373`, `439–451`, `628–650`, `959–963`, `1234–1257`, `1395–1404`, `1441–1445`, `1474–1488`, `1564–1582` |

### 2.2. Orchestration that stays in `src/services/`

- Multi-row locking sequences (`begin_locking_tx`, `begin_locking_tx_bounded`, `lock_application_for_review`, `lock_and_guard_with_speaker`, `lock_actor_verified_user`) and cross-aggregate invariants (`check_attendee_conflicts`, `activate_fallback`, `waitlist::promote_eligible_in_tx`, `event_tickets::Model::issue_in_tx`).
- External storage mediation (`SubmissionStorage` / `AvatarStorage` `RawS3` OpenDAL operators bypassing `RetryLayer`, presigned PUT/GET URL generation, `probe_storage`, `run_cleanup`, `run_inventory_sweep`).
- Bounded CPU/memory image validation & normalization (`avatar_codec` `decode_semaphore` + `spawn_blocking`).
- Outbox/email lease state machines (`claim`, `renew_lease`, `fan_out_batch*`, `create_single_recipient*`, `recheck_and_render`, `revalidate`, `send`, `sweep_and_enqueue`) and post-commit `BackgroundWorker` enqueue calls.

---

## 3. Backend service & settings submodule contracts

Every `mod.rs` below re-exports 100% of the existing module's public and `pub(crate)` / `#[doc(hidden)]` API so callers in `src/controllers/`, `src/workers/`, `src/tasks/`, `src/services/`, and `tests/` compile unchanged.

### 3.1. Task 1 modules: `src/services/outbox/` & `src/services/email_notifications/`

1. **`src/services/outbox/`** (replaces `src/services/outbox.rs`, 1,036 lines):
   - `mod.rs`: `Claimed`, `Renewed`, `BatchStep`, `Progress`, `FanOutResult`, `SingleRecipientStep`, `SweepReport`, `error_code`, `classify_fan_out_error`, `is_known_event_type`, `enqueue_emails` (shared `pub(super)` helper), plus `pub use` of all submodules and backward-compatible `insert_*` wrappers delegating to `models::outbox_events::Model::insert_*` (including unit test `a_missing_bound_or_cursor_is_permanent_and_a_database_error_is_transient`).
   - `claim_lease.rs`: `claim`, `renew_lease`, `complete`, `fail_transient`, `fail_permanent` (`lines 111–188`, `410–483`).
   - `published_fanout.rs`: `#[doc(hidden)] pub async fn fan_out_batch_in_tx`, `fan_out_batch`, `fan_out_event_published` (`lines 194–368`) — clean extension seam for Wave 1 Plans 1 & 3 participant/reminder fan-out!
   - `single_recipient.rs`: `SingleRecipientRenewed`, `renew_single_recipient_lease`, `single_recipient_spec`, `TARGET_FROM_APPLICATION`, `TARGET_FROM_FALLBACK`, `#[doc(hidden)] pub async fn create_single_recipient_in_tx`, `create_single_recipient`, `dispatch_attendee_application` (`lines 774–1000`) — clean extension seam for Wave 1 Plan 1 `speaker_submission.*`!
   - `sweep.rs`: `sweep`, `unique_key`, `enqueue`, `sweep_and_enqueue`, `enqueue_after_commit` (`lines 489–607`).
2. **`src/services/email_notifications/`** (replaces `src/services/email_notifications.rs`, 1,110 lines):
   - `mod.rs`: `WRITE_PAUSES`, `write`, `write_with`, `mask_email`, `error_code`, `unique_key`, `Claimed`, `Prepared`, `SendResult`, `SweepReport`, `SKIP_*` constants, `admin_retry` (calling `models::email_notifications::Model::reset_failed_for_admin_retry` + `enqueue`), and `pub use` of all submodules.
   - `claim_lease.rs`: `defer`, `claim`, `revalidate`, `mark_sent`, `skip`, `fail_transient`, `fail_permanent` (`lines 127–209`, `657–682`, `745–849`) + `write`/`write_with` unit tests.
   - `recheck.rs`: `resolve_application_target`, `check_application_status`, `FallbackTarget`, `check_fallback_status`, `recheck_and_render` (`lines 235–651`) — isolated seam for Wave 1 Plans 1 & 3 recheck rules!
   - `delivery.rs`: `send`, `to_send_result`, `notification_error_code` (`lines 684–743`) + `send_outcomes_use_the_design_vocabulary` unit test.
   - `sweep.rs`: `sweep`, `enqueue`, `sweep_and_enqueue` (`lines 855–959`).

### 3.2. Task 2 module: `src/services/submission_files/`

Replaces `src/services/submission_files.rs` (2,106 lines):
- `mod.rs`: Public structs/enums (`InitUploadInput`, `ValidatedUploadMetadata`, `InitUploadResult`, `DownloadUrlResult`, `StorageFailureKind`, `ProbeOutcome`, `CleanupSummary`), shared `parse_pid` / `materials_deadline` / `ensure_materials_editable` (`pub(super)`), and full `pub use` re-exports.
- `validation.rs`: `clean_filename_segment`, `truncate_filename_preserving_ext`, `validate_and_sanitize_metadata`, `has_valid_magic_bytes`, `rejection_validation_error` (`lines 116–249`, `553–570`) + filename/metadata/magic unit tests (`lines 1383–1501`).
- `storage_driver.rs`: `classify_storage_error` (re-exported publicly for `services::avatars`), `classify_io_kind`, `classify_opendal_error`, `classify_error_chain`, `log_permission_denied`, `map_storage_verify_error`, `read_magic_prefix`, `SubmissionStorage`, `build_raw_s3_operator` (`pub(crate)` so `services::avatars` can share the exact S3 operator builder instead of duplicating it!), `resolve_submission_storage` (`lines 287–551`) + `MockDriver`, `spawn_mock_s3_server`, and retry-layer classification tests (`lines 1503–1636`, `1667–2105`).
- `upload.rs`: `compute_remaining_upload_presign_ttl`, `reject_and_fail`, `init_upload` (`API-26`), `complete_upload` (`API-27`), `delete_file` (`API-28`) (`lines 572–1116`) delegating row mutations to `models::speaker_submission_files` + TTL unit test (`lines 1638–1665`). Cleanly isolates `complete_upload` for Wave 1 Plan 2 (`admin_share_slides_approved` reset) and Wave 2 Plan 12 (`V26` `etag` capture)!
- `download.rs`: `presign_download_inner`, `presign_download_for_author` (`API-29`), `presign_download_for_admin` (`API-42`) (`lines 1118–1210`) — cleanly isolates download presigning for Wave 1 Plan 2 (`API-75`) and Wave 2 Plan 12 (`V26` `etag` check)!
- `cleanup.rs`: `probe_storage`, `probe_storage_with`, `run_cleanup` (`lines 1212–1369`).

### 3.3. Task 3 module: `src/services/speaker_submissions/`

Replaces `src/services/speaker_submissions.rs` (1,701 lines):
- `mod.rs`: `NewProposalInput`, `UpdateProposalInput`, `FallbackSnapshot`, `MySubmissionsSort`, `MySubmissionsFilter`, `AdminSubmissionsFilter`, `parse_pid` (`pub(super)`), and full `pub use` re-exports (including `sanitize_tags` via `models::speaker_submissions` if needed internally).
- `fallback.rs`: `FALLBACK_REASON_FIELD`, `load_fallback_view_data`, `snapshot_of`, `validate_submit_fallback`, `FallbackPatch`, `parse_edit_fallback`, `ensure_fallback_window_open`, `ensure_fallback_quota`, `apply_fallback_patch`, `activate_fallback` (`lines 128–272`, `645–714`, `1201–1303`), delegating row writes to `models::speaker_submission_fallbacks`.
- `proposals.rs`: `submit_proposal` (`API-21`), `edit_pending_proposal` (`API-24`), `withdraw_proposal` (`API-25`) (`lines 360–643`, `716–829`).
- `admin_review.rs`: `admin_approve` (`API-40`, preserving `event_tickets::Model::issue_in_tx`), `admin_reject` (`API-41`) (`lines 831–1199`) — ready for Wave 1 Plan 1 emails, Wave 1 Plan 2 `API-73` scheduling, and Wave 2 Plan 10 `revoke` / `request-changes`!
- `queries.rs`: `get_mine` (`API-23`), `list_mine` (`API-22`), `admin_list` (`API-38`), `admin_get` (`API-39`), `load_active_file`, `load_active_files_map` (`lines 1305–1701`).

### 3.4. Task 4 modules: `src/services/participation/` & `src/services/events/`

1. **`src/services/participation/`** (replaces `src/services/participation.rs`, 1,991 lines; `src/services/registrations.rs` continues to `pub use super::participation::*;`):
   - `mod.rs`: Re-exports all public types & functions (`AttendeeReviewOutcome`, `TimeFilter`, `MySort`, `MyRegistrationFilter`, `MyApplicationRow`, `AttendeeFilter`, `AttendeeSummary`, `AttendeeApplicationRow`, `AttendeeRow`, `AdminQueueFilter`, `ApproveBlockReason`, `AdminApplicationRow`, `apply*`, `approve*`, `reject*`, `cancel*`, `parse_time_filter`, `list_mine*`, `get_mine*`, `list_attendees*`, `compute_approve_block_reason`, `can_reject_application`, `admin_list_applications`, `audit_extras`, `admin_get_application`) **plus** all `pub(crate)` helpers relied upon by `services::waitlist` and `services::speaker_submissions` (`parse_optional_event_id`, `not_open_reason`, `sorted_unique_pair`, `normalize_reason`, `normalize_reason_for_field`, `normalize_required_review_note`, `guarded_transition_attendee`, `check_attendee_conflicts`, `LockedReviewContext`, `load_reviewer_opt`, `lock_application_for_review`, `apply_event_time_filter`, `source_submission_pids`).
   - `validation.rs`: `parse_pid`, `parse_optional_event_id`, `not_open_reason`, `sorted_unique_pair`, `normalize_reason`, `normalize_reason_for_field`, `normalize_optional_review_note`, `normalize_required_review_note`, `ensure_active_review_admin` (`lines 44–200`, `1807–1814`).
   - `apply.rs`: `check_attendee_conflicts`, `apply_in_tx`, `apply_in_tx_with_outbox`, `apply` (`API-17`) (`lines 278–480`).
   - `review.rs`: `AttendeeReviewOutcome`, `LockedReviewContext`, `load_reviewer_opt`, `lock_application_for_review`, `approve_in_tx`, `approve_in_tx_with_outbox`, `approve` (`API-50`, preserving `event_tickets::Model::issue_in_tx`), `reject_in_tx`, `reject_in_tx_with_outbox`, `reject_in_tx_full`, `reject` (`API-51`) (`lines 482–941`).
   - `cancel.rs`: `cancel_in_tx`, `cancel_in_tx_full`, `cancel_with_application`, `cancel` (`API-20`) (`lines 943–1152`) — ready for Wave 2 Plan 8 account deactivation reuse!
   - `queries.rs`: `TimeFilter`, `MySort`, `MyRegistrationFilter`, `parse_time_filter`, `apply_event_time_filter`, `MyApplicationRow`, `source_submission_pids`, `list_mine_with_applications`, `get_mine_with_application`, `list_mine`, `get_mine`, `AttendeeFilter`, `AttendeeSummary`, `AttendeeApplicationRow`, `AttendeeRow`, `batch_load_users_and_apps`, `list_attendees_v14`, `list_attendees`, `AdminQueueFilter`, `ApproveBlockReason`, `compute_approve_block_reason`, `can_reject_application`, `AdminApplicationRow`, `admin_list_applications`, `audit_extras`, `admin_get_application` (`lines 1158–1991`).
2. **`src/services/events/`** (replaces `src/services/events.rs`, 998 lines):
   - `mod.rs`: Re-exports `EventDateMode`, `EventFilter`, `EventSort`, `EventStatusSelection`, `ListScope`, `RawEventFilter` (from `models::events`), `LocationInput`, `NewEvent`, `EventPatch`, `Guarded`, `EventWithContext`, `AdminEventRow`, `PublicProgramRow`, and all functions from `validation`, `lifecycle`, and `queries`.
   - `validation.rs`: `LocationInput`, `NewEvent`, `EventPatch`, `FieldErrors`, `check_times`, `check_location`, `parse_pid` (`lines 39–177`).
   - `lifecycle.rs`: `Guarded`, `lock_actor_and_optional_speaker_for_share`, `lock_and_guard_with_speaker`, `lock_and_guard`, `transition`, `create` (`API-31`), `update` (`API-32`), `delete` (`API-33`), `publish` / `publish_in_tx` / `publish_tx` (`API-35`), `cancel` (`API-34`) (`lines 179–653`) — ready for Wave 1 Plan 1, Wave 2 Plan 7 (`delete` banner retirement), Plan 9 (`clone`), and Plan 11 (`V53` audit log)!
   - `queries.rs`: `EventWithContext`, `AdminEventRow`, `list_public` (`API-14`), `list_admin` / `list_admin_with_pending_counts` (`API-30`), `pending_application_count_for_admin`, `waitlist_figures_for_admin`, `get_for_viewer` (`API-15`), `PublicProgramRow`, `public_program` (`API-16`) (`lines 659–998`).

### 3.5. Task 5 modules: `src/services/avatars/`, `src/services/avatar_codec/`, & `src/settings/`

1. **`src/services/avatar_codec/`** (replaces `src/services/avatar_codec.rs`, 1,459 lines):
   - `mod.rs`: `DECODE_SEMAPHORE_STATE`, `decode_semaphore`, `DeclaredImageMime`, `MultipartAvatarPayload`, `NormalizedAvatar`, `normalize_avatar_blocking`, `normalize_avatar`, `pub use` of all public entrypoints (`parse_declared_mime`, `read_single_avatar_part`, `validate_declared_container`), and codec integration unit tests (`lines 1081–1459`). Ready for Wave 2 Plan 7's `ImageDecodeSpec` / `normalize_banner_blocking`!
   - `multipart.rs`: `parse_declared_mime`, `is_length_limit_in_chain`, `map_multipart_rejection`, `map_multipart_err`, `read_single_avatar_part` (`lines 116–211`).
   - `containers.rs`: `PNG_MAGIC`, `PNG_IEND_CRC`, `JPEG_MAGIC`, `is_truncated_magic_prefix`, `sniff_magic_mime`, `validate_declared_container`, `validate_png_container`, `validate_webp_container`, `is_jpeg_sof_marker`, `validate_jpeg_container` (`lines 41–43`, `213–658`).
   - `decode.rs`: `dimensions_error`, `read_orientation`, `check_predecode_limits`, `map_image_decode_err`, `decode_with_limits` (`lines 103–114`, `660–734`).
   - `color.rs`: `convert_to_srgb_8bit` (`moxcms` 8-bit & 16-bit RGB/RGBA/Gray/GrayAlpha → sRGB 8-bit, `lines 736–951`).
   - `webp.rs`: Bounded resize, lossless `WebPEncoder::new_lossless` write, output byte-cap check, and SHA-256 hex digest helper (`lines 994–1050`).
2. **`src/services/avatars/`** (replaces `src/services/avatars.rs`, 1,819 lines):
   - `mod.rs`: Result/summary types (`AvatarError`, `UploadedAvatarResult`, `RemovedAvatarResult`, `AvatarDownload`, `AvatarUploadSnapshot`, `AvatarCleanupSummary`, `AvatarInventorySummary`) and full `pub use` re-exports.
   - `headers.rs`: `avatar_etag`, `parse_if_match_header`, `parse_upload_attempt_id_header`, `parse_canonical_uuid_v4`, `ensure_avatars_enabled` (`lines 127–208`) + header unit tests (`lines 1705–1806`).
   - `storage.rs`: `AvatarStorage` (`put_webp`, `get_bytes`, `delete_object`, `list_prefix`) reusing `services::submission_files::build_raw_s3_operator` (`lines 210–313`).
   - `upload.rs`: `begin_locking_tx_bounded`, `lock_actor_verified_user`, `check_upload_preconditions_in_tx`, `bump_user_avatar_version`, `retire_own_pending_as_failed`, `retire_and_return_503`, `upload_avatar` (`API-54`), `finalize_avatar_tx`, `remove_avatar` (`API-55`), `fetch_avatar_bytes` (`API-56`), `abandon_upload` (`API-60`), `get_upload_status` (`API-61`) (`lines 315–1295`).
   - `cleanup.rs`: `retire_expired_pending_batch`, `backoff_minutes_for_attempt`, `mark_object_deleted`, `record_cleanup_delete_failure`, `run_cleanup`, `run_inventory_sweep` (`lines 1297–1698`) + backoff unit test (`lines 1808–1818`).
3. **`src/settings/`** (replaces `src/settings.rs`, 1,505 lines):
   - `mod.rs`: `AppSettings` (`from_config`, `get`), `MailSettings`, `AuthSettings`, `AuthEmailSettings`, `AccountVerificationSettings`, `Secret`, and `pub use` of all constants/types/functions so `crate::settings::*` is 100% unchanged.
   - `notifications.rs`: `MIN_UNSUBSCRIBE_SECRET_LEN`, `MIN_PRODUCTION_UNSUBSCRIBE_SECRET_LEN`, `NotificationSettings` + `validate` + notification settings unit tests.
   - `storage_assets.rs`: `SubmissionFilesSettings`, `AvatarsSettings`, `AVATAR_*` constants, `parse_origin`, `parse_endpoint_host_port`, `parse_authority` + `submission_files` & `avatars` validation unit tests (natural home for Wave 2 Plan 7's `EventBannersSettings`).
   - `participation.rs`: `MAX_APPLICATIONS_PER_EVENT_LIMIT`, `WAITLIST_MAX_BATCH_PROMOTE_LIMIT`, `RegistrationSettings`, `WaitlistSettings` + validation unit tests.
   - `production_guard.rs`: `MIN_PRODUCTION_JWT_SECRET_BYTES`, `production_findings`, `production_storage_findings`, `enforce_production` + `#[serial_test::serial]` production findings unit tests.

---

## 4. Frontend page & component decomposition contracts

All extracted components preserve identical CSS classes (`card`, `grid-2`, `grid-3`, `grid-4`, `stat-card`, `tabs`, `tab-btn`, `table-wrap`, `modal-backdrop`, `modal-panel`), Vietnamese copy, `aria-*` attributes, and keyboard/focus behavior.

### 4.1. `AdminUserDetailPage.tsx` (1,002 lines → ~250 lines)

1. **`frontend/src/lib/accountVerification.ts`:**
   - Extract `VERIFY_REASON_MAX`, `VERIFY_ACCOUNT_NOTICE`, `isAccountVerified`, `getVerificationTimestamp`, `getVerificationMethod`, `formatVerificationMethodLabel`, `formatAuditSourceLabel`, and `validateVerifyReason` (`lines 34–95`). Moving these pure helpers out of `.tsx` into `.ts` removes all 6 `// eslint-disable-next-line react-refresh/only-export-components` pragmas!
2. **`frontend/src/components/admin/VerifyAccountModal.tsx`:**
   - Extract `getFocusableElements` and `VerifyAccountModal` (`lines 97–247`), preserving `role="dialog"`, `aria-modal="true"`, `aria-labelledby="verify-account-modal-title"`, `aria-describedby="verify-account-modal-desc"`, `#verify-account-reason` initial focus, `Tab`/`Shift+Tab` focus trap, and `Escape`/backdrop close guard while `!submitting`.
   - Update `frontend/src/pages/admin/AdminUsersPage.tsx` (`lines 31–38`) to import `VerifyAccountModal` from `../../components/admin/VerifyAccountModal` and the 5 helper functions from `../../lib/accountVerification`.
3. **`frontend/src/components/admin/UserVerificationSection.tsx`:**
   - Extract `AuditDetails` (`lines 249–303`) + the two side-by-side verification & email-ownership cards (`lines 723–863`).
4. **`frontend/src/components/admin/UserRoleStatusCard.tsx` & `UserParticipationSummary.tsx`:**
   - Extract the role/suspend/reactivate card + suspend `Modal` (`lines 866–927`, `963–999`) and the 3-stat participation summary card (`lines 929–945` — clean slot for Wave 1 Plan 4 `API-77` attendance/no-show insights!).
   - `AdminUserDetailPage.tsx` retains `loadDetail` (`reqSeqRef` / `mutationSeqRef` / `AbortController`), `policySettings` fetch, `headingRef` / `verifyTriggerRef` focus restoration, and the profile header card.

### 4.2. `EventDetailPage.tsx` (773 lines → ~240 lines)

1. **`frontend/src/components/events/EventHeroCard.tsx`:**
   - Extract the event status badges, `<h1>`, date range, venue/location label, and authorized `online_url` link (`lines 370–410` — clean slot for Wave 2 Plan 7 hero `EventBannerImage` and Wave 1 Plan 3 `.ics` export button!).
2. **`frontend/src/components/events/EventParticipationSidebar.tsx`:**
   - Extract the `<aside>` capacity/deadline summary + guest / confirmed-attendee / waitlisted (`role="status" aria-live="polite"`) / pending-attendee / active-speaker / open-apply-or-waitlist CTA branches (`lines 450–695`).
3. **`frontend/src/components/events/CancelParticipationModal.tsx`:**
   - Extract the 3-mode confirmation `Modal` (`waitlisted` vs `pending` vs `registered`, `lines 726–770`).
   - `EventDetailPage.tsx` retains `loadEvent`, `loadProgram`, `handleApplyAttendee` (with `event_full` ↔ `event_not_full` modal mode switching), `handleCancelRegistration`, tab bar, `ProgramTab`, `ParticipationModal`, and `RegistrationApplicationModal`.

### 4.3. `MyParticipationsPage.tsx` (792 lines → ~180 lines)

1. **`frontend/src/components/participations/RegistrationsTab.tsx`:**
   - Extract the registration status/time/sort filter bar, empty states, registration cards (preserving `WAITLIST_NOTICE`, `PROMOTION_NOTICE`, fallback badge, reason/review-note boxes, and `/me/participations/${encodeURIComponent(reg.id)}/ticket` link), and `Pagination` (`lines 231–532`).
2. **`frontend/src/components/participations/SubmissionsTab.tsx`:**
   - Extract the speaker submission status/time/sort filter bar, empty states (including `event_id` query param clear), submission cards (preserving fallback & file badges and speaker `/me/participations/${encodeURIComponent(sub.participation_id)}/ticket` link), and `Pagination` (`lines 534–746`).
3. **`frontend/src/components/participations/CancelRegistrationModal.tsx`:**
   - Extract the leave-waitlist / withdraw-application / cancel-registration `Modal` (`lines 748–789`).
   - `MyParticipationsPage.tsx` retains `?tab=` URL search param state, `loadRegistrations` (`regsReqIdRef`), `loadSubmissions` (`subsReqIdRef`), and the header + `role="tablist"` switcher.

### 4.4. `AdminEventDetailPage.tsx` (704 lines → ~210 lines)

1. **`frontend/src/components/admin/AdminEventHeaderStats.tsx`:**
   - Extract the event header card, action buttons (preserving `<Link to={\`/admin/check-in?event_id=\${encodeURIComponent(event.id)}\`}>Check-in</Link>`, edit, publish, delete draft, cancel event), and the 5-card responsive stats grid (`lines 259–367` — clean slot for Wave 2 Plan 9 Clone button & Plan 10 CSV Roster export!).
2. **`frontend/src/components/admin/AdminEventAttendeesTab.tsx`:**
   - Extract attendee status/sort filter card, queue link, table, and `Pagination` (`lines 399–530`).
3. **`frontend/src/components/admin/AdminEventSubmissionsTab.tsx`:**
   - Extract event speaker submissions table and `Pagination` (`lines 532–597`).
4. **`frontend/src/components/admin/AdminEventNotificationsTab.tsx`:**
   - Extract notification outbox summary grid and `/admin/notifications?event_id=...` link (`lines 599–636`).
5. **`frontend/src/components/admin/AdminEventLifecycleModals.tsx`:**
   - Extract publish, cancel-with-reason, and delete-draft `Modal`s (`lines 638–702`).

### 4.5. `AvatarEditor.tsx` (817 lines → ~260 lines)

1. **`frontend/src/components/account/avatarFileValidation.ts`:**
   - Extract `MAX_AVATAR_SIZE_BYTES`, `ALLOWED_AVATAR_MIME_TYPES`, `ALLOWED_AVATAR_EXTENSIONS`, `MAX_RECONCILE_LOOPS`, `EditorPhase`, `validateAvatarFile`, `safeCreatePreviewUrl`, `safeRevokePreviewUrl` (`lines 25–80`).
2. **`frontend/src/components/account/useAvatarUploadReconciler.ts`:**
   - Extract the custom state/lifecycle hook encapsulating `reconcileAttempt`, `executeUploadAttempt`, `handleSaveUpload`, `handleCancelClick`, `handleAbandonOtherPending`, `handleRemoveAvatar`, `AbortController` cleanup, and 1s `retryCountdown` timer (`lines 85–621`).
3. **`frontend/src/components/account/AvatarEditorAlerts.tsx` & `AvatarEditor.tsx`:**
   - Extract error/info/success alert banners (`AvatarEditorAlerts.tsx`, `lines 654–713`) and keep `<AvatarEditor />` in `AvatarEditor.tsx` with the exact same zero-prop signature imported by `AccountPage.tsx`.

---

## 5. File and interface map

| File / Directory | Action | Responsibility |
|---|---|---|
| `src/models/outbox_events.rs` | Modify | Add 6 single-row `Model::insert_*` outbox helpers (`ON CONFLICT (dedupe_key) DO NOTHING RETURNING id`). |
| `src/models/email_notifications.rs` | Modify | Add `Model::reset_failed_for_admin_retry` atomic status transition. |
| `src/services/outbox/{mod,claim_lease,published_fanout,single_recipient,sweep}.rs` | Replace `src/services/outbox.rs` | Split outbox lease fencing, `event.published` keyset fan-out, single-recipient dispatch, and sweep; re-export full public & `#[doc(hidden)]` surface. |
| `src/services/email_notifications/{mod,claim_lease,recheck,delivery,sweep}.rs` | Replace `src/services/email_notifications.rs` | Split email lease fencing, eligibility recheck/render, SMTP delivery classification, and sweep; re-export full surface. |
| `src/models/speaker_submission_files.rs` | Modify | Add `Model::insert_pending` and `ActiveModel::{mark_rejected,mark_superseded,mark_active,mark_deleted}`. |
| `src/services/submission_files/{mod,validation,storage_driver,upload,download,cleanup}.rs` | Replace `src/services/submission_files.rs` | Split filename/magic validation, `RawS3`/`Loco` storage driver & error classifier, upload lifecycle, presigned GET, and cleanup; preserve all mock-S3 unit tests. |
| `src/models/speaker_submissions.rs` | Modify | Add `sanitize_tags`, `Model::insert_proposal`, and `ActiveModel::{apply_content_patch,record_review,touch_updated_at}`. |
| `src/models/speaker_submission_fallbacks.rs` | Modify | Add `Model::{insert_requested,resolve_if_requested}` and `ActiveModel::{resolve_with_outcome,update_reason,reactivate_cancelled}`. |
| `src/services/speaker_submissions/{mod,proposals,admin_review,fallback,queries}.rs` | Replace `src/services/speaker_submissions.rs` | Split author proposals (`API-21/24/25`), admin review (`API-40/41`), fallback activation (`D4`), and author/admin queries (`API-22/23/38/39`). |
| `src/models/{event_participations,attendee_applications,events}.rs` | Modify | Add single-table finders, atomic counter `bump_*`/`drop_*` helpers, and `ActiveModel` participation/application/event state transitions. |
| `src/services/participation/{mod,validation,apply,review,cancel,queries}.rs` | Replace `src/services/participation.rs` | Split attendee validation, `apply*` (`API-17`), `approve*`/`reject*` (`API-50/51`), `cancel*` (`API-20`), and queries (`API-18/19/36/52/53`); preserve `pub` + `pub(crate)` re-exports. |
| `src/services/events/{mod,validation,lifecycle,queries}.rs` | Replace `src/services/events.rs` | Split event input/time/location validation, locking lifecycle (`create`, `update`, `delete`, `publish*`, `cancel`), and public/admin/program read queries. |
| `src/models/user_avatars.rs` | Modify | Add ordered non-retired lock helper, pending/tombstone inserts, purge/metrics queries, and `ActiveModel` retire/activate/cleanup transitions. |
| `src/services/avatar_codec/{mod,multipart,containers,decode,color,webp}.rs` | Replace `src/services/avatar_codec.rs` | Split multipart streaming, PNG/WebP/JPEG container framing, bounded decode/EXIF, `moxcms` sRGB conversion, and lossless WebP encoding + all codec tests. |
| `src/services/avatars/{mod,headers,storage,upload,cleanup}.rs` | Replace `src/services/avatars.rs` | Split `If-Match`/`Upload-Attempt-ID` parsers, storage adapter, upload/remove/fetch/abandon/status workflows, and cleanup/inventory tasks. |
| `src/settings/{mod,notifications,storage_assets,participation,production_guard}.rs` | Replace `src/settings.rs` | Split typed config structs, validators, and production boot guards by domain while keeping `crate::settings::*` identical. |
| `frontend/src/lib/accountVerification.ts` & `frontend/src/components/admin/{VerifyAccountModal,UserVerificationSection,UserRoleStatusCard,UserParticipationSummary}.tsx` | Create; modify `AdminUserDetailPage.tsx` & `AdminUsersPage.tsx` | Decompose `AdminUserDetailPage.tsx` (1,002 → ~250 lines) and remove all 6 `react-refresh/only-export-components` suppressions. |
| `frontend/src/components/events/{EventHeroCard,EventParticipationSidebar,CancelParticipationModal}.tsx` | Create; modify `EventDetailPage.tsx` | Decompose `EventDetailPage.tsx` (773 → ~240 lines). |
| `frontend/src/components/participations/{RegistrationsTab,SubmissionsTab,CancelRegistrationModal}.tsx` | Create; modify `MyParticipationsPage.tsx` | Decompose `MyParticipationsPage.tsx` (792 → ~180 lines). |
| `frontend/src/components/admin/{AdminEventHeaderStats,AdminEventAttendeesTab,AdminEventSubmissionsTab,AdminEventNotificationsTab,AdminEventLifecycleModals}.tsx` | Create; modify `AdminEventDetailPage.tsx` | Decompose `AdminEventDetailPage.tsx` (704 → ~210 lines). |
| `frontend/src/components/account/{avatarFileValidation.ts,useAvatarUploadReconciler.ts,AvatarEditorAlerts.tsx,AvatarEditor.tsx}` | Create/Modify | Decompose `AvatarEditor.tsx` (817 → ~260 lines) keeping `<AvatarEditor />` props/DOM unchanged. |

---

## 6. Implementation tasks

### Task 1: Modularize `services::outbox` and `services::email_notifications`

**Files:**
- Modify: `src/models/outbox_events.rs`, `src/models/email_notifications.rs`
- Replace `src/services/outbox.rs` with: `src/services/outbox/{mod,claim_lease,published_fanout,single_recipient,sweep}.rs`
- Replace `src/services/email_notifications.rs` with: `src/services/email_notifications/{mod,claim_lease,recheck,delivery,sweep}.rs`
- Test: `tests/models/notifications.rs`, `tests/workers/outbox.rs`, `tests/workers/email_notification.rs`, `tests/workers/waitlist_notifications.rs`

- [ ] **Step 1: Add model-level unit/integration tests** in `tests/models/notifications.rs` covering `outbox_events::Model::insert_*` idempotency (`ON CONFLICT (dedupe_key) DO NOTHING` returning `Some(id)` then `None`) and `email_notifications::Model::reset_failed_for_admin_retry` (`NotFound` on unknown PID, `InvalidStateTransition` on `sent`/`pending`, and `Ok(pending_row)` on `failed`). Run `cargo test --test mod models::notifications` to confirm red before adding the model methods.
- [ ] **Step 2: Implement model helpers and split `src/services/outbox/` + `src/services/email_notifications/`** per §2.1 and §3.1, preserving all `pub` and `#[doc(hidden)] pub` re-exports (`fan_out_batch_in_tx`, `create_single_recipient_in_tx`) and moving all existing `#[cfg(test)] mod tests` blocks without deleting a single assertion.
- [ ] **Step 3: Run full behavior-preservation gates** (`cargo fmt --all --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `npm.cmd --prefix frontend run lint`, `npm.cmd --prefix frontend test`, `npm.cmd --prefix frontend run build`) and verify 100% green.

### Task 2: Modularize `services::submission_files` and `models::speaker_submission_files`

**Files:**
- Modify: `src/models/speaker_submission_files.rs`, `src/models/speaker_submissions.rs` (`touch_updated_at`)
- Replace `src/services/submission_files.rs` with: `src/services/submission_files/{mod,validation,storage_driver,upload,download,cleanup}.rs`
- Test: `src/services/submission_files/{validation,storage_driver,upload}.rs` (`#[cfg(test)]`), `tests/requests/submission_files.rs`

- [ ] **Step 1: Write failing model transition tests** (in `tests/requests/submission_files.rs` or a dedicated model test module in `tests/models/`) verifying `speaker_submission_files::Model::insert_pending` and `ActiveModel::{mark_rejected, mark_superseded, mark_active, mark_deleted}` state/timestamp invariants.
- [ ] **Step 2: Implement `speaker_submission_files` transitions and split `src/services/submission_files/`** into `validation`, `storage_driver` (exposing `pub fn classify_storage_error`, `pub enum StorageFailureKind`, and `pub(crate) fn build_raw_s3_operator`), `upload`, `download`, and `cleanup` per §3.2, keeping every unit test (`clean_filename_*`, `metadata_validation_*`, `magic_bytes_*`, `classify_storage_errors_*`, `compute_remaining_upload_presign_ttl_*`, `read_magic_prefix_*`, `retry_layer_wrapped_opendal_adapter_and_raw_s3_classification`) intact.
- [ ] **Step 3: Run full behavior-preservation gates** (`cargo fmt --all --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `npm.cmd --prefix frontend run lint`, `npm.cmd --prefix frontend test`, `npm.cmd --prefix frontend run build`) and verify 100% green.

### Task 3: Modularize `services::speaker_submissions` and speaker/fallback model transitions

**Files:**
- Modify: `src/models/speaker_submissions.rs`, `src/models/speaker_submission_fallbacks.rs`, `src/models/event_participations.rs` (speaker helpers), `src/models/events.rs` (`bump_approved_speaker_count`, `drop_approved_speaker_count`)
- Replace `src/services/speaker_submissions.rs` with: `src/services/speaker_submissions/{mod,proposals,admin_review,fallback,queries}.rs`
- Test: `src/models/speaker_submissions.rs` (`#[cfg(test)]`), `tests/requests/speaker_submissions.rs`, `tests/requests/speaker_fallback.rs`, `tests/services/speaker_fallback_service.rs`

- [ ] **Step 1: Write unit tests on `src/models/speaker_submissions.rs`** for `sanitize_tags` (trimming, case-insensitive deduplication, `2..=50` char bounds, `> 10` tag rejection) and DB model tests in `tests/models/speaker_submission_fallbacks.rs` for `insert_requested`, `resolve_with_outcome`, and `reactivate_cancelled`.
- [ ] **Step 2: Implement model methods and split `src/services/speaker_submissions/`** into `proposals`, `admin_review` (preserving self-review check order and `event_tickets::Model::issue_in_tx`), `fallback`, and `queries` per §2.1 and §3.3, re-exporting all existing public items from `src/services/speaker_submissions/mod.rs`.
- [ ] **Step 3: Run full behavior-preservation gates** (`cargo fmt --all --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `npm.cmd --prefix frontend run lint`, `npm.cmd --prefix frontend test`, `npm.cmd --prefix frontend run build`) and verify 100% green.

### Task 4: Modularize `services::participation` and `services::events`

**Files:**
- Modify: `src/models/event_participations.rs`, `src/models/attendee_applications.rs`, `src/models/events.rs`
- Replace `src/services/participation.rs` with: `src/services/participation/{mod,validation,apply,review,cancel,queries}.rs` (keeping `src/services/registrations.rs` unchanged)
- Replace `src/services/events.rs` with: `src/services/events/{mod,validation,lifecycle,queries}.rs`
- Test: `tests/models/{attendee_applications,events}.rs`, `tests/requests/{events_read,events_write,registrations_read,registrations_write,admin_registrations,waitlist,tickets,admin_check_ins}.rs`, `tests/services/{event_concurrency,registration_concurrency,waitlist_concurrency,waitlist_service}.rs`

- [ ] **Step 1: Write model tests** in `tests/models/events.rs` and `tests/models/attendee_applications.rs` covering `events::Model::{bump_registered_count, drop_registered_count}` (including underflow guard when `registered_count == 0`), `event_participations::Model::guarded_transition_attendee`, and `attendee_applications::ActiveModel::record_review`.
- [ ] **Step 2: Move single-table transitions to models and split `src/services/participation/` + `src/services/events/`** per §2.1 and §3.4, verifying all `pub(crate)` re-exports required by `src/services/waitlist.rs` and `src/services/speaker_submissions/` and preserving `event_tickets::Model::issue_in_tx` in `participation/review.rs`.
- [ ] **Step 3: Run full behavior-preservation gates** (`cargo fmt --all --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `npm.cmd --prefix frontend run lint`, `npm.cmd --prefix frontend test`, `npm.cmd --prefix frontend run build`) and verify 100% green.

### Task 5: Modularize `services::avatars`, `services::avatar_codec`, and `src/settings`

**Files:**
- Modify: `src/models/user_avatars.rs`
- Replace `src/services/avatar_codec.rs` with: `src/services/avatar_codec/{mod,multipart,containers,decode,color,webp}.rs`
- Replace `src/services/avatars.rs` with: `src/services/avatars/{mod,headers,storage,upload,cleanup}.rs`
- Replace `src/settings.rs` with: `src/settings/{mod,notifications,storage_assets,participation,production_guard}.rs`
- Test: `src/services/avatar_codec/mod.rs`, `src/services/avatars/{headers,cleanup}.rs`, `src/settings/*.rs`, `tests/requests/avatars.rs`, `tests/services/avatar_concurrency.rs`, `tests/tasks/avatar_cleanup.rs`

- [ ] **Step 1: Add unit tests** on `src/models/user_avatars.rs` / `tests/tasks/avatar_cleanup.rs` for `user_avatars` retirement/activation/cleanup transitions and verify all existing `avatar_codec`, `avatars`, and `settings` unit tests are enumerated before moving.
- [ ] **Step 2: Move `user_avatars` row helpers to `src/models/user_avatars.rs` and split `src/services/avatar_codec/`, `src/services/avatars/` (reusing `submission_files::build_raw_s3_operator`), and `src/settings/`** per §2.1 and §3.5, keeping 100% of `crate::services::avatar_codec::*`, `crate::services::avatars::*`, and `crate::settings::*` exports intact.
- [ ] **Step 3: Run full behavior-preservation gates** (`cargo fmt --all --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `npm.cmd --prefix frontend run lint`, `npm.cmd --prefix frontend test`, `npm.cmd --prefix frontend run build`) and verify 100% green.

### Task 6: Decompose large Frontend pages & `AvatarEditor` with Vitest characterization suites

**Files:**
- Create:
  - `frontend/src/lib/accountVerification.ts`, `frontend/src/lib/accountVerification.test.ts`
  - `frontend/src/components/admin/{VerifyAccountModal,UserVerificationSection,UserRoleStatusCard,UserParticipationSummary}.tsx`
  - `frontend/src/components/events/{EventHeroCard,EventParticipationSidebar,CancelParticipationModal}.tsx`
  - `frontend/src/components/participations/{RegistrationsTab,SubmissionsTab,CancelRegistrationModal}.tsx`
  - `frontend/src/components/admin/{AdminEventHeaderStats,AdminEventAttendeesTab,AdminEventSubmissionsTab,AdminEventNotificationsTab,AdminEventLifecycleModals}.tsx`
  - `frontend/src/components/account/{avatarFileValidation.ts,useAvatarUploadReconciler.ts,AvatarEditorAlerts.tsx}`
  - `frontend/src/pages/admin/AdminUserDetailPage.test.tsx`, `frontend/src/pages/public/EventDetailPage.test.tsx`, `frontend/src/pages/me/MyParticipationsPage.test.tsx`, `frontend/src/pages/admin/AdminEventDetailPage.test.tsx`, `frontend/src/components/account/AvatarEditor.test.tsx`
- Modify:
  - `frontend/src/pages/admin/AdminUserDetailPage.tsx`, `frontend/src/pages/admin/AdminUsersPage.tsx`
  - `frontend/src/pages/public/EventDetailPage.tsx`
  - `frontend/src/pages/me/MyParticipationsPage.tsx`
  - `frontend/src/pages/admin/AdminEventDetailPage.tsx`
  - `frontend/src/components/account/AvatarEditor.tsx`

- [ ] **Step 1: Write characterization Vitest + Testing Library suites BEFORE extracting JSX** covering:
  - `AdminUserDetailPage`: loads user + ownership policy, opens `VerifyAccountModal`, traps `Tab`/`Shift+Tab` focus, closes on `Escape` restoring trigger focus, submits `verify-account`, and handles role/suspend/reactivate flows; plus unit tests for `accountVerification.ts`.
  - `EventDetailPage`: renders hero + `online_url` visibility, switches `Tổng quan sự kiện` / `Chương trình & Diễn giả` tabs, handles apply ↔ waitlist `409 event_full` modal transition, and cancels registration.
  - `MyParticipationsPage`: switches `?tab=registrations` and `?tab=submissions`, filters/resets empty states, renders `/me/participations/:id/ticket` links, and confirms registration cancellation.
  - `AdminEventDetailPage`: renders stats + `/admin/check-in?event_id=...` link, switches `attendees` / `submissions` / `notifications` tabs, and executes publish/cancel/delete-draft modals.
  - `AvatarEditor`: rejects `> 2 MiB` or unsupported MIME files, previews valid PNG/JPEG/WebP, uploads with progress, reconciles pending attempts on mount, and handles `412` conflict refresh + avatar removal.
  Run `npm.cmd --prefix frontend test` and confirm all characterization tests pass against the pre-split baseline!
- [ ] **Step 2: Extract cohesive subcomponents and hooks per §4.1–4.5**, updating `AdminUsersPage.tsx` imports (`VerifyAccountModal` + `accountVerification.ts`) and removing all 6 `react-refresh/only-export-components` lint suppressions from `AdminUserDetailPage.tsx`.
- [ ] **Step 3: Run all final verification gates** and confirm zero warnings, zero DOM/ARIA regressions, and zero deleted tests:
  - `cargo fmt --all --check`
  - `cargo clippy --all-targets -- -D warnings`
  - `cargo test`
  - `npm.cmd --prefix frontend run lint`
  - `npm.cmd --prefix frontend test`
  - `npm.cmd --prefix frontend run build`

---

## 7. Completion criteria & review questions for user

Before authorizing execution of **Plan 13**, please confirm if these defaults match your workflow preference:

1. **Incremental execution cadence (interleaved vs. upfront batch):** Tasks 1–6 are independent vertical slices ordered so you can either execute **all 6 tasks upfront** on a clean refactor branch before starting Wave 1/Wave 2 feature implementation, **or** execute each task immediately before the feature plan it unlocks (e.g., Task 1 right before Wave 1 Plan 1; Task 2 + Task 3 right before Wave 1 Plan 2; Task 5 right before Wave 2 Plan 7). Which cadence do you prefer?
2. **Zero-churn `mod.rs` façade re-exports:** Keeping `pub use` façades in `src/services/<domain>/mod.rs` (and `src/settings/mod.rs`) lets every existing controller, worker, task, and integration test (`tests/requests/*.rs`, `tests/workers/*.rs`, `tests/services/*.rs`) compile unchanged at each commit while new code imports from focused submodules or models. Confirm keeping these `mod.rs` re-exports?
3. **Scope inclusion of `src/settings/` (1,505 lines) and `AvatarEditor.tsx` (817 lines):** Alongside the 8 large `src/services/*.rs` files and 4 React page components, Task 5 splits `src/settings.rs` into `src/settings/{mod,notifications,storage_assets,participation,production_guard}.rs` (preparing for `EventBannersSettings` in Plan 7) and Task 6 extracts `useAvatarUploadReconciler.ts` + `avatarFileValidation.ts` from `AvatarEditor.tsx`. Confirm including both?
