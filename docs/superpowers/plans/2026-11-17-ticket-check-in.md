# Ticket and Check-in Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.
>
> **Execution boundary:** The user requested a new plan. This document does not authorize implementation, migrations, dependency installation, commits, or deployment. Resolve available equivalents of the template's skill names when implementation is requested; do not assume those skills are installed or delegate solely because this template mentions them.

**Goal:** Give confirmed attendees and approved speakers event tickets containing a QR code and readable ticket ID, and give admins a phone-friendly section for checking people in by either method.

**Architecture:** Attach one durable ticket to each eligible `event_participations` row. Issue tickets within existing approval transactions, render their QR codes locally in the SPA, and record attendance through an authenticated, event-scoped, transactional admin endpoint. Keep attendance separate from registration status and capacity counters.

**Tech Stack:** Existing Loco 1.3.1, Axum, SeaORM 2, PostgreSQL, React 19, TypeScript, Vite, Vitest and Testing Library. Proposed frontend dependencies: `qrcode.react` for SVG rendering and `qr-scanner` for camera decoding with a non-native fallback; verify and pin compatible versions when implementing.

**Spec:** The user request and proposed contracts in sections 1–7 below. Baseline references: `docs/SYSTEM_DESIGN.md`, `AGENTS.md`, `.claude/skills/loco/SKILL.md`, and `docs/UI_DESIGN/DESIGN.md`. All new contracts in this file are **Proposed / Pending implementation**.

## Global constraints

- Requested behavior: “every speakers and attendees will have a qr and identifier(ID) in their tickets”; “admin will have a new section to scan qr using their phone or input the ID for check-in”.
- “Generate, then edit.” Use Loco generators for new models, controllers, migration, and backfill task; regenerate `_entities` from the schema.
- “Use the batteries.” Reuse database transactions, auth extractors, API client, pagination, validation, and test harness. No new queue, database, native mobile app, or external QR service.
- “Fat model, slim controller.” New ticket and attendance rules belong on models. Existing approval services call those model methods; do not introduce another service layer or refactor unrelated services.
- Preserve registration/speaker approval rules, capacity counts, email ownership settings, account verification semantics, and existing API identifiers.
- Use existing Vietnamese UI conventions and shared `formatEventDateTime`, default `vi-VN` / `Asia/Ho_Chi_Minh`; retain event instants and event timezone data.
- Writing this plan must preserve the pre-existing modifications to `docs/SYSTEM_DESIGN.md` and untracked `install.ps1`.
- Future implementation checks: `cargo fmt --all`, `cargo clippy --all-targets -- -D warnings`, `cargo test`; frontend tests, lint, and build.

## 1. Verified baseline and scope

Inspected 2026-11-17. Recheck before implementation.

| File | Relevant current behavior |
|---|---|
| `src/models/event_participations.rs` | Unifies attendee and speaker participation. Attendee admission status is `registered`; speaker admission status is `approved`. |
| `src/models/_entities/event_participations.rs` | Has an internal integer ID and public UUID `pid`; no ticket or attendance fields. |
| `src/services/participation.rs` | Attendee approval transaction; historical cancelled/rejected rows are not reactivated. New applications receive new participation rows. |
| `src/services/registrations.rs` | Compatibility re-export of `participation`; the approval implementation is not in this file. |
| `src/services/speaker_submissions.rs` | Speaker approval/withdrawal, with event → participation → submission → user lock ordering. |
| `src/extractors/current_user.rs` | `CurrentUser` checks JWT revocation and active account status; `RequireAdmin` also checks admin role. |
| `src/views/speaker_submissions.rs` | Owner submission `id` is the submission UUID, not the participation UUID. Add an explicit `participation_id`; never interchange these IDs. |
| `frontend/src/pages/me/MyParticipationsPage.tsx` | Existing attendee and speaker tabs; no issued ticket UI. |
| `frontend/src/components/layout/AppShell.tsx`, `frontend/src/App.tsx` | Shared admin navigation and guarded routes. There is no separate `AdminShell` to extend. |
| `frontend/src/lib/api.ts`, `frontend/src/types/api.ts` | Existing API client, error handling, request cancellation, and types. |
| `config/production.yaml` | Existing CSP uses `script-src 'self'`, `style-src 'self'`, and `img-src 'self' blob:`; verify bundled QR workers under this actual policy. |
| `src/services/rate_limiter.rs` | Notification-send limiter, not an HTTP request limiter. Do not reuse it as an endpoint authorization/abuse control. |
| `docs/SYSTEM_DESIGN.md` | Check-in is currently out of scope; API-01..64 implemented, API-65..69 reserved for proposed v1.7 waiting-list/fallback work. |

The user specified ticket identifiers and two check-in methods. The following are proposed defaults, not prior user decisions:

- An attendee receives an admission ticket only after approval (`registered`); a speaker receives one after approval (`approved`). Pending, rejected, waitlisted, cancelled, or withdrawn applications do not grant admission.
- Tickets are in-app, accessible from “Tham gia của tôi” and the speaker submission detail. Printed pages/screenshots can be scanned, but this release does not add PDF generation or QR email attachments.
- All existing event location types receive tickets. Admin check-in records attendance for online events too; automatic meeting attendance integration is outside scope.
- Check-in opens two hours before `starts_at` and closes at `ends_at`: `[starts_at - 2 hours, ends_at)`. Use backend UTC time and live event dates. Expose this window in the UI. No configurable opening hours or late overrides in the first release.
- A person can be checked in once per event across roles and application history. No checkout, undo, bulk admission, ticket transfer, guest registration, offline write queue, or self-check-in in this release.
- Scanning a valid QR performs check-in immediately; submitting a manual ID does the same. Show the person's name and role in the result for staff to compare with the person present. A copied ticket does not prove identity; server deduplication prevents repeated admission records, not ticket sharing.

