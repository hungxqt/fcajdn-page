# Phase 4 Implementation Plan: Event Registration

## Sources to read first

Source of truth: `docs/SYSTEM_DESIGN.md` v1.2. Read these sections before editing:

- **Requirements and tables:** 2.5 (FR-REG-01..03), 2.2 FR-USER-06, 6.7 (table, invariant, effective status), 6.11 (capacity control: lock event, then registration, `ON CONFLICT … DO UPDATE … WHERE`, counter + CHECK).
- **Policies and errors:** 5.6 (lock order: events → users → event_registrations), 7.10 policies (`can_view_registration`, `can_view_attendees`, `can_view_attendee_email`, `can_view_online_url`), 7.13, 12.2 (registration error codes).
- **API:** 8.1 (incl. the 8.5.3 rule paragraph), 8.6 (EventView `viewer`, `online_url`), 8.6.8 (#31), 8.7.1–8.7.3 (#32, #16, #14; #15 detail), 8.2 rows #14–16, #31, #32.
- **Workflows:** 9.6, 9.7.
- **Tests:** 15.3 (TC-CON-01..05, TC-AZ-07, TC-AZ-08 registered part).
- **Roadmap and appendix:** 16 Phase 4 (acceptance: TC-CON-01..05 and TC-AZ-07 stable over 20 repeated runs, no deadlock), 18.3 V4, 19.2 DDL (`event_registrations` ~line 4444), 19.3 (counter reconciliation query).

Also read these before starting:

- `AGENTS.md`, `.agents/HANDOFF.md` §2.3–2.4 (conventions), `.agents/tasks/phase3/REPORT.md`.
- Phase 3 code is the style reference: `src/services/events.rs` (`lock_and_guard`, read side), `src/views/events.rs`, `src/controllers/{events,me_events}.rs`, `tests/services/event_concurrency.rs` (race harness, `blocked_then`, overlap measurement), `tests/security/events.rs`.
- The `// Phase 4` markers in `src/authz/policies.rs`, `src/services/admin_users.rs`, `src/views/admin.rs`, `src/views/events.rs`.

## Environment and order

- Paths: `<root>` = `C:/cmd-folder/fcaj-sharing/web-source`. PowerShell 7 + Bash.
- Cargo timeouts ≥ 1 200 000 ms.
- The dev server is stopped; do not start it.
- Order: **WS-A → review → WS-B → review → WS-C → review → WS-D → review → integration**, strictly one after another, because there is one test DB.

---

## 0. Decisions

| # | Decision |
|---|---|
| R1 | **Register (6.11, 9.6), one `begin_locking_tx` transaction:**<br>1. Event `FOR UPDATE` by pid (missing/malformed/draft → 404).<br>2. Status `cancelled`/`completed` → `409 event_not_open_for_registration` with `errors.reason = cancelled`/`completed`. Published with `now >= coalesce(registration_closes_at, starts_at)` → reason `registration_closed`.<br>3. Existing registration for (event, actor) `FOR UPDATE`. If `registered` → `409 already_registered` with `errors.registration_id = <pid>`.<br>4. `registered_count >= capacity` → `409 event_full`.<br>5. `INSERT … ON CONFLICT (event_id, user_id) DO UPDATE SET status='registered', registered_at=now(), cancelled_at=NULL, updated_at=now() WHERE event_registrations.status='cancelled' RETURNING …`. No row returned → `already_registered` (safety net).<br>6. `UPDATE events SET registered_count = registered_count + 1, updated_at = now()`. A CHECK violation `ck_events_registered_count_range` → `event_full` (safety net).<br>A reactivated registration keeps its `pid`. Any role may register (speaker, admin, own event). The `CurrentUser` extractor already guarantees active + verified. |
| R2 | **Cancel (9.7):**<br>1. Pre-read the registration by pid **and** `user_id = actor` without a lock. Not found, or someone else's (TC-AZ-07) → 404.<br>2. Then in one transaction: event `FOR UPDATE` → registration `FOR UPDATE`.<br>3. Already `cancelled` → 200 unchanged.<br>4. Event `cancelled`/`completed` → `409 event_not_open_for_registration` with `reason`.<br>5. `now >= coalesce(cancellation_deadline, starts_at)` → `409 cancellation_window_closed`.<br>6. Otherwise status `cancelled`, `cancelled_at = now()`, and `registered_count = registered_count - 1` (SQL expression, never a value read earlier). |
| R3 | **Error variants and constraint mapping.**<br>New `AppError` variants (all 409): `AlreadyRegistered { registration_id: Option<Uuid> }` → `already_registered` with `errors.registration_id` when known; `EventFull` → `event_full`; `EventNotOpenForRegistration { reason: &'static str }` → `event_not_open_for_registration` with `errors.reason`; `CancellationWindowClosed` → `cancellation_window_closed`.<br>`CONSTRAINT_ERRORS` becomes SQLSTATE-aware: rows are `(sqlstate, constraint_name, builder)` (review-a Phase 2 MINOR). New rows:<br>• `("23505","uq_event_registrations_event_user", AlreadyRegistered{None})`<br>• `("23514","ck_events_registered_count_range", EventFull)`<br>Keep the existing pending-application row. |
| R4 | **V4.** Try to express R1 step 5 with SeaORM 2.0 `OnConflict::…update_columns…` plus a `WHERE` (`action_and_where` or equivalent). If that isn't possible, use a parameterised raw `Statement`. Record the answer in the notes as the V4 result. |
| R5 | **`RegistrationView` (8.7.1):**<br>• `id`, `status`, `registered_at`, `cancelled_at`<br>• `can_cancel_until` = `coalesce(cancellation_deadline, starts_at)`<br>• `event {id, title, status, starts_at, ends_at}`<br>• `effective_status` (6.7): `registered` / `cancelled` / `event_cancelled` / `event_completed`<br>`effective_status` appears in every registration response, not only the list (adding a field is non-breaking). RFC 3339 `Z`, nulls present. 201 responses carry `Location: /api/v1/me/registrations/{id}`. |
| R6 | **`GET /me/registrations` (#14):**<br>• `status` ∈ {registered, cancelled}; no default filter.<br>• `time` ∈ {upcoming (`event.starts_at >= now`), past (`< now`), all (default)}.<br>• `sort` ∈ {registered_at, -registered_at (default), event_starts_at, -event_starts_at}, with an `id` tiebreak.<br>• Pagination. Own registrations only. Batch-load the events (no N+1).<br>**#15** `GET /me/registrations/{id}`: own only, else 404. |
| R7 | **`GET /events/{id}/registrations` (#31, 8.6.8):**<br>• Reads take no locks. `can_manage` comes from the viewer's current DB row (as #25). Event not viewable → 404; viewable but not manageable → 403.<br>• `status` ∈ {registered (default), cancelled}; `sort` ∈ {registered_at (default, ascending), -registered_at}; `id` tiebreak; pagination.<br>• Items: `{id, status, registered_at, attendee {id, name, email}}`. `email` is non-null **only for admin** (`can_view_attendee_email`).<br>• An owner speaker sees `email: null`. |
| R8 | **Filling the Phase 4 placeholders:**<br>• `EventView.viewer.registration_id` and `registration_status` are the viewer's own registration for that event (any status), else null.<br>• `can_view_online_url = can_manage || viewer has a registration with status registered` (TC-AZ-08 registered part). Lists still never show `online_url`.<br>• `GET /admin/users/{id}` gains `registration_count` = the user's registrations with status `registered` (all events).<br>• Write responses (#26–30) keep their current behaviour; the actor's own registration may be filled too. |
| R9 | **Counter reconciliation (19.3):**<br>• `events::Model::registration_counter_mismatches(db) -> Vec<(event pid, registered_count, actual)>` runs the 19.3 query.<br>• Task `check_registration_counters` prints the count and the event pids (no personal data) and exits non-zero if any are found. If Loco 1.3.1 tasks can't set an exit code, return an `Err` and record that.<br>• Concurrency tests assert the invariant after every scenario. |
| R10 | **Lock order:** events → event_registrations (users are not locked by registration paths). Event PATCH/cancel already lock events first, so register vs event-cancel and register vs capacity-PATCH serialise on the event row. `complete_past_events` updates events rows only. |
| R11 | **Commits:** local only, `phase4 ws-X: …`. Stage files by name, use LF line endings, and end each commit with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`. Never push or touch git config (the orchestrator pushes on request). |

---

## 1. Contract

### 1.1 Schema and model (WS-A)

- **Migration.** `migration/src/m20261225_000001_event_registrations.rs` contains the 19.2 DDL exactly (every constraint and index name), raw SQL, with a `down`. Regenerate the entities. In `App::truncate`, `event_registrations` comes first.
- **Model.** `src/models/event_registrations.rs`:
  - `before_save`: set `pid` on insert and `updated_at` on update.
  - `RegistrationStatus` enum (`registered|cancelled`).
  - `find_for_update(tx, event_id, user_id)`, `find_by_pid_for_update(tx, Uuid)`, `find_own_by_pid(db, Uuid, user_id)`.
  - `effective_status(reg_status, event_status) -> &'static str`, with unit tests.
- **Policies** in `src/authz/policies.rs`:
  - `can_view_registration(actor_id, actor_role, reg_user_id)`: own, or admin.
  - `can_view_attendees(can_manage)`.
  - `can_view_attendee_email(role)`: admin.
  - `can_view_online_url(can_manage, has_registered_registration)`: replaces the Phase 3 single-argument version. Update its callers in the same commit.
  - Exhaustive unit tests.

### 1.2 Service `src/services/registrations.rs`

```rust
// WS-B
pub async fn register(ctx, actor: &Actor, event_pid: &str) -> Result<(event_registrations::Model, events::Model), AppError>;
pub async fn cancel(ctx, actor, registration_pid: &str) -> Result<(event_registrations::Model, events::Model), AppError>;
// WS-C
pub async fn list_mine(ctx, actor, filter: MyRegistrationFilter, page) -> Result<PageResponse<(Model, events::Model)>, AppError>;
pub async fn get_mine(ctx, actor, pid) -> Result<(Model, events::Model), AppError>;
pub async fn list_attendees(ctx, actor, event_pid, filter, page) -> Result<PageResponse<(Model, users::Model)>, AppError>;
```

Both write paths use `begin_locking_tx`. Do not call `perform_later` or the network inside a transaction.

### 1.3 Routes

| # | Route | Extractor | Success | WS |
|---|---|---|---|---|
| 32 | `POST /api/v1/events/{event_id}/registrations` | `CurrentUser` | 201 + `Location` | B |
| 16 | `POST /api/v1/me/registrations/{registration_id}/cancel` | `CurrentUser` | 200 | B |
| 14 | `GET /api/v1/me/registrations` | `CurrentUser` | 200 list | C |
| 15 | `GET /api/v1/me/registrations/{registration_id}` | `CurrentUser` | 200 / 404 | C |
| 31 | `GET /api/v1/events/{event_id}/registrations` | `CurrentUser` | 200 / 403 / 404 | C |

- **Bodies.** Neither POST takes a body; ignore any body sent.
- **Controllers.** Use `src/controllers/registrations.rs` for #14–16. Put #31/#32 in `controllers/events.rs` routes, or in `registrations.rs` under the `/events` prefix, as long as there is no route conflict. Generate controllers with `cargo loco generate controller <name> --auth`, then remove the stubs.
- **Routing check.** Every route must appear in `cargo loco routes`. Non-UUID ids → 404.

---

## 2. File ownership

| Path | Owner |
|---|---|
| Migration, entities, `src/models/event_registrations.rs`, `src/models/events.rs` (reconciliation fn), `src/errors.rs`, `src/authz/policies.rs` (+ callers of `can_view_online_url`), `src/app.rs` (truncate, task), `src/tasks/check_registration_counters.rs`, `tests/models/event_registrations.rs`, `tests/tasks/check_registration_counters.rs` | A |
| `src/services/registrations.rs` (write), `src/views/registrations.rs`, routes #32 and #16, `tests/requests/registrations_write.rs` | B |
| `src/services/registrations.rs` (read, appended), routes #14, #15, #31, R8 changes in `src/services/events.rs`, `src/views/events.rs`, `src/services/admin_users.rs`, `src/views/admin.rs`, `tests/requests/registrations_read.rs`, updates to event/admin tests for R8 | C |
| `tests/services/registration_concurrency.rs`, `tests/security/registrations.rs`, bug fixes listed in the commit | D |
| `tests/support/*` | any WS may **add** helpers; never change existing signatures |
| `.agents/tasks/phase4/verification-notes.md` | each WS appends `## ws-X` |
| `docs/SYSTEM_DESIGN.md`, `REPORT.md`, `.agents/HANDOFF.md` | integration only |

---

## 3. Workstreams

**Gate after every WS:**

- `cargo fmt --all -- --check`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test --workspace`

All must be green, with the real output recorded. Then append notes and make one commit.

### WS-A: schema, model, errors, policies, reconciliation

- A1. Migration per 1.1, with an up/down/up round trip on the dev DB. Regenerate the entities. `App::truncate` order.
- A2. Model per 1.1. Errors and the SQLSTATE-aware `CONSTRAINT_ERRORS` per R3; extend the unit tests, and keep the Phase 2 pending-application mapping working. Policies per 1.1.
- A3. V4 investigation per R4. Put the chosen upsert in a model method, e.g. `event_registrations::Model::upsert_registered(tx, event_id, user_id) -> Option<Model>`, and test both outcomes: insert new, and reactivate a cancelled row with the same pid. A `registered` row must return `None`.
- A4. Reconciliation fn and task per R9, with tests: clean DB → 0; a deliberately broken counter → reported.
- A5. `tests/models/event_registrations.rs`:
  - Each CHECK fails with `23514` and the exact constraint name.
  - `uq_event_registrations_event_user` → `23505`; `AppError::from` maps it to `already_registered`.
  - `ck_events_registered_count_range` on a counter bump past capacity maps to `event_full`.
  - The lock helpers really lock (NOWAIT probe → `55P03`).
  - The pid/updated_at hooks work.

### WS-B: register and cancel (#32, #16)

- B1. Write service per R1/R2, using the WS-A model helpers. `RegistrationView` per R5. Routes per 1.3.
- B2. Request tests (`tests/requests/registrations_write.rs`). Assert DB state, including `registered_count`.
  - **Register:**
    - 201: body shape, `Location`, `can_cancel_until`, counter +1.
    - Draft or unknown → 404.
    - Cancelled / completed / closed (by deadline and by `starts_at` passed) → 409 with the exact `errors.reason`.
    - Registering twice → 409 `already_registered` with `errors.registration_id`.
    - Full → 409 `event_full`.
    - Re-register after cancel → 201, same pid, counter back up.
    - A speaker or admin may register.
    - A suspended user is blocked by the extractor.
  - **Cancel:**
    - 200: `cancelled_at` set, counter −1.
    - Repeat → 200 unchanged with the counter unchanged.
    - **TC-AZ-07:** someone else's registration → 404 and theirs is unchanged.
    - Event cancelled / completed → 409 with `reason`.
    - Window closed (deadline, or starts passed) → 409 `cancellation_window_closed`.
  - Malformed ids → 404; no token → 401.
  - Run the 19.3 invariant after every scenario.

### WS-C: reads (#14, #15, #31) and R8

- C1. Read service, routes, views.
- C2. Request tests (`tests/requests/registrations_read.rs`), plus updated event and admin tests.
  - **#14:** filters (`status`, `time` boundaries), every sort, invalid values → 400 with pinned codes, pagination, only own, `effective_status` for all 4 combinations.
  - **#15:** own → 200; someone else's / unknown / malformed → 404.
  - **#31:**
    - Owner speaker → 200 with `email: null`; admin → emails present.
    - Another speaker on a published event → 403; on a draft → 404; a user → 403; a guest → 401.
    - Status filter, sorts, pagination.
  - **R8:**
    - `viewer.registration_id`/`registration_status` for a registered viewer, a cancelled one, and a viewer with no registration.
    - TC-AZ-08: a registered user sees `online_url`; a cancelled or unregistered user doesn't; lists never show it.
    - `registration_count` in admin user detail.

### WS-D: concurrency, security, stability

- D1. `tests/services/registration_concurrency.rs`, using the Phase 3 race harness. Call the service directly (`registrations::register`/`cancel` with an `Actor`); HTTP overhead isn't needed here. Create the many users with **direct SQL inserts using one precomputed password hash**, since Argon2 per user is too slow.
  - **TC-CON-01:** capacity 10, `registered_count` 9, 50 users → exactly 1 success; the rest `event_full`, or `service_unavailable` if a lock times out; nothing else. Counter = 10 = `COUNT(registered)`.
  - **TC-CON-02:** capacity 100, 300 users → exactly 100 successes. If pool size or lock timeout produces 503s, size the test or pool so it is deterministic, and record why. Design 15.3 expects exactly 100.
  - **TC-CON-03:** 1 user, 20 concurrent registrations → exactly 1 success, 19 `already_registered`, 1 row, counter +1.
  - **TC-CON-04:** interleaved register and cancel (N and M tasks) → no `40P01`; counter = count; never above capacity.
  - **TC-CON-05:** capacity 10 with 8 registered; concurrently, PATCH capacity to 8 plus 5 registrations → either the capacity drops and all later registrations are `event_full`, or the PATCH gets `capacity_below_registrations`. No CHECK violation surfaces as a 500.
  - **Also cover:** register vs event cancel; register vs `complete_past_events`; cancel vs event cancel. End states must be serialisable.
  - **Deterministic lock proofs (`blocked_then` + `pg_blocking_pids`):** register blocks on a held event row; cancel blocks on a held event row.
  - **Lock timeout:** a held event row → register returns 503 + `Retry-After: 1` with no change.
- D2. `tests/security/registrations.rs`:
  - BOLA on #15, #16 and #31 (one shared 404 body for unknown/foreign ids).
  - Attendee email is never visible to a non-admin.
  - No numeric ids or secrets in registration views.
  - No echo of input.
- D3. Acceptance stability: run `registration_concurrency` **20 times in a row** (filtered test run) and record each result. Run the full suite 3 times. Fix any flake at the root.

### Integration (orchestrator)

- Gate; Haiku route check vs 8.2; live smoke test (register, full, cancel, re-register, attendee list as owner vs admin, `online_url` for a registered viewer); `check_registration_counters` on the dev DB.
- Design doc: 0.7, 16 status, V4 in 18.3. REPORT.md, HANDOFF.md, commit. Push only if the user asks. Restart the server.

---

## 4. Review protocol

Same as Phases 2–3 (`.agents/tasks/phase2/PLAN.md` §4):

- A fresh Opus reviewer, read-only on source.
- It writes `review-X.md` and `review-X.json` here.
- BLOCKER or MAJOR findings go back to the worker.
