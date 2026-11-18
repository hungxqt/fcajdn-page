# One-Click Event Cloning Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.
>
> **Execution boundary:** This document is a plan only. Do not implement code, run migrations, install dependencies, commit, or deploy until the user reviews this plan and explicitly authorizes execution. Resolve available equivalents of the template's skill names when implementation is requested. Do not modify `docs/SYSTEM_DESIGN.md`, `install.ps1`, or `docs/superpowers/plans/2026-11-17-ticket-check-in.md` during planning.

**Goal:** Eliminate repetitive 13-field form entry for recurring community events by letting Admins clone any existing event (`draft`, `published`, `completed`, or `cancelled`) into a clean `draft` in one click—automatically preserving event duration, shifting all relative deadline offsets around the new `starts_at`, resetting counters/lifecycle state, and landing the organizer directly on `/admin/events/:newEventId/edit` for final review before publishing.

**Architecture:**
1. **Model-Centric Clone Builder (`src/models/events.rs`):** Add pure domain helpers on `events::Model` (`default_clone_title` and `build_cloned_draft`) that compute Unicode-scalar-safe `"<source.title> (Bản sao)"` titles capped at `TITLE_MAX` (`200` chars), preserve `duration = source.ends_at - source.starts_at` when `ends_at` is omitted, shift all four optional deadlines (`registration_closes_at`, `cancellation_deadline`, `speaker_application_closes_at`, `speaker_materials_closes_at`) by their original lead-time offset (`offset = source.starts_at - source_deadline`) clamped within DB `CHECK` bounds, and construct a fresh `draft` `events::ActiveModel` with zeroed counters and cleared lifecycle timestamps in a single `INSERT`.
2. **Transactional Clone Endpoint (`API-91`, `POST /api/v1/admin/events/{event_id}/clone`):** Add a thin `RequireAdmin` route in `src/controllers/admin_events.rs` delegating to `services::events::clone_event`, which runs inside `begin_locking_tx` following the global lock order (`events FOR UPDATE` → `users FOR SHARE` via `lock_and_guard`), inserts only the new `events` row (copying zero participations, tickets, banners, feedback, or outbox rows), and returns `201 Created` (`Location: /api/v1/admin/events/{pid}`) with `AdminEventView`.
3. **Admin SPA Clone Flow (`CloneEventModal.tsx`):** Provide a lightweight `"Nhân bản sự kiện"` (`Copy` icon) button + modal on `AdminEventDetailPage.tsx` and a `"Nhân bản"` row action on `AdminEventsPage.tsx` across all event statuses. Pre-fill the truncated-safe `"<source.title> (Bản sao)"` title and a suggested future `starts_at` in the source event's `timezone` (`toDatetimeLocalValue`), submit `POST /api/v1/admin/events/{id}/clone`, and navigate to `/admin/events/${cloned.id}/edit`.

**Tech Stack:** Existing Rust 1.95.0, Loco 1.3.1, Axum 0.8, SeaORM 2.0, PostgreSQL 17, `chrono` 0.4, `chrono-tz` 0.10.4, `validator` 0.20, React 19, TypeScript 5.9, Vite, Vitest and Testing Library. Zero schema migrations, zero new Rust crates, zero new npm packages.

**Spec:** Finding 9 in `docs/superpowers/2026-11-17-feature-recommendations.md` and sections 1–6 below. Baseline references: `src/controllers/admin_events.rs`, `src/services/events.rs`, `src/models/events.rs`, `src/views/events.rs`, `migration/src/m20261220_000001_events.rs`, `migration/src/m20261301_000001_event_participations.rs`, `AGENTS.md`, `.claude/skills/loco/SKILL.md`, and `.claude/skills/loco/doctrine.md`. All new contracts in this document are **Proposed / Pending review**.

---

## Global constraints

- Follow `AGENTS.md`, `.claude/skills/loco/SKILL.md`, and `.claude/skills/loco/doctrine.md`.
- **“Generate, then edit.”** Because `API-91` extends the existing `events` model (`src/models/events.rs`), `events` service (`src/services/events.rs`), and `admin_events` controller (`src/controllers/admin_events.rs`) with **zero** new tables, controllers, workers, or tasks, no `cargo loco generate` scaffolding or `cargo loco db entities` regeneration is needed. Never hand-edit `src/models/_entities/`, never modify applied migrations, and leave `deploy/postgres/harden.sql` and `App::truncate` in `src/app.rs` unchanged.
- **“Use the batteries.”** Reuse `RequireAdmin`, `ValidJson`, `single_line_nonempty_opt`, `clean_single_line`, `begin_locking_tx`, `lock_and_guard`, `LocationInput::normalized`, `ActiveModelBehavior::before_save` (`Uuid::new_v4()` `pid` minting), and `AdminEventView::new`. Add zero Rust crates and zero npm packages.
- **“Fat model, slim controller.”** Place pure title truncation, duration calculation, deadline offset shifting, and `ActiveModel` draft construction on `impl crate::models::events::Model` (`src/models/events.rs`); keep transaction/lock orchestration in `src/services/events.rs::clone_event`; keep `src/controllers/admin_events.rs::clone_event` to DTO parsing and `201 Created` JSON rendering.
- **Global lock ordering & authorization precedence (`docs/SYSTEM_DESIGN.md` §5.6 & Invariant `I1`):**
  1. Inside `begin_locking_tx(&ctx.db)` (`SET LOCAL lock_timeout = '3s'`), call `lock_and_guard(&tx, actor, source_pid)` so locks are acquired strictly in `events FOR UPDATE` → `users FOR SHARE` (ascending `id`) order—preventing `40P01` deadlocks against concurrent `admin_users` or `events::{update,delete}` transactions.
  2. Policy and existence checks (`404 not_found` on unknown/malformed `event_id`, `401`/`403` on revoked/suspended/non-admin actors) execute **before** `400 validation_failed` payload checks, matching `events::{update,delete,publish,cancel}`.