## 2. Ticket and attendance contracts

### Ticket identity

Use a new random admission identifier rather than a user ID, email address, submission ID, participation UUID, or sequential row ID.

| Property | Proposed contract |
|---|---|
| Canonical `ticket_id` | Exactly 20 uppercase hexadecimal characters, generated from 10 random bytes using the existing OS-backed random facility. 80 bits of randomness plus a database unique constraint. |
| Display | Five groups of four characters, for example `7A2F-9C10-BD63-E084-52AC`. Preserve leading zeroes. |
| Manual normalization | Bound input to 64 bytes, trim surrounding ASCII whitespace, remove ASCII spaces and hyphens, uppercase ASCII letters, then require exactly `[0-9A-F]{20}`. Reject other Unicode, punctuation, partial matches and extra text. |
| QR payload | Exact text `EH1:7A2F9C10BD63E08452AC`. Versioned, bounded, and parsed strictly; no URL, personal information, JWT, or login token. |
| QR normalization | Require `EH1:` plus exactly 20 uppercase hex characters. Reject unknown versions and oversized input. Do not open or fetch scanned text. |
| Lookup | QR and manual ID resolve the same ticket in the selected event. A wrong-event ticket returns the same `404 ticket_not_found` as an unknown ID. |
| Persistence | Store the code so the owner can view the same ticket again. This is an admission reference, never an authentication credential or public data lookup key. |
| Collision handling | Insert with an explicit unique-code conflict path; generate again up to five times, then fail the approval transaction with a generic server error. Do not retry arbitrary database errors. |

Approval retries and backfill reruns must reuse the existing ticket. Do not regenerate IDs on page refresh or issue tickets during GET requests. Cancellation/withdrawal/event cancellation disables admission through live state validation, without deleting the ticket or any historical check-in. A newly approved application gets a new ticket; an older ticket remains ineligible.

### Data model

Create `event_tickets`:

```sql
CREATE TABLE event_tickets (
  id BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
  pid UUID NOT NULL UNIQUE,
  participation_id BIGINT NOT NULL UNIQUE
    REFERENCES event_participations(id) ON DELETE RESTRICT,
  ticket_code VARCHAR(20) NOT NULL UNIQUE
    CHECK (ticket_code ~ '^[0-9A-F]{20}$'),
  issued_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
```

Create `event_check_ins`:

```sql
CREATE TABLE event_check_ins (
  id BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
  pid UUID NOT NULL UNIQUE,
  ticket_id BIGINT NOT NULL UNIQUE REFERENCES event_tickets(id) ON DELETE RESTRICT,
  event_id BIGINT NOT NULL REFERENCES events(id) ON DELETE RESTRICT,
  user_id BIGINT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  checked_in_by BIGINT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  checked_in_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  method VARCHAR(16) NOT NULL CHECK (method IN ('qr', 'manual')),
  created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  CONSTRAINT uq_event_check_ins_person UNIQUE (event_id, user_id)
);
CREATE INDEX ix_event_check_ins_event_time
  ON event_check_ins(event_id, checked_in_at DESC, id DESC);
```

The model derives `event_id` and `user_id` from the locked ticket's participation, and `checked_in_by` from the authenticated admin. None is accepted as caller-supplied identity. Test that the inserted values match the participation. The immutable check-in row is the audit record: actor, person, event, ticket, method and server timestamp; no second audit table is necessary for this append-only feature.

Do not add `checked_in` to participation status enums or increment/decrement `registered_count` / `approved_speaker_count`. Historical check-ins remain counted if a person later cancels, withdraws, or is suspended. Reapplication does not reset their event attendance.

### Transaction algorithm

New proposed model interface in `src/models/event_check_ins.rs`:

```rust
pub enum CheckInMethod { Qr, Manual }
pub enum CheckInOutcome {
    CheckedIn(Model),
    AlreadyCheckedIn(Model),
}
// In impl Model. AppError is the existing application error type.
pub async fn admit(
    db: &sea_orm::DatabaseConnection,
    actor: &crate::authz::Actor,
    actor_token_version: i32,
    event_pid: uuid::Uuid,
    ticket_code: &str,
    method: CheckInMethod,
) -> Result<CheckInOutcome, crate::errors::AppError>;
```

1. Require `RequireAdmin` at the HTTP boundary. The model also checks admin/active actor state so task callers cannot bypass authorization.
2. Start the existing locking transaction via `services::begin_locking_tx`; its reuse is a narrow bridge to existing transaction infrastructure, not new domain logic in a service.
3. Lock selected event `FOR UPDATE`; scoped ticket lookup may precede later locks only to discover IDs, not authorize admission. Reject nonexistent/wrong-event tickets without exposing another event.
4. Lock the participation `FOR UPDATE`, then attendee/speaker detail row if read for role validation; lock participant and admin users `FOR SHARE` in ascending ID order (deduplicate when they are the same user). Recheck admin role, status and token version after locking, and participant active status. Match the existing event-first global lock order; ticket/check-in writes are leaf operations.
5. Validate current participation is `attendee/registered` or `speaker/approved`. Unknown or future statuses fail closed. Validate event is `published` and current server time is inside the window; expired dates block even if the completion scheduler has not run.
6. Look for `(event_id, user_id)` attendance. If present, return `AlreadyCheckedIn` with the original timestamp/admin/method; never overwrite it, including after a new application or role change. Eligibility checks above still apply to the ticket being presented.
7. Insert one attendance row; unique constraints protect against duplicate writes. Commit before returning success. If a unique-person conflict is observed, safely reread the winning row using `ON CONFLICT DO NOTHING` or a savepoint; do not query a transaction aborted by a uniqueness error.
8. Return the persisted receipt. Any rollback leaves no successful admission. QR/manual provenance is an admin-client assertion for audit, not a security boundary.

