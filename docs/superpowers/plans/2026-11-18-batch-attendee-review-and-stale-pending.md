# Transactional Batch Curated Attendee Review and Stale Pending Bottleneck Controls Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.
>
> **Execution boundary:** This document is a plan only. Do not implement code, run migrations, install dependencies, commit, or deploy until the user reviews this plan and explicitly authorizes execution. Resolve available equivalents of the template's skill names (and execute `modern-web-guidance` first before writing frontend HTML/CSS/TSX) when implementation is requested. Do not modify `docs/SYSTEM_DESIGN.md`, `docs/superpowers/2026-11-17-feature-recommendations.md`, `install.ps1`, or any other plan during planning.

**Goal:** Eliminate the one-by-one review bottleneck on curated events (`Q60`) and surface/unblock stale `pending` applications (`Q57`) that silently hold review slots and stall `v1.7` waiting-list auto-promotion—while preserving 100% behavioral, ticket-issuance, outbox, and two-person self-review parity with `API-50` and `API-51`.

**Architecture:** Zero database schema migration is required—reuse `events`, `event_participations`, `attendee_applications`, `event_tickets`, and `outbox_events` together with existing indexes (`ix_event_participations_event_type_status`, `ix_event_participations_pending_queue`, `uq_attendee_applications_participation`). Introduce:
1. **Atomic Single-Event Curated Batch Review (`API-111` — `POST /api/v1/admin/events/{event_id}/registrations/batch-review`):** Accepts `1..=50` unique `registration_ids`, `decision: "approve" | "reject"`, and `review_note` (optional `1..=1000` chars on `approve`, mandatory `1..=1000` chars on `reject`). Acquires locks strictly in global lock order (`events FOR UPDATE` → `event_participations FOR UPDATE ORDER BY id ASC` → `attendee_applications FOR UPDATE ORDER BY id ASC` → `users FOR SHARE ORDER BY id ASC`), enforces all-or-nothing preflight guards (`404` missing/cross-event/non-attendee, `403` self-review on any row, `409` conflicting status / inactive applicant / insufficient capacity), issues `event_tickets` (`v1.8`) on `approve`, runs `waitlist::promote_eligible_in_tx` (`v1.7`) once after batch `reject`, and enqueues all `attendee_application.reviewed` + `waitlist.promoted` outbox IDs post-commit.
2. **Stale `pending` Bottleneck Visibility & Filtering (`Q57`):** Extend `API-52` (`GET /api/v1/admin/registrations`) and `API-36` (`GET /api/v1/admin/events/{event_id}/registrations`) with optional `stale_hours: Option<u32>` (`1..=720`, e.g. `48`) filtering `COALESCE(attendee_applications.promoted_at, event_participations.registered_at) <= now() - make_interval(hours => $1)` so waitlist-promoted applicants receive a fair 48-hour review window from `promoted_at`. Expose additive `stale_pending_count` (`pending > 48h` on upcoming `published` events) on `AttendeeSummaryView` (`API-36`), `AdminRegistrationsListResponse` (`API-52`), `AdminEventView` (`API-31, 32, 34, 35`), and `AdminEventSummaryView` (`API-30`), powering a `"Chờ duyệt > 48h"` quick filter chip and a waiting-list bottleneck warning callout when `waitlisted > 0 && stale_pending_count > 0`.

**Tech Stack:** Existing Rust 1.95.0, Loco 1.3.1, Axum 0.8, SeaORM 2.0, PostgreSQL 17, React 19, TypeScript, Vite, Vitest, and Testing Library. Zero new Rust crates, zero new npm packages, zero schema migrations.