- **Clean draft & zero side-effect hard invariants:**
  1. The cloned row **must** insert in a single atomic SQL `INSERT` with `status = 'draft'`, `registered_count = 0`, `approved_speaker_count = 0`, `published_at = None`, `cancelled_at = None`, `cancellation_reason = None`, `completed_at = None`, `speaker_id = None`, `created_by = actor.id`, and `..Default::default()` (so any additive default columns from sibling plans such as `schedule_revision` or `banner_version` initialize cleanly to `0`).
  2. Cloning **never** copies or creates rows in `event_participations`, `attendee_applications`, `speaker_submissions`, `speaker_submission_files`, `speaker_submission_fallbacks`, `event_tickets`, `event_check_ins`, `outbox_events`, `email_notifications`, `event_banners`, or feedback tables.
- **Concurrent workspace file note:** Re-read `src/controllers/admin_events.rs`, `src/services/events.rs`, `tests/requests/mod.rs`, and `frontend/src/pages/admin/AdminEventDetailPage.tsx` immediately before editing so uncommitted `ticket-check-in` (`API-70..72`) changes remain intact.
- Future verification commands before completion: `cargo fmt --all`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `npm.cmd --prefix frontend run lint`, `npm.cmd --prefix frontend test`, and `npm.cmd --prefix frontend run build`.

---

## 1. Verified baseline and scope

Inspected on 2026-11-17. Recheck before implementation.

| Existing file | Relevant current behavior |
|---|---|
| `migration/src/m20261220_000001_events.rs` (lines 15–58) | Defines `events` (`title varchar(200)`, `description text`, `starts_at`, `ends_at`, `timezone`, `location_*`, `capacity`, `registered_count`, `created_by bigint NOT NULL`, lifecycle timestamps) with `ck_events_time_range (ends_at > starts_at)`, `ck_events_capacity (1..=100000)`, `ck_events_location_fields`, and `ck_events_status_timestamps (status = 'draft' AND published_at IS NULL ...)`. |
| `migration/src/m20261301_000001_event_participations.rs` (lines 17–33) | Adds `speaker_applications_enabled`, `speaker_application_closes_at`, `speaker_materials_closes_at`, `max_speakers`, `approved_speaker_count`; drops `ck_events_speaker_required`; enforces `ck_events_deadlines` requiring **all four** optional deadlines (`registration_closes_at`, `cancellation_deadline`, `speaker_application_closes_at`, `speaker_materials_closes_at`) to be `NULL` or `<= starts_at`, plus `ck_events_speaker_limit` (`1..=1000`) and `ck_events_approved_speaker_count_range`. |
| `src/models/events.rs` (lines 251–374) & `src/models/_entities/events.rs` | `ActiveModelBehavior::before_save` automatically assigns `this.pid = ActiveValue::Set(Uuid::new_v4())` on `insert == true`; `Model::find_by_pid_for_update` locks `events` row exclusively before `users`. |
| `src/controllers/events.rs` (lines 31–32) & `src/controllers/admin_events.rs` (lines 43–45, 248–327, 457–468) | `TITLE_MIN = 3`, `TITLE_MAX = 200`, `DESCRIPTION_MAX = 20_000`, `CAPACITY_MIN = 1`, `CAPACITY_MAX = 100_000`. Note: `admin_events::create` (`API-31`) currently performs two transactions (`events::create` + `events::update`) when speaker fields are present and returns `201` + `Location: /api/v1/admin/events/{pid}` + `AdminEventView::new(&event, 0, 0, false)`. |
| `src/services/events.rs` (lines 108–327, 398–442, 562–620) | `lock_and_guard` enforces `events FOR UPDATE` → `users FOR SHARE` + `policies::can_manage_events`; `FieldErrors` + `AppError::ValidationFailed` map validation errors to `400 validation_failed` (`src/errors.rs:153-155`); `publish_tx` checks `starts_in_past` and `registration_closes_in_past` only when publishing (`API-34`). |
| `src/extractors/valid_json.rs` (lines 214–275) | `clean_single_line` and `single_line_nonempty_opt` strip control chars, trim whitespace, reject `\0` with `400 validation_failed` (`contains_nul`), and collapse blank strings to `None`. |
| `src/views/events.rs` (lines 89–300) | `EventSummaryView` already exposes `id`, `title`, `status`, `starts_at`, `ends_at`, and `timezone`; `AdminEventView` flattens `EventView` with `pending_application_count` and `waitlisted_count`. |
| `frontend/src/lib/format.ts` (lines 15, 70–121) | `DEFAULT_DISPLAY_TIME_ZONE = 'Asia/Ho_Chi_Minh'`; `toDatetimeLocalValue` and `toIsoUtcOrNull` convert between RFC 3339 instants and IANA-zoned `datetime-local` strings with strict DST gap/overlap detection. |
| `frontend/src/pages/admin/{AdminEventsPage,AdminEventDetailPage,AdminEventFormPage}.tsx` | `AdminEventsPage` lists all events without a clone action; `AdminEventDetailPage` renders lifecycle modals (`<Modal>`) without a clone button; `AdminEventFormPage` loads `/admin/events/:eventId/edit` (note: line 107 currently caps client-side `description` at `10000` instead of backend `DESCRIPTION_MAX = 20_000`). |