The event lock intentionally serializes check-in with cancellation, approval and completion. Measure latency before expanding this to high-volume venues; do not weaken locking without replacement concurrency tests.

## 3. API contract

Proposed numbering starts at API-70 because the current document already reserves API-65..69. Verify the registry immediately before implementation and allocate the next unused numbers if it changes.

| Proposed API | Endpoint | Access and behavior |
|---|---|---|
| API-70 | `GET /api/v1/me/participations/{participation_id}/ticket` | Active owner only. `404` for another person's/nonexistent participation, `409 ticket_not_issued` for one's participation without a ticket. Pure read. |
| API-71 | `POST /api/v1/admin/events/{event_id}/check-ins` | Active admin only; QR/manual admission, same eligibility/transaction. |
| API-72 | `GET /api/v1/admin/events/{event_id}/check-ins` | Active admin only; paginated attendance history and separate role counts. |

All these responses use `Cache-Control: no-store`. Public endpoints must never expose ticket codes, QR payloads, attendee identities, or attendance records. The frontend route guard supplements server authorization. Exclude request credentials, ticket codes, QR payloads and participant names from request-body logging, tracing and analytics; operational logs may record request ID, event UUID, result code and duration. Keep person/admin identity in the protected attendance record.

API-70 example (public IDs are UUIDs; compact sample uses example UUIDs):

```json
{
  "ticket_id": "7A2F9C10BD63E08452AC",
  "qr_payload": "EH1:7A2F9C10BD63E08452AC",
  "participation_id": "ed546770-27db-4a0d-b841-39a342c85291",
  "participant": { "name": "Nguyen An", "type": "speaker" },
  "event": {
    "id": "5b166c36-f283-41c4-8fc2-7a034348c98d",
    "title": "Community sharing",
    "starts_at": "2026-12-20T02:00:00Z",
    "ends_at": "2026-12-20T05:00:00Z",
    "timezone": "Asia/Ho_Chi_Minh"
  },
  "issued_at": "2026-12-01T00:00:00Z",
  "admission_status": "eligible",
  "blocked_reason": null,
  "check_in_opens_at": "2026-12-20T00:00:00Z",
  "check_in_closes_at": "2026-12-20T05:00:00Z",
  "checked_in_at": null
}
```

`admission_status` is `eligible` or `ineligible` based on live participation/event/account state; it is not the check-in window. `blocked_reason` is null or `participation_ineligible`, `participant_suspended`, `event_cancelled`, `event_completed`, `event_not_published`, `event_ended`. An upcoming eligible ticket remains visible before doors open. A previously issued ineligible ticket is returned for the owner with the ID/history, but the UI hides its QR and labels it invalid. `checked_in_at` is the person's attendance for this event, including an earlier ticket.

API-71 accepts a discriminated request; reject unknown keys, mixed shapes, empty values and payloads over the stated bounds:

```json
{ "method": "qr", "qr_payload": "EH1:7A2F9C10BD63E08452AC" }
```

```json
{ "method": "manual", "ticket_id": "7A2F-9C10-BD63-E084-52AC" }
```

Return `201` for a new check-in or `200` for an existing one:

```json
{
  "result": "checked_in",
  "ticket_id": "7A2F9C10BD63E08452AC",
  "participant": { "name": "Nguyen An", "type": "speaker" },
  "check_in": {
    "id": "7f1c050b-51ee-4307-8d20-2b03100314c2",
    "checked_in_at": "2026-12-20T01:15:00Z",
    "method": "qr",
    "checked_in_by": { "id": "9ec82871-d806-43dd-9871-40e7a8060729", "name": "Admin" }
  }
}
```

For duplicates, `result` is `already_checked_in`. The outer ticket/person describes the presented ticket; the receipt always describes the original admission. Never relabel that timestamp or method after a retry.

| Failure | HTTP and stable code |
|---|---|
| Missing, expired or revoked authentication | Existing `401` behavior |
| Non-admin / suspended caller | Existing `403` policy and codes |
| Malformed ID, QR version, UUID or body | `400 validation_failed` with a field error |
| Ticket absent or belongs to another selected event | `404 ticket_not_found` |
| Participation not approved/confirmed | `409 participation_ineligible` |
| Participant suspended | `409 participant_suspended` |
| Draft, cancelled, completed, early or ended event | `409 check_in_unavailable`, `errors.reason`: `not_published`, `cancelled`, `completed`, `not_open`, or `ended` |
| Database unavailable / lock timeout | Existing retryable failure mapping; no success toast |

API-72 uses existing `{data, meta}` pagination (default 20, max 100), optional `type=attendee|speaker`, order `(checked_in_at DESC, id DESC)`, and a `summary` object `{checked_in_total, checked_in_attendees, checked_in_speakers}` computed across the whole event, independent of the page/filter. Items contain receipt, person name/type and ticket ID, with no email. Derive admission role from the original ticket participation. Check-in totals are historical attendance, not current approval/capacity counts. No dashboard polling is required: refresh after success, on page change, and with a visible refresh button.

