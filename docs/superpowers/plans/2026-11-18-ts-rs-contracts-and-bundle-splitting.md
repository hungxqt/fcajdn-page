# Automated `ts-rs` API Contract Generation, Live Drift Fixes, and Route-Level Bundle Splitting Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.
>
> **Execution boundary:** This document is a plan only. Do not implement code, run migrations, install dependencies, commit, or deploy until the user reviews this plan and explicitly authorizes execution. Resolve available equivalents of the template's skill names when implementation is requested. Do not modify `docs/SYSTEM_DESIGN.md`, `install.ps1`, or `docs/superpowers/plans/2026-11-17-ticket-check-in.md` during planning.

**Goal:** Eliminate Rust↔TypeScript API response contract drift across all 12 `src/views/*.rs` modules (88 existing response structs + `PageMeta` = 89 exported DTOs) using the already-installed `ts-rs = "12"` dependency, fix all verified live wire/UI drift bugs across Admin and participant pages, enforce zero-drift in GitHub Actions CI, and split non-discovery SPA routes (`24` of `29` page components: all `13` `/admin/*` screens, `MyTicketPage`, and `10` secondary `/me/*` & token screens) behind `React.lazy()` + `<Suspense>` + a CSP-safe chunk-load error boundary.

**Architecture:** Zero database schema migration and zero new HTTP API endpoints (`Assigned API IDs: None`). Activate `uuid-impl` on the existing `ts-rs = "12"` dependency (`uuid = "1"` is already in `Cargo.toml:41`), derive `ts_rs::TS` across all 12 files in `src/views/*.rs` with explicit JSON-number (`#[ts(type = "number")]` / `#[ts(type = "number | null")]`) and closed string-literal union annotations, and export deterministic LF-normalized bindings into `frontend/src/types/generated/` via a single sequential test target (`tests/ts_bindings.rs`) that prevents Windows NTFS parallel file-lock races and rejects accidental `bigint` emissions. Preserve `frontend/src/types/api.ts` as the canonical barrel re-export + request-payload + compatibility-alias module so existing page/component imports remain stable while fixing verified UI drift in `AdminNotificationsPage.tsx`, `AdminEventsPage.tsx`, `AdminEventDetailPage.tsx`, `AdminReviewQueuePage.tsx`, `AdminCheckInPage.tsx`, and `ApplyToSpeakPage.tsx`. In `frontend/src/App.tsx`, keep core public discovery and primary auth (`EventsDiscoveryPage`, `EventDetailPage`, `LoginPage`, `RegisterPage`, `NotFoundPage`) eager while lazy-loading `/admin/*`, QR ticket/scanner, and secondary `/me/*` routes inside `<RequireAdmin>` / `<RequireAuth>` so unauthenticated visitors never download Admin or QR bundles.

**Tech Stack:** Existing Rust 1.95.0, Loco 1.3.1, SeaORM 2.0, `ts-rs` 12.0.1 (`chrono-impl`, `serde-compat`, `uuid-impl`), React 19, TypeScript 5.9, Vite 8.3, Vitest 5.1, and Testing Library. Zero new Rust crates, zero new npm packages, zero schema migrations, zero new API IDs.