### Proposed product defaults (for user review)

1. **Assigned API ID (`API-91`):** Following `API-01..69` (`main`), `API-70..72` (`ticket-check-in`), `API-73..83` (Wave 1 Plans 2–5), `API-84..86` (Plan 7), and `API-87..90` (Plan 8), this plan uses **`API-91`** (`POST /api/v1/admin/events/{event_id}/clone`).
2. **Cloneable from any event status (`draft`, `published`, `completed`, `cancelled`):** Organizers most often clone last month's `completed` meetup, an active `published` series template, a `draft` template, or a `cancelled` event being rescheduled. No status on the source event is blocked.
3. **Truncated-safe default title (`"<base> (Bản sao)"` within `3..=200` chars):** Omitting or leaving `title` blank appends `" (Bản sao)"` (`10` Unicode scalar values). When `source.title` is already `191..=200` chars (or repeatedly cloned), `base` is truncated on Unicode scalar boundaries to `190` chars (`trim_end()`) before appending `" (Bản sao)"` so `3..=200` and PostgreSQL `varchar(200)` **never** overflow.
4. **Future `starts_at` requirement + draft-tolerant shifted deadlines:**
   - `starts_at` on `API-91` must be in the future (`> Utc::now()`, matching `API-31` `events::create` with `400 validation_failed` `starts_in_past`).
   - Shifted optional deadlines (`new_starts_at - (source.starts_at - source_deadline)`) may land before `Utc::now()` if an Admin clones an event with a 14-day lead-time deadline into a date 5 days from now: `API-91` **allows** saving the `draft` (since `ck_events_deadlines` only requires `<= starts_at`), and redirects to `/admin/events/:id/edit` where the organizer can inspect/adjust deadlines before `API-34` (`publish`) enforces `registration_closes_in_past`.
5. **Smart recurring `starts_at` pre-fill in the Admin modal:** `CloneEventModal` advances `source.starts_at` forward in whole 7-day increments until strictly after `now + 1 hour` while preserving the source event's local `HH:mm` wall-clock time in `source.timezone` (`toDatetimeLocalValue`), keeping the same weekday and start hour by default.

---

## 2. Domain & timestamp-shifting contract

### 2.1. Safe default title generation & 200-char boundary handling (`src/models/events.rs`)

- Constants:
  - `TITLE_MIN = 3`, `TITLE_MAX = 200` (`src/controllers/events.rs:31-32`, matching `events.title varchar(200)`).
  - `pub const CLONE_TITLE_SUFFIX: &str = " (Bản sao)";` — **10 Unicode scalar values** (`chars().count() == 10`; `12` UTF-8 bytes due to `'ả'`).
  - `const MAX_CLONE_BASE_CHARS: usize = (TITLE_MAX as usize) - 10;` (`190` Unicode scalar values).
- Algorithm (`events::Model::default_clone_title(&self) -> String`):
  ```rust
  pub const CLONE_TITLE_SUFFIX: &str = " (Bản sao)";

  pub fn default_clone_title_from(source_title: &str) -> String {
      let cleaned = crate::extractors::valid_json::clean_single_line(source_title)
          .unwrap_or_else(|_| source_title.trim().to_string());
      let suffix_chars = CLONE_TITLE_SUFFIX.chars().count(); // 10
      let max_base_chars = (crate::controllers::events::TITLE_MAX as usize)
          .saturating_sub(suffix_chars); // 190
      let base: String = cleaned
          .chars()
          .take(max_base_chars)
          .collect::<String>()
          .trim_end()
          .to_string();
      if base.is_empty() {
          "Bản sao sự kiện".to_string()
      } else {
          format!("{base}{CLONE_TITLE_SUFFIX}")
      }
  }
  ```
- Edge-case guarantees:
  1. **Multi-byte Vietnamese safety:** Truncates via `.chars().take(190)` (never byte-index slicing `&s[..190]`), eliminating UTF-8 char-boundary panics on accented Vietnamese letters (`'ệ'`, `'ự'`, `'ắ'`, `'đ'`).
  2. **195–200 char source titles & repeated clones:** A `195`-char or `200`-char `source.title` truncates cleanly to `<= 190` base chars + `10`-char suffix = `<= 200` chars (`>= 10 >= TITLE_MIN`), satisfying both `validator` and PostgreSQL `varchar(200)`.
  3. **Trailing space hygiene:** `.trim_end()` after `.take(190)` prevents awkward double spaces (`"foo  (Bản sao)"`) if character `190` happened to be a space.

### 2.2. Duration preservation & custom `ends_at` validation