## 4. User interface

### Tickets

- Add “Xem vé” to eligible attendee/speaker rows in `MyParticipationsPage` and approved speaker submission detail. For historical issued tickets, allow viewing their disabled state/history; pending rows without issuance do not show an admission QR.
- Add `/me/participations/:participationId/ticket`, protected by `RequireAuth`, with participant name, event title/date, role badge, QR, grouped ID, copy-ID action, admission status and check-in time.
- Add `participation_id: string` to the owner `SpeakerSubmissionView` and frontend type. Attendee registration `id` already identifies the participation. Keep original `id` meanings and public program DTOs unchanged.
- Render QR as black-on-white SVG, minimum 240 CSS pixels on a roomy screen, with four-module quiet zone and no decorative logo. Visible text ID is the accessible/manual alternative. The QR and ID must encode the same canonical value.
- Fetch only when opening a ticket; avoid per-row ticket requests in lists. Revalidate on focus/visibility restoration and clear loaded ticket data when auth changes. Do not persist ticket payloads in local/session storage or a service-worker cache.

### Admin check-in

- Add admin navigation “Check-in” → `/admin/check-in`, protected by `RequireAdmin`, with a searchable/paginated event chooser using existing admin event data. An `event_id` URL parameter may preselect an event; never put ticket IDs in URLs.
- Add “Check-in” action in `AdminEventDetailPage` linking to that selection. Always show selected event title, date and window prominently. History remains viewable for closed events; mutation controls explain why admission is unavailable.
- On phones, use a single-column layout: event → camera controls/preview → manual ID → result → recent attendance. No forced landscape, installed app, or camera prerequisite.
- Request camera only after “Bật camera”, with nearby text explaining local QR decoding. Prefer the rear camera and provide start/stop controls. Render video `playsInline` and muted, with no microphone request.
- Keep a labelled single text input with paste enabled, spelling/autocorrection disabled, max length 64, and an explicit “Check-in” submit button. Use normal form submission semantics in the SPA; Enter submits. Show inline errors linked via `aria-describedby` and `aria-invalid`, and use `role="status"` for results.
- Use at least 48px touch targets and 16px control text, visible focus, and text/icons as well as colors. Success: “Check-in thành công”; duplicate: “Đã check-in” with original time; invalid: explanation without exposing another event/person.
- Camera states: idle → requesting → scanning → submitting → result. Pause detection immediately when accepting one QR; use a synchronous in-flight guard, not just React state, to prevent repeated frames causing multiple requests. Resume only after “Quét vé tiếp theo”.
- Stop/destroy the scanner and tracks on stop, manual-mode selection, selected-event change, logout, route departure, unmount, or document becoming hidden. Cancel late camera-start promises and ignore late results. Return from background to an explicit resume action.
- Camera denied/unavailable/insecure context/decoder load failure: show a concise explanation and keep manual entry working. No repeated permission prompts. QR decode errors from ordinary empty frames are not user-facing failures.
- On network timeout, show “Chưa xác nhận kết quả. Thử lại cùng mã vé.” Retry the same ticket/event; server idempotency resolves a request that committed before its response was lost. Do not display optimistic attendance or queue offline admissions. Honor `Retry-After` if the deployment returns a throttle response.
- Abort reads and ignore stale responses when changing events; once a write is submitted, changing events does not cancel its server transaction. Keep its result associated with its original event and refresh history when returning.

## 5. Browser/deployment requirements and sources