**Spec:** Wave 3 — **Finding 16** (corresponds to Wave 3 Rank #2 / item 15 in discovery report; shifted +1 after Finding 14 `2026-11-18-admin-manual-email-dispatch.md`) and sections 1–6 below. Baseline references: `Cargo.toml:41-45`, `src/dtos/common.rs`, `src/views/*.rs` (12 modules), `frontend/src/types/api.ts`, `frontend/src/App.tsx`, `config/production.yaml` (CSP `script-src 'self'; style-src 'self'`), `.github/workflows/ci.yaml`, `AGENTS.md`, and `.claude/skills/loco/SKILL.md`. All contracts in this document are **Proposed / Pending review**.

---

## Global constraints

- Follow `AGENTS.md`, `.claude/skills/loco/SKILL.md`, and `.claude/skills/loco/doctrine.md`.
- **“Use the batteries.”** Add zero crates and zero npm packages. `ts-rs = "12"` (`Cargo.toml:45`) and `uuid = "1.6"` (`Cargo.toml:41`) are already in `Cargo.lock` (`ts-rs 12.0.1`, `uuid 1.29.2`); enabling `uuid-impl` on `ts-rs` activates no new crate.
- **Zero wire-format breaking changes & zero new API IDs:** Rust JSON serialization on the wire (`serde_json`) MUST remain 100% byte-for-byte identical. Never serialize SeaORM entities (`src/models/_entities/*`) directly (`doctrine.md` P5); only DTOs in `src/views/` and `src/dtos/` derive `TS`.
- **Critical `ts-rs` 12 & security invariants:**
  1. **No `bigint` on JSON-number fields (`CRITICAL`):** By default in `ts-rs` 12, `i64` and `u64` export as TypeScript `bigint`, whereas `serde_json` serializes them as JSON `number` (`JSON.parse` produces `number`). Every `i64`, `u64`, and `usize` view field serialized as a JSON number MUST carry `#[ts(type = "number")]`, and every `Option<i64>` / `Option<u64>` field MUST carry `#[ts(type = "number | null")]` (because `#[ts(type = "...")]` overrides the outer `Option<T>` wrapper in `ts-rs` 12!). `tests/ts_bindings.rs` enforces an automated `!content.contains("bigint")` gate across every generated `.ts` file.
  2. **Preserve intentional `Debug` omissions (`SEC` log hygiene):** `TicketView` (`src/views/tickets.rs:49-52`) and `CheckInResponseView` (`src/views/check_ins.rs:39-41`) intentionally omit `#[derive(Debug)]` so `ticket_id`, `qr_payload`, and participant names cannot leak into logs. `#[derive(TS)]` does not require `Debug`—keep `Debug` omitted on both structs.
  3. **Preserve `online_url` and `draft` privacy boundaries (`ADR-022`, design §8.5.1):** Public `EventSummaryView` and `EventView` never gain `pending_application_count` or `waitlisted_count` (those belong strictly on `AdminEventSummaryView` and `AdminEventView`).
  4. **Windows-safe sequential export & LF line endings:** Never scatter 88 parallel `#[ts(export)]` tests across shared transitive dependencies (`UserView`, `PageMeta`, `LocationView`), which causes intermittent NTFS `ERROR_SHARING_VIOLATION (os error 32)` under multi-threaded `cargo test` on Windows. Use a single sequential export & audit test in `tests/ts_bindings.rs` (plus `#[ts(export)]` only on generic `ListResponse<T>`) and pin `frontend/src/types/generated/*.ts text eol=lf` in `.gitattributes`.
  5. **CSP compliance (`config/production.yaml:53`):** `ChunkErrorBoundary` and all updated React views use class names from `frontend/src/styles/`—zero inline `style={{ ... }}` attributes (`style-src 'self'`) and zero `unsafe-eval`.
- Future verification commands before completion: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test`, `git diff --exit-code -- frontend/src/types/generated`, `npm.cmd --prefix frontend run lint`, `npm.cmd --prefix frontend test`, and `npm.cmd --prefix frontend run build`.

---

## 1. Verified baseline and scope

Inspected on 2026-11-18 against the live workspace (including `v1.7` waitlist/fallback, `API-70..72` ticket check-in, and Wave 1 `API-73..83`). Recheck before implementation.

### 1.1. Complete module-by-module audit (`src/views/*.rs` vs `frontend/src/types/api.ts`)

Currently `Cargo.toml:45` declares `ts-rs = { version = "12", features = ["chrono-impl", "serde-compat"] }` (without `"uuid-impl"`), `src/dtos/common.rs:12, 42` derives `TS` on unused starter types (`Page<T>`, `ApiError`), and **0 of the 12 modules (88 structs) in `src/views/*.rs`** derive `TS`. `frontend/src/types/api.ts` (`947` lines) is 100% hand-maintained.

| Rust view module | Exported Rust structs (`89` total incl. `PageMeta`) | `i64` / `u64` / `usize` fields requiring `number` (`54` total) | Verified state vs `frontend/src/types/api.ts` |
|---|---|---|---|
| `src/views/common.rs` (`1–53`) | `ListResponse<T>` (+ new `PageMeta` mirror of `PagerMeta`) | `PageMeta.{page, page_size, total_pages, total_items}: u64` (`4`) | `loco_rs::controller::views::pagination::PagerMeta` does not implement `TS`; `#[ts(as = "PageMeta")]` bridges `PagerMeta` without touching controllers. |
| `src/views/auth.rs` (`1–39`) | `LoginResponse`, `MessageResponse` | `LoginResponse.expires_in: u64` (`1`) | Matches `api.ts:112-121`. |
| `src/views/users.rs` (`1–200`) | `AvatarView`, `EmailOwnershipView`, `EmailOwnershipConfirmResponse`, `AccountVerificationView`, `AvatarUploadStatusView`, `EmailOwnershipPolicyView`, `UserView` (`7`) | `AvatarView.size_bytes: i64` (`1`); `avatar_version` is already `String` | **Lax optionality drift (`api.ts:106-109`):** `UserView.{email_ownership, verification, avatar_version, avatar}` are always serialized by Rust (`users.rs:169-173`) but marked optional `?:` in `api.ts`. |
| `src/views/admin.rs` (`1–306`) | `UserAttendanceSummaryView`, `ApplicantAttendanceBriefView`, `UserAttendanceEventBriefView`, `UserAttendanceHistoryItemView`, `VerificationAuditView`, `AdminUserView`, `AdminUserDetailView`, `AdminVerifyAccountView`, `EmailOwnershipPolicyAuditView`, `AdminEmailOwnershipSettingsView` (`10`) | `UserAttendanceSummaryView` (`4` × `i64`), `ApplicantAttendanceBriefView` (`3` × `i64`), `AdminUserDetailView` (`3` × `u64`) | Uses nested `#[serde(flatten)]` (`UserView` → `AdminUserView` → `AdminUserDetailView` / `AdminVerifyAccountView`). `api.ts:587-591` marks 5 required `AdminUserDetailView` fields optional `?:`. |
| `src/views/events.rs` (`1–300`) | `LocationView`, `SpeakerApplicationWindowView`, `RegistrationWindowView`, `ViewerParticipationView`, `ViewerView`, `EventView`, `EventSummaryView`, `AdminEventView`, `AdminEventSummaryView` (`9`) | `ViewerParticipationView.waitlist_position: Option<i64>` (`1`), `AdminEventView` (`2` × `i64`), `AdminEventSummaryView` (`2` × `i64`) | **Drift Bug #3:** `AdminEventSummaryView` (`API-30`) & `AdminEventView` (`API-31/32/34/35`) are **missing** in `api.ts`; `waitlisted_count` is dropped completely, and `pending_application_count?: number` was wrongly placed on public `EventSummaryView` (`api.ts:206`). |
| `src/views/notifications.rs` (`1–152`) | `PreferenceView`, `PreferencesResponse`, `UnsubscribeView`, `NotificationSummaryView`, `EmailEventView`, `AdminEmailView` (`6`) | `NotificationSummaryView.{fanout_cursor, fanout_upper_bound}: Option<i64>` (`2`) + `{total, pending, sending, sent, failed, skipped}: i64` (`6`) | **Drift Bug #1 (`AdminEmailView`) & Drift Bug #2 (`NotificationSummaryView`):** Detailed in §1.2 below. |
| `src/views/registrations.rs` (`1–471`) | `RegistrationEventBrief`, `MyRegistrationApplicationView`, `RegistrationView`, `AdminApplicationDetailView`, `AttendeeBrief`, `AttendeeView`, `AttendeeSummaryView`, `AttendeesListResponse`, `AdminApplicantBrief`, `AdminRegistrationEventBrief`, `AdminReviewHintsView`, `AdminRegistrationView` (`12`) | `RegistrationView.waitlist_position: Option<i64>` (`1`), `AttendeeSummaryView.{waitlisted, pending, registered, checked_in, rejected, cancelled}: i64` (`6`) | **Nullability drift (`registrations.rs:219` vs `api.ts:289`):** `AttendeeBrief.email` is `Option<String>` (`string \| null`) in Rust, but typed as non-null `string` in `AttendeeProfile` (`api.ts:289`). |
| `src/views/speaker_submissions.rs` (`1–576`) | `SubmissionFileView`, `UploadTargetView`, `InitUploadView`, `DownloadUrlView`, `SubmissionEventView`, `AttendeeFallbackView`, `AttendeeFallbackSummaryView`, `SpeakerSubmissionView`, `ApplicantView`, `ReviewerView`, `AdminSpeakerSubmissionView`, `AdminSpeakerSubmissionSummaryView`, `PublicProgramSpeakerView`, `SharedSlideProgramView`, `PublicProgramItemView` (`15`) | `SubmissionFileView.size_bytes: Option<i64>` (`1`), `SharedSlideProgramView.size_bytes: i64` (`1`) | **Drift Bug #4a & #4b:** `AttendeeFallbackSummaryView` and `AdminSpeakerSubmissionSummaryView.attendee_fallback` (`speaker_submissions.rs:489`) are missing in `api.ts:490-505`; `DownloadUrlView` (`71-75`) has 3 required `String`s marked optional in `api.ts:476-480`. Internal `#[serde(skip)] both_share_flags` (`492-493`) is skipped via `serde-compat`. |
| `src/views/waitlist.rs` (`1–124`) | `WaitlistUserView`, `WaitlistItemView`, `PromotedEntryView`, `PromoteNextView` (`4`) | `WaitlistItemView.{active_pending_count: i64, fifo_position: Option<i64>}` (`2`), `PromoteNextView.{requested_count: i64, promoted_count: usize, remaining_eligible_waitlist_count: i64}` (`3`) | `applicant_attendance` is always required on `WaitlistItemView` (`waitlist.rs:35` vs `api.ts:685` `?:`). |
| `src/views/tickets.rs` (`1–106`) | `TicketParticipantView`, `TicketEventView`, `TicketView` (`3`) | None (`0`) | Matches `api.ts:719-745`; omits `Debug` intentionally (`tickets.rs:49-50`). |
| `src/views/check_ins.rs` (`1–158`) | `CheckInParticipantView`, `CheckInActorView`, `CheckInReceiptView`, `CheckInResponseView`, `CheckInHistoryItemView`, `CheckInSummaryView`, `CheckInHistoryResponse` (`7`) | `CheckInSummaryView.{checked_in_total, checked_in_attendees, checked_in_speakers}: i64` (`3`) | Matches `api.ts:755-798`; `CheckInResponseView` omits `Debug` intentionally (`check_ins.rs:39-40`). |
| `src/views/feedback.rs` (`1–297`) | `FeedbackDistributionView`, `OwnEventFeedbackView`, `OwnSessionFeedbackView`, `MyEventFeedbackStateView`, `AnonymizedSpeakerCommentView`, `SpeakerOwnFeedbackSummaryView`, `AdminOverallFeedbackStatsView`, `AdminSessionFeedbackStatsView`, `AdminEventFeedbackSummaryView`, `AdminFeedbackSubmissionBriefView`, `AdminFeedbackAttendeeBriefView`, `AdminFeedbackItemView` (`12`) | `FeedbackDistributionView` (`5` × `i64`), `SpeakerOwnFeedbackSummaryView.rating_count` (`1`), `AdminOverallFeedbackStatsView.rating_count` (`1`), `AdminSessionFeedbackStatsView.rating_count` (`1`) | `MyEventFeedbackStateView.session_feedbacks: BTreeMap<Uuid, OwnSessionFeedbackView>` (`feedback.rs:107`) exports as `{ [key in string]?: OwnSessionFeedbackView }`; guard `if (!fb) continue;` in `EventFeedbackPanel.tsx:101`. |

*(Total structs across the 12 modules: `1 + 1 (PageMeta) + 2 + 7 + 10 + 9 + 6 + 12 + 15 + 4 + 3 + 7 + 12 = 89` exported struct definitions—every single HTTP response DTO in `src/views/`!)*

### 1.2. Summary of the 6 verified live contract & status-guard bugs to fix

1. **`AdminEmailView` 6-field drift (`src/views/notifications.rs:120-133` vs `frontend/src/types/api.ts:626-638` & `AdminNotificationsPage.tsx:151-190`):**
   - Rust sends `event: Option<EmailEventView>` (`{ id, title }`), `last_error_code: Option<String>`, and `failed_at: Option<String>`, and intentionally omits `user_id` and `next_retry_at`.
   - `frontend/src/types/api.ts:628-635` declares nonexistent `event_id`, `user_id`, and `next_retry_at`, and omits `event`, `last_error_code`, and `failed_at`—leaving `AdminNotificationsPage.tsx` unable to show which event an email belongs to, the structured `last_error_code`, or `failed_at` timestamps.
2. **`NotificationSummaryView` wire-type mismatch (`src/views/notifications.rs:78-79` vs `frontend/src/types/api.ts:602-603`):**
   - `fanout_cursor` and `fanout_upper_bound` are `Option<i64>` (`number | null` in JSON), hand-typed in TS as `string | null`.
3. **`AdminEventSummaryView` / `AdminEventView` & waitlist visibility (`src/views/events.rs:253-285` vs `api.ts:188-217`, `AdminEventsPage.tsx:21, 50, 197-206`, `AdminEventDetailPage.tsx:41, 180, 206, 320-360, 407-432`):**
   - `API-30` (`GET /api/v1/admin/events`) returns `AdminEventSummaryView` with `pending_application_count` and `waitlisted_count`, while `API-34`/`35` (`publish`/`cancel`) return `AdminEventView`.
   - `AdminEventsPage.tsx:50` types `API-30` as `EventSummaryView` and drops `waitlisted_count`.
   - `AdminEventDetailPage.tsx` types `publish`/`cancel` as `EventView`, omits a `"Danh sách chờ"` stat card (available from `attendees?.summary.waitlisted` on `API-36` and `AdminEventView.waitlisted_count` after `publish`/`cancel`), and omits `<option value="waitlisted">Danh sách chờ</option>` from the attendee status filter (`AdminEventDetailPage.tsx:416-432`, even though `AttendeeFilter::parse` in `src/services/participation.rs:1474` supports `status=waitlisted`).
4. **`AdminSpeakerSubmissionSummaryView.attendee_fallback` & `DownloadUrlView` (`src/views/speaker_submissions.rs:71-75, 231-237, 489` vs `api.ts:476-505` & `AdminReviewQueuePage.tsx:160-166`):**
   - `AdminSpeakerSubmissionSummaryView` (`API-38`) omits `attendee_fallback: AttendeeFallbackSummaryView` in TS, hiding speaker fallback intents in `AdminReviewQueuePage.tsx` and `AdminEventDetailPage.tsx` (`submissions` tab).
   - `DownloadUrlView` (`url`, `download_url`, `expires_at` all required `String`s) was typed with all fields optional in `SubmissionDownloadUrlResponse`.
5. **`AttendeeBrief.email` nullability (`src/views/registrations.rs:219` vs `api.ts:289` & `AdminEventDetailPage.tsx:500`):**
   - `AttendeeBrief.email` is `Option<String>` (`string | null`), typed as `string` in `api.ts:289`; render `row.attendee.email ?? '—'` cleanly in `AdminEventDetailPage.tsx:500`.
6. **Missing `'waitlisted'` conflict guard on `ApplyToSpeakPage.tsx` (`frontend/src/pages/me/ApplyToSpeakPage.tsx:81-87, 112-127`):**
   - `src/models/event_participations.rs:19` defines `ACTIVE_STATUSES = ["registered", "pending", "waitlisted", "approved"]` (`uq_event_participations_active`).
   - `ApplyToSpeakPage.tsx:82-84` only checks `participation.status === 'registered' || participation.status === 'pending'`, letting `waitlisted` users fill out the entire speaker proposal form before failing with `409 participation_conflict` on submit.

### 1.3. Verified bundle-splitting baseline (`frontend/src/App.tsx:5-33`)

- `frontend/src/App.tsx:5-33` eagerly imports **all 29 page components** in the root bundle—forcing every unauthenticated visitor landing on `/events` or `/events/:eventId` to download and parse all **13 `/admin/*` pages**, `AdminCheckInPage` (`qr-scanner` + camera worker), `MyTicketPage` (`qrcode.react`), `SlideUploader`, and `AccountPage` avatar uploaders upfront.
- Only `EventsCalendar` (`@fullcalendar/react` v7) is currently lazy-loaded (`frontend/src/pages/public/EventsDiscoveryPage.tsx:23-27`), and it has no `<ErrorBoundary>` around `<Suspense>` if a chunk fetch fails across a deployment rollout.

---

## 2. Backend `ts-rs` contract & export architecture

### 2.1. Cargo, environment, and Git line-ending configuration

1. **`Cargo.toml` (line 45) & `Cargo.lock`:** Enable `"uuid-impl"` on the existing `ts-rs` 12 dependency (zero new crates downloaded—binds directly to the already-locked `uuid 1.29.2` in `Cargo.lock:5125`):
   ```toml
   ts-rs = { version = "12", features = ["chrono-impl", "serde-compat", "uuid-impl"] }
   ```
2. **`.cargo/config.toml` (new):** Configure workspace-relative `TS_RS_EXPORT_DIR` so `ts_rs::Config::from_env()` always targets `frontend/src/types/generated` regardless of working directory:
   ```toml
   [env]
   TS_RS_EXPORT_DIR = { value = "frontend/src/types/generated", relative = true }
   ```
3. **`.gitattributes` (modify):** Append `frontend/src/types/generated/*.ts text eol=lf` so Windows (`core.autocrlf=true`) and Linux CI check out identical `\n` line endings and `git diff --exit-code` never false-fails on CRLF.

### 2.2. `src/views/*.rs` derive rules (`ts-rs` 12 + `serde-compat`)

1. **`PageMeta` bridge (`src/views/common.rs`):**
   ```rust
   #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ts_rs::TS)]
   pub struct PageMeta {
       #[ts(type = "number")]
       pub page: u64,
       #[ts(type = "number")]
       pub page_size: u64,
       #[ts(type = "number")]
       pub total_pages: u64,
       #[ts(type = "number")]
       pub total_items: u64,
   }

   #[derive(Debug, Serialize, ts_rs::TS)]
   #[ts(export)]
   pub struct ListResponse<T> {
       pub data: Vec<T>,
       #[ts(as = "PageMeta")]
       pub meta: PagerMeta,
   }
   ```
   Use `#[ts(as = "crate::views::common::PageMeta")]` on `AttendeesListResponse.meta` (`src/views/registrations.rs:310`) and `CheckInHistoryResponse.meta` (`src/views/check_ins.rs:134`) so `PagerMeta` stays untouched in all controllers.
2. **Numeric `i64` / `u64` / `usize` overrides:**
   - Non-nullable `i64`, `u64`, `usize` → `#[ts(type = "number")]`
   - Nullable `Option<i64>`, `Option<u64>` → `#[ts(type = "number | null")]`
   - `i16`, `i32`, `f64` → native `ts-rs` `number` (no attribute needed)
   - `UserView.avatar_version` & `AvatarUploadStatusView.avatar_version` → remain `String` (`string` on the wire per design §8.13).
3. **Closed string-literal union annotations (preserving strict frontend narrowing):**
   Annotate closed enum-backed `String` / `&'static str` / `Option<String>` / `Option<&'static str>` fields in `src/views/*.rs` with `#[ts(type = "...")]` matching the exact database/model enum values so helpers like `locationTypeLabel(loc.type)`, `computeEffectiveSubmissionStatus(sub.status, ev.status)`, `approveBlockedReasonLabel(hints.approve_blocked_reason)`, and `participationRoleLabel(p.type)` compile under `strict: true` without unsafe casts:
   - Event status fields (`EventView`, `EventSummaryView`, `RegistrationEventBrief`, `AdminRegistrationEventBrief`, `SubmissionEventView`, `WaitlistItemView.event_status`, `UserAttendanceEventBriefView`): `#[ts(type = "'draft' | 'published' | 'cancelled' | 'completed'")]`
   - `LocationView.kind` (`#[serde(rename = "type")]`): `#[ts(type = "'in_person' | 'online' | 'hybrid'")]`
   - Participation role fields (`ViewerParticipationView.kind`, `TicketParticipantView.participation_type`, `CheckInParticipantView.participation_type`, `UserAttendanceHistoryItemView.participation_type`): `#[ts(type = "'attendee' | 'speaker'")]`
   - `UserView.role`: `#[ts(type = "'user' | 'admin'")]`; `UserView.status`, `AdminApplicantBrief.status`, `WaitlistUserView.status`: `#[ts(type = "'active' | 'suspended'")]`
   - `EmailOwnershipView.status`: `#[ts(type = "'proven' | 'unproven'")]`; `EmailOwnershipPolicyAuditView.setting_key`: `#[ts(type = "'require_email_ownership_for_password_reset' | 'require_email_ownership_for_event_emails'")]`
   - `AccountVerificationView`: `status` → `"'verified' | 'unverified'"`, `method` → `"'email_link' | 'admin_manual' | null"`
   - `AvatarUploadStatusView`: `status` → `"'pending' | 'active' | 'retired'"`, `retired_reason` → `"'failed' | 'abandoned' | 'expired' | 'replaced' | 'removed' | null"`
   - Registration status fields (`RegistrationView`, `AttendeeView`, `AdminRegistrationView`, `WaitlistItemView`): `#[ts(type = "'waitlisted' | 'pending' | 'registered' | 'rejected' | 'cancelled'")]`; `AttendeeFallbackView.activated_participation_status`: `"... | null"`
   - `ViewerParticipationView.status`: `#[ts(type = "'waitlisted' | 'pending' | 'registered' | 'rejected' | 'cancelled' | 'approved' | 'withdrawn'")]`
   - `source_type` fields: `#[ts(type = "'direct' | 'speaker_fallback'")]`
   - `AdminReviewHintsView.approve_blocked_reason`: `#[ts(type = "'own_application' | 'event_full' | 'event_not_open' | 'started' | 'applicant_not_active' | 'not_pending' | null")]`
   - Submission status fields (`SpeakerSubmissionView`, `AdminSpeakerSubmissionView`, `AdminSpeakerSubmissionSummaryView`): `#[ts(type = "'pending' | 'approved' | 'rejected' | 'withdrawn'")]`
   - `SubmissionFileView.status`: `#[ts(type = "'pending' | 'active' | 'superseded' | 'rejected' | 'expired' | 'deleted'")]`
   - `AttendeeFallbackView.intent_status` & `AttendeeFallbackSummaryView.intent_status`: `#[ts(type = "'requested' | 'cancelled' | 'superseded_approved' | 'activated' | 'unavailable' | null")]`
   - `UploadTargetView.headers`: `#[ts(type = "Record<string, string>")]`
   - `AdminEmailView.notification_type`: `#[ts(type = "'event_published' | 'attendee_application_received' | 'attendee_application_reviewed' | 'waitlist_joined' | 'waitlist_promoted' | 'speaker_fallback_unavailable' | 'speaker_submission_received' | 'speaker_submission_reviewed' | 'event_cancelled' | 'event_schedule_changed' | 'event_reminder_24h'")]`
   - `TicketView`: `admission_status` → `"'eligible' | 'ineligible'"`, `blocked_reason` → `"'participation_ineligible' | 'participant_suspended' | 'event_cancelled' | 'event_completed' | 'event_not_published' | 'event_ended' | null"`
   - `CheckInReceiptView.method` & `CheckInHistoryItemView.method`: `"'qr' | 'manual'"`; `AttendeeView.check_in_method` & `UserAttendanceHistoryItemView.check_in_method`: `"'qr' | 'manual' | null"`; `CheckInResponseView.result`: `"'checked_in' | 'already_checked_in'"`; `UserAttendanceHistoryItemView.outcome`: `"'checked_in' | 'no_show'"`; `AdminFeedbackItemView.scope`: `"'event' | 'sessions'"`.
4. **`#[serde(flatten)]` and `#[serde(skip)]`:** Handled automatically by `ts-rs` 12's `serde-compat` feature on `AdminEventView`, `AdminEventSummaryView`, `AdminUserView`, `AdminUserDetailView`, `AdminVerifyAccountView`, and `AdminSpeakerSubmissionSummaryView.both_share_flags`.

### 2.3. Deterministic sequential export & contract test (`tests/ts_bindings.rs`)

Create `tests/ts_bindings.rs` containing `#[test] fn export_bindings()` that:
1. Reads `let cfg = ts_rs::Config::from_env();` and exports every concrete struct across all 12 `event_platform::views::*` modules sequentially via `<T as ts_rs::TS>::export_all(&cfg)`.
2. Verifies `ListResponse.ts` (exported by `views::common::export_bindings_list_response`) + all concrete `<StructName>.ts` files match the exact expected file set in `frontend/src/types/generated/`—failing immediately if any stale/orphan `.ts` file from a renamed or deleted struct remains on disk.
3. Scans every generated `.ts` file and asserts `!content.contains("bigint")`, normalizing any `\r\n` to `\n`.
4. Writes `frontend/src/types/generated/index.ts` (`// Auto-generated by tests/ts_bindings.rs — do not edit manually.\n` + sorted `export type { <Name> } from './<Name>';\n`).
5. Runs in `< 1s` via `cargo test export_bindings` with **zero** PostgreSQL, Mailpit, or MinIO requirement.

---

## 3. Frontend barrel compatibility & verified drift bug fixes

### 3.1. `frontend/src/types/api.ts` barrel & ESLint ignore

- Add `'src/types/generated'` to `ignores` in `frontend/eslint.config.js` while keeping `src/types/generated` inside `frontend/tsconfig.app.json` (`"include": ["src"]`), so `tsc -b` strictly typechecks every generated file while ESLint ignores machine-generated headers.
- Replace hand-maintained response interfaces in `frontend/src/types/api.ts` with:
  1. `export * from './generated';`
  2. Exact compatibility type aliases for historical frontend names (`EventViewerView = ViewerView`, `PublicSpeakerView = PublicProgramSpeakerView`, `PublicSharedSlideView = SharedSlideProgramView`, `RegistrationEventSummary = RegistrationEventBrief`, `RegistrationApplicationView = MyRegistrationApplicationView`, `AttendeeProfile = AttendeeBrief`, `AdminRegistrationApplicationDetail = AdminApplicationDetailView`, `AttendeeSummary = AttendeeSummaryView`, `AttendeeListResponse = AttendeesListResponse`, `AdminRegistrationApplicantView = AdminApplicantBrief`, `AdminRegistrationEventSummary = AdminRegistrationEventBrief`, `AdminRegistrationReviewHints = AdminReviewHintsView`, `SubmissionEventSummary = SubmissionEventView`, `UploadPresignInstruction = UploadTargetView`, `SubmissionUploadInitResponse = InitUploadView`, `SubmissionDownloadUrlResponse = DownloadUrlView`, `AdminApplicantView = ApplicantView`, `AdminReviewerSummary = ReviewerView`, `NotificationPreferenceView = PreferenceView`, `NotificationPreferenceListResponse = PreferencesResponse`, `UnsubscribeResponse = UnsubscribeView`, `AdminVerifyAccountResult = AdminVerifyAccountView`, `AdminWaitlistItemView = WaitlistItemView`, `PromoteNextResult = PromoteNextView`, `TicketEventSummary = TicketEventView`, `TicketParticipantSummary = TicketParticipantView`, `CheckInActorSummary = CheckInActorView`, `CheckInParticipantSummary = CheckInParticipantView`, `CheckInResponse = CheckInResponseView`, `UserAttendanceEventSummary = UserAttendanceEventBriefView`, `UserAttendanceListResponse = ListResponse<UserAttendanceHistoryItemView>`, `FeedbackDistribution = FeedbackDistributionView`, `AdminFeedbackSubmissionBrief = AdminFeedbackSubmissionBriefView`, `AdminFeedbackAttendeeBrief = AdminFeedbackAttendeeBriefView`, `AdminFeedbackListResponse = ListResponse<AdminFeedbackItemView>`).
  3. Named string-union aliases (`EventStatus`, `LocationType`, `RegistrationStatus`, `SubmissionStatus`, etc.) and client-to-server request payload interfaces (`EventMutationPayload`, `SubmissionPayload`, `RegistrationApplyPayload`, `CheckInCredential`, `UpsertEventFeedbackPayload`, `UpsertSessionFeedbackPayload`, `AdminVerifyAccountPayload`, `AdminEmailOwnershipSettingsPatchPayload`, `AdminSubmissionSchedulePatchPayload`, `ErrorDetailBody`).
- Update any incomplete mock objects in `frontend/src/**/__tests__/*.test.{ts,tsx}` (such as `PublicProgramItemView[]` in `PostEventFeedback.test.tsx:261-278`) surfaced by `tsc -b` so test fixtures match real backend wire payloads.

### 3.2. Fixing the 6 verified UI / contract drift bugs

1. **`AdminNotificationsPage.tsx` (`AdminEmailView` drift fix):**
   - Add an `"Sự kiện"` column (or subtitle under `"Loại"`) rendering a `<Link to={`/admin/events/${row.event.id}`}>` when `row.event` is non-null (`"—"` otherwise).
   - Render `row.last_error_code` badge/prefix alongside `row.last_error`, and format `row.sent_at ?? row.failed_at ?? row.created_at` in the timestamp column.
2. **`AdminEventsPage.tsx` & `AdminCheckInPage.tsx` (`AdminEventSummaryView` drift fix):**
   - Type `GET /api/v1/admin/events` (`API-30`) as `ListResponse<AdminEventSummaryView>`.
   - In `AdminEventsPage.tsx:197-206` (`"Tham dự"` column), render both `ev.pending_application_count > 0` (`"{n} chờ duyệt"`) and `ev.waitlisted_count > 0` (`"{n} danh sách chờ"`).
3. **`AdminEventDetailPage.tsx` (`AdminEventView` + waitlist stat & filter fix, zero new API IDs):**
   - Type state as `EventView | AdminEventView`, and type `POST .../publish` (`API-34`) and `POST .../cancel` (`API-35`) responses as `AdminEventView`.
   - Derive `pendingCount = attendees?.summary.pending ?? ('pending_application_count' in event ? event.pending_application_count : 0)` and `waitlistedCount = attendees?.summary.waitlisted ?? ('waitlisted_count' in event ? event.waitlisted_count : 0)`.
   - Add a `"Danh sách chờ"` stat card (`waitlistedCount`, linking to `/admin/waitlist?event_id=${encodeURIComponent(event.id)}`) in `.stats-auto-grid` (`AdminEventDetailPage.tsx:320-360`).
   - Add `<option value="waitlisted">Danh sách chờ ({attendees.summary.waitlisted})</option>` to `<select aria-label="Lọc trạng thái người tham dự">` (`AdminEventDetailPage.tsx:407-432`), and render `row.attendee.email ?? '—'` (`line 500`).
4. **`AdminReviewQueuePage.tsx`, `AdminEventDetailPage.tsx` (`submissions` tab), & `submissionFilesApi.ts`:**
   - Render a compact fallback indicator badge (`fallbackStatusLabel(sub.attendee_fallback.effective_status)`) when `sub.attendee_fallback.requested || sub.attendee_fallback.intent_status !== null` on `AdminSpeakerSubmissionSummaryView` rows.
   - Simplify `extractPresignedDownloadUrl` (`submissionFilesApi.ts:115-117`) against non-optional `DownloadUrlView` (`res.download_url || res.url`).
5. **`EventFeedbackPanel.tsx` (`BTreeMap` index safety):**
   - Guard `if (!fb) continue;` in `Object.entries(next.session_feedbacks ?? {})` (`EventFeedbackPanel.tsx:100-102`).
6. **`ApplyToSpeakPage.tsx` (`'waitlisted'` conflict guard fix):**
   - Extract a shared pure helper `isActiveAttendeeParticipationStatus(status)` (`status === 'registered' || status === 'pending' || status === 'waitlisted'`, mirroring `src/models/event_participations.rs:19` `ACTIVE_STATUSES`).
   - Update `ApplyToSpeakPage.tsx:81-87, 112-127` so `'waitlisted'` users see an immediate warning (`"Bạn đang nằm trong danh sách chờ tham dự cho sự kiện này... vui lòng rời danh sách chờ trước."` + `"Quay lại sự kiện để rời danh sách chờ"` CTA) instead of hitting `409 participation_conflict` after filling out the form.

---

## 4. Route-level code splitting, chunk resilience & CI drift gate

### 4.1. Eager vs. `React.lazy()` route partition (`frontend/src/App.tsx`)

- **Keep EAGER in the main entry chunk (5 lightweight public/auth screens):**
  - `EventsDiscoveryPage` (`/events`, `/` redirect; `EventsCalendar` + `@fullcalendar/react` remains lazy inside `EventsDiscoveryPage.tsx:23-27`)
  - `EventDetailPage` (`/events/:eventId`)
  - `LoginPage` (`/login`)
  - `RegisterPage` (`/register`)
  - `NotFoundPage` (`*`)
- **Convert to `React.lazy()` via typed `lazyNamed()` (`frontend/src/lib/lazyRoute.ts`) (24 screens):**
  - **All 13 `/admin/*` screens:** `AdminCheckInPage` (`qr-scanner`), `AdminEventsPage`, `AdminEventFormPage`, `AdminEventDetailPage`, `AdminRegistrationsQueuePage`, `AdminWaitlistPage`, `AdminRegistrationDetailPage`, `AdminReviewQueuePage`, `AdminSubmissionDetailPage`, `AdminUsersPage`, `AdminUserDetailPage`, `AdminNotificationsPage`, `AdminSettingsPage`.
  - **Ticket QR + 10 secondary `/me/*` & token screens:** `MyTicketPage` (`qrcode.react`), `AccountPage`, `EmailOwnershipConfirmPage`, `ApplyToSpeakPage`, `MyParticipationsPage`, `MySubmissionDetailPage`, `VerifyEmailPage`, `ForgotPasswordPage`, `ResetPasswordPage`, `UnsubscribePage`, `AccountSuspendedPage`.
- **Auth-first `<Suspense>` placement:** Place `<RouteSuspense>` (`<ChunkErrorBoundary resetKey={location.pathname}><Suspense fallback={<LoadingState label="Đang tải trang..." />}>...</Suspense></ChunkErrorBoundary>`) **inside** `<RequireAdmin>` and `<RequireAuth>` (or wrap lazy elements directly) so unauthenticated or non-admin visitors hitting `/admin/*` are redirected or blocked by `Guards.tsx` **before** React mounts the lazy component or fetches any `/admin/*` JS chunk. Also wrap `<EventsCalendar>`'s `<Suspense>` in `EventsDiscoveryPage.tsx:388` with `<ChunkErrorBoundary>`.

### 4.2. `ChunkErrorBoundary` (`frontend/src/components/layout/ChunkErrorBoundary.tsx`) & `vite:preloadError`

- Because `config/production.yaml:59-67` configures Loco's `static` fallback to `frontend/dist/index.html`, requesting a stale hashed chunk (`/assets/*-<oldhash>.js`) across a rollout returns `text/html` (`MIME` error) or triggers Vite 8's `vite:preloadError` window event.
- Register a `window.addEventListener('vite:preloadError', ...)` listener in `lazyRoute.ts` alongside the `<ChunkErrorBoundary>` class boundary catching dynamic `import()` / CSS preload failures (`Failed to fetch dynamically imported module`, `Importing a module script failed`, `not a valid JavaScript MIME type`, `Unable to preload CSS`, `ChunkLoadError`).
- **Stale-deploy single auto-reload:** On a chunk-load error, check `sessionStorage.getItem('fcaj:chunk_reload:' + pathname)` (wrapped in `try/catch` for restricted storage). If unset, set `'1'` and call `window.location.reload()` once to pick up the new `index.html` manifest; clear the key once routes render cleanly.
- **Offline / second-failure fallback UI:** Renders an accessible Vietnamese `<Card>` + `<Alert tone="destructive" title="Không thể tải trang">` with a `"Tải lại trang"` `<Button>` and `"Quay lại Sự kiện"` `<Link to="/events">`, using existing CSS classes only (`0` inline styles). Resets automatically when `resetKey` (`location.pathname`) changes.

### 4.3. GitHub Actions CI drift verification (`.github/workflows/ci.yaml`)

In `.github/workflows/ci.yaml` inside the `clippy` job (right after `cargo clippy --workspace --all-targets -- -D warnings`, reusing the warmed Rust 1.95.0 cache with zero Docker service overhead):
```yaml
      - name: Verify generated TypeScript API contracts
        run: |
          cargo test export_bindings
          git diff --exit-code -- frontend/src/types/generated
          test -z "$(git status --porcelain -- frontend/src/types/generated)"
```
*(Both modified tracked files AND uncommitted newly generated `.ts` files fail CI immediately; `frontend` job then runs `npm run build` (`tsc -b && vite build`) against those exact generated bindings.)*

---

## 5. File and interface map

| File | Planned change |
|---|---|
| `Cargo.toml`, `Cargo.lock`, `.cargo/config.toml` (new), `.gitattributes` | Enable `uuid-impl` on `ts-rs = "12"` (binding to existing locked `uuid 1.29.2`), set `TS_RS_EXPORT_DIR = { value = "frontend/src/types/generated", relative = true }`, enforce `eol=lf` on `frontend/src/types/generated/*.ts`. |
| `src/views/{common,auth,users,admin,events,notifications,registrations,speaker_submissions,waitlist,tickets,check_ins,feedback}.rs` | Derive `ts_rs::TS` across all 89 response structs (`PageMeta` + `#[ts(as = "PageMeta")]`, `#[ts(type = "number")]` / `"number \| null"` on all 54 `i64`/`u64`/`usize` fields, closed literal union annotations, `Debug` omitted on `TicketView` & `CheckInResponseView`). |
| `tests/ts_bindings.rs` (new) | Sequential `export_bindings` test exporting all views, asserting `0` `bigint` tokens, `0` orphan `.ts` files, LF endings, and generating `frontend/src/types/generated/index.ts`. |
| `frontend/src/types/generated/*.ts` (generated) & `frontend/eslint.config.js` | Machine-generated `ts-rs` contract files + barrel `index.ts`; ignore `src/types/generated` in ESLint while keeping `tsc -b` strict checking active. |
| `frontend/src/types/api.ts` | Re-export `./generated`, define backward-compatible type aliases and client request payload interfaces, and export `isActiveAttendeeParticipationStatus`. |
| `frontend/src/pages/admin/{AdminNotificationsPage,AdminEventsPage,AdminEventDetailPage,AdminReviewQueuePage,AdminCheckInPage}.tsx`, `frontend/src/pages/me/ApplyToSpeakPage.tsx`, `frontend/src/components/feedback/EventFeedbackPanel.tsx`, `frontend/src/lib/submissionFilesApi.ts` | Fix all 6 verified contract/UI drift bugs (`AdminEmailView`, `NotificationSummaryView`, `AdminEventSummaryView`/`AdminEventView` + waitlist stat/filter, `AdminSpeakerSubmissionSummaryView.attendee_fallback` + `DownloadUrlView`, `AttendeeBrief.email`, `ApplyToSpeakPage` `'waitlisted'` guard) + strict test fixture alignment. |
| `frontend/src/lib/lazyRoute.ts` (new), `frontend/src/components/layout/ChunkErrorBoundary.tsx` (new), `frontend/src/App.tsx`, `frontend/src/pages/public/EventsDiscoveryPage.tsx` | Typed `lazyNamed` helper, CSP-safe `ChunkErrorBoundary` with single-reload guard, lazy-loading of 24 `/admin/*`, QR, and secondary `/me/*` routes inside auth guards. |
| `frontend/src/components/__tests__/ContractsAndBundleSplitting.test.tsx` (new) & `.github/workflows/ci.yaml` | Vitest suite covering all 6 drift fixes, lazy route Suspense/guard behavior, and `ChunkErrorBoundary` recovery + CI drift check step. |

---

## 6. Implementation tasks

### Task 1: Enable `ts-rs` 12 across all 12 `src/views/*.rs` modules & `tests/ts_bindings.rs`

**Files:**
- Create: `.cargo/config.toml`, `tests/ts_bindings.rs`, `frontend/src/types/generated/*.ts`
- Modify: `Cargo.toml`, `.gitattributes`, `src/views/{common,auth,users,admin,events,notifications,registrations,speaker_submissions,waitlist,tickets,check_ins,feedback}.rs`

- [ ] **Step 1: Write failing contract export & invariant test** in `tests/ts_bindings.rs` (`export_bindings`) asserting that all 12 view modules export cleanly to `frontend/src/types/generated/`, `AdminEmailView.ts` contains `event: EmailEventView | null`, `last_error_code: string | null`, and `failed_at: string | null` (and NOT `user_id` or `next_retry_at`), `NotificationSummaryView.ts` types `fanout_cursor: number | null`, `AdminEventSummaryView.ts` & `AdminEventView.ts` include `waitlisted_count: number` and `pending_application_count: number`, zero generated `.ts` files contain `bigint`, and zero orphan `.ts` files exist.
- [ ] **Step 2: Configure `Cargo.toml` (`uuid-impl`), `.cargo/config.toml` (`TS_RS_EXPORT_DIR`), `.gitattributes` (`eol=lf`), and `#[derive(TS)]` annotations** across all 12 files in `src/views/*.rs` (preserving omitted `Debug` on `TicketView` and `CheckInResponseView`).
- [ ] **Step 3: Run `cargo test export_bindings` and `cargo clippy --workspace --all-targets -- -D warnings`** and verify all generated `.ts` files + `index.ts` are written cleanly with zero `bigint` occurrences.

### Task 2: Rewire `frontend/src/types/api.ts` barrel & fix the 6 verified UI/contract drift bugs

**Files:**
- Modify: `frontend/eslint.config.js`, `frontend/src/types/api.ts`, `frontend/src/lib/submissionFilesApi.ts`, `frontend/src/components/feedback/EventFeedbackPanel.tsx`, `frontend/src/pages/admin/{AdminNotificationsPage,AdminEventsPage,AdminEventDetailPage,AdminReviewQueuePage,AdminCheckInPage}.tsx`, `frontend/src/pages/me/ApplyToSpeakPage.tsx` (+ any strict mock fixtures in `frontend/src/**/__tests__/*.test.{ts,tsx}`)
- Create: `frontend/src/components/__tests__/ContractsAndBundleSplitting.test.tsx`

- [ ] **Step 1: Rewire `frontend/src/types/api.ts` to re-export `./generated`** + compatibility aliases + request payloads, ignore `src/types/generated` in `frontend/eslint.config.js`, and write failing Vitest tests in `ContractsAndBundleSplitting.test.tsx` covering:
  1. `AdminNotificationsPage` rendering `row.event.title` link, `row.last_error_code`, and `row.failed_at`.
  2. `AdminEventsPage` rendering `ev.waitlisted_count` badge alongside `ev.pending_application_count`.
  3. `AdminEventDetailPage` rendering the `"Danh sách chờ"` stat card, `<option value="waitlisted">Danh sách chờ</option>` attendee filter, `AdminEventView` counts after `publish`/`cancel`, and `null`-safe attendee email.
  4. `AdminReviewQueuePage` / `AdminEventDetailPage` rendering `sub.attendee_fallback` badges on speaker queue rows.
  5. `ApplyToSpeakPage` blocking `participation.status === 'waitlisted'` with the Vietnamese leave-waitlist callout before form entry.
- [ ] **Step 2: Implement the 6 UI drift fixes** and align any partial mock fixtures flagged by `tsc -b`.
- [ ] **Step 3: Run `npm.cmd --prefix frontend run lint`, `npm.cmd --prefix frontend test`, and `npm.cmd --prefix frontend run build`** and verify `tsc -b` passes with zero errors.

### Task 3: Route-level `React.lazy()` code splitting, `ChunkErrorBoundary`, and CI gate

**Files:**
- Create: `frontend/src/lib/lazyRoute.ts`, `frontend/src/components/layout/ChunkErrorBoundary.tsx`
- Modify: `frontend/src/App.tsx`, `frontend/src/pages/public/EventsDiscoveryPage.tsx`, `frontend/src/components/__tests__/ContractsAndBundleSplitting.test.tsx`, `.github/workflows/ci.yaml`

- [ ] **Step 1: Write failing Vitest tests** in `ContractsAndBundleSplitting.test.tsx` asserting:
  1. Unauthenticated access to `/admin/events` redirects to `/login` via `RequireAdmin` without mounting the lazy Admin page; non-admin access renders `"Không có quyền truy cập"`; authenticated Admin resolves `<Suspense>` and renders the lazy route.
  2. `ChunkErrorBoundary` triggers `window.location.reload()` at most once per pathname via `sessionStorage` on a simulated `TypeError('Failed to fetch dynamically imported module')`, renders the CSP-compliant Vietnamese recovery card (`0` `[style]` attributes) when already reloaded, and resets cleanly on route navigation.
- [ ] **Step 2: Implement `lazyNamed`, `ChunkErrorBoundary`, lazy route definitions in `App.tsx` (keeping `EventsDiscoveryPage`, `EventDetailPage`, `LoginPage`, `RegisterPage`, and `NotFoundPage` eager), wrap `EventsCalendar` in `EventsDiscoveryPage.tsx`, and add the `export_bindings` + `git diff` / `git status --porcelain` step in `.github/workflows/ci.yaml`.**
- [ ] **Step 3: Run full verification gates and inspect Vite build output** (confirming `dist/assets/index-*.js` no longer bundles `Admin*Page`, `qrcode.react`, `qr-scanner`, or `@fullcalendar`):
  - `cargo fmt --all -- --check`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo test`
  - `git diff --exit-code -- frontend/src/types/generated`
  - `npm.cmd --prefix frontend run lint`
  - `npm.cmd --prefix frontend test`
  - `npm.cmd --prefix frontend run build`

---

## 7. Completion criteria & review questions for user

Before authorizing implementation, please confirm if these details look right:

1. **Zero new API IDs & zero schema migrations:** Fixes `AdminEventDetailPage`'s initial waitlist/pending visibility using existing `API-36` (`AttendeeSummaryView.waitlisted` / `pending`) and `API-34`/`35` (`AdminEventView`) rather than introducing a new `GET /api/v1/admin/events/{event_id}` endpoint. Keep zero new endpoints, or would you prefer adding a dedicated `GET /api/v1/admin/events/{event_id}` later?
2. **Committed `frontend/src/types/generated/` with CI drift gate:** Commits generated `.ts` files to Git so `frontend` CI (`npm ci && npm run build`) stays fast without needing Cargo inside the Node job, while the `clippy` Rust job enforces `cargo test export_bindings` + `git diff --exit-code` + `git status --porcelain`. Confirm?
3. **Eager vs. lazy route boundary (`App.tsx`):** Keeps `/events`, `/events/:eventId`, `/login`, `/register`, and `404` eager for instant first paint, while splitting all 13 `/admin/*` screens, `MyTicketPage` (`qrcode.react`), and secondary `/me/*` + token screens into on-demand chunks with a single-reload stale-deploy guard. Confirm?