Let `source_start = source.starts_at.to_utc()` and `source_end = source.ends_at.to_utc()`.
1. **Future start check:** Validate `new_starts_at > now` (`Utc::now()`); otherwise record field error `("starts_at", "starts_in_past", "Thời gian bắt đầu phải ở tương lai.")`.
2. **Duration preservation (`ends_at` omitted / `None`):**
   - By `ck_events_time_range` (`ends_at > starts_at`), `source_duration = source_end - source_start` is strictly positive (`> TimeDelta::zero()`; guard `source_duration <= TimeDelta::zero()` with `AppError::Internal` defensively).
   - Compute `new_ends_at = new_starts_at.checked_add_signed(source_duration)` (returning `400 validation_failed` `timestamp_overflow` on overflow). Because `source_duration > 0`, `new_ends_at > new_starts_at` holds automatically.
3. **Explicit custom `ends_at` (`Some(custom_ends_at)`):**
   - Validate `custom_ends_at > new_starts_at`; if `custom_ends_at <= new_starts_at`, record `("ends_at", "after_starts_at", "Thời gian kết thúc phải sau thời gian bắt đầu.")` (identical to `check_times` in `src/services/events.rs:137-143`).

### 2.3. Relative deadline offset shifting & PostgreSQL `CHECK` safety

- **Verified DB & service rules:**
  - In `migration/src/m20261301_000001_event_participations.rs:25-29`:
    ```sql
    CONSTRAINT ck_events_deadlines CHECK (
      (registration_closes_at IS NULL OR registration_closes_at <= starts_at)
      AND (cancellation_deadline IS NULL OR cancellation_deadline <= starts_at)
      AND (speaker_application_closes_at IS NULL OR speaker_application_closes_at <= starts_at)
      AND (speaker_materials_closes_at IS NULL OR speaker_materials_closes_at <= starts_at))
    ```
  - In `src/services/events.rs:144-157, 418-430` and `src/controllers/admin_events.rs:255-275`, all four deadlines are validated `<= starts_at`.
- **Offset-shifting formula (applied independently to each of the 4 optional deadlines when `Some(source_dl)`):**
  1. Compute `offset = source_start - source_dl.to_utc()` (`chrono::TimeDelta`).
     - When `source_dl` was before `source_start` (e.g., `48h` before start), `offset = +48h`, and `raw_shifted = new_starts_at - offset` places the new deadline `48h` before `new_starts_at`.
     - Note: if a future schema revision ever permits `speaker_materials_closes_at` after `starts_at` (up to `ends_at`), `offset` becomes negative (`source_start - source_dl < 0`), so `new_starts_at - offset` naturally places `raw_shifted` after `new_starts_at` by the exact same post-start delta!
  2. **Constraint-safe clamping:**
     - For `registration_closes_at`, `cancellation_deadline`, and `speaker_application_closes_at`: clamp `new_dl = raw_shifted.min(new_starts_at)`.
     - For `speaker_materials_closes_at`: under the current `ck_events_deadlines` (`speaker_materials_closes_at <= starts_at`) and `ends_at > starts_at`, clamp `new_dl = raw_shifted.min(new_starts_at).min(new_ends_at)` (note: if a future migration relaxes `speaker_materials_closes_at <= ends_at`, clamping to `<= new_ends_at` also guarantees a shortened custom `ends_at` can never violate DB `CHECK` constraints).
     - Uses `checked_sub_signed(offset)` so extreme timestamp inputs return a clean `400 validation_failed` rather than panicking.
  3. **UTC duration determinism across timezones:** Computing `offset` in UTC preserves exact lead-time durations (`24h`, `72h`, `7d`) unambiguously without failing on DST spring-forward gaps or fall-back overlaps; for `Asia/Ho_Chi_Minh` (fixed `UTC+07:00`, no DST), UTC offset shifting and wall-clock offset shifting are identical.

### 2.4. Clean draft field mapping & zero side-effect isolation