- Phone camera access requires a secure context. Use a trusted HTTPS staging URL for real-device tests; `http://<LAN-IP>` is not a valid camera test environment. [MDN getUserMedia](https://developer.mozilla.org/en-US/docs/Web/API/MediaDevices/getUserMedia)
- Do not depend solely on native `BarcodeDetector`, which has limited availability. Bundle a QR decoder fallback and test with the native API absent. [MDN Barcode Detection API](https://developer.mozilla.org/en-US/docs/Web/API/Barcode_Detection_API)
- Proposed `qr-scanner` handles decoding and exposes lifecycle cleanup; lazy-load it only for scanning and destroy instances on cleanup. Verify Vite emits the fallback worker locally. [qr-scanner documentation](https://github.com/nimiq/qr-scanner)
- Proposed `qrcode.react` supports SVG output and configurable margins. Generate the QR in the app; no remote image endpoint receives the ticket. [qrcode.react documentation](https://github.com/zpao/qrcode.react)
- Check actual production headers for both direct and client-side navigation. If an inherited `Permissions-Policy` blocks camera, allow `camera=(self)` on the SPA document while keeping microphone disabled. If the fallback worker needs a CSP adjustment, first serve a same-origin emitted worker with `worker-src 'self'`; allow `blob:` only if the verified build requires it. Preserve other directives; no wildcard, `unsafe-eval`, or blanket CSP removal.
- The `forms` guidance informed ID input and feedback: “turn off text correction on fields that hold identifiers rather than prose” and “announce AJAX submission results via `role="status"` or `aria-live`”. The `privacy` guidance informed camera startup: “provide a clear reason and context *before* requesting powerful browser permissions”. Scope these rules to this feature; do not redesign existing auth/session storage.

## 6. Implementation tasks

Each task is a reviewable unit with a targeted red/green verification cycle. Commands below are for future execution, not actions taken while creating this plan. Save focused commits after each passing task only when implementation/committing is authorized; never stage unrelated files.

### Task 1: Durable ticket issuance and existing-data backfill

**Files:** Create `src/models/event_tickets.rs`, `src/tasks/backfill_event_tickets.rs`, `tests/models/event_tickets.rs`, `tests/tasks/backfill_event_tickets.rs`, and the generator-named migration under `migration/src/`. Modify `migration/src/lib.rs`, generated entity/module wiring, `src/models/mod.rs`, `src/tasks/mod.rs`, `src/app.rs`, `src/services/participation.rs`, `src/services/speaker_submissions.rs`, `tests/models/mod.rs`, `tests/tasks/mod.rs`.

**Interfaces:** `event_tickets::Model::issue_in_tx(tx: &DatabaseTransaction, participation: &event_participations::Model) -> Result<event_tickets::Model, AppError>` validates eligible participation and inserts-or-returns one ticket; pure `normalize_ticket_id(raw: &str) -> Result<String, AppError>` and `parse_ticket_qr(raw: &str) -> Result<String, AppError>` implement section 2. Backfill consumes the same issuance function.

- [x] Generate scaffolding after reading Loco `workflow.md` and `recipes/model-and-migration.md`; inspect generated migrations before applying. The generator supplies the exact migration filename; append it after current migrations, not by lexicographic timestamp (existing migration names include synthetic future month values).

```powershell
cargo loco generate model --help
cargo loco generate migration add_event_tickets_and_check_ins
cargo loco generate task backfill_event_tickets
```

Use the model generator's local documented column syntax for both schemas in section 2; consolidate its migrations with the named migration if needed so each table is created once. Preserve generated wiring and add SQL constraints/indexes with the migration builder or parameter-free static DDL. Run `cargo loco db entities` after migrating the development/test database; never hand-edit generated entities.

- [x] Write parser tests before implementation, including these exact boundary cases:

```rust
assert_eq!(normalize_ticket_id(" 7a2f-9c10-bd63-e084-52ac ").unwrap(),
           "7A2F9C10BD63E08452AC");
assert!(normalize_ticket_id("7A2F9C10BD63E08452AG").is_err());
assert!(normalize_ticket_id(&"A".repeat(65)).is_err());
assert_eq!(parse_ticket_qr("EH1:7A2F9C10BD63E08452AC").unwrap(),
           "7A2F9C10BD63E08452AC");
assert!(parse_ticket_qr("https://example.test/ticket").is_err());
assert!(parse_ticket_qr("EH2:7A2F9C10BD63E08452AC").is_err());
```

- [x] Add PostgreSQL tests using existing `boot_test::<App>()` and `tests/support` fixtures: same participation issued twice returns the same ID; pending/rejected/withdrawn/cancelled denied; both approved roles issued; forced code collision retries; unrelated DB failure rolls back; two participations cannot share a code. Run `cargo test event_tickets` and verify these fail for missing behavior, not environment setup.
- [x] Implement generation with 10 OS-random bytes (`rand::rngs::OsRng` / `TryRngCore`, as used in `src/services/tokens.rs`) and uppercase `hex::encode`. Return an application error if entropy acquisition fails; never fall back to predictable values. Use bounded collision retries and an insert conflict target for `participation_id`. A ticket-code uniqueness error aborts a PostgreSQL transaction: wrap each attempt in a savepoint and roll it back before retrying, or use a conflict-safe insert and explicitly distinguish existing participation from code collision. Avoid swallowing a code collision as successful reuse. Integrate issuance before commit in attendee `approve_in_tx_with_outbox` and speaker `approve`; existing idempotent approval branches must return/ensure the original ticket. Rollback approval, counters, ticket and outbox together on failure.
- [x] Implement backfill in ascending participation ID batches of 200. For each candidate, lock event → participation → users in existing order, reread eligibility, and issue if missing. Cover registered attendees and approved speakers on published events whose `ends_at` is still future, including ongoing events. Skip inactive users/invalid rows; report counts and fail on DB errors. Support dry-run and rerun safely. No email fan-out.
- [x] Test approval rollback, repeated approval, concurrent approval/backfill, interrupted/restarted backfill, cancellation during backfill, and exact preservation of counters. Add a reconciliation query for eligible ongoing/upcoming participations without tickets; enable UI only after it returns zero. Run `cargo test event_tickets` again.

### Task 2: Transactional attendance model

**Files:** Create `src/models/event_check_ins.rs`, `tests/models/event_check_ins.rs`, `tests/services/check_in_concurrency.rs`; modify `src/models/mod.rs`, `src/errors.rs`, `tests/models/mod.rs`, `tests/services/mod.rs`. Use the generated table/entity from Task 1.

**Interfaces:** `CheckInMethod`, `CheckInOutcome`, and `Model::admit` from section 2; return persisted rows for controller DTO assembly. A shared eligibility helper on `event_tickets::Model` evaluates live event/participation/account state for both owner display and admission; window validation is separate and uses server time.

- [x] Write a failing transaction test for each row below, using real PostgreSQL connections for races:

| Test name | Required assertion |
|---|---|
| `check_in_attendee_and_speaker` | Both roles succeed, with independent event/person attendance. |
| `check_in_window_boundaries` | One instant before opening fails; opening succeeds; one instant before end succeeds; end fails. Inject a clock into the private eligibility helper for deterministic boundary tests. |
| `check_in_rejects_ineligible_state` | Pending/rejected/cancelled/withdrawn/unknown status, suspended participant, draft/cancelled/completed event fail without insertion. Include waitlisted if v1.7 has landed. |
| `check_in_concurrent_qr_and_manual` | Two admin requests for one ticket create one row; outcomes are one new and one duplicate. Original actor/method/time survive. |
| `check_in_reapplication_same_person` | A replacement valid participation/ticket still returns the original event attendance, never a second row. |
| `check_in_vs_event_cancel` | Event and check-in locks yield a valid serial order; if cancellation commits first, admission fails. |
| `check_in_vs_participation_cancel_or_withdraw` | A terminal participation observed under lock cannot be admitted. |
| `check_in_vs_user_suspension` | Admission rechecks locked participant/admin status; suspension committed first blocks. |
| `check_in_failure_rolls_back` | A failed insert leaves no check-in and no capacity changes. |

- [x] Run `cargo test check_in` to establish failing coverage. Implement the transaction algorithm from section 2 and stable errors from section 3, preserving existing lock-timeout handling.
- [x] Add exact assertions after successful/raced requests:

```rust
assert_eq!(persisted_rows.len(), 1);
assert_eq!(first_receipt.checked_in_at, retry_receipt.checked_in_at);
assert_eq!(first_receipt.checked_in_by, retry_receipt.checked_in_by);
assert_eq!(event_before.registered_count, event_after.registered_count);
assert_eq!(event_before.approved_speaker_count, event_after.approved_speaker_count);
```

The named values are fixtures/results in these tests, not new application interfaces. Also assert event/user/ticket linkage and method preservation. Run `cargo test check_in`; every listed scenario must pass before API wiring.

### Task 3: Protected ticket, check-in, and history APIs

**Files:** Generate `src/controllers/tickets.rs`, `src/controllers/admin_check_ins.rs`; create `src/views/tickets.rs`, `src/views/check_ins.rs`, `tests/requests/tickets.rs`, `tests/requests/admin_check_ins.rs`, `tests/security/check_ins.rs`. Modify `src/app.rs`, controller/view/test module wiring, `src/views/speaker_submissions.rs`, `src/errors.rs`.

**Interfaces:** Exact section 3 endpoints/DTOs; model admission from Task 2; owner lookup joins participation ownership and ticket in the database. For history, add model queries with typed pagination and `type` filtering, and aggregate counts without loading all rows.

- [x] Write request tests with the existing authenticated `TestServer` pattern. Start with a ticket owned by A, then assert B receives 404; guests receive 401; regular users cannot post/read admin attendance. Assert each successful response has `Cache-Control: no-store` and exact allowlisted keys.
- [x] Generate controllers with `cargo loco generate controller tickets` and `cargo loco generate controller admin_check_ins`, then replace sample routes with the section 3 routes. Use `CurrentUser`, `RequireAdmin`, `ValidJson`/`ValidQuery`, typed views and `AppError`; route handlers must not perform domain transitions directly.
- [x] Use a tagged request enum with `#[serde(tag = "method", rename_all = "snake_case", deny_unknown_fields)]`, variants `Qr { qr_payload: String }` and `Manual { ticket_id: String }`. Enforce raw bounds before normalization and reuse the existing body size limit. Pass authenticated user token version to the model.
- [x] Add `participation_id` to the owner speaker DTO, including constructor and snapshot/exact-key tests. Do not add it or ticket fields to public program views unnecessarily.
- [x] Assert the API contract using real HTTP calls:

```rust
let response = request.post(&format!("/api/v1/admin/events/{event_pid}/check-ins"))
    .authorization_bearer(&admin_token)
    .json(&serde_json::json!({"method":"manual","ticket_id": ticket_code}))
    .await;
assert_eq!(response.status_code(), 201);
let body: serde_json::Value = serde_json::from_str(&response.text()).unwrap();
assert_eq!(body["result"], "checked_in");
```

Repeat the same request and assert 200, `already_checked_in`, equal receipt timestamp and one database row. Add wrong-event/malformed/mixed-body tests, suspended and demoted admin tests, stale-token test, no ticket GET side effects, history pagination/count tests, and no public code leakage. Define fixtures with `tests/support` helpers as in existing admin request tests.
- [x] Run `cargo test tickets`, `cargo test check_in`, and `cargo loco routes`; confirm all three routes are registered once and schema snapshots only change intentionally.

### Task 4: Participant ticket UI

**Files:** Create `frontend/src/pages/me/MyTicketPage.tsx`, `frontend/src/components/tickets/EventTicket.tsx`, `frontend/src/components/tickets/tickets.css`, `frontend/src/components/__tests__/EventTicket.test.tsx`. Modify `frontend/src/types/api.ts`, `frontend/src/pages/me/MyParticipationsPage.tsx`, `frontend/src/pages/me/MySubmissionDetailPage.tsx`, `frontend/src/App.tsx`, `frontend/src/lib/errors.ts`, `frontend/package.json`, `frontend/package-lock.json`.

**Interfaces:** `EventTicket({ ticket }: { ticket: TicketView })`; `TicketView` exactly mirrors API-70. Use existing `apiFetch<TicketView>` for loading and `formatEventDateTime` for dates. Add `participation_id` to the owner speaker type and affected fixtures.

- [x] Add failing component tests for attendee/speaker ticket rendering and correct link IDs, preserved leading zeroes, disabled tickets hiding QR, pending application without admission QR, copy-ID, another-owner error, and logout clearing ticket data. Run `npm.cmd --prefix frontend test -- EventTicket`.
- [x] Verify current peer dependencies for `qrcode.react`, install a compatible exact version and commit the lockfile during implementation *(pinned exact `"qrcode.react": "4.2.0"` in `frontend/package.json` & `frontend/package-lock.json`; `git commit` left to operator per shared-workspace rule)*. Render SVG locally:

```tsx
<QRCodeSVG value={ticket.qr_payload} size={240} level="M" marginSize={4}
  title="Mã QR check-in" />
```

Import `QRCodeSVG` from the pinned package. Wrap it in an `admission_status === 'eligible'` condition and render the visible grouped ID regardless of QR availability for an issued ticket. Use component CSS classes under the existing production CSP, not inline style-based layout.
- [x] Add guarded route and links, request cancellation and auth/visibility revalidation. Show `ticket_not_issued` as an application/ticket state, not an empty QR or an infinite spinner. Do not invent ticket values in the browser.
- [x] Run the targeted component suite and `npm.cmd --prefix frontend run build`. Validate a rendered SVG decodes to exactly the API payload with the chosen decoder; a mocked QR component alone does not prove scannability.

### Task 5: Admin manual check-in and attendance history

**Files:** Create `frontend/src/pages/admin/AdminCheckInPage.tsx`, `frontend/src/components/check-in/CheckInResult.tsx`, `frontend/src/components/check-in/check-in.css`, `frontend/src/components/__tests__/AdminCheckIn.test.tsx`. Modify `frontend/src/App.tsx`, `frontend/src/components/layout/AppShell.tsx`, `frontend/src/pages/admin/AdminEventDetailPage.tsx`, `frontend/src/types/api.ts`, `frontend/src/lib/errors.ts`.

**Interfaces:** `CheckInResponse`, `CheckInHistoryResponse` mirror APIs 71/72; page function `submitCredential(eventId: string, credential: {method:'qr'; qr_payload:string} | {method:'manual'; ticket_id:string}): Promise<void>` captures the event at submission, calls the existing API client, and applies results only to that event. Its synchronous in-flight guard is shared with Task 6.

- [x] Add failing tests for admin-only navigation, event selection/preselection, manual Enter submission, leading zeroes, normalized ID, unavailable window, success/duplicate/error distinction, loading guard, lost-response retry and stale event responses. Run `npm.cmd --prefix frontend test -- AdminCheckIn`.
- [x] Implement event selection, form, result and history. Do not submit on event selection. Fetch event-specific history only after selection; refresh after a successful/duplicate admission and make manual refresh available.
- [x] Submit only a selected event and explicit credential:

```ts
const result = await apiFetch<CheckInResponse>(
  `/api/v1/admin/events/${eventId}/check-ins`,
  { method: 'POST', body: credential, retryOnTransient: false },
);
```

Prefer a visible retry to hidden POST retries; the endpoint remains idempotent if the user retries. Do not treat abort/timeout as proof the write failed. Keep the input and captured event available for retry.
- [x] Add accessible status text, keyboard focus recovery, 48px controls and narrow viewport layout. Verify an admin can complete the whole flow without a camera. Run targeted tests, then frontend lint and build.

### Task 6: Phone camera scanner

**Files:** Create `frontend/src/components/check-in/QrScannerPanel.tsx`, `frontend/src/components/__tests__/QrScannerPanel.test.tsx`. Modify `AdminCheckInPage.tsx`, check-in CSS, frontend dependency/lock files, and `config/production.yaml` only if verified headers require it.

**Interfaces:** `QrScannerPanel({ enabled, onDecoded }: { enabled: boolean; onDecoded: (payload: string) => void })`; decoded data goes through the page's existing `submitCredential` as `{method:'qr', qr_payload:payload}`. Do not add a second admission implementation.

- [x] Write failing tests with a scanner adapter mock for permission rejection, unsupported camera, one submission per accepted QR, event-switch disposal, hidden-page stop, unmount during an unresolved start, logout cleanup and recoverable restart. Run `npm.cmd --prefix frontend test -- QrScannerPanel`.
- [x] Verify and pin `qr-scanner`; lazy-load it after explicit start *(pinned exact `"qr-scanner": "1.4.2"` in `frontend/package.json` & `frontend/package-lock.json`)*. Use rear-camera preference and detailed scan result as documented:

```ts
const { default: QrScanner } = await import('qr-scanner');
const scanner = new QrScanner(videoElement, result => onDecoded(result.data), {
  preferredCamera: 'environment',
  returnDetailedScanResult: true,
  maxScansPerSecond: 5,
});
await scanner.start();
// Component owns this instance and must call scanner.destroy() on disposal.
```

Surround this integration with a generation/disposed guard before and after both awaits. If disposal occurs while starting, destroy the late instance and suppress callbacks. `enabled=false` stops capture; only a deliberate resume starts it again. Do not upload frames, store camera identifiers, or log decoded text.
- [x] Accept only `EH1:` payloads within the expected bound; show “Mã QR không hợp lệ” for unrelated scans without navigation or fetch. The server repeats validation. Protect the submit callback with the same in-flight guard as manual entry.
- [x] Build and serve under the production CSP; test the fallback worker with `BarcodeDetector` absent and verify the network panel shows only same-origin assets/API requests. Run camera tests and the full frontend suite; retain manual flow when any scanner step fails. *(Verified locally: Vite `8.3.8` emits same-origin `dist/assets/qr-scanner.min-DF5i7DS-.js` and `dist/assets/qr-scanner-worker.min-CJaXo3yu.js`; `config/production.yaml` + `src/transport.rs` enforce `worker-src 'self' blob:` and `Permissions-Policy: "camera=(self), microphone=()"`; `EventTicket.test.tsx` & `QrScannerPanel.test.tsx` pass with `BarcodeDetector` absent across all `20/20` Vitest files; live staging HTTPS browser DevTools check remains part of the real-device gate in Task 7.)*

### Task 7: Documentation, deployment rehearsal and final acceptance

**Files:** Modify `docs/SYSTEM_DESIGN.md`, `docs/UI_DESIGN/DESIGN.md`; create `docs/runbooks/ticket-check-in.md`. Update this plan's checkboxes only for work actually completed.

- [x] Update system-design scope, schema, state/eligibility rules, API registry, screens, security, lock order, test matrix and delivery status. Add a new proposed feature section rather than changing historical v1.7 waiting-list status. Keep unrelated current edits. Check API-70..72 are still free; document an eventual target of 72 business endpoints only if no intervening additions exist.
- [ ] Document ticket availability, the two-hour window, admin workflow, duplicate behavior, no offline admission, ticket-sharing limitation, camera permission recovery and historical attendance semantics. Include the approved dependency versions and real-device test results. *(All operational rules and approved pinned versions `qrcode.react@4.2.0` & `qr-scanner@1.4.2` are documented in `docs/runbooks/ticket-check-in.md`; kept unchecked because physical real-device HTTPS test results have not been executed yet — see §12 and the final step below.)*
- [x] Rehearse additive schema deployment → backend issuance/API deployment → dry-run backfill → live backfill → zero-missing-ticket reconciliation → frontend activation. Run backfill again after draining old backend processes so approvals made during a rolling upgrade are covered. Keep API/UI unavailable to staff until reconciliation passes. *(Rehearsed locally on PostgreSQL via `m20261117_150421_add_event_tickets_and_check_ins` → `cargo loco task backfill_event_tickets dry_run:true` (`scanned=1 issued=0 would_issue=1 missing_after=1`) → live `backfill_event_tickets` (`scanned=1 issued=1 missing_after=0`) → rerun (`scanned=0 issued=0 missing_after=0`) → `mode:reconcile` (`missing_eligible_tickets=0`) → `frontend` build; multi-container rolling process drain procedure documented in `docs/runbooks/ticket-check-in.md` §9 for staging/production deployment.)*
- [x] Verify migration up/down on a disposable database; rollback rehearsal for production is application rollback with tables/data retained. Never drop attendance history as routine rollback. New fields/endpoints are additive; verify old clients still work. *(Verified via `migration::tc_mig_v18::tc_mig_16_ticket_and_check_in_schema_constraints_and_down_up_round_trip` and full regression suites.)*
- [x] Run required checks and record actual outcomes *(recorded in `docs/runbooks/ticket-check-in.md` §11: `cargo fmt --all -- --check` exit 0; `cargo clippy --all-targets -- -D warnings` exit 0; `cargo test` exit 0 with `src/lib.rs` `183/183` & `tests/mod.rs` `619/619` = `802/802` green; `npm.cmd --prefix frontend test` `20/20` files / `149/149` tests green; `npm.cmd --prefix frontend run lint` exit 0; `npm.cmd --prefix frontend run build` exit 0, `2214` modules)*:

```powershell
cargo fmt --all
cargo clippy --all-targets -- -D warnings
cargo test
npm.cmd --prefix frontend test
npm.cmd --prefix frontend run lint
npm.cmd --prefix frontend run build
```

- [ ] Real-device acceptance on HTTPS: iOS Safari and Android Chrome; narrow desktop/mobile widths; attendee QR and speaker QR from another screen and paper; manual typing/paste; two admins scanning one ticket; wrong event; cancelled ticket; exact closing time; permission denied; browser background/restore; navigation/logout camera shutdown; production fallback decoder; interrupted network followed by retry. Record device/browser versions and observed outcomes, not just a screenshot. *(Not executed in local CLI environment — physical iOS Safari and Android Chrome tests over a trusted HTTPS staging URL remain `Pending / Not Executed` (`V83`); operator acceptance table ready in `docs/runbooks/ticket-check-in.md` §12.)*

## 7. Completion criteria and review checklist

- [x] Both eligible roles receive stable, unique tickets automatically on approval and via backfill for existing upcoming/ongoing events.
- [x] Each ticket visibly contains the same identifier encoded by its QR; participant ticket links use the correct participation UUID.
- [x] Admins have a dedicated phone-usable section supporting camera scan and manual ID independently. *(Verified locally via Vitest + responsive CSS; physical HTTPS phone acceptance remains Pending per Task 7.)*
- [x] Unauthorized users cannot read another person's ticket, inspect attendance, or write check-ins; wrong-event IDs disclose no cross-event information.
- [x] Admission enforces live eligibility and event window in a transaction; one person/event has at most one immutable receipt under concurrency and retry.
- [x] Approval/capacity counters and email ownership policies retain existing behavior; historical attendance survives later cancellation or suspension.
- [x] Camera streams/workers are released reliably, QR fallback works under production headers, and no decoded payload/frame goes to an external service or analytics. *(Verified locally via `QrScannerPanel.test.tsx`, `EventTicket.test.tsx` `BarcodeDetector`-absent worker decode, Vite `dist` bundle inspection, and `src/transport.rs` production header tests; physical HTTPS browser check remains Pending per Task 7.)*
- [x] Documentation describes proposed defaults distinctly from user requirements, and no unexecuted step is called implemented or verified.

Plan review performed at creation: user requirements map to Tasks 1/4 (tickets), Tasks 3/5 (admin/manual admission), Task 6 (phone camera), Tasks 1/2/3/7 (integrity, compatibility, rollout and tests). This file is the only intended repository change from the planning session; application code, dependencies and runtime data are unchanged.