**Spec:** Wave 3 Finding 20 (board `#13` Rank #6 / `#38`, addressing `docs/SYSTEM_DESIGN.md` `Q60` & `Q57` and `v1.7` `D1`/`Q76`/`Q78`) and sections 1–6 below. Assigned API ID: **`API-111`**, plus additive extensions on `API-52`, `API-36`, and `API-30..35`. Baseline references: `src/services/{participation,waitlist,events}.rs`, `src/models/{event_tickets,attendee_applications,event_participations,users}.rs`, `src/controllers/{admin_events,admin_registrations}.rs`, `AGENTS.md`, and `.claude/skills/loco/{SKILL.md,doctrine.md}`. All new contracts in this document are **Proposed / Pending review**.

---

## Global constraints

- Follow `AGENTS.md`, `.claude/skills/loco/SKILL.md`, and `.claude/skills/loco/doctrine.md`.
- **“Use the batteries.”** Add zero Rust crates and zero npm packages. Reuse `RequireAdmin`, `ValidJson`, `ValidQuery`, `begin_locking_tx` (`SET LOCAL lock_timeout = '3s'`), `event_tickets::Model::issue_in_tx`, `waitlist::promote_eligible_in_tx`, `outbox::insert_attendee_application_reviewed`, `outbox::enqueue_after_commit`, `Modal`, `Alert`, and `TextareaField`.
- **“Fat model, slim controller.”** Keep SQL lock/count/counter finders on `src/models/{event_participations,attendee_applications,events,users}.rs`, transactional batch orchestration in `src/services/participation.rs`, and thin HTTP handlers in `src/controllers/{admin_events,admin_registrations}.rs`.
- **Hard security, concurrency & domain invariants (CRITICAL):**
  1. **100% side-effect parity with `API-50` (`approve_in_tx_with_outbox`) & `API-51` (`reject_in_tx_full`):**
     - **Batch `approve`:** Every `pending` row transitions `pending -> registered` via `guarded_transition_attendee`, stamps `reviewed_by = Some(admin_row.id)`, `reviewed_at = Some(now)`, `review_note = cleaned_note`, `updated_at = now` on `attendee_applications`, issues a durable admission ticket via `event_tickets::Model::issue_in_tx(tx, &updated_part)` (`v1.8` `ADR-036`), and inserts an `attendee_application.reviewed` (`Approved`) outbox row. Rows already `registered` are treated as `already_decided` idempotent no-ops (preserving original `reviewed_by` / `reviewed_at` / `review_note`, emitting no outbox row, and calling `event_tickets::Model::issue_in_tx` just as `src/services/participation.rs:618` does). `events.registered_count` increments atomically by `newly_transitioned_count` (`ck_events_registered_count_range`). Never triggers `waitlist::promote_eligible_in_tx`.
     - **Batch `reject`:** Every `pending` row transitions `pending -> rejected` via `guarded_transition_attendee`, stamps `reviewed_by = Some(admin_row.id)`, `reviewed_at = Some(now)`, `review_note = Some(cleaned_note)`, `updated_at = now`, and inserts an `attendee_application.reviewed` (`Rejected`) outbox row. Rows already `rejected` are `already_decided` no-ops. If `newly_transitioned_count > 0`, calls `waitlist::promote_eligible_in_tx(tx, &mut event)` **once** at the end of the transaction so up to `N` eligible FIFO `waitlisted` rows promote `waitlisted -> pending` in one pass (`D1`, `ADR-032`). Post-commit, enqueues every emitted `attendee_application.reviewed` and `waitlist.promoted` outbox ID.
  2. **Deadlock-free global lock order (`design §5.6`):** Every `API-111` transaction locks strictly in order:
     `events FOR UPDATE` → `event_participations FOR UPDATE ORDER BY id ASC` → `attendee_applications FOR UPDATE ORDER BY id ASC` → `users FOR SHARE ORDER BY id ASC` (deduplicated `{admin.id} ∪ applicant_user_ids`) → row transitions & `event_tickets::Model::issue_in_tx` → optional `waitlist::promote_eligible_in_tx` (which acquires `FOR UPDATE` on `waitlisted` participations/applications under the already-held `events FOR UPDATE` lock and takes **no** `users` locks, preserving lock-graph acyclicity against `admin_users` mutations per `src/services/waitlist.rs:482-486`) → leaf `outbox_events` inserts.
  3. **All-or-nothing atomicity & error precedence (`404` / `403` before `409`):**
     - Any non-existent `event_id` (or `draft` event) or any `registration_id` missing, belonging to another event, or having `participation_type != 'attendee'` aborts the entire transaction with `404 not_found`.
     - Re-verifying the locked `admin_row` (`role == Admin && status == Active`) and `policies::can_review_attendee_application(&fresh_admin, part.user_id)` across all locked rows runs **before** `409` state/capacity checks: if **any** selected row belongs to `admin.id`, the entire batch aborts with `403 forbidden` (matching `API-68` `Q76`).
     - Any row in a conflicting status (`cancelled`, `waitlisted`, `rejected` when approving, `registered` when rejecting) aborts the entire batch with `409 invalid_state_transition`—partial or surprising mutations never occur.
  4. **Curated review preserved (`Q60`):** `API-111` requires `1..=50` explicit, unique `registration_ids` chosen after inspecting applicant reasons and attendance badges; there is no blind `"Approve All Pending"` mode.
  5. **Fair `promoted_at`-aware staleness (`Q57` / `v1.7`):** Pending age is always `COALESCE(attendee_applications.promoted_at, event_participations.registered_at)` (matching `attendee_applications::Model::pending_queue_metrics` at `src/models/attendee_applications.rs:230`), never raw `registered_at` alone, so applicants recently promoted off the waiting list receive a full 48-hour review window.
  6. **Zero PII / note leakage in logs & strict CSP (`style-src 'self'`):** `tracing::info!` logs only UUIDs and integer counts (`event_pid`, `admin_pid`, `decision`, `requested_count`, `transitioned_count`, `already_decided_count`, `auto_promoted_count`)—never `review_note` or applicant emails. All UI elements (sticky action bar, checkboxes, `<progress>` capacity gauge) use CSS classes in `frontend/src/styles/global.css` with **zero** inline `style` attributes.
- Future verification commands before completion: `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `npm.cmd --prefix frontend run lint`, `npm.cmd --prefix frontend test`, and `npm.cmd --prefix frontend run build`.

---

## 1. Verified baseline and scope

Inspected on 2026-11-18. Recheck before implementation.

| Existing file | Verified current behavior |
|---|---|
| `src/services/participation.rs` (lines 518–762) | `lock_application_for_review` locks `events FOR UPDATE` → `event_participations FOR UPDATE` → `attendee_applications FOR UPDATE` → `users FOR SHARE` (`sorted_unique_pair`), enforcing `can_review_attendee_application` (`403`). `approve_in_tx_with_outbox` (`API-50`) handles idempotent `registered` (`event_tickets::Model::issue_in_tx`), checks `published` + `starts_at > now` (`Q54`) + `ApplicantNotActive` + `EventFull`, transitions `pending -> registered`, updates `attendee_applications`, bumps `registered_count`, calls `event_tickets::Model::issue_in_tx`, and inserts `attendee_application.reviewed` (`Approved`). |
| `src/services/participation.rs` (lines 794–942) | `reject_in_tx_full` (`API-51`) handles idempotent `rejected`, allows `published` events **both before and after `starts_at`** and for `suspended` applicants (`Q57` cleanup of `application_expired` rows), transitions `pending -> rejected` with mandatory `review_note` (`1..=1000`), inserts `attendee_application.reviewed` (`Rejected`), and calls `waitlist::promote_eligible_in_tx` (`D1`), enqueuing both decision and promotion outbox IDs post-commit. |
| `src/models/event_tickets.rs` (lines 253–323) | `event_tickets::Model::issue_in_tx(tx, &participation)` allocates a 20-char uppercase hex `ticket_code` via `OsRng` using `INSERT ... ON CONFLICT DO NOTHING RETURNING id`, safely handling collisions inside `tx` without aborting the outer PostgreSQL transaction. |
| `src/services/waitlist.rs` (lines 108–118, 464–507, 1135–1219) | `promote_eligible_in_tx` computes `slots = max(0, capacity - registered_count - active_pending_count)` (where unreviewed `pending` rows of active users consume review slots) and promotes FIFO `waitlisted` candidates (`MODE_AUTO_FIFO`) without locking `users`. `promote_next` (`API-68`) establishes the project's single-event batch pattern (`1..=50`, `403` whole-batch refusal if `admin.id` is among candidates). |
| `src/models/attendee_applications.rs` (lines 213–245) & `migration/src/m20261401_000001_attendee_applications.rs` (lines 39, 49–51) | `pending_queue_metrics` already defines pending age as `COALESCE(a.promoted_at, ep.registered_at)`. Partial index `ix_event_participations_pending_queue (registered_at, id) WHERE participation_type = 'attendee' AND status = 'pending'` and `uq_attendee_applications_participation (participation_id)` already exist. |
| `src/controllers/admin_events.rs` (lines 201–226, 430–468) & `src/controllers/admin_registrations.rs` (lines 23–138) | **Route note:** `API-36` (the per-event attendee/application list handler `attendees`) is mounted at `GET /api/v1/admin/events/{event_id}/registrations` (`admin_events.rs:466`), and `API-52` is mounted at `GET /api/v1/admin/registrations` (`admin_registrations.rs:134`). Neither accepts `stale_hours`, and only single-row `approve` (`API-50`) / `reject` (`API-51`) exist. |
| `src/views/registrations.rs` (lines 214–312) & `src/views/events.rs` (lines 252–300) | `AttendeeSummaryView` (`API-36`) exposes `{ waitlisted, pending, registered, checked_in, rejected, cancelled, capacity, seats_remaining }`. `AttendeeView` (`API-36`) currently omits `attendee.status` and `review` hints (`can_approve`, `can_reject`, `approve_blocked_reason`). `AdminEventView` and `AdminEventSummaryView` expose `pending_application_count` and `waitlisted_count` without `stale_pending_count`. |
| `frontend/src/pages/admin/AdminRegistrationsQueuePage.tsx` & `AdminEventDetailPage.tsx` | `AdminRegistrationsQueuePage` only offers single-row `"Duyệt nhanh"` (disabling every button while `approvingId !== null`) and a link to detail for rejection; `AdminEventDetailPage` (`Người tham dự` tab) has no inline/batch review controls, no `"Chờ duyệt > 48h"` filter, and no waiting-list bottleneck warning when stale `pending` rows block auto-promotion. |

### Proposed product defaults (for user review)

1. **API numbering (`API-111`):** Following Wave 3 Finding 14 (`API-98..101`) and sibling Wave 3 allocations (`API-102..110`), this plan allocates **`API-111`** to `POST /api/v1/admin/events/{event_id}/registrations/batch-review`, plus additive query/response fields on `API-52`, `API-36`, and `API-30..35`. Recheck the live API registry before implementation.
2. **Batch size cap (`1..=50`):** Bounded by `settings.registration.max_batch_review` (default `50`, hard cap `50`, matching `settings.waitlist.max_batch_promote = 50` on `API-68` and `page_size` ergonomics) so lock hold time under `SET LOCAL lock_timeout = '3s'` stays well below sub-100ms budgets. Duplicate UUIDs in `registration_ids` fail fast with `400 validation_failed` (`duplicate_ids`).
3. **`starts_at` parity between batch `approve` (`Q54`) and batch `reject` (`Q57`):** Matching `API-50` and `API-51` (`src/services/participation.rs:667, 855`), batch `approve` requires `event.status == "published" && event.starts_at > now()` (`409 event_not_open_for_registration` with `errors.reason = "started"` once started), whereas batch `reject` remains allowed on `published` events **both before and after `starts_at`** (and for `suspended` applicants) so organizers can also batch-clean post-`starts_at` `application_expired` rows (`#13` Finding 19) while `waitlist::promote_eligible_in_tx` safely no-ops after `starts_at`.
4. **Default staleness threshold (`48` hours):** Configured via `settings.registration.default_stale_pending_hours = 48` (validated `1..=720`), used for `stale_pending_count` summary fields and the `"Chờ duyệt > 48h"` UI quick filter (`?status=pending&stale_hours=48`), while allowing any `stale_hours` in `1..=720` via query string.

---

## 2. Backend domain, concurrency & SQL contracts

### 2.1. Settings (`src/settings.rs` & `config/{development,test,production}.yaml`)

Extend `RegistrationSettings` (`#[serde(default)]` preserves backward compatibility when keys are omitted):
```rust
pub const REGISTRATION_MAX_BATCH_REVIEW_LIMIT: usize = 50;
pub const STALE_PENDING_HOURS_MIN: u32 = 1;
pub const STALE_PENDING_HOURS_MAX: u32 = 720;

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct RegistrationSettings {
    pub reason_min_length: usize,
    pub reason_max_length: usize,
    pub review_note_max_length: usize,
    pub max_applications_per_event: u64,
    pub max_batch_review: usize,            // default: 50 (1..=50)
    pub default_stale_pending_hours: u32,   // default: 48 (1..=720)
}
```
Boot validation in `RegistrationSettings::validate` rejects `max_batch_review` outside `1..=50` and `default_stale_pending_hours` outside `1..=720` with descriptive `settings.registration.<key>` messages.

### 2.2. Lock ordering & all-or-nothing transaction contract (`API-111`)

```mermaid
flowchart TD
    A["Validate request: 1..=50 unique registration_ids + review_note rules"] --> B["begin_locking_tx (SET LOCAL lock_timeout = '3s')"]
    B --> C["1. Lock events FOR UPDATE by event_pid (404 if missing or draft)"]
    C --> D["2. Lock event_participations FOR UPDATE (event_id, attendee, pid IN ids) ORDER BY id ASC"]
    D --> E{"locked.len() == ids.len()?"}
    E -- "No" --> F["Rollback: 404 not_found"]
    E -- "Yes" --> G["3. Lock attendee_applications FOR UPDATE ORDER BY id ASC"]
    G --> H["4. Lock users FOR SHARE (admin.id U applicant_ids) ORDER BY id ASC"]
    H --> I{"Active Admin & admin.id not in applicant_ids?"}
    I -- "No" --> J["Rollback: 403 forbidden"]
    I -- "Yes" --> K{"Partition statuses: target vs pending vs conflicting"}
    K -- "conflicting non-empty" --> L["Rollback: 409 invalid_state_transition"]
    K -- "pending empty (100% already_decided)" --> M["Approve: ensure event_tickets::issue_in_tx; Commit 200 idempotent"]
    K -- "pending non-empty" --> N["Check event published (+ starts_at > now on approve) -> 409 event_not_open_for_registration"]
    N --> O["On approve: check all pending applicants active (409 applicant_not_active) & registered_count + pending.len() <= capacity (409 event_full)"]
    O --> P["Transition pending rows + update attendee_applications + issue_in_tx (approve) + bump_counter_by (approve) + insert_attendee_application_reviewed"]
    P --> Q["On reject (if transitioned > 0): waitlist::promote_eligible_in_tx once"]
    Q --> R["Commit TX -> outbox::enqueue_after_commit for all outbox IDs"]
```

Exact preflight & mutation step order inside `participation::batch_review_in_tx`:

1. **Input normalization before opening transaction:**
   - Verify `ensure_active_review_admin(admin)?` (`403 forbidden`).
   - Parse `event_pid = parse_pid(event_id)?` (`404 not_found`).
   - Validate `registration_ids`:
     - Length in `1..=settings.registration.max_batch_review` (`400 validation_failed` on `registration_ids`, code `"length"`, `params: { "min": 1, "max": max_batch_review }`).
     - All UUIDs unique (`HashSet` check; duplicates return `400 validation_failed` on `registration_ids`, code `"duplicate_ids"`).
   - Normalize `review_note`:
     - `BatchDecision::Approve`: `normalize_optional_review_note(review_note, &settings.registration)?` (`None` or `1..=1000` chars).
     - `BatchDecision::Reject`: `normalize_required_review_note(review_note.as_deref().unwrap_or_default(), &settings.registration)?` (`1..=1000` chars required).
2. **Acquire locks in strict global order (`design §5.6`):**
   - **Lock 1 (`events`):** `let mut event = events::Model::find_by_pid_for_update(tx, event_pid).await?.ok_or(AppError::NotFound)?;` If `event.status_enum()? == EventStatus::Draft`, return `Err(AppError::NotFound)` immediately.
   - **Lock 2 (`event_participations`):** `event_participations::Model::find_event_attendees_by_pids_for_update(tx, event.id, &registration_ids).await?` (`WHERE event_id = $1 AND participation_type = 'attendee' AND pid IN (...) ORDER BY id ASC FOR UPDATE`). If `locked_parts.len() != registration_ids.len()`, return `Err(AppError::NotFound)` (catches unknown UUIDs, UUIDs from another event, and `speaker` rows uniformly).
   - **Lock 3 (`attendee_applications`):** `AttendeeAppModel::find_map_by_participation_ids_for_update(tx, &part_ids).await?` (`WHERE participation_id IN (...) ORDER BY id ASC FOR UPDATE`).
   - **Lock 4 (`users`):** Collect `admin.id` + all `part.user_id`s and call `users::Model::find_by_ids_for_share(tx, &user_ids).await?` (which sorts and deduplicates `ORDER BY id ASC FOR SHARE`).
3. **Authorization & self-review guard (`403` before `409`):**
   - Reconstruct `fresh_admin` from locked `admin_row` (`ok_or(AppError::Unauthorized)?`). If `fresh_admin.status != AccountStatus::Active || fresh_admin.role != Role::Admin`, return `Err(AppError::Forbidden)`.
   - If `locked_parts.iter().any(|p| !policies::can_review_attendee_application(&fresh_admin, p.user_id))`, return `Err(AppError::Forbidden)`—aborting the entire batch if the Admin's own application is included (`Q58` / `Q76`).
4. **State partition, conflict check, and 100%-idempotent fast path:**
   - Target status is `RegistrationStatus::Registered` for `Approve`, `RegistrationStatus::Rejected` for `Reject`.
   - Partition `locked_parts` (preserving `id ASC` lock order for writes) into:
     - `already_decided`: `part.status == target_status.as_str()`
     - `to_transition`: `part.status == "pending"`
     - `conflicting`: any other status (`cancelled`, `waitlisted`, `rejected` when approving, `registered` when rejecting)
   - If `!conflicting.is_empty()`: return `Err(AppError::BatchInvalidStateTransition { to: target_status.as_str(), conflicts })` (`409 invalid_state_transition`).
   - **100%-idempotent repeat (`to_transition.is_empty()`):** Match `API-50` (`participation.rs:617-636`) and `API-51` (`participation.rs:808-827`)—when every requested row is already in `target_status`, on `Approve` run `event_tickets::Model::issue_in_tx(tx, part).await?` for each row (ensuring ticket presence without mutating review metadata or counters) and return `Ok` with `transitioned_count = 0`, `already_decided_count = already_decided.len()`, `outbox_ids = []`!
5. **Event window, active applicant, and capacity guards (when `!to_transition.is_empty()`):**
   - **Event lifecycle:**
     - `EventStatus::Cancelled` → `Err(AppError::EventNotOpenForRegistration { reason: "cancelled" })`
     - `EventStatus::Completed` → `Err(AppError::EventNotOpenForRegistration { reason: "completed" })`
     - `EventStatus::Published`:
       - When `decision == BatchDecision::Approve` and `event.starts_at <= Utc::now()`: `Err(AppError::EventNotOpenForRegistration { reason: "started" })` (`Q54`).
       - When `decision == BatchDecision::Reject`: permitted before and after `starts_at` (`Q57`).
   - Verify every `part` in `to_transition` has an `attendee_applications` row in `locked_apps` (`ok_or_else(|| AppError::Internal(...))`).
   - **When `decision == BatchDecision::Approve`:**
     - **Active applicant guard:** Collect `part.pid` for every `part` in `to_transition` whose locked `applicant.account_status()? != AccountStatus::Active`. If non-empty, abort with `Err(AppError::BatchApplicantNotActive { registration_ids: inactive_pids })` (`409 applicant_not_active`).
     - **Capacity guard:** Let `newly_transitioned = i32::try_from(to_transition.len())...` and `seats_remaining = (event.capacity - event.registered_count).max(0)`. If `i64::from(event.registered_count) + i64::from(newly_transitioned) > i64::from(event.capacity)`, abort with `Err(AppError::BatchEventFull { capacity: event.capacity, registered_count: event.registered_count, seats_remaining, requested_count: newly_transitioned })` (`409 event_full`).
6. **Atomic state transitions, tickets, counters & outbox rows:**
   - Stamp single transaction instant `let now = Utc::now().fixed_offset();`.
   - **Branch `Approve`:**
     - For each `part` in `already_decided`: `event_tickets::Model::issue_in_tx(tx, part).await?;`
     - For each `part` in `to_transition` (`id ASC`):
       1. `let updated_part = guarded_transition_attendee(tx, part.id, RegistrationStatus::Pending, RegistrationStatus::Registered, None, now).await?;`
       2. Update `attendee_applications`: `reviewed_by = Set(Some(admin_row.id))`, `reviewed_at = Set(Some(now))`, `review_note = Set(cleaned_note.clone())`, `updated_at = Set(now)`.
       3. `event_tickets::Model::issue_in_tx(tx, &updated_part).await?;`
       4. `outbox_ids.extend(outbox::insert_attendee_application_reviewed(tx, updated_app.id, ApplicationDecision::Approved).await?);`
     - `bump_counter_by(tx, event.id, newly_transitioned).await?;` (`UPDATE events SET registered_count = registered_count + $1, updated_at = now() WHERE id = $2`) and `event.registered_count += newly_transitioned;`.
   - **Branch `Reject`:**
     - `already_decided` rows are untouched.
     - For each `part` in `to_transition` (`id ASC`):
       1. `guarded_transition_attendee(tx, part.id, RegistrationStatus::Pending, RegistrationStatus::Rejected, None, now).await?;`
       2. Update `attendee_applications`: `reviewed_by = Set(Some(admin_row.id))`, `reviewed_at = Set(Some(now))`, `review_note = Set(Some(cleaned_note.clone()))`, `updated_at = Set(now)`.
       3. `outbox_ids.extend(outbox::insert_attendee_application_reviewed(tx, updated_app.id, ApplicationDecision::Rejected).await?);`
     - Call `let promoted_outbox_ids = waitlist::promote_eligible_in_tx(tx, &mut event).await?;` **once** (`auto_promoted_count = promoted_outbox_ids.len()`), and `outbox_ids.extend(promoted_outbox_ids)`.
7. **Post-commit outbox dispatch:**
   - Commit `tx`, then iterate `for id in outbox_ids { outbox::enqueue_after_commit(ctx, id).await; }`.

### 2.3. Error variants & structured `errors` diagnostics (`src/errors.rs`)

Keep top-level `error` codes identical to existing `API-50`/`API-51` codes (`invalid_state_transition`, `applicant_not_active`, `event_full`) so existing `ERROR_MESSAGES` mappings in `frontend/src/lib/errors.ts` continue to work, while attaching batch-specific `errors` payloads:

| Variant / Condition | HTTP | `error` code | `errors` JSON payload |
|---|---|---|---|
| `BatchApplicantNotActive { registration_ids: Vec<Uuid> }` | `409` | `applicant_not_active` | `{ "registration_ids": ["..."] }` |
| `BatchInvalidStateTransition { to: &'static str, conflicts: Vec<BatchStateConflict> }` | `409` | `invalid_state_transition` | `{ "to": "registered", "conflicting_registrations": [{ "registration_id": "...", "status": "cancelled" }] }` |
| `BatchEventFull { capacity: i32, registered_count: i32, seats_remaining: i32, requested_count: i32 }` | `409` | `event_full` | `{ "capacity": 50, "registered_count": 48, "seats_remaining": 2, "requested_count": 5 }` |
| `EventNotOpenForRegistration { reason }` | `409` | `event_not_open_for_registration` | `{ "reason": "cancelled" \| "completed" \| "started" }` |
| Self-review or inactive Admin | `403` | `forbidden` | `null` |
| Unknown/draft event or missing/cross-event/speaker `pid` | `404` | `not_found` | `null` |

### 2.4. Stale `pending` SQL contracts (`Q57`)

1. **Query filter `stale_hours: Option<u32>` on `AttendeeFilter` (`API-36`) and `AdminQueueFilter` (`API-52`):**
   - Validation in `AttendeeFilter::parse` / `AdminQueueFilter::parse`:
     - If `stale_hours` is `Some(h)` and `!(1..=720).contains(&h)`: return `400 validation_failed` on `stale_hours` (`code: "range"`, `params: { "min": 1, "max": 720 }`).
     - If `stale_hours.is_some()`:
       - When `status` query param was omitted (`None`), default `filter.status` to `RegistrationStatus::Pending` on both `API-52` and `API-36`.
       - When `status` was explicitly supplied as anything other than `"pending"`, return `400 validation_failed` on `stale_hours` (`code: "requires_pending_status"`, `"Bộ lọc stale_hours chỉ áp dụng khi status=pending."`).
   - SQL predicate (when `let Some(hours) = filter.stale_hours`):
     - `LEFT JOIN attendee_applications` on `ParticipationRelation::AttendeeApplications.def()` (safe for pre-v1.4 rows where `attendee_applications` is `NULL`).
     - Compute `let cutoff = (Utc::now() - chrono::Duration::hours(i64::from(hours))).fixed_offset();` and filter with parameterized `Expr::cust_with_values(r#"COALESCE("attendee_applications"."promoted_at", "event_participations"."registered_at") <= $1"#, [cutoff])`.
2. **Derived `stale_pending_count` helpers on `event_participations::Model` (`src/models/event_participations.rs`):**
   - Definition: count of `attendee` rows in `status = 'pending'` belonging to **upcoming `published` events** (`events.status = 'published' AND events.starts_at > now()`) where `COALESCE(attendee_applications.promoted_at, event_participations.registered_at) <= now() - ($hours * interval '1 hour')` (using `settings.registration.default_stale_pending_hours`, default `48`). Once `starts_at <= now()` or an event is `cancelled`/`completed`, `stale_pending_count` is `0` because those rows are `application_expired`/`event_*` rather than live waitlist bottlenecks.
   - Provide three single-round-trip model methods (zero N+1 queries):
     1. `stale_pending_count_for_event(db, event_id, stale_hours) -> ModelResult<i64>` (used by `API-36` `list_attendees_v14` and `admin_event_view` on `API-31/32/34/35`).
     2. `stale_pending_counts_by_event_ids(db, event_ids, stale_hours) -> ModelResult<HashMap<i64, i64>>` (1 `GROUP BY ep.event_id` query used by `events::list_admin_with_pending_counts` on `API-30`).
     3. `stale_pending_count_for_queue(db, event_pid: Option<Uuid>, stale_hours) -> ModelResult<i64>` (used by `API-52` `admin_list_applications` to return queue-wide or event-scoped `stale_pending_count`).

---

## 3. HTTP API contracts (`API-111` + `API-52`, `API-36`, `API-30..35` enhancements)

All Admin endpoints require `RequireAdmin` and emit `Cache-Control: no-store` (`with_no_store`).

### 3.1. `API-111` — `POST /api/v1/admin/events/{event_id}/registrations/batch-review`

- **Request body (`#[serde(deny_unknown_fields)]`):**
  ```json
  {
    "registration_ids": [
      "4f7c0000-0000-4000-8000-000000000001",
      "4f7c0000-0000-4000-8000-000000000002"
    ],
    "decision": "approve",
    "review_note": "Chào mừng bạn tham gia buổi chia sẻ FCAJ!"
  }
  ```
  - `registration_ids`: `1..=50` unique UUIDs belonging to `event_id` (`attendee` participations).
  - `decision`: `"approve"` or `"reject"`.
  - `review_note`: optional (`1..=1000` chars after trim; empty/whitespace normalized to `null`) when `decision == "approve"`; mandatory (`1..=1000` chars after trim) when `decision == "reject"`.
- **Response `200 OK` (`BatchReviewRegistrationsView`):**
  ```json
  {
    "event_id": "3f2e0000-0000-4000-8000-000000000001",
    "decision": "approve",
    "requested_count": 2,
    "transitioned_count": 2,
    "already_decided_count": 0,
    "auto_promoted_count": 0,
    "registered_count": 42,
    "capacity": 50,
    "seats_remaining": 8,
    "results": [
      {
        "registration_id": "4f7c0000-0000-4000-8000-000000000001",
        "status": "registered",
        "transitioned": true
      },
      {
        "registration_id": "4f7c0000-0000-4000-8000-000000000002",
        "status": "registered",
        "transitioned": true
      }
    ]
  }
  ```
  *(Results are ordered matching the caller's `registration_ids` order; on `decision == "reject"`, `auto_promoted_count` reports the exact number of `waitlisted` entries auto-promoted `waitlisted -> pending` in the same transaction.)*

### 3.2. `API-52` — `GET /api/v1/admin/registrations`

- **Additive query parameter:** `stale_hours: Option<u32>` (`1..=720`, e.g. `?status=pending&stale_hours=48`).
- **Additive response metadata (`AdminRegistrationsListResponse`):** Flattens `ListResponse<AdminRegistrationView>` (`data`, `meta`) and adds top-level `stale_pending_count: i64` (upcoming `published` events' `pending` rows older than `default_stale_pending_hours`, scoped to `event_id` if supplied):
  ```json
  {
    "data": [ /* AdminRegistrationView[] */ ],
    "meta": { "page": 1, "page_size": 20, "total_pages": 1, "total_items": 3 },
    "stale_pending_count": 3
  }
  ```

### 3.3. `API-36` — `GET /api/v1/admin/events/{event_id}/registrations`

- **Additive query parameter:** `stale_hours: Option<u32>` (`1..=720`, e.g. `?status=pending&stale_hours=48`).
- **Additive `AttendeeSummaryView` field:** `stale_pending_count: i64` (`0` when event is not upcoming `published`).
- **Additive `AttendeeView` fields (zero extra DB queries, reusing `compute_approve_block_reason` & `can_reject_application`):**
  - `attendee.status: String` (`"active"` | `"suspended"`)
  - `review: AdminReviewHintsView` (`{ can_approve, can_reject, approve_blocked_reason }`) so `AdminEventDetailPage.tsx` has identical self-review (`"own_application"`), `"applicant_not_active"`, `"started"`, and `"event_full"` hints as `AdminRegistrationsQueuePage.tsx`.

### 3.4. `AdminEventView` (`API-31, 32, 34, 35`) & `AdminEventSummaryView` (`API-30`)

- Add `pub stale_pending_count: i64` alongside `pending_application_count` and `waitlisted_count` (`src/views/events.rs:253-300`), enabling Admin event list/detail cards to surface stale pending backlogs without extra requests.

---

## 4. Frontend UX contract

### 4.1. Shared Confirmation Modal (`frontend/src/components/admin/BatchReviewModal.tsx`)

Built on existing `Modal`, `Alert`, `Badge`, `Button`, and `TextareaField` (`validateReviewNote`, `countChars`, `REVIEW_NOTE_MAX` from `frontend/src/lib/validation.ts`):
- **Props:** `open`, `decision` (`'approve' | 'reject'`), `event` (`{ id, title, capacity, registered_count, seats_remaining, waitlisted_count? }`), `selectedItems` (`Array<{ id, applicantName, applicantEmail }>`), `onClose`, `onSuccess(result: BatchReviewResult)`.
- **Live capacity gauge (`style-src 'self'` compliant):**
  - Uses native semantic `<progress className="batch-capacity-progress" value={projectedRegistered} max={event.capacity} />` plus tabular numeric summary:
    - On `approve`: `"Sức chứa sau khi duyệt: ${registered_count} → ${registered_count + N} / ${capacity} (còn ${seats_remaining - N} chỗ trống)"`.
    - On `reject`: `"Sức chứa giữ nguyên: ${registered_count} / ${capacity} (còn ${seats_remaining} chỗ trống)"` + informational note when `(waitlisted_count ?? 0) > 0` explaining that rejecting `N` pending applications frees `N` review slots and will automatically promote up to `N` eligible FIFO waitlisted applicants to `pending`.
- **Selected applicants preview:** Shows up to 5 applicant names/emails + `"...và K đơn khác"` when `N > 5`.
- **`review_note` input:** Optional (`0..=1000` chars) on `approve`; required (`1..=1000` chars) on `reject`, with live character count and field validation error display.
- **Error handling:** Calls `POST /api/v1/admin/events/${encodeURIComponent(event.id)}/registrations/batch-review`. On `409` (`applicant_not_active`, `event_full`, `invalid_state_transition`), renders friendly Vietnamese alert naming the specific conflict count/seats remaining and triggers parent list refresh so stale rows update immediately.

### 4.2. `AdminRegistrationsQueuePage.tsx` (`/admin/registrations`)

1. **`"Chờ duyệt > 48h"` quick filter chip:**
   - Toggle button in the filter bar (`aria-pressed={staleHours === 48}`): displays `"Chờ duyệt > 48h"` (with `(N)` badge when `result?.stale_pending_count > 0`).
   - Toggling ON sets URL search params `status=pending&stale_hours=48&sort=applied_at&page=1`; toggling OFF removes `stale_hours`. Changing `status` away from `pending` clears `stale_hours`.
2. **Event-scoped multi-select checkboxes (when `status === 'pending'`):**
   - Uses `const { user } = useAuth();`.
   - **Own-application guard:** If `item.applicant.id === user?.id || item.review.approve_blocked_reason === 'own_application'`, the row checkbox is `disabled` with `title="Bạn không thể tự duyệt hoặc từ chối đơn của chính mình"`.
   - **Single-event scoping:** `targetEventId` is `eventIdParam || firstSelectedItem?.event.id || null`. Once at least one row from event `E` is checked (when unfiltered across events), rows from other events (`item.event.id !== E`) disable their checkbox with `title="Chỉ có thể duyệt hàng loạt các đơn thuộc cùng một sự kiện"` (plus a 1-click `"Chỉ lọc sự kiện này"` link in the sticky bar). Header `"Chọn tất cả trên trang"` checkbox selects/deselects all eligible rows on the current page matching `targetEventId` (up to `50` total selected across pages of the same event).
   - Selection resets automatically when `event_id`, `status`, or `stale_hours` changes.
3. **Sticky selection action bar (`.batch-selection-bar` in `global.css`):**
   - Appears when `selectedIds.size > 0`, showing `"Đã chọn N đơn · Sự kiện: <title> · Còn <seats_remaining> chỗ"`:
     - **`"Duyệt N đơn đã chọn"`**: disabled (with visible reason/tooltip) if `N > 50`, if any selected row has `!item.review.can_approve` (e.g. `started` / `applicant_not_active`), or if `N > targetEvent.seats_remaining`.
     - **`"Từ chối N đơn đã chọn..."`**: enabled whenever `1 <= N <= 50` and all selected rows have `item.review.can_reject` (including post-`starts_at` `application_expired` cleanup!).
     - **`"Bỏ chọn"`**: clears selection.

### 4.3. `AdminEventDetailPage.tsx` (`/admin/events/:eventId` → `Người tham dự` tab)

1. **Stale `pending` bottleneck warning callout (`Q57` / `v1.7`):**
   - When `event.status === 'published'` and `(attendees?.summary?.waitlisted ?? 0) > 0 && (attendees?.summary?.stale_pending_count ?? 0) > 0`, render `<Alert tone="warning" title="Đơn chờ duyệt quá 48 giờ đang giữ chỗ xét duyệt Danh sách chờ">` explaining that unreviewed `pending` applications hold review slots (`slots = capacity - registered_count - active_pending_count`) and prevent `waitlisted` candidates from auto-promoting, with an action `<Button size="sm" variant="secondary">` **`"Lọc đơn chờ > 48h (${stale_pending_count})"`** that switches the tab directly to `status = 'pending'`, `sort = 'applied_at'`, `staleHours = 48`.
2. **Status filter & `"Chờ duyệt > 48h"` chip:**
   - Include `"waitlisted"` (`Danh sách chờ (${summary.waitlisted})`) in the status `<select>` alongside `pending`, `registered`, `rejected`, `cancelled`.
   - Add `"Chờ duyệt > 48h"` quick filter chip (`aria-pressed={staleHours === 48}`), passing `stale_hours: 48` to `API-36`.
3. **Inline multi-select + sticky action bar + `BatchReviewModal`:**
   - When `attendeeStatus === 'pending'`, render row & header checkboxes (disabling own row via `row.attendee.id === user?.id || row.review?.approve_blocked_reason === 'own_application'` with tooltip), sticky selection bar (`"Duyệt N đơn đã chọn"` / `"Từ chối N đơn đã chọn..."`), and `BatchReviewModal`.
   - After batch completion, call `await Promise.all([loadEvent(), loadAttendees()])` so header stat cards (`Đơn chờ duyệt`, `Đã xác nhận`, `Chỗ còn lại`) and table rows update in lockstep.

---

## 5. File and interface map

| File | Planned change |
|---|---|
| `src/settings.rs` & `config/{development,test,production}.yaml` | Add `max_batch_review` (`50`) and `default_stale_pending_hours` (`48`) to `RegistrationSettings` + boot validation unit tests. |
| `src/errors.rs` | Add `BatchApplicantNotActive`, `BatchInvalidStateTransition`, and `BatchEventFull` variants mapping to `409` (`applicant_not_active`, `invalid_state_transition`, `event_full`) with structured `errors` JSON payloads. |
| `src/models/event_participations.rs` & `src/models/attendee_applications.rs` | Add `find_event_attendees_by_pids_for_update` (`ORDER BY id ASC FOR UPDATE`), `find_map_by_participation_ids_for_update` (`ORDER BY id ASC FOR UPDATE`), `stale_pending_count_for_event`, `stale_pending_counts_by_event_ids`, and `stale_pending_count_for_queue`. |
| `src/services/participation.rs` | Add `bump_counter_by`, `BatchDecision`, `BatchReviewOutcome`, `batch_review_in_tx`, and `batch_review` (`API-111`); extend `AttendeeFilter`, `AdminQueueFilter`, `list_attendees_v14`, and `admin_list_applications` with `stale_hours` filtering and `stale_pending_count`. |
| `src/services/events.rs` & `src/views/events.rs` | Populate `stale_pending_count` in `AdminEventRow`, `AdminEventSummaryView` (`API-30`), and `AdminEventView` (`API-31, 32, 34, 35`) via batched query. |
| `src/views/registrations.rs` | Add `BatchReviewRegistrationsView` / `BatchReviewItemResultView` (`API-111`), `AdminRegistrationsListResponse` (`API-52`), `stale_pending_count` on `AttendeeSummaryView`, and `attendee.status` + `review` hints on `AttendeeView` (`API-36`). |
| `src/controllers/admin_events.rs` & `src/controllers/admin_registrations.rs` | Wire `POST /{event_id}/registrations/batch-review` (`API-111`, `with_no_store`), add `stale_hours: Option<u32>` to `AttendeesQuery` (`API-36`) and `AdminRegistrationsQuery` (`API-52`), and pass `&admin.actor` to `AttendeeView::new`. |
| `tests/requests/batch_registrations_review.rs` (registered in `tests/requests/mod.rs`) & `tests/services/` | End-to-end HTTP, `Barrier` concurrency, ticket-issuance, outbox/worker, self-review `403`, capacity/conflict `409`, waitlist auto-FIFO promotion, and `promoted_at` vs `registered_at` `stale_hours` tests. |
| `frontend/src/types/api.ts` & `frontend/src/styles/global.css` | Add `BatchReviewDecision`, `BatchReviewPayload`, `BatchReviewResult`, `stale_pending_count`, `AttendeeView.review`, and CSP-safe `.batch-selection-bar` / `.batch-capacity-progress` / `.filter-chip` CSS rules. |
| `frontend/src/components/admin/BatchReviewModal.tsx` & `BatchReviewModal.test.tsx` | Shared batch approve/reject confirmation modal with `<progress>` capacity gauge, applicant summary, and `review_note` validation. |
| `frontend/src/pages/admin/{AdminRegistrationsQueuePage,AdminEventDetailPage}.tsx` (+ Vitest tests) | Event-scoped multi-select checkboxes, sticky selection bar, `"Chờ duyệt > 48h"` quick filter chip, and stale-pending waitlist bottleneck warning callout. |

---

## 6. Implementation tasks

### Task 1: Settings, `AppError` batch diagnostics, and model lock/staleness finders

**Files:**
- Modify: `src/settings.rs`, `config/{development,test,production}.yaml`, `src/errors.rs`, `src/models/{event_participations,attendee_applications}.rs`

- [ ] **Step 1: Write failing unit/model tests** covering:
  - `RegistrationSettings::validate` bounds for `max_batch_review` (`1..=50`) and `default_stale_pending_hours` (`1..=720`).
  - `AppError` serialization (`status()`, `code()`, `ErrorDetail.errors`) for `BatchApplicantNotActive`, `BatchInvalidStateTransition`, and `BatchEventFull`.
  - `stale_pending_count_for_event` & `stale_pending_counts_by_event_ids`: verifies `registered_at` aging for direct applications, `promoted_at` aging for waitlist-promoted applications (a row waitlisted 72h ago but promoted 2h ago is **not** counted as stale > 48h!), and `0` count once `starts_at <= now()` or `status != 'published'`.
- [ ] **Step 2: Implement settings fields, error variants, and model lock/count helpers.**
- [ ] **Step 3: Run `cargo test settings`, `cargo test errors`, and `cargo test event_participations`** and verify green.

### Task 2: Transactional batch review service & `API-111` endpoint (`POST /api/v1/admin/events/{event_id}/registrations/batch-review`)

**Files:**
- Create: `tests/requests/batch_registrations_review.rs`
- Modify: `src/services/participation.rs`, `src/views/registrations.rs`, `src/controllers/admin_events.rs`, `tests/requests/mod.rs`

- [ ] **Step 1: Write failing HTTP & concurrency integration tests** covering:
  1. **Batch `approve` happy path & ticket/outbox parity:** Approving `3` `pending` rows in 1 request transitions all `3` to `registered`, increments `events.registered_count` by `3`, issues `3` distinct valid `EH1:<20_hex>` rows in `event_tickets` (`count_missing_eligible_tickets == 0`), stamps `reviewed_by` / `reviewed_at` / `review_note`, and delivers `3` `attendee_application_reviewed` emails via outbox/worker.
  2. **Batch `reject` + single-pass `v1.7` FIFO auto-promotion:** On a full/queued event with `4` eligible `waitlisted` users, batch-rejecting `3` `pending` rows transitions all `3` to `rejected`, promotes the top `3` FIFO `waitlisted` users to `pending` (`promoted_at IS NOT NULL`, `MODE_AUTO_FIFO`), and enqueues `3` `attendee_application.reviewed` + `3` `waitlist.promoted` outbox events. Also verifies post-`starts_at` batch `reject` succeeds (`Q57` cleanup of `application_expired` rows) with `auto_promoted_count == 0`, while post-`starts_at` batch `approve` fails with `409 event_not_open_for_registration` (`reason: "started"`).
  3. **Idempotency & conflict atomicity:** Retrying an already-committed batch (`registered` on `approve`, `rejected` on `reject`) returns `200 OK` with `transitioned_count: 0, already_decided_count: N` (even when `registered_count == capacity`) without overwriting `review_note` or re-emitting outbox rows; mixed `pending` + target-status succeeds for the `pending` subset; including any `cancelled`, `waitlisted`, or opposite-decision row aborts the entire TX with `409 invalid_state_transition` (`0` rows mutated).
  4. **Whole-batch security & capacity guards:** Including the calling Admin's own row aborts the entire TX with `403 forbidden` (`0` rows mutated); cross-event/missing/speaker `pid` returns `404`; suspended applicant on `approve` returns `409 applicant_not_active` naming `errors.registration_ids`; requesting `5` approvals when `seats_remaining == 3` returns `409 event_full` with `seats_remaining: 3, requested_count: 5` (`0` rows mutated); `0` IDs, `51` IDs, duplicate UUIDs, or missing `review_note` on `reject` returns `400 validation_failed`.
  5. **`tokio::sync::Barrier` concurrency test:** Two Admins concurrently batch-approving overlapping/competing `pending` slices on a tight-capacity event complete with `0` deadlocks (`40P01`), `registered_count <= capacity`, and clean `AttendeeAppModel::reconcile_invariants` (`is_clean() == true`).
- [ ] **Step 2: Implement `batch_review_in_tx`, `batch_review`, `BatchReviewRegistrationsView`, and `admin_events::batch_review_registrations`.**
- [ ] **Step 3: Run `cargo test --test requests batch_registrations_review` and `cargo test --test requests admin_registrations`** and verify green.

### Task 3: `stale_hours` filter & `stale_pending_count` across `API-52`, `API-36`, `AdminEventView`, and `AdminEventSummaryView`

**Files:**
- Modify: `src/services/{participation,events}.rs`, `src/views/{registrations,events}.rs`, `src/controllers/{admin_registrations,admin_events}.rs`, `tests/requests/batch_registrations_review.rs`

- [ ] **Step 1: Write failing request tests** verifying:
  - `GET /api/v1/admin/registrations?status=pending&stale_hours=48` (`API-52`) and `GET /api/v1/admin/events/{id}/registrations?status=pending&stale_hours=48` (`API-36`) return only `pending` rows where `COALESCE(promoted_at, registered_at) <= now() - 48h` (excluding a waitlisted row promoted 1h ago even if `registered_at` was 72h ago).
  - `stale_hours=0`, `stale_hours=721`, and `status=registered&stale_hours=48` return `400 validation_failed`.
  - `AttendeeSummaryView` (`API-36`), `AdminRegistrationsListResponse` (`API-52`), `AdminEventSummaryView` (`API-30`), and `AdminEventView` (`API-32/34`) expose accurate `stale_pending_count`, and `AttendeeView` (`API-36`) includes `attendee.status` + `review` (`can_approve`, `can_reject`, `approve_blocked_reason`).
- [ ] **Step 2: Implement filter parsing, SQL predicates, and additive view fields.**
- [ ] **Step 3: Run `cargo test --test requests batch_registrations_review`, `cargo test --test requests events_write`, and `cargo test --test requests registrations_read`** and verify green.

### Task 4: Frontend `BatchReviewModal`, event-scoped multi-select, sticky bar & stale-pending UX

**Files:**
- Create: `frontend/src/components/admin/BatchReviewModal.tsx`, `frontend/src/components/admin/BatchReviewModal.test.tsx`
- Modify: `frontend/src/types/api.ts`, `frontend/src/styles/global.css`, `frontend/src/pages/admin/{AdminRegistrationsQueuePage,AdminEventDetailPage}.tsx` (+ Vitest tests)

- [ ] **Step 1: Consult `modern-web-guidance`** (`confirmation modal dialog`, `data table row selection`, `progress meter`) before writing HTML/CSS/TSX, ensuring 100% compliance with `style-src 'self'` (zero inline `style` attributes).
- [ ] **Step 2: Write failing Vitest + Testing Library tests** covering:
  - `BatchReviewModal`: optional vs mandatory `review_note` validation (`1..=1000` chars), `<progress>` capacity gauge math (`registered_count + N / capacity`), waitlist auto-promotion hint on reject, `API-111` payload submission, and `409` error handling.
  - `AdminRegistrationsQueuePage`: `"Chờ duyệt > 48h"` chip toggling `stale_hours=48` query param, own-application checkbox disabled with tooltip, cross-event checkbox scoping when `event_id` is unset, sticky bar `"Duyệt N đơn đã chọn"` (disabled when `N > seats_remaining`) & `"Từ chối N đơn đã chọn..."`, and post-submit refresh.
  - `AdminEventDetailPage` (`Người tham dự` tab): bottleneck `<Alert tone="warning">` rendered when `summary.waitlisted > 0 && summary.stale_pending_count > 0` with working `"Lọc đơn chờ > 48h"` CTA, multi-select batch approve/reject flow, and dual refresh of `loadEvent()` + `loadAttendees()`.
- [ ] **Step 3: Implement `BatchReviewModal`, CSS classes, and updates to `AdminRegistrationsQueuePage.tsx` and `AdminEventDetailPage.tsx`.**
- [ ] **Step 4: Run full verification gates:**
  - `cargo fmt --all -- --check`
  - `cargo clippy --all-targets -- -D warnings`
  - `cargo test`
  - `npm.cmd --prefix frontend run lint`
  - `npm.cmd --prefix frontend test`
  - `npm.cmd --prefix frontend run build`

---

## 7. Completion criteria & review questions for user

Before authorizing implementation, please confirm if these details look right:

1. **Curated single-event batch cap (`1..=50` on `API-111`, zero schema migration):** Requires explicit `registration_ids` (preserving human review of reasons/attendance badges rather than blind approve-all), aborts the entire transaction with `403` if the Admin's own application is included (`Q58`/`Q76`) or `409` on state/capacity conflicts, issues `event_tickets` on `approve`, and runs single-pass `waitlist::promote_eligible_in_tx` on `reject`. Confirm?
2. **Post-`starts_at` batch `reject` parity with `API-51` (`Q57`):** Batch `approve` blocks once `starts_at <= now()` (`409 event_not_open_for_registration` with `reason: "started"`), while batch `reject` remains allowed on `published` events after `starts_at` so Admins can also bulk-close `application_expired` rows in one pass (with `auto_promoted_count = 0` after `starts_at`). Keep this parity with `API-50`/`API-51`?
3. **`promoted_at`-aware 48h staleness window (`Q57` / `v1.7`):** Measures pending age from `COALESCE(attendee_applications.promoted_at, event_participations.registered_at)` (default `48` hours, configurable in `settings.registration.default_stale_pending_hours`) and surfaces a warning callout when `waitlisted > 0 && stale_pending_count > 0`. Keep `48` hours as the default threshold?