| `events` column | Cloned `ActiveModel` value | Rationale / Constraint |
|---|---|---|
| `id` | `NotSet` (DB identity) | Fresh primary key. |
| `pid` | Minted via `before_save` (`Uuid::new_v4()`) | Unique `uq_events_pid`, distinct from `source.pid`. |
| `title` | `Set(custom_title.unwrap_or_else(|| source.default_clone_title()))` | Validated `3..=200` single-line chars. |
| `description` | `Set(source.description.clone())` | Preserves full Markdown/plain-text description (`1..=20000` chars). |
| `starts_at` | `Set(new_starts_at.fixed_offset())` | Required future timestamp (`> Utc::now()`). |
| `ends_at` | `Set(new_ends_at.fixed_offset())` | Preserved duration or validated custom `ends_at > new_starts_at`. |
| `timezone` | `Set(source.timezone.clone())` | Preserves source IANA timezone (e.g. `Asia/Ho_Chi_Minh`). |
| `location_type`, `venue_name`, `venue_address`, `online_url` | Normalized via `LocationInput::normalized()` & checked via `check_location` | Satisfies `ck_events_location_type` & `ck_events_location_fields`. |
| `capacity` | `Set(source.capacity)` | Preserves seat cap (`1..=100000`, `ck_events_capacity`). |
| `registered_count` | **`Set(0)`** | Reset; satisfies `ck_events_registered_count_range`. |
| `registration_closes_at` | `Set(shifted_reg_closes.map(DateTime::fixed_offset))` | Shifted by relative offset; `<= new_starts_at`. |
| `cancellation_deadline` | `Set(shifted_cancel_dl.map(DateTime::fixed_offset))` | Shifted by relative offset; `<= new_starts_at`. |
| `speaker_applications_enabled` | `Set(source.speaker_applications_enabled)` | Preserves CFS toggle in the **same** single `INSERT`. |
| `speaker_application_closes_at` | `Set(shifted_spk_closes.map(DateTime::fixed_offset))` | Shifted by relative offset; `<= new_starts_at`. |
| `speaker_materials_closes_at` | `Set(shifted_mat_closes.map(DateTime::fixed_offset))` | Shifted by relative offset; clamped `<= new_starts_at` (& `<= new_ends_at`). |
| `max_speakers` | `Set(source.max_speakers)` | Preserves speaker quota (`NULL` or `1..=1000`, `ck_events_speaker_limit`). |
| `approved_speaker_count` | **`Set(0)`** | Reset; satisfies `ck_events_approved_speaker_count_range`. |
| `speaker_id` | **`Set(None)`** | Legacy v1.2 column never carried onto new v1.3+ drafts. |
| `created_by` | **`Set(actor.id)`** | Records the Admin performing the clone (`users.id` FK). |
| `status` | **`Set("draft".to_string())`** | Always starts as a private `draft`. |
| `published_at`, `cancelled_at`, `cancellation_reason`, `completed_at` | **`Set(None)`** for all four | Satisfies `ck_events_status_timestamps` even when cloning `published`, `completed`, or `cancelled` events. |
| `..Default::default()` | DB defaults (`created_at`, `updated_at`, plus any sibling Wave 1/2 columns) | Zero merge friction with `schedule_revision` or `banner_version`. |

### 2.5. Source status eligibility & lock-order contract (`src/services/events.rs`)

1. `pub async fn clone_event(ctx: &AppContext, actor: &Actor, source_pid: &str, input: CloneEventInput) -> Result<Model, AppError>`:
   - Open transaction via `let tx = begin_locking_tx(&ctx.db).await?;`.
   - Call `let g = lock_and_guard(&tx, actor, source_pid).await?;` (locks `events FOR UPDATE` by `source_pid`, then locks `actor` in `users FOR SHARE`, and verifies `policies::can_manage_events(role, status)`).
   - Do **not** restrict `g.status`: `EventStatus::{Draft, Published, Completed, Cancelled}` are all valid clone sources.
   - Build and validate the cloned `ActiveModel` via `g.event.build_cloned_draft(actor.id, input, Utc::now())?` (checking `starts_at > now`, `ends_at > starts_at`, location invariants, and shifted deadlines).
   - `let cloned = active_model.insert(&tx).await?;` → `tx.commit().await?;`.
   - Emit structured audit log: `tracing::info!(source_event_pid = %g.event.pid, cloned_event_pid = %cloned.pid, actor_pid = %actor.pid, "event cloned");`.

---

## 3. API contract (`API-91`)

### 3.1. Endpoint summary

| ID | Method & Path | Auth | Request Body | Success Response | Error Responses |
|---|---|---|---|---|---|
| **`API-91`** | `POST /api/v1/admin/events/{event_id}/clone` | `RequireAdmin` | `ValidJson<CloneEventParams>` (`{ title?, starts_at, ends_at? }`) | `201 Created` + `Location: /api/v1/admin/events/{cloned.pid}` + `AdminEventView` (`pending_application_count = 0`, `waitlisted_count = 0`) | `400 invalid_request` (malformed JSON / wrong types), `400 validation_failed` (`title` length or `contains_nul`, `starts_at` `starts_in_past`, `ends_at` `after_starts_at`), `401 unauthorized`, `403 account_suspended` / `forbidden`, `404 not_found` (invalid UUID or unknown `event_id`), `503 service_unavailable` (`55P03` lock timeout). |

### 3.2. Request DTO (`src/controllers/admin_events.rs`)

```rust
#[derive(Debug, Deserialize, Validate)]
pub struct CloneEventParams {
    #[serde(default, deserialize_with = "single_line_nonempty_opt")]
    #[validate(length(
        min = TITLE_MIN,
        max = TITLE_MAX,
        message = "Tiêu đề phải từ 3 đến 200 ký tự."
    ))]
    pub title: Option<String>,
    pub starts_at: DateTime<FixedOffset>,
    #[serde(default)]
    pub ends_at: Option<DateTime<FixedOffset>>,
}
```

- When `title` is omitted, `null`, `""`, or whitespace/control-chars-only, `single_line_nonempty_opt` yields `None`, which passes `#[validate(length(...))]` and falls back to `source.default_clone_title()`.
- When `title` is non-empty after trimming/cleaning and has `< 3` or `> 200` Unicode scalar values, `ValidJson` returns `400 validation_failed` with `errors.title[0].code = "length"`.
- Route registration in `src/controllers/admin_events.rs::routes()`:
  ```rust
  .add("/{event_id}/clone", post(clone_event))
  ```

---

## 4. Frontend UX contract

### 4.1. Reusable `CloneEventModal.tsx` (`frontend/src/components/admin/CloneEventModal.tsx`)

