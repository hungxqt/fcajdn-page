# Offline-Resilient Event-Day Check-In Queue, Data-Router Unsaved-Form Guards & 20,000-Char Validation Parity Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.
>
> **Execution boundary:** This document is a plan only. Do not implement code, run migrations, install dependencies, commit, or deploy until the user reviews this plan and explicitly authorizes execution. Resolve available equivalents of the template's skill names when implementation is requested. Do not modify `docs/SYSTEM_DESIGN.md`, `install.ps1`, or any other plan during planning.

**Goal:** Keep event-day QR and manual ticket check-in fast and operational through venue/basement Wi-Fi dead-zones via a privacy-preserving encrypted offline roster pack (`API-129`) and idempotent batch scan reconciliation (`API-130`), prevent accidental loss of unsaved drafts across event, speaker proposal, and account forms by upgrading the SPA to React Router v7's Data Router (`createBrowserRouter`) with `useUnsavedChangesGuard`, and fix the live `10,000` vs. `20,000`-character validation mismatch on `AdminEventFormPage.tsx`.

**Architecture:** Zero database schema migrations, zero new Cargo crates, and zero new npm packages:
1. **Privacy-Preserving Offline Check-In Pack (`API-129`) & Idempotent Batch Sync (`API-130`):** Extend `src/models/{event_tickets,event_check_ins}.rs`, `src/views/check_ins.rs`, and `src/controllers/admin_check_ins.rs` following Loco's fat-model / slim-controller pattern. `API-129` (`GET /api/v1/admin/events/{event_id}/check-in-pack`) emits a `Cache-Control: no-store` snapshot for `published` events within `[starts_at - 24h, ends_at)` containing **SHA-256 hex digests** of canonical 20-char `ticket_code`s (`services::tokens::hash`), `ep.pid` (`registration_id`), `u.name`, `participation_type`, and `checked_in_at`—never raw `ticket_code` secrets, never participant `email`s, and never `events.online_url`. On the client (`frontend/src/lib/offlineCheckInStore.ts`), encrypt both the pack and queued scans in `IndexedDB` (with an automatic in-memory ciphertext fallback when `indexedDB` is absent in `jsdom` or restricted private browsing) using an ephemeral non-extractable Web Crypto `AES-GCM-256` `CryptoKey` wiped on `logout()`, `logoutAll()`, `401`, or `now >= expires_at`. Offline scans verify `SHA-256(normalizedCode)` locally in `< 5ms`, detect local duplicates immediately, and flush via `API-130` (`POST /api/v1/admin/events/{event_id}/check-ins/sync`) in chronological order inside isolated per-item locking transactions so one cancelled/revoked ticket (`status: "rejected", error_code: "ticket_not_live"`) never rolls back the other 99 valid check-ins.
2. **React Router v7 Data Router (`createBrowserRouter`) & `useUnsavedChangesGuard`:** Refactor `frontend/src/App.tsx` to export a canonical `appChildRoutes: RouteObject[]` and `appRoutes: RouteObject[]` mounted via `createBrowserRouter(appRoutes)` + `<RouterProvider>` in `frontend/src/main.tsx` (and `createMemoryRouter` in `renderWithDataRouter`), while retaining `export function AppRoutes()` backed by `useRoutes(appChildRoutes)` so 100% of the 26 existing `<MemoryRouter>` Vitest test files remain green. Implement `useUnsavedChangesGuard` (`useBlocker` inside a `UNSAFE_DataRouterContext`-gated child component + accessible `<Modal>` `"Rời trang khi chưa lưu?"` + `window` `beforeunload` + synchronous post-submit & logout/401 bypasses) across `AdminEventFormPage.tsx`, `ApplyToSpeakPage.tsx`, `MySubmissionDetailPage.tsx`, and dirty sections of `AccountPage.tsx`.
3. **Unicode Scalar Length Parity (`20,000` chars):** Align `AdminEventFormPage.tsx` with `src/controllers/admin_events.rs:43, 125` (`DESCRIPTION_MAX = 20_000`) and `src/extractors/valid_json.rs:229-239` (`clean_multi_line` + `validator` `.chars().count()`) using `EVENT_DESCRIPTION_MAX = 20_000` and `countChars` (`Array.from(...).length`) across event and speaker submission forms.

**Tech Stack:** Existing Rust 1.95.0, Loco 1.3.1, Axum 0.8, SeaORM 2.0, PostgreSQL 17, `sha2` 0.10, `hex` 0.4, React 19.3, TypeScript 5.9 (`strict: true`), React Router DOM 7.18 (`7.18.5`), Browser Web Crypto (`SubtleCrypto` `AES-GCM` & `SHA-256`) + `IndexedDB`, Vite 8.3, Vitest 5.1, and Testing Library (`jsdom` 28). Zero new Rust crates, zero new npm packages, zero schema migrations.

**Spec:** Wave 4 — **Finding 30** (Board `#64`), `docs/superpowers/plans/2026-11-17-ticket-check-in.md` (`API-70..72`, deferred *"offline write queue"* at line 52), `src/controllers/admin_check_ins.rs`, `src/models/{event_tickets,event_check_ins}.rs`, `src/controllers/admin_events.rs:43, 125`, `config/production.yaml:53`, `AGENTS.md`, and `.claude/skills/loco/{SKILL,doctrine}.md`. **Assigned API IDs: `API-129..130`.** All new contracts in this document are **Proposed / Pending review**.

---

## Global constraints