1. **Props & minimal source shape:**
   - Accepts `source: Pick<EventSummaryView, 'id' | 'title' | 'starts_at' | 'ends_at' | 'timezone'> | null`, `open: boolean`, `onClose: () => void`. Because `EventSummaryView` already carries these 5 fields, the exact same modal works on both `AdminEventDetailPage` (`EventView`) and `AdminEventsPage` (`EventSummaryView`) with zero extra GET requests.
2. **Formatting & default-suggestion helpers (`frontend/src/lib/format.ts`):**
   - `buildDefaultCloneTitle(sourceTitle: string): string`:
     - Strips control characters, trims whitespace, slices at most `190` Unicode code points (`Array.from(cleaned).slice(0, 190).join('').trimEnd()`, and further trims if UTF-16 `.length + 10 > 200`), and appends `' (Bản sao)'`.
   - `suggestClonedStartsAt(sourceStartsAt: string, timeZone = DEFAULT_DISPLAY_TIME_ZONE, nowMs = Date.now()): string`:
     - Parses `sourceStartsAt`; advances by whole weeks `k = Math.max(1, Math.ceil((nowMs + 3_600_000 - sourceMs) / (7 * 86_400_000)))` so the candidate date is at least 1 hour in the future on the same weekday.
     - Combines the candidate date's `YYYY-MM-DD` in `timeZone` with the `THH:mm(:ss)` wall time from `toDatetimeLocalValue(sourceStartsAt, timeZone)` and verifies uniqueness via `toIsoUtcOrNull(..., timeZone)` (falling back to `toDatetimeLocalValue(shiftedInstantIso, timeZone)` if the wall time lands in a rare DST gap).
   - `formatDurationLabel(startsAt: string, endsAt: string): string`:
     - Renders human-readable Vietnamese duration (e.g., `"2 giờ"`, `"2 giờ 30 phút"`, `"45 phút"`) for the modal helper text.
3. **Modal fields & submission flow:**
   - Uses existing `<Modal>` (`role="dialog"`, `aria-modal="true"`, Escape & backdrop-dismiss disabled while `submitting`).
   - **Tên sự kiện bản sao** (`TextInput`, id `clone-ev-title`): pre-filled with `buildDefaultCloneTitle(source.title)`, hint `"Để trống sẽ tự đặt tên kèm (Bản sao)."`.
   - **Thời gian bắt đầu mới** (`TextInput`, id `clone-ev-starts-at`, `type="datetime-local"`, `step="any"`, `required`): pre-filled with `suggestClonedStartsAt(source.starts_at, tz)`, hint `"Theo múi giờ sự kiện gốc (${tz})."`.
   - **Thời gian kết thúc mới (tùy chọn)** (`TextInput`, id `clone-ev-ends-at`, `type="datetime-local"`, `step="any"`): defaults to `''` with hint `"Để trống để giữ nguyên thời lượng gốc (${formatDurationLabel(source.starts_at, source.ends_at)}). Các mốc hạn đăng ký và diễn giả sẽ tự dịch chuyển tương ứng."`.
   - On submit: validates `startsAt` (`toIsoUtcOrNull(startsAt, tz)` and `> Date.now()`), optional `endsAt` (`> startsAt`), and optional `title` (`3..=200` chars when non-empty); calls `cloneAdminEvent(source.id, payload)` (`POST /api/v1/admin/events/${encodeURIComponent(source.id)}/clone`); on `201`, closes modal and calls `navigate(\`/admin/events/\${cloned.id}/edit\`)`.

### 4.2. Entry points on `AdminEventDetailPage.tsx` & `AdminEventsPage.tsx`

1. **`AdminEventDetailPage.tsx`:**
   - Add `<Button variant="outline" size="sm" onClick={() => setCloneOpen(true)}><Copy size={14} aria-hidden="true" /> Nhân bản sự kiện</Button>` in the top action bar (`lines 275–315`) unconditionally across `draft`, `published`, `completed`, and `cancelled` events.
   - Render `<CloneEventModal open={cloneOpen} source={event} onClose={() => setCloneOpen(false)} />`.
2. **`AdminEventsPage.tsx`:**
   - Add a `"Nhân bản"` button (`type="button"`, `className="btn btn-outline btn-sm"`, `<Copy size={13} aria-hidden="true" /> Nhân bản`) in the `Thao tác` cell (`lines 213–226`) for every event row (`draft`, `published`, `completed`, `cancelled`), opening `<CloneEventModal open={Boolean(cloneTarget)} source={cloneTarget} onClose={() => setCloneTarget(null)} />`.

### 4.3. `AdminEventFormPage.tsx` description limit alignment

- In `frontend/src/pages/admin/AdminEventFormPage.tsx:107-109`, align the client-side `description` maximum from `10000` to `20000` (`'Mô tả sự kiện cần từ 1 đến 20000 ký tự.'`) to match `DESCRIPTION_MAX = 20_000` in `src/controllers/admin_events.rs:43`, ensuring cloned events with `10,001..=20,000`-char descriptions can be edited and saved without a false client-side error.

---

## 5. File and interface map

| File | Planned change |
|---|---|
| `src/models/events.rs` | Add `CLONE_TITLE_SUFFIX`, `CloneEventInput`, `Model::default_clone_title_from`, `Model::default_clone_title`, and `Model::build_cloned_draft` (duration preservation, 4-deadline offset shifting + clamping, clean `draft` `ActiveModel` builder) with unit tests. |
| `src/services/events.rs` | Re-export `CloneEventInput`; add `pub async fn clone_event(ctx, actor, source_pid, input) -> Result<Model, AppError>` using `begin_locking_tx` + `lock_and_guard`. |
| `src/controllers/admin_events.rs` | Add `CloneEventParams`, `#[debug_handler] async fn clone_event` (`API-91`, `201 Created` + `Location` header + `AdminEventView`), and `.add("/{event_id}/clone", post(clone_event))` in `routes()`. |
| `tests/requests/event_cloning.rs` & `tests/requests/mod.rs` | Integration request suite covering `API-91` authz, all 4 source statuses, title truncation edge cases, duration preservation, custom `ends_at`, all 4 relative deadline shifts/clamps, counter/status resets, and zero copied participations/outbox rows. |
| `frontend/src/types/api.ts` & `frontend/src/lib/api.ts` | Add `CloneEventPayload` interface and `cloneAdminEvent(eventId, payload)` helper (`POST` with `retryOnTransient = false` default). |
| `frontend/src/lib/format.ts` & `frontend/src/lib/format.clone.test.ts` | Add `buildDefaultCloneTitle`, `suggestClonedStartsAt`, and `formatDurationLabel` + unit tests (195+ char Vietnamese titles, timezone wall-clock preservation, DST/past/future dates). |
| `frontend/src/components/admin/CloneEventModal.tsx` & `CloneEventModal.test.tsx` | Reusable accessible clone modal + Vitest tests (pre-fill, validation, `API-91` POST payload, error display, and `/admin/events/:id/edit` navigation). |
| `frontend/src/pages/admin/{AdminEventDetailPage,AdminEventsPage,AdminEventFormPage}.tsx` | Wire `"Nhân bản sự kiện"` / `"Nhân bản"` triggers + `CloneEventModal`; align `AdminEventFormPage` `description` max length to `20000`. |

---

## 6. Implementation tasks

### Task 1: Model clone helpers (`default_clone_title` & `build_cloned_draft`) in `src/models/events.rs`

**Files:**
- Modify: `src/models/events.rs`

- [ ] **Step 1: Write failing unit tests** inside `#[cfg(test)] mod tests` in `src/models/events.rs`:
  1. `default_clone_title_from` appends `" (Bản sao)"` on short ASCII/Vietnamese titles (`"FCAJ Sharing #12"` → `"FCAJ Sharing #12 (Bản sao)"`).
  2. `default_clone_title_from` safely truncates `190`-, `195`-, and `200`-char multi-byte Vietnamese titles (e.g. repeated `'ự'` / `'Đ'`) to `<= 200` Unicode scalar values without panicking and trims trailing whitespace before `" (Bản sao)"`.
  3. Repeatedly calling `default_clone_title_from` 10 times on a 185-char title never exceeds `200` chars.
  4. `build_cloned_draft` preserves `ends_at - starts_at` when `ends_at` is `None`, validates `custom_ends_at > new_starts_at` (`after_starts_at` error when `<=`), rejects `new_starts_at <= now` (`starts_in_past`), shifts all 4 optional deadlines by `source.starts_at - source_deadline` (clamping `speaker_materials_closes_at` to `<= new_starts_at` and `<= new_ends_at`), and resets `status = "draft"`, `registered_count = 0`, `approved_speaker_count = 0`, `published_at = None`, `cancelled_at = None`, `cancellation_reason = None`, `completed_at = None`, `speaker_id = None`.
- [ ] **Step 2: Implement `CLONE_TITLE_SUFFIX`, `CloneEventInput`, `default_clone_title_from`, `default_clone_title`, and `build_cloned_draft` on `events::Model`.**
- [ ] **Step 3: Run `cargo test --lib models::events`** and verify 100% green.

### Task 2: `services::events::clone_event` & `API-91` (`POST /api/v1/admin/events/{event_id}/clone`)

**Files:**
- Modify: `src/services/events.rs`, `src/controllers/admin_events.rs`, `tests/requests/mod.rs`
- Create: `tests/requests/event_cloning.rs`