- Follow `AGENTS.md`, `.claude/skills/loco/SKILL.md`, and `.claude/skills/loco/doctrine.md`.
- **“Use the batteries.”** Add zero crates to `Cargo.toml` and zero packages to `frontend/package.json`. `sha2 = "0.10"` (`Cargo.toml:52`), `hex = "0.4"` (`Cargo.toml:56`), `services::tokens::hash` (`src/services/tokens.rs:45`), `react-router-dom@^7.18.0` (`frontend/package.json:21`), Web Crypto (`crypto.subtle`), and `IndexedDB` are already present.
- **“Fat model, slim controller.”** Keep check-in pack queries, SHA-256 ticket hashing, window calculations, and transactional per-item sync admission on `src/models/{event_tickets,event_check_ins}.rs` (matching `API-70..72` in `2026-11-17-ticket-check-in.md:20`); keep allowlisted DTO assembly in `src/views/check_ins.rs` and thin HTTP parsing/rendering in `src/controllers/admin_check_ins.rs`.
- **Hard security, privacy, concurrency & CSP invariants (CRITICAL):**
  1. **Zero raw `ticket_code` secrets & zero email PII in `API-129`:** `GET /api/v1/admin/events/{event_id}/check-in-pack` MUST return **only** 64-char lowercase SHA-256 hex digests of canonical 20-char uppercase hex `ticket_code`s (`ticket_code_sha256`), `registration_id` (`event_participations.pid`), `participant_name`, `participation_type`, and `checked_in_at`. Never serialize raw `ticket_code`, `qr_payload`, `users.email`, `users.pid`, or `events.online_url`.
  2. **Omitted `Debug` & credential log hygiene (`SEC`):** `CheckInSyncItemParams`, `CheckInSyncParams`, `CheckInPackResponseView`, and `CheckInSyncResponseView` MUST omit `#[derive(Debug)]` (matching `CheckInParams` in `src/controllers/admin_check_ins.rs:67-73` and `CheckInResponseView` in `src/views/check_ins.rs:39-41`) so raw credentials and participant names never leak into logs. Operational `tracing::info!` records only `event_id`, `total`, `checked_in`, `already_checked_in`, `rejected`, and `duration_ms`.
  3. **Canonical global lock order & deadlock-free per-item isolation (`API-130`):** Never hold a single multi-item transaction across out-of-order `event_participations` IDs (which risks `40P01` deadlocks against concurrent `API-71` door scans or `API-20` cancellations). Execute items in chronological `(scanned_at ASC, original_index ASC)` order, each inside its own short-lived `services::begin_locking_tx` (`SET LOCAL lock_timeout = '3s'`) following the exact lock order of `admit_with_receipt_at` (`src/models/event_check_ins.rs:380-429`): `events FOR UPDATE` → `event_participations FOR UPDATE` → `attendee_applications` / `speaker_submissions` `FOR UPDATE` → `users FOR SHARE` (`sorted_unique_pair(actor.id, part.user_id)`) → `INSERT INTO event_check_ins ... ON CONFLICT DO NOTHING RETURNING id`.
  4. **Append-only `event_check_ins` & `REVOKE UPDATE, DELETE` compatibility:** `API-130` executes only `SELECT` and `INSERT ... ON CONFLICT DO NOTHING` on `event_check_ins`—never `UPDATE` or `DELETE`—preserving original receipts on duplicate scans and remaining 100% compatible with Wave 4 Finding 26's `REVOKE UPDATE, DELETE ON event_tickets, event_check_ins FROM app_runtime;`.
  5. **Wave 4 Finding 23 (`check_in_staff`) compatibility:** `API-129` and `API-130` use the exact same check-in authorization boundary as `API-71` and `API-72` (`RequireAdmin` + `actor.role == Role::Admin` today; drop-in compatible with Finding 23's `RequireEventCheckInAccess` granting global `Admin` or active event-scoped `check_in_staff` / `co_organizer` on `event_id` with zero extra PII exposure).
  6. **Non-extractable Web Crypto `AES-GCM-256` & deterministic session teardown:** `offlineCheckInStore.ts` generates an in-memory, non-extractable `CryptoKey` (`extractable = false`), encrypts every `IndexedDB` record with a fresh 96-bit CSPRNG IV and `{recordKind, userId, eventId}` AAD, and destroys key + storage immediately on `logout()`, `logoutAll()`, `401` (`notifyUnauthorized`), `account_suspended`, or `Date.now() >= Date.parse(pack.expires_at)`.
     > **Superseded for pending check-ins by ADR-056 (Multi-account Switch, 2026-12).** The teardown above now applies only to attendee rosters (check-in packs) and other session-bound data. Pending (unsynced) check-ins are business records bound to the account that scanned them: they are kept across logout, session expiry or revocation, `401`, account switches and restarts, are encrypted per owner in `eventhub-offline-check-in-v2` without attendee names, and leave the device only through a server sync answer, the owner's discard (`POST /api/v1/me/offline-check-ins/discards`), or the sync deadline (24 h after the event ends). See `docs/SYSTEM_DESIGN.md` ADR-056 and section 6.28.
  7. **Strict Production CSP (`config/production.yaml:53`) & Monochromatic Design (`docs/UI_DESIGN/DESIGN.md`):** `script-src 'self'; worker-src 'self' blob:; connect-src 'self' ...; style-src 'self'`. Never inject inline `<script>` or `<style>` tags, never add JSX `style={{ ... }}` attributes (remove legacy inline `style={{ ... }}` in touched lines of `AdminEventFormPage.tsx` and `ApplyToSpeakPage.tsx`), and use existing semantic CSS tokens (`check-in.css`, `global.css`).
- Future verification commands before completion: `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `npm.cmd --prefix frontend run lint`, `npm.cmd --prefix frontend test`, and `npm.cmd --prefix frontend run build`.

---

## 1. Verified baseline and scope

Inspected directly on 2026-11-18 against the live workspace. Recheck line numbers before implementation.

| Existing file | Verified current behavior & exact gap |
|---|---|
| `src/models/event_tickets.rs` (`19–29, 121–170, 194–246`) | Defines `QR_PREFIX = "EH1:"`, `TICKET_CODE_LEN = 20`, `QR_PAYLOAD_LEN = 24`, `MAX_RAW_TICKET_INPUT_BYTES = 64`, `CHECK_IN_EARLY_HOURS = 2`, `normalize_ticket_id`, `parse_ticket_qr`, `check_in_window_bounds` (`[starts_at - 2h, ends_at)`), `is_admissible_participation` (`attendee/registered` \| `speaker/approved`), and `evaluate_live_eligibility`. |
| `src/models/event_check_ins.rs` (`358–552`) | `admit_with_receipt_at` locks `events FOR UPDATE` → `event_participations FOR UPDATE` → `attendee_applications` / `speaker_submissions` `FOR UPDATE` → `users FOR SHARE` (`sorted_unique_pair`), rechecks `admin_row.token_version == actor_token_version`, active status, and `Role::Admin`, validates `[opens_at, closes_at)`, deduplicates `(event_id, user_id)`, and inserts with `ON CONFLICT DO NOTHING RETURNING id`. Has no roster-pack query or timestamp-clamped sync variant. |
| `src/controllers/admin_check_ins.rs` (`68–94, 174–181`) | Registers `POST` (`API-71`) and `GET` (`API-72`) on `/api/v1/admin/events/{event_id}/check-ins` with `with_no_store`. `CheckInParams` omits `Debug`. |
| `src/services/tokens.rs` (`45–47`) | `pub fn hash(raw: &str) -> String` computes lowercase 64-char SHA-256 hex via `hex::encode(Sha256::digest(raw.as_bytes()))`. |
| `src/errors.rs` (`138–145, 227–230, 303–306, 418–421`) | Defines `TicketNotFound` (`404`), `ParticipationIneligible` (`409`), `ParticipantSuspended` (`409`), and `CheckInUnavailable { reason }` (`409`). Needs `CheckInWindowClosed` (`409 check_in_window_closed`) for `API-129`/`API-130` after window closure. |
| `src/controllers/admin_events.rs` (`43, 125, 165`) & `src/extractors/valid_json.rs` (`229–239`) | Backend enforces `pub const DESCRIPTION_MAX: u64 = 20_000;` after `clean_multi_line` (`\r\n` → `\n`, strip control chars except `\n`, `.trim()`), counting Unicode scalar values (`s.chars().count()`). |
| `frontend/src/pages/admin/AdminEventFormPage.tsx` (`103–109, 194, 216, 426`) | **Live bug at lines 107–108:** hardcodes `if (cleanDesc.length < 1 || cleanDesc.length > 10000)` using UTF-16 `.length` instead of `countChars` (`20,000`), rejecting valid `10,001..=20,000`-char event descriptions. Also has zero unsaved-changes guard on `"← Quay lại"` (`216`), `"Hủy"` (`426`), or browser Back/reload. |
| `frontend/src/pages/admin/AdminCheckInPage.tsx` (`314–381`) | `submitCredential` calls `POST /api/v1/admin/events/${eventId}/check-ins` (`retryOnTransient: false`) on every scan; Wi-Fi drops fail immediately with `uncertain` (`network_error`) with zero local verification or offline queue. |
| `frontend/src/main.tsx` (`3, 13–19`) & `frontend/src/App.tsx` (`35–255`) | Mounts legacy `<BrowserRouter>` + `<Routes>`, where React Router `7.18.5` (`chunk-6KYCQHYJ.mjs:6544`) throws `invariant: useBlocker must be used within a data router`. Meanwhile, existing Vitest suites (`AdminCheckIn.test.tsx:103-108`, `EventTicket.test.tsx:5`, `QrScannerPanel.test.tsx:64`, etc.) import `AppRoutes` inside `<MemoryRouter>`. |
| `frontend/src/pages/me/{ApplyToSpeakPage,MySubmissionDetailPage,AccountPage}.tsx` & `SubmissionForm.tsx` | Zero `useBlocker` or `beforeunload` protection across speaker proposal creation (`ApplyToSpeakPage`), inline proposal editing (`MySubmissionDetailPage`), and profile/password/avatar edits (`AccountPage`). `SubmissionForm.tsx:80-91` also checks UTF-16 `.length` instead of imported `countChars`. |
| `frontend/src/context/AuthContext.tsx` (`79–86, 153–165, 235–246`) & `frontend/src/lib/api.ts` (`49–53`) | `logout()`, `logoutAll()`, and `notifyUnauthorized()` clear `sessionStorage` and `avatarCache`; `AppShell.tsx:26-29` calls `logout()` synchronously followed immediately by `navigate('/events')`. |

### Proposed product defaults (for user review)

1. **Assigned API IDs (`API-129..130`, zero migrations):**
   - `API-129`: `GET /api/v1/admin/events/{event_id}/check-in-pack`
   - `API-130`: `POST /api/v1/admin/events/{event_id}/check-ins/sync`
2. **Offline pack download window (`[starts_at - 24h, ends_at)`):** Staff can pre-stage the encrypted check-in pack starting **24 hours before `event.starts_at`** (`CHECK_IN_PACK_LEAD_HOURS = 24`) up until `window_closes_at` (`event.ends_at`), while actual check-in scans remain strictly valid only within `[window_opens_at, window_closes_at) = [starts_at - 2h, ends_at)`. Pack `expires_at` is `min(window_closes_at, generated_at + 36h)`.
3. **Post-event sync grace window (`24h` after `window_closes_at`):** If venue Wi-Fi stays down through the end of an event, staff regaining connectivity within **24 hours after `ends_at`** (`CHECK_IN_SYNC_GRACE_HOURS = 24`, even after `complete_past_events` transitions `events.status` from `published` to `completed`) can still flush scans whose `scanned_at` fell strictly inside `[window_opens_at, window_closes_at)`, with `checked_in_at` clamped into `[window_opens_at, min(server_now, window_closes_at - 1µs)]` while `created_at` records `server_now`. Cancelled or draft events always reject syncs (`409`).
4. **Offline uncached fallback vs. fresh-pack rejection:** When a fresh pack is present (`now < expires_at`), an unknown hash is rejected immediately as `not_in_pack` (with a Secondary `"Xếp hàng chờ máy chủ đối chiếu"` override button solely for attendees approved *after* `pack.generated_at`). If an event went offline before any pack could be downloaded, scans can still be queued as `unverified_offline` with an explicit warning that identity will be verified upon reconnection.

---

## 2. Backend domain, transaction & HTTP API contracts (`API-129..130`)

### 2.1. Ticket hash & window helpers (`src/models/event_tickets.rs` & `src/errors.rs`)

1. **`src/models/event_tickets.rs` additions:**
   - `pub const CHECK_IN_PACK_LEAD_HOURS: i64 = 24;`
   - `pub const CHECK_IN_PACK_MAX_TTL_HOURS: i64 = 36;`
   - `pub const CHECK_IN_SYNC_GRACE_HOURS: i64 = 24;`
   - `pub const CHECK_IN_SYNC_MAX_ITEMS: usize = 100;`
   - `pub fn hash_ticket_code(ticket_code: &str) -> Result<String, AppError>`: validates canonical `[0-9A-F]{20}` and returns `Ok(crate::services::tokens::hash(ticket_code))` (64-char lowercase ASCII hex SHA-256).
   - `pub fn check_in_pack_window_bounds(event: &events::Model) -> (DateTime<Utc>, DateTime<Utc>, DateTime<Utc>)`: returns `(pack_opens_at, window_opens_at, window_closes_at)` where `pack_opens_at = event.starts_at.to_utc() - Duration::hours(CHECK_IN_PACK_LEAD_HOURS)`.
2. **`src/errors.rs` addition:**
   - Add `AppError::CheckInWindowClosed` → HTTP `409 Conflict`, `error: "check_in_window_closed"`, `description: "Khung giờ check-in của sự kiện đã đóng."` (no `errors` payload needed).
   - Reuse existing `AppError::CheckInUnavailable { reason: "pack_not_open" | "not_published" | "cancelled" | "not_open" }` for pre-open/draft/cancelled states.

### 2.2. `API-129` — `GET /api/v1/admin/events/{event_id}/check-in-pack`

- **Auth & Headers:** `RequireAdmin` (compatible with Finding 23 `RequireEventCheckInAccess` for `check_in_staff` / `co_organizer`), `Cache-Control: no-store`.
- **Model method (`event_check_ins::Model::build_check_in_pack_at`):**
  1. Verify active caller (`actor.status != Suspended`, `actor.role == Role::Admin`).
  2. Load `events::Model` by `event_pid` (`404 not_found` if absent).
  3. Compute `(pack_opens_at, window_opens_at, window_closes_at) = check_in_pack_window_bounds(&event)`.
  4. Enforce live event & window preconditions at `now`:
     - `EventStatus::Draft` → `Err(AppError::CheckInUnavailable { reason: "not_published" })` (`409`).
     - `EventStatus::Cancelled` → `Err(AppError::CheckInUnavailable { reason: "cancelled" })` (`409`).
     - `EventStatus::Completed` or `now >= window_closes_at` → `Err(AppError::CheckInWindowClosed)` (`409 check_in_window_closed`).
     - `now < pack_opens_at` (`now < starts_at - 24h`) → `Err(AppError::CheckInUnavailable { reason: "pack_not_open" })` (`409`).
  5. Query active confirmed participants holding an issued `event_tickets` row in a single indexed SQL query:
     ```sql
     SELECT et.ticket_code,
            ep.pid AS registration_id,
            u.name AS participant_name,
            ep.participation_type,
            ci.checked_in_at
       FROM event_participations ep
       JOIN event_tickets et ON et.participation_id = ep.id
       JOIN users u ON u.id = ep.user_id
       LEFT JOIN event_check_ins ci
              ON ci.event_id = ep.event_id AND ci.user_id = ep.user_id
      WHERE ep.event_id = $1
        AND u.status = 'active'
        AND (
          (ep.participation_type = 'attendee' AND ep.status = 'registered')
          OR (ep.participation_type = 'speaker' AND ep.status = 'approved')
        )
      ORDER BY ep.id ASC
     ```
  6. Hash each `et.ticket_code` in Rust via `hash_ticket_code(&row.ticket_code)?` and drop the raw `ticket_code` before constructing the DTO. Compute `expires_at = std::cmp::min(window_closes_at, now + Duration::hours(CHECK_IN_PACK_MAX_TTL_HOURS))`.
- **Response `200 OK` (`CheckInPackResponseView`, `Debug` omitted):**
  ```json
  {
    "event_id": "5b166c36-f283-41c4-8fc2-7a034348c98d",
    "event_title": "Vietnam Rust Meetup",
    "window_opens_at": "2026-12-20T00:00:00Z",
    "window_closes_at": "2026-12-20T05:00:00Z",
    "generated_at": "2026-12-19T14:00:00Z",
    "expires_at": "2026-12-20T05:00:00Z",
    "entries": [
      {
        "ticket_code_sha256": "6b86b273ff34fce19d6b804eff5a3f5747ada4eaa22f1d49c01e52ddb7875b4b",
        "registration_id": "ed546770-27db-4a0d-b841-39a342c85291",
        "participant_name": "Nguyễn Văn An",
        "participation_type": "attendee",
        "checked_in_at": null
      }
    ]
  }
  ```

### 2.3. `API-130` — `POST /api/v1/admin/events/{event_id}/check-ins/sync`

- **Auth & Headers:** `RequireAdmin` (compatible with Finding 23 `check_in_staff`), `Cache-Control: no-store`.
- **Request Body (`CheckInSyncParams`, `#[serde(deny_unknown_fields)]`, `Debug` omitted):**
  ```json
  {
    "items": [
      {
        "client_scan_id": "b19d4e31-3b7b-4f88-9e1d-555555555555",
        "method": "qr",
        "credential": "EH1:7A2F9C10BD63E08452AC",
        "scanned_at": "2026-12-20T01:12:05Z"
      },
      {
        "client_scan_id": "c28a5f42-4c8c-4a99-8f2e-666666666666",
        "method": "manual",
        "credential": "0012-9C10-BD63-E084-52AC",
        "scanned_at": "2026-12-20T01:14:22Z"
      }
    ]
  }
  ```
  - **Batch-level `400 validation_failed` rules:**
    - `items.len()` must be `1..=100` (`code: "range"`, `"Số lượng lượt quét đồng bộ mỗi lần phải từ 1 đến 100."`).
    - All `client_scan_id` UUIDs in `items` must be unique within the request (`code: "duplicate_client_scan_id"`, `"Danh sách đồng bộ chứa client_scan_id bị trùng lặp."`).
    - `method` must be `"qr"` or `"manual"` (`SyncScanMethod` enum with `#[serde(rename_all = "snake_case")]`); `credential` byte length bounded `<= 128` at batch parse (malformed syntax inside `credential` is isolated per-item as `"invalid_qr_payload"` or `"invalid_ticket_id"` so one typo cannot block 99 valid scans).
- **Batch-level event & actor guards (before item loop):**
  1. Load `events::Model` by `event_pid` (`404 not_found` if absent).
  2. Compute `(window_opens_at, window_closes_at) = check_in_window_bounds(&event)` and `sync_closes_at = window_closes_at + Duration::hours(CHECK_IN_SYNC_GRACE_HOURS)`.
  3. Reject batch if:
     - `EventStatus::Draft` → `409 check_in_unavailable` (`reason: "not_published"`).
     - `EventStatus::Cancelled` → `409 check_in_unavailable` (`reason: "cancelled"`).
     - `server_now < window_opens_at` → `409 check_in_unavailable` (`reason: "not_open"` — prevents backdated offline syncs before doors open).
     - `server_now > sync_closes_at` or `window_closes_at <= window_opens_at` → `409 check_in_window_closed`.
- **Per-item isolated execution (`event_check_ins::Model::sync_batch_at`):**
  1. Sort indexed items by `(scanned_at.to_utc(), original_index)` ascending so that if the same participant was scanned twice offline (e.g., QR then manual), the earliest valid scan wins the immutable `event_check_ins` receipt; write outcomes back to `results[original_index]` so response order matches request order.
  2. For each item:
     - **Step A — Credential normalization:** `Qr` → `parse_ticket_qr(&item.credential)` (`Err` → `status: "rejected", error_code: Some("invalid_qr_payload")`); `Manual` → `normalize_ticket_id(&item.credential)` (`Err` → `status: "rejected", error_code: Some("invalid_ticket_id")`).
     - **Step B — Scan window validation & panic-free timestamp clamping:**
       - Let `scanned_utc = item.scanned_at.to_utc()`.
       - If `scanned_utc < window_opens_at` → `status: "rejected", error_code: Some("scanned_before_window_open")`.
       - If `scanned_utc >= window_closes_at` → `status: "rejected", error_code: Some("scanned_after_window_close")`.
       - Compute `max_allowed_instant = std::cmp::min(server_now, window_closes_at - Duration::microseconds(1))` and `clamped_checked_in_at = std::cmp::max(window_opens_at, std::cmp::min(scanned_utc, max_allowed_instant))` (never calls `Ord::clamp`, eliminating any panic risk if `min > max`, while guaranteeing `window_opens_at <= clamped_checked_in_at < window_closes_at` and `clamped_checked_in_at <= server_now`).
     - **Step C — Per-item locking transaction (`begin_locking_tx`):**
       - Lock `events FOR UPDATE` → lookup `(ticket, part)` scoped to `event.id` (missing or wrong event → rollback & return `status: "rejected", error_code: Some("ticket_not_found")` with `ticket_id: None, participant: None`) → lock `event_participations FOR UPDATE` → lock `attendee_applications` / `speaker_submissions` `FOR UPDATE` → lock `users FOR SHARE` (`sorted_unique_pair(actor.id, part.user_id)`).
       - Recheck `admin_row`: stale `token_version` (`401`), `Suspended` (`403`), or non-Admin (`403`) aborts the entire HTTP request immediately.
       - Recheck live event status under lock (`Draft` / `Cancelled` aborts with `409 check_in_unavailable`; `Published` or `Completed` within `sync_closes_at` proceeds).
       - Recheck participant & participation live eligibility:
         - `participant.account_status()? != AccountStatus::Active` → rollback & return `status: "rejected", error_code: Some("participant_suspended")`.
         - `!TicketModel::is_admissible_participation(&part)` (cancelled, withdrawn, rejected, pending, waitlisted) → rollback & return `status: "rejected", error_code: Some("ticket_not_live")`.
       - Check `(event_id, user_id)` in `event_check_ins`: if present, commit & return `status: "already_checked_in"` with the **original** `CheckInReceiptView`.
       - Otherwise `INSERT INTO event_check_ins (pid, ticket_id, event_id, user_id, checked_in_by, checked_in_at, method, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $8) ON CONFLICT DO NOTHING RETURNING id` where `$6 = clamped_checked_in_at.fixed_offset()` and `$8 = server_now.fixed_offset()`, committing and returning `status: "checked_in"` (or rereading the winning row as `"already_checked_in"` on race).
       - If a transient lock timeout (`AppError::ServiceUnavailable`, SQLSTATE `55P03`/`40001`/`40P01`) occurs on one item after earlier items already committed, record `status: "rejected", error_code: Some("service_unavailable")` for that item so previously committed items return cleanly and the client retains only `"service_unavailable"` items in its retry queue.
- **Response `200 OK` (`CheckInSyncResponseView`, `Debug` omitted):**
  ```json
  {
    "event_id": "5b166c36-f283-41c4-8fc2-7a034348c98d",
    "summary": {
      "total": 3,
      "checked_in": 1,
      "already_checked_in": 1,
      "rejected": 1
    },
    "results": [
      {
        "client_scan_id": "b19d4e31-3b7b-4f88-9e1d-555555555555",
        "status": "checked_in",
        "ticket_id": "7A2F9C10BD63E08452AC",
        "participant": { "name": "Nguyễn Văn An", "type": "attendee" },
        "check_in": {
          "id": "7f1c050b-51ee-4307-8d20-2b03100314c2",
          "checked_in_at": "2026-12-20T01:12:05Z",
          "method": "qr",
          "checked_in_by": { "id": "9ec82871-d806-43dd-9871-40e7a8060729", "name": "Quản Trị Viên" }
        },
        "error_code": null,
        "error_message": null
      },
      {
        "client_scan_id": "c28a5f42-4c8c-4a99-8f2e-666666666666",
        "status": "rejected",
        "ticket_id": null,
        "participant": null,
        "check_in": null,
        "error_code": "ticket_not_live",
        "error_message": "Vé không còn đủ điều kiện check-in (đơn đã hủy hoặc rút)."
      }
    ]
  }
  ```
  *(Note on Wave 3 Finding 16 `ts-rs` compatibility: if Finding 16 has landed when implementing, annotate `CheckInPackEntryView`, `CheckInPackResponseView`, `CheckInSyncSummaryView`, `CheckInSyncItemView`, and `CheckInSyncResponseView` with `#[derive(ts_rs::TS)]` and `#[ts(type = "number")]` on summary counts while keeping `Debug` omitted.)*

---

## 3. Frontend Encrypted Offline Check-In Store & `AdminCheckInPage` UX Contract

### 3.1. Web Crypto `AES-GCM-256` + `IndexedDB` Store (`frontend/src/lib/offlineCheckInStore.ts`)

1. **Cryptographic Primitives:**
   - `sha256Hex(asciiInput: string): Promise<string>`: encodes `asciiInput` with `TextEncoder`, calls `crypto.subtle.digest('SHA-256', bytes)`, and formats 64 lowercase hex characters (matching `src/services/tokens.rs:45` byte-for-byte).
   - Ephemeral session key (`sessionKeyPromise: Promise<CryptoKey> | null`):
     ```ts
     crypto.subtle.generateKey(
       { name: 'AES-GCM', length: 256 },
       false, // non-extractable
       ['encrypt', 'decrypt'],
     )
     ```
   - Every stored record (`EncryptedEnvelope { v: 1; ivBase64: string; ciphertextBase64: string; expiresAtMs: number }`) uses a fresh 12-byte random IV (`crypto.getRandomValues(new Uint8Array(12))`) and `additionalData = new TextEncoder().encode(\`eventhub:offline-checkin:v1:\${kind}:\${actorUserId}:\${eventId}\`)`.
   - Because `sessionKeyPromise` lives strictly in tab JS memory, closing the tab permanently discards the key; any stale `IndexedDB` ciphertext from a prior tab fails AES-GCM authentication on read and is automatically deleted.
2. **Dual Storage Backend (`IndexedDB` + `jsdom` In-Memory Ciphertext Fallback):**
   - Database `'eventhub_offline_checkin_v1'` with object stores `'packs'` (keyed by `${actorUserId}:${eventId}`) and `'scan_queue'` (keyed by `${actorUserId}:${eventId}`).
   - When `typeof indexedDB === 'undefined'` (e.g., `jsdom` in Vitest) or `indexedDB.open` throws `SecurityError`, transparently fall back to an internal `Map<string, EncryptedEnvelope>` while **still executing real `crypto.subtle` AES-GCM encrypt/decrypt and SHA-256** so unit tests exercise the real cryptographic path.
   - Bound `scan_queue` to at most `500` unsynced items per event (`MAX_OFFLINE_QUEUE_PER_EVENT = 500`).
3. **Mandatory Destruction Hooks (`destroyOfflineCheckInState()`):**
   - Increments `keyEpoch` (invalidating in-flight operations), nulls `sessionKeyPromise`, clears in-memory ciphertext maps, and clears/deletes `'eventhub_offline_checkin_v1'` in `IndexedDB`.
   - Invoked synchronously from:
     - `AuthContext.tsx`: `logout()`, `logoutAll()`, `handleUnauthorized()`, and `suspended` / `401` / `403` session resets.
     - `frontend/src/lib/api.ts`: `notifyUnauthorized()` and automatic `401` handling (`line 220`).
     - Any read where `Date.now() >= envelope.expiresAtMs` (`pack.expires_at`).

### 3.2. `AdminCheckInPage.tsx` & `CheckInResult.tsx` Offline Workflow

1. **Pack Preload & Readiness Bar:**
   - When `selectedEvent` is `published` and `Date.now()` is within `[starts_at - 24h, ends_at)`, `AdminCheckInPage` fetches `GET /api/v1/admin/events/${selectedEvent.id}/check-in-pack` (`API-129`) and saves it via `saveEncryptedCheckInPack(user.id, pack)`.
   - Renders an accessible readiness & sync bar inside the selected-event card:
     - Online + fresh pack: `"Sẵn sàng ngoại tuyến · {entries.length} vé đã mã hóa cục bộ"` + `"Cập nhật gói ngoại tuyến"` button.
     - Offline (`!isOnline`): `"Đang ngoại tuyến — đối chiếu mã băm SHA-256 cục bộ & xếp hàng đồng bộ"`.
     - Pending queue (`queuedScans.length > 0`): badge `"Chờ đồng bộ: {N}"` + primary button **`"Đồng bộ {N} lượt quét"`**.
2. **Offline Scan Verification (`submitCredential` fallback):**
   - Triggered immediately when `navigator.onLine === false` OR when `POST /api/v1/admin/events/${eventId}/check-ins` (`API-71`) throws `isUncertainCheckInError(err)` (`status === 0` / `network_error` / `408` / `502` / `504`).
   - Validates client time against `[window_opens_at, window_closes_at)` (`computeCheckInWindowBounds`); rejects out-of-window scans locally without queueing.
   - Extracts canonical 20-char `code` (`normalizeTicketIdInput` for manual; strip `'EH1:'` after `isValidTicketQrPayload` for QR) and computes `digest = await sha256Hex(code)`.
   - Evaluates against decrypted pack + decrypted `scan_queue` for `eventId`:
     - **`already_checked_in_offline`:** `entry?.checked_in_at !== null` OR `scan_queue` already contains `digest` or `entry?.registration_id` → shows duplicate warning banner with `participant_name`, role badge, and prior check-in/scan timestamp; does **not** enqueue a duplicate item.
     - **`verified_offline`:** `entry` found in fresh pack with `checked_in_at === null` → appends `{ client_scan_id: crypto.randomUUID(), method, credential, ticket_code_sha256: digest, registration_id: entry.registration_id, participant_name: entry.participant_name, participation_type: entry.participation_type, scanned_at: new Date().toISOString() }` to encrypted `scan_queue`, marks `entry.checked_in_at` locally in the encrypted pack, clears manual input on manual entry, and renders `"Đã xác thực ngoại tuyến — chờ đồng bộ"` with `entry.participant_name` and role badge so door staff can verify the attendee immediately.
     - **`not_in_pack`:** Fresh pack exists (`now < expires_at`) and `digest` is absent → renders `"Không tìm thấy vé trong gói dữ liệu ngoại tuyến"` (noting `pack.generated_at` and offering an explicit secondary `"Xếp hàng chờ máy chủ đối chiếu"` action only if staff suspects approval occurred after `pack.generated_at`).
     - **`unverified_offline`:** No fresh pack is cached → queues scan and renders `"Đã lưu hàng đợi ngoại tuyến (chưa xác thực danh tính)"` warning staff to verify ID or sync when online.
3. **Auto-Sync & Reconciliation (`flushOfflineQueue`):**
   - Subscribes to `window` `'online'` and `'offline'` events (plus `'visibilitychange'` when returning to foreground online), protected by a synchronous `syncInFlightRef` mutex.
   - Replays queued items in batches of up to `100` (`API-130`).
   - Removes `checked_in` and `already_checked_in` items from `scan_queue`; retains `"service_unavailable"` items for retry; moves terminal `rejected` items (`ticket_not_live`, `participant_suspended`, `ticket_not_found`, `scanned_before_window_open`, `scanned_after_window_close`, `invalid_ticket_id`, `invalid_qr_payload`) into a dismissible **Sync Conflict Summary** alert on `AdminCheckInPage` so staff see exact rejected items, then refreshes `fetchHistory` (`API-72`) and refreshes the offline pack (`API-129`).

---

## 4. React Router v7 Data Router, `useUnsavedChangesGuard` & `20,000`-Char Validation Parity

### 4.1. Data Router Upgrade (`frontend/src/{App,main}.tsx`) & Vitest Compatibility (`frontend/src/test/routerTestUtils.tsx`)

1. **`frontend/src/App.tsx` dual-compatible route table:**
   - Convert the 28 `<Route>` declarations into `export const appChildRoutes: RouteObject[]` (preserving exact paths, `<GuestOnly>`, `<RequireAuth>`, and `<RequireAdmin>` wrappers—and compatible with Wave 3 Finding 16's `React.lazy()` elements).
   - Export `appRoutes: RouteObject[]`:
     ```tsx
     function RootLayout() {
       return (
         <AuthProvider>
           <AppShell>
             <Outlet />
           </AppShell>
         </AuthProvider>
       );
     }

     export const appRoutes: RouteObject[] = [
       {
         id: 'root',
         element: <RootLayout />,
         children: appChildRoutes,
       },
     ];
     ```
   - **Preserve `export function AppRoutes()` for existing `<MemoryRouter>` Vitest suites:**
     ```tsx
     export function AppRoutes() {
       const element = useRoutes(appChildRoutes);
       return <AppShell>{element}</AppShell>;
     }
     ```
     Because `AdminCheckIn.test.tsx`, `EventTicket.test.tsx`, `QrScannerPanel.test.tsx`, and 23 other Vitest files render `<MemoryRouter initialEntries={[...]}><AuthProvider><AppRoutes /></AuthProvider></MemoryRouter>`, keeping `AppRoutes` backed by `useRoutes(appChildRoutes)` avoids React Router v7's nested `<Router>` invariant (`chunk-6KYCQHYJ.mjs:7149`) and keeps 100% of existing tests green without duplicate route definitions.
2. **`frontend/src/main.tsx`:**
   - Replace `<BrowserRouter><App /></BrowserRouter>` with `const router = createBrowserRouter(appRoutes);` and `<RouterProvider router={router} />`.
3. **`frontend/src/test/routerTestUtils.tsx` (new shared test helper):**
   - Export `renderWithDataRouter(initialEntries: InitialEntry[] = ['/'], routes: RouteObject[] = appRoutes)` returning `{ router, ...render(<RouterProvider router={router} />) }` via `createMemoryRouter(routes, { initialEntries })` so Vitest suites can test real `useBlocker` SPA link/back/cancel interception end-to-end.

### 4.2. `useUnsavedChangesGuard` (`frontend/src/hooks/useUnsavedChangesGuard.tsx`)

- **Why naive `useBlocker(isDirty)` fails in React Router `7.18.5` (`chunk-6KYCQHYJ.mjs:6543-6580`):**
  1. Calling `useBlocker` when `UNSAFE_DataRouterContext` is `null` (inside plain `<MemoryRouter>` unit tests) throws an invariant error, while calling `useBlocker` inside an `if` violates `react-hooks/rules-of-hooks`.
  2. `useBlocker` updates its registered `blockerFunction` inside `useEffect` *after* commit (`chunk-6KYCQHYJ.mjs:6575-6579`). When an `async` `handleSubmit` resolves `await apiFetch(...)` and immediately calls `navigate(...)` on the next line (`AdminEventFormPage.tsx:194`, `ApplyToSpeakPage.tsx:55`), queued `setState` updates have not committed yet—so `useBlocker(isDirty)` falsely blocks the post-save redirect!
  3. Clicking `"Đăng xuất"` in `AppShell.tsx:26-29` calls `logout()` (`clearSession()`) followed synchronously by `navigate('/events')` before `<RequireAuth>` unmounts—so an unguarded blocker would trap logout.
- **Clean, lint-compliant solution:**
  1. `useUnsavedChangesGuard(isDirty: boolean)` maintains:
     - `isDirtyRef` synced in `useEffect`, plus a synchronous `bypassRef` (`allowNextNavigation()` flips `bypassRef.current = true` immediately before post-submit `navigate(...)`).
     - `shouldBlock: BlockerFunction`: returns `true` **only** when `!bypassRef.current && isDirtyRef.current && loadSession() !== null && currentLocation.pathname !== nextLocation.pathname` (never blocks same-pathname search/hash updates, post-save redirects, or `logout()` / `401` redirects where `sessionStorage` was already cleared).
     - `window` `beforeunload` `useEffect`: attaches `beforeunload` (`e.preventDefault(); e.returnValue = '';`) whenever `isDirty` is `true` and resets `bypassRef.current = false` when `isDirty` returns to `false`.
     - `confirmDiscard(onConfirm: () => void)`: if `!isDirty`, runs `onConfirm()` immediately; if `isDirty`, opens the same confirmation `<Modal>` for in-page state resets (such as inline `"Hủy"` on `MySubmissionDetailPage.tsx`).
  2. `<UnsavedChangesModal>` (returned as `unsavedChangesModal: ReactNode` from the hook):
     - Checks `const dataRouterCtx = useContext(UNSAFE_DataRouterContext);`.
     - When `dataRouterCtx !== null`, mounts `<DataRouterBlockerBridge>` which calls `useBlocker(shouldBlock)` unconditionally at top level (100% compliant with `react-hooks/rules-of-hooks`) and auto-calls `blocker.reset()` if `isDirty` turns `false` while blocked.
     - Renders `<Modal open={isBlocked || pendingLocalDiscard !== null} title="Rời trang khi chưa lưu?" onClose={handleStay}>` with body `"Bạn có thay đổi chưa lưu trên biểu mẫu này. Nếu rời đi ngay bây giờ, các nội dung vừa chỉnh sửa sẽ bị mất."`, secondary button **`"Ở lại chỉnh sửa"`** (`blocker.reset()`), and destructive button **`"Rời trang"`** (`blocker.proceed()` / `pendingLocalDiscard()`).

### 4.3. Form Dirty Tracking & `20,000`-Char Unicode Scalar Parity

1. **`frontend/src/lib/validation.ts`:**
   - Export `export const EVENT_TITLE_MIN = 3;`, `export const EVENT_TITLE_MAX = 200;`, `export const EVENT_DESCRIPTION_MAX = 20_000;`, `export const SUBMISSION_TITLE_MIN = 3;`, `export const SUBMISSION_TITLE_MAX = 200;`, `export const SUBMISSION_DESCRIPTION_MAX = 5000;`, `export const SUBMISSION_BIO_MAX = 2000;`, `export const SUBMISSION_NOTES_MAX = 2000;`.
   - Export `normalizeMultiLineForValidation(raw: string): string` (`raw.replace(/\r\n/g, '\n').replace(/[^\n\P{Cc}]/gu, '').trim()` after rejecting `\0`, stripping all Unicode `Cc` control characters other than `\n` so pasted tabs/CRs match `clean_multi_line` in `src/extractors/valid_json.rs:233-238` 1:1) and `normalizeSingleLineForValidation(raw: string): string` (`raw.replace(/\p{Cc}/gu, '').trim()` after rejecting `\0`, matching `clean_single_line` in `valid_json.rs:218-222`).
2. **`AdminEventFormPage.tsx`:**
   - **Fix `10,000` → `20,000` bug (`lines 102–109`):** Reject NUL characters (`\0`), compute `cleanTitle = normalizeSingleLineForValidation(title)` with `countChars(cleanTitle)` (`3..=200`), and compute `cleanDesc = normalizeMultiLineForValidation(description)` with `descLen = countChars(cleanDesc)` against `1..=EVENT_DESCRIPTION_MAX` (`20,000`), updating the error message to `'Mô tả sự kiện cần từ 1 đến 20000 ký tự.'` and adding a live hint `${countChars(normalizeMultiLineForValidation(description))}/${EVENT_DESCRIPTION_MAX} ký tự` on `<TextareaField id="ev-description">`.
   - **Wire `useUnsavedChangesGuard(isDirty)`:** Compare current form fields against create defaults (`mode === 'create'`) or loaded `originalEvent` snapshot (`mode === 'edit'`, `false` while `loading || Boolean(loadError)`). Call `allowNextNavigation()` immediately before `navigate(\`/admin/events/\${saved.id}\`)` (`line 194`), render `{unsavedChangesModal}`, and replace the 3 legacy inline `style={{ ... }}` attributes (`lines 216, 290, 376`) with semantic classes in `global.css`.
3. **`SubmissionForm.tsx`, `ApplyToSpeakPage.tsx`, & `MySubmissionDetailPage.tsx`:**
   - In `SubmissionForm.tsx`: switch `topic_title`, `topic_description`, `speaker_bio`, and `notes_to_admin` validation (`lines 80–91`) from UTF-16 `.length` to `countChars(...)` over `normalizeSingleLineForValidation` / `normalizeMultiLineForValidation` (after rejecting `\0`), and add optional `onDirtyChange?: (isDirty: boolean) => void` comparing current fields against `initialValues` and `fallback`.
   - In `ApplyToSpeakPage.tsx`: wire `useUnsavedChangesGuard(isDirty)`, call `allowNextNavigation()` right before `navigate(\`/me/submissions/\${created.id}\`, { replace: true })` (`line 55`), render `{unsavedChangesModal}`, and replace the 2 inline `style={{ ... }}` attributes (`lines 96, 101`) with `global.css` classes (`.page-narrow-760`, `.link-underline`).
   - In `MySubmissionDetailPage.tsx`: wire `useUnsavedChangesGuard(editing && editDirty)`, reset `editDirty` on save/withdraw/exit, wrap inline `onCancel` (`line 365`) in `confirmDiscard(() => { setEditing(false); setEditError(null); setEditDirty(false); })`, and render `{unsavedChangesModal}`.
4. **`AccountPage.tsx` (+ `AvatarEditor.tsx`):**
   - Add optional `onDirtyChange?: (isDirty: boolean) => void` to `AvatarEditor.tsx` (`selectedFile !== null || phase === 'uploading' || phase === 'processing'`).
   - In `AccountPage.tsx`: compute `isNameDirty = Boolean(user) && name !== user.name` (updating `setName(updated.name)` on `handleSaveName` success at `line 133` so trailing whitespace does not leave `isNameDirty` stuck `true`), `isPasswordDirty = currentPassword.length > 0 || newPassword.length > 0`, and `isAccountDirty = isNameDirty || isPasswordDirty || isAvatarDirty`. Wire `useUnsavedChangesGuard(isAccountDirty)` and render `{unsavedChangesModal}`.

---

## 5. File and interface map

| File | Planned change |
|---|---|
| `src/errors.rs` | Add `AppError::CheckInWindowClosed` (`409 check_in_window_closed`). |
| `src/models/event_tickets.rs` | Add `CHECK_IN_PACK_LEAD_HOURS` (`24`), `CHECK_IN_PACK_MAX_TTL_HOURS` (`36`), `CHECK_IN_SYNC_GRACE_HOURS` (`24`), `CHECK_IN_SYNC_MAX_ITEMS` (`100`), `hash_ticket_code`, and `check_in_pack_window_bounds`. |
| `src/models/event_check_ins.rs` | Add `CheckInPackEntryRow`, `CheckInPackBundle`, `SyncScanMethod`, `SyncScanInput`, `SyncScanStatus`, `SyncScanItemOutcome`, `SyncBatchOutcome`, `Model::build_check_in_pack` / `build_check_in_pack_at`, and `Model::sync_batch` / `sync_batch_at` (chronological sort + per-item `begin_locking_tx` isolation + timestamp clamping). |
| `src/views/check_ins.rs` | Add `CheckInPackEntryView`, `CheckInPackResponseView`, `CheckInSyncSummaryView`, `CheckInSyncItemView`, and `CheckInSyncResponseView` (`Debug` omitted on response envelopes). |
| `src/controllers/admin_check_ins.rs` | Add `GET /{event_id}/check-in-pack` (`API-129`) and `POST /{event_id}/check-ins/sync` (`API-130`) with `CheckInSyncParams` (`Debug` omitted, `deny_unknown_fields`, `1..=100` & unique `client_scan_id` validation) and `with_no_store`. |
| `tests/requests/admin_check_ins.rs` | Add end-to-end integration tests for `API-129` (pack window bounds, SHA-256 verification, zero raw `ticket_code` / `email` leakage, `no-store`, authz) and `API-130` (partial-batch rejection isolation for `ticket_not_live` / `participant_suspended` / `ticket_not_found`, timestamp clamping, duplicate idempotency, chronological ordering, post-end sync grace). |
| `frontend/src/types/api.ts` & `frontend/src/lib/errors.ts` | Add `CheckInPackEntryView`, `CheckInPackResponse`, `CheckInSyncItemPayload`, `CheckInSyncRequestPayload`, `CheckInSyncItemResult`, `CheckInSyncResponse`, and Vietnamese error mappings for `check_in_window_closed` & `pack_not_open`. |
| `frontend/src/lib/offlineCheckInStore.ts` | Web Crypto `AES-GCM-256` (non-extractable `CryptoKey` + AAD) + `SHA-256` + `IndexedDB` store with `jsdom` ciphertext fallback and `destroyOfflineCheckInState()`. |
| `frontend/src/context/AuthContext.tsx` & `frontend/src/lib/api.ts` | Invoke `destroyOfflineCheckInState()` on `logout()`, `logoutAll()`, `notifyUnauthorized()`, and `401` / `account_suspended` clears. |
| `frontend/src/components/check-in/CheckInResult.tsx`, `check-in.css`, & `frontend/src/pages/admin/AdminCheckInPage.tsx` | Offline pack preload, readiness/queue bar, `< 5ms` local SHA-256 verification (`verified_offline`, `already_checked_in_offline`, `not_in_pack`, `unverified_offline`), auto/manual `"Đồng bộ N lượt quét"` batch flush, and sync conflict summary. |
| `frontend/src/{App,main}.tsx` & `frontend/src/test/routerTestUtils.tsx` | Upgrade entry to `createBrowserRouter(appRoutes)` + `<RouterProvider>`, retain `AppRoutes` (`useRoutes(appChildRoutes)`) for `<MemoryRouter>` test compatibility, and add `renderWithDataRouter`. |
| `frontend/src/hooks/useUnsavedChangesGuard.tsx` | Data-router-safe `useBlocker` bridge + `<Modal>` `"Rời trang khi chưa lưu?"` + `beforeunload` + `allowNextNavigation` & `confirmDiscard` + logout/401 bypass. |
| `frontend/src/lib/validation.ts`, `frontend/src/pages/admin/AdminEventFormPage.tsx`, `frontend/src/components/submissions/SubmissionForm.tsx`, `frontend/src/pages/me/{ApplyToSpeakPage,MySubmissionDetailPage,AccountPage}.tsx`, `frontend/src/components/account/AvatarEditor.tsx`, & `frontend/src/styles/global.css` | Fix `AdminEventFormPage` `20,000`-char `countChars` parity + `SubmissionForm` `countChars` parity, wire `useUnsavedChangesGuard` across all 4 form surfaces, and replace touched inline `style={{ ... }}` attributes with `global.css` classes. |
| `frontend/src/components/__tests__/{OfflineCheckIn,UnsavedFormGuards}.test.tsx` | Comprehensive Vitest suites covering Web Crypto encryption/teardown, offline QR/manual scan & batch sync reconciliation, Data Router `useBlocker` modal/bypass/logout flows, `<MemoryRouter>` compatibility, and `20,000`-char Unicode scalar validation. |

---

## 6. Implementation tasks

### Task 1: Backend Offline Check-In Pack (`API-129`) & Isolated Batch Sync (`API-130`)

**Files:**
- Modify: `src/errors.rs`, `src/models/event_tickets.rs`, `src/models/event_check_ins.rs`, `src/views/check_ins.rs`, `src/controllers/admin_check_ins.rs`, `tests/requests/admin_check_ins.rs`

- [ ] **Step 1: Write failing model & request integration tests** in `src/models/event_check_ins.rs` (`#[cfg(test)]` / `tests/models/`) and `tests/requests/admin_check_ins.rs` asserting:
  1. `API-129` returns `200 OK` (`Cache-Control: no-store`) for `published` events within `[starts_at - 24h, ends_at)`, includes only active `attendee/registered` and `speaker/approved` participants with `ticket_code_sha256 == sha256_hex(ticket_code)`, and contains **zero** occurrences of raw `ticket_code`, `EH1:`, participant `email`, or `online_url` anywhere in the response text.
  2. `API-129` returns `409 check_in_unavailable` (`pack_not_open`) before `starts_at - 24h`, `409 check_in_unavailable` (`not_published` / `cancelled`) for `draft` / `cancelled` events, `409 check_in_window_closed` at or after `ends_at` (and on `completed` events), `404` for unknown `event_id`, and `401`/`403` for guests/non-admins/suspended admins.
  3. `API-130` replays a mixed batch (valid QR scan, valid manual scan with hyphens/lowercase, duplicate scan of same person, cancelled attendee `ticket_not_live`, suspended user `participant_suspended`, wrong-event ticket `ticket_not_found`, and out-of-window `scanned_before_window_open` / `scanned_after_window_close`), committing all valid items while isolating each rejected item with exact `error_code` and zero cross-event PII leakage.
  4. `API-130` clamps a fast client clock (`scanned_at > server_now`) to `server_now`, clamps post-end sync (`server_now >= ends_at` within 24h grace, including after `events.status = 'completed'`) into `[opens_at, closes_at)`, orders two offline scans for the same person by `scanned_at ASC` so the earlier scan wins the receipt while preserving request array order in `results`, and rejects `0` items, `101` items, or duplicate `client_scan_id`s with `400 validation_failed`.
- [ ] **Step 2: Implement `AppError::CheckInWindowClosed`, `event_tickets` hash/window helpers, `event_check_ins::Model::{build_check_in_pack_at, sync_batch_at}`, `check_ins` views (`Debug` omitted), and `admin_check_ins` routes.**
- [ ] **Step 3: Run `cargo test --lib check_in`, `cargo test --test mod requests::admin_check_ins`, and `cargo clippy --all-targets -- -D warnings`** and verify green.

### Task 2: Encrypted `offlineCheckInStore` & `AdminCheckInPage` Offline Queue / Sync UI

**Files:**
- Create: `frontend/src/lib/offlineCheckInStore.ts`, `frontend/src/components/__tests__/OfflineCheckIn.test.tsx`
- Modify: `frontend/src/types/api.ts`, `frontend/src/lib/errors.ts`, `frontend/src/lib/api.ts`, `frontend/src/context/AuthContext.tsx`, `frontend/src/components/check-in/CheckInResult.tsx`, `frontend/src/components/check-in/check-in.css`, `frontend/src/pages/admin/AdminCheckInPage.tsx`

- [ ] **Step 1: Write failing Vitest tests** in `OfflineCheckIn.test.tsx` verifying:
  1. `offlineCheckInStore` encrypts packs and scan queues with non-extractable `AES-GCM-256` (`crypto.subtle.exportKey` throws `InvalidAccessError`; raw `participant_name` and `credential` never appear in serialized backing storage), rejects AAD tampering across `eventId`/`userId`, purges expired packs (`now >= expires_at`), and wipes everything on `logout()`, `logoutAll()`, and `401` responses.
  2. When `navigator.onLine === false` (or `POST .../check-ins` fails with `network_error`), scanning/entering a valid ticket in the pack renders `"Đã xác thực ngoại tuyến — chờ đồng bộ"` with `participant_name` and role badge; scanning the same ticket (or QR + manual for the same `registration_id`) renders `"Đã check-in"` duplicate warning without double-queueing; scanning an unknown ticket when a fresh pack is loaded renders `"Không tìm thấy vé trong gói dữ liệu ngoại tuyến"`.
  3. Firing `window` `online` (or clicking `"Đồng bộ N lượt quét"`) flushes queued items via `POST /api/v1/admin/events/{id}/check-ins/sync`, clears `checked_in` / `already_checked_in` items, displays a dismissible reconciliation summary for any `ticket_not_live` rejected item, and reloads `API-72` attendance history.
- [ ] **Step 2: Implement `offlineCheckInStore.ts`, `AuthContext` / `api.ts` teardown hooks, and `AdminCheckInPage.tsx` / `CheckInResult.tsx` offline verification & batch sync.**
- [ ] **Step 3: Run `npm.cmd --prefix frontend test -- OfflineCheckIn` and `npm.cmd --prefix frontend test -- AdminCheckIn`** and verify green.

### Task 3: React Router v7 Data Router (`createBrowserRouter`) & `useUnsavedChangesGuard`

**Files:**
- Create: `frontend/src/hooks/useUnsavedChangesGuard.tsx`, `frontend/src/test/routerTestUtils.tsx`, `frontend/src/components/__tests__/UnsavedFormGuards.test.tsx`
- Modify: `frontend/src/App.tsx`, `frontend/src/main.tsx`

- [ ] **Step 1: Write failing Vitest tests** in `UnsavedFormGuards.test.tsx` asserting:
  1. Rendering `appRoutes` via `renderWithDataRouter` blocks `<Link>`, `navigate(...)`, and back navigation when `isDirty === true`, opens `<Modal>` titled `"Rời trang khi chưa lưu?"`, stays on the form when clicking `"Ở lại chỉnh sửa"` or pressing `Escape`, and navigates when clicking `"Rời trang"`.
  2. Calling `allowNextNavigation()` immediately before `navigate(...)` in an `async` submit handler bypasses the blocker synchronously with zero modal flash.
  3. Calling `logout()` or receiving a `401` (`clearSession()`) while a form is dirty navigates cleanly to `/events` or `/login` without trapping the user behind `"Rời trang khi chưa lưu?"`.
  4. `beforeunload` calls `preventDefault()` when `isDirty === true` and does not fire when clean; rendering a guarded component inside legacy `<MemoryRouter><AuthProvider><AppRoutes /></AuthProvider></MemoryRouter>` does **not** throw.
- [ ] **Step 2: Refactor `App.tsx` (`appChildRoutes`, `appRoutes`, and `<MemoryRouter>`-compatible `AppRoutes`), update `main.tsx` to `createBrowserRouter(appRoutes)` + `<RouterProvider>`, and implement `useUnsavedChangesGuard.tsx` + `routerTestUtils.tsx`.**
- [ ] **Step 3: Run `npm.cmd --prefix frontend test`** and verify both `UnsavedFormGuards.test.tsx` and all existing `<MemoryRouter>` test suites pass.

### Task 4: Wire Form Guards Across All 4 Pages & Fix `20,000`-Char Validation Parity

**Files:**
- Modify: `frontend/src/lib/validation.ts`, `frontend/src/pages/admin/AdminEventFormPage.tsx`, `frontend/src/components/submissions/SubmissionForm.tsx`, `frontend/src/pages/me/ApplyToSpeakPage.tsx`, `frontend/src/pages/me/MySubmissionDetailPage.tsx`, `frontend/src/pages/me/AccountPage.tsx`, `frontend/src/components/account/AvatarEditor.tsx`, `frontend/src/styles/global.css`, `frontend/src/components/__tests__/UnsavedFormGuards.test.tsx`

- [ ] **Step 1: Expand `UnsavedFormGuards.test.tsx` with failing page-level tests** covering:
  1. `AdminEventFormPage` (`create` & `edit`): accepts `15,000`-char and `20,000`-Unicode-scalar descriptions (including multi-code-unit emoji like `'🚀'.repeat(15_000)` whose UTF-16 `.length` is `30,000` but `countChars` is `15,000`, as well as `20,000` scalars padded with pasted `\t` / `\r\n` control characters stripped by `normalizeMultiLineForValidation`), rejects `20,001` Unicode scalars with `'Mô tả sự kiện cần từ 1 đến 20000 ký tự.'`, blocks `"← Quay lại"` / `"Hủy"` when dirty, and navigates without blocking on successful `POST` / `PATCH`.
  2. `ApplyToSpeakPage` & `MySubmissionDetailPage`: blocks route departure on dirty `SubmissionForm`, prompts on inline `"Hủy"` in `MySubmissionDetailPage` when edited, closes immediately without prompt when clean, and bypasses guard on successful proposal submit/save.
  3. `AccountPage`: blocks route departure when display name is modified (`name !== user.name`), password inputs are non-empty, or `AvatarEditor` holds an uncommitted file selection; resets `isDirty` cleanly after saving name (including trimmed whitespace) or changing password.
  4. Zero `[style]` inline attributes on touched elements in `AdminEventFormPage` and `ApplyToSpeakPage`.
- [ ] **Step 2: Implement `EVENT_DESCRIPTION_MAX = 20_000` + `countChars` parity in `validation.ts`, `AdminEventFormPage.tsx`, and `SubmissionForm.tsx`, wire `useUnsavedChangesGuard` across all 4 pages + `AvatarEditor.onDirtyChange`, and move touched inline styles to `global.css`.**
- [ ] **Step 3: Run full verification gates:**
  - `cargo fmt --all -- --check`
  - `cargo clippy --all-targets -- -D warnings`
  - `cargo test`
  - `npm.cmd --prefix frontend run lint`
  - `npm.cmd --prefix frontend test`
  - `npm.cmd --prefix frontend run build`

---

## 7. Completion criteria & review questions for user

Before authorizing implementation, please confirm if these details look right:

1. **Zero schema migrations & `API-129..130` privacy boundary:** `GET /api/v1/admin/events/{event_id}/check-in-pack` (`API-129`) transmits **only** SHA-256 digests of canonical 20-char ticket codes, `registration_id`, `participant_name`, `participation_type`, and `checked_in_at` (never raw `ticket_code`s or `email`s), encrypted client-side with a non-extractable Web Crypto `AES-GCM-256` key and synced via `POST /api/v1/admin/events/{event_id}/check-ins/sync` (`API-130`). Confirm?
2. **24h pre-event pack window & 24h post-end sync grace window:** Allows staff to download the encrypted offline pack starting `24h` before `starts_at`, and allows syncing offline scans (whose `scanned_at` was inside `[starts_at - 2h, ends_at)`) for up to `24h` after `ends_at` if venue connectivity only returns after the event finishes. Keep both `24h` windows?
3. **Dual-compatible Data Router (`createBrowserRouter` + `AppRoutes`):** Upgrades production `main.tsx` to `createBrowserRouter(appRoutes)` so `useBlocker` protects `AdminEventFormPage`, `ApplyToSpeakPage`, `MySubmissionDetailPage`, and `AccountPage`, while keeping `AppRoutes` compatible with existing `<MemoryRouter>` Vitest tests. Confirm?