- [ ] **Step 1: Write failing integration tests** in `tests/requests/event_cloning.rs`:
  1. **Authorization & Precedence (`TC-AZ`):** Unauthenticated → `401`; regular user → `403 forbidden`; suspended Admin → `403 account_suspended`; unknown/non-UUID `event_id` → `404 not_found` (even when `starts_at` is in the past, verifying `404`/`403` precede `400`).
  2. **All 4 source event states:** Cloning from `draft`, `published` (with `registered_count > 0`, `approved_speaker_count > 0`, `published_at != NULL`), `completed` (`completed_at != NULL`), and `cancelled` (`cancelled_at` & `cancellation_reason != NULL`) all return `201 Created` + `Location: /api/v1/admin/events/{new_id}` + `AdminEventView` with `status == "draft"`, fresh `id != source.id`, `registered_count == 0`, `approved_speaker_count == 0`, `pending_application_count == 0`, `waitlisted_count == 0`, and `published_at == cancelled_at == cancellation_reason == null`.
  3. **Metadata & location fidelity:** Copies `description`, `timezone`, `location` (`in_person`, `online` with `https://` `online_url`, `hybrid`), `capacity`, `speaker_applications_enabled` (both `true` and `false`!), and `max_speakers`, and sets `created_by` to the cloning Admin's `user.id` (verified when Admin B clones Admin A's event).
  4. **Duration & relative deadline shifting:** Source 2h30m event with `registration_closes_at = start - 48h`, `cancellation_deadline = start - 24h`, `speaker_application_closes_at = start - 7d`, `speaker_materials_closes_at = start - 12h` cloned to `new_starts_at` without `ends_at` produces `new_ends_at = new_starts_at + 2h30m` and shifts all 4 deadlines by those exact offsets; custom `ends_at` overrides duration (`400 after_starts_at` if `<= starts_at`); long lead-time offsets landing before `Utc::now()` still succeed as `draft` on `API-91` while `API-34` `publish` enforces `registration_closes_in_past` until updated.
  5. **Title validation & 198-char source edge case:** Omitted/blank `title` on a 198-char Vietnamese source title produces a valid 200-char `"<truncated> (Bản sao)"` title; explicit `title: "ab"` returns `400 validation_failed` (`length`); explicit `title` containing `\u0000` returns `400 validation_failed` (`contains_nul`).
  6. **Zero copied side-effects:** Source event with `event_participations` (attendees + speakers), `event_tickets`/`event_check_ins`, and `outbox_events`/`email_notifications` produces **zero** child or outbox rows referencing `cloned.id`.
- [ ] **Step 2: Implement `services::events::clone_event` and `controllers::admin_events::clone_event` (`API-91`), wiring `.add("/{event_id}/clone", post(clone_event))`.**
- [ ] **Step 3: Run `cargo test --test requests event_cloning` and `cargo test --test requests events_write`** and verify green.

### Task 3: Frontend `CloneEventModal`, Admin page actions, and Vitest suite

**Files:**
- Modify: `frontend/src/types/api.ts`, `frontend/src/lib/api.ts`, `frontend/src/lib/format.ts`, `frontend/src/pages/admin/AdminEventDetailPage.tsx`, `frontend/src/pages/admin/AdminEventsPage.tsx`, `frontend/src/pages/admin/AdminEventFormPage.tsx`
- Create: `frontend/src/lib/format.clone.test.ts`, `frontend/src/components/admin/CloneEventModal.tsx`, `frontend/src/components/admin/CloneEventModal.test.tsx`

- [ ] **Step 1: Write failing Vitest unit & component tests:**
  1. `format.clone.test.ts`: tests `buildDefaultCloneTitle` (normal title, 195–200 char Vietnamese title capped `<= 200` chars, whitespace trimming), `suggestClonedStartsAt` (past event jumps forward in 7-day multiples past `now + 1h` keeping exact local `HH:mm` in `Asia/Ho_Chi_Minh` and `America/Los_Angeles`; future event advances `+7 days`), and `formatDurationLabel`.
  2. `CloneEventModal.test.tsx`: verifies modal pre-fills `title` and `starts_at` in `source.timezone`, rejects past `starts_at` or `ends_at <= starts_at` inline, submits `POST /api/v1/admin/events/{id}/clone` with ISO UTC `starts_at` (and omitted `ends_at` by default, or ISO UTC `ends_at` when specified), surfaces server `ApiError` messages, and navigates to `/admin/events/${cloned.id}/edit` on `201`.
  3. Verify `"Nhân bản sự kiện"` opens the modal on `AdminEventDetailPage` (including on `completed` and `cancelled` events) and `"Nhân bản"` opens the modal from `AdminEventsPage` rows.
- [ ] **Step 2: Implement `CloneEventPayload`, `cloneAdminEvent`, `format.ts` helpers, `CloneEventModal.tsx`, `AdminEventDetailPage.tsx` & `AdminEventsPage.tsx` triggers, and `AdminEventFormPage.tsx` `20000`-char description cap.**
- [ ] **Step 3: Run full backend & frontend verification gates:**
  - `cargo fmt --all --check`
  - `cargo clippy --all-targets -- -D warnings`
  - `cargo test`
  - `npm.cmd --prefix frontend run lint`
  - `npm.cmd --prefix frontend test`
  - `npm.cmd --prefix frontend run build`

---

## 7. Completion criteria & review questions for user

Before authorizing implementation, please confirm if these defaults look right:

1. **Cloning allowed from all 4 statuses (`draft`, `published`, `completed`, `cancelled`) directly into `/admin/events/:newId/edit`:** Lets organizers re-run completed monthly meetups, duplicate draft templates, or reschedule cancelled events in one click. Confirm?
2. **Draft-tolerant deadline shifting (`offset = source.starts_at - source_deadline`):** When a source event had a long lead-time deadline (e.g. `14 days` before start) and is cloned to a date `5 days` away, `API-91` still creates the `draft` with the shifted deadline so the Admin can adjust it on `/admin/events/:newId/edit` (while `API-34` `publish` continues to block publishing until `registration_closes_at` is in the future). Confirm this over rejecting short-notice clones?
3. **Default suggested `starts_at` in the modal (next future 7-day multiple preserving local `HH:mm` in `source.timezone`):** Keeps the same day-of-week and local start hour (e.g. Saturday `09:00` `Asia/Ho_Chi_Minh`) for recurring series while remaining one-field editable before cloning. Confirm?
