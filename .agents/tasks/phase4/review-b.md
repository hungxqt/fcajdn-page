# Phase 4 WS-B review (commit `bdc4289`)

**Verdict: APPROVED.** There are no BLOCKER or MAJOR findings. Three MINOR findings follow, all in tests or unreachable safety-net code.

## Evidence

- **Tests (my own rerun).** `cargo test --workspace`: 66 unit and 296 integration tests passed, 0 failed (integration run 208.8 s). This matches the worker's notes (baseline 277 + 19 new).
- **Routes.** `cargo loco routes` lists both new routes next to the Phase 3 ones, with no conflict:
  - `/api/v1/events/{event_id}/registrations POST`, in the same `/events` subtree as `GET/PATCH/DELETE /{event_id}`, `/cancel` and `/publish`;
  - `/api/v1/me/registrations/{registration_id}/cancel POST`.
- **Hygiene.**
  - `git diff --check e336e00 bdc4289` is clean.
  - Every touched file is `i/lf w/lf`.
  - The diff stat is purely additive (1043 insertions, 0 deletions) across 11 files.
- **Design read.** I compared against 2.5 FR-REG-01/02, 5.6, 6.7, 6.11, 8.7.1, 8.7.2, 9.6, 9.7, 12.2, 12.3 and 15.3 TC-AZ-07.

## Checklist

### 1. Register (`src/services/registrations.rs:81-140`): correct

The step order matches R1, 6.11 and 9.6 exactly, all inside one `begin_locking_tx` (`SET LOCAL lock_timeout = '3s'`):

1. `events::Model::find_by_pid_for_update` (`:89`, `lock_exclusive()` = `FOR UPDATE`). Missing → 404, and a malformed pid → 404 through `parse_pid` before any DB access.
2. Status is checked before the window (`:94-108`):
   - `Draft` → `NotFound`;
   - `Cancelled`/`Completed` → `event_not_open_for_registration` with reason `cancelled`/`completed`;
   - only then `now >= coalesce(registration_closes_at, starts_at)` → reason `registration_closed`.

   So the reasons are exactly the three 12.2 values. The test helper creates `completed` events with `starts_at` in the past, so the `completed` case in `register_on_a_closed_event_reports_the_reason` also proves that status takes precedence over the window.
3. `find_for_update(tx, event.id, actor.id)` (`:111`). A `registered` row → `AlreadyRegistered { registration_id: Some(pid) }`.
4. `registered_count >= capacity` → `EventFull`.

   Because step 3 runs first, a registered user on a full event gets `already_registered`. That is the right precedence: 9.6 orders the alternatives the same way, and the user's state is the more specific answer. The test `already_registered_wins_over_event_full` pins it.
5. `upsert_registered` (WS-A's `ON CONFLICT … DO UPDATE … WHERE status='cancelled'`). `None` → `already_registered` (safety net; see MINOR-3).
6. `bump_counter` (`:41-52`): `UPDATE events SET registered_count = registered_count + 1, updated_at = now() WHERE id = $1`, a SQL expression. A CHECK violation maps to `event_full` through `CONSTRAINT_ERRORS` (`23514`). It runs in the same tx, then commits.

Any `?` before `commit()` drops the `DatabaseTransaction`, which rolls back. That is the same pattern Phase 3 uses.

### 2. Cancel (`src/services/registrations.rs:148-200`): correct

The step order matches R2 and 9.7:

1. `find_own_by_pid(&ctx.db, pid, actor.id)` runs outside the tx with no lock. Unknown, malformed and foreign ids all return the same `NotFound`.
2. In the tx:
   - the event is locked first: `events::Entity::find_by_id(owned.event_id).lock_exclusive()` (`:159-164`), keyed by the pre-read row's `event_id`;
   - then the registration: `find_by_pid_for_update(&tx, owned.pid)` with `.filter(|r| r.user_id == actor.id)` (`:165-168`). This closes review-a MINOR-4, and the doc comment on `find_by_pid_for_update` now carries the BOLA warning (`src/models/event_registrations.rs:113-114`).
3. Already `cancelled` → `Ok` with the row unchanged (`:170-172`). This comes before the event status and window checks, as R2 step 3 requires.
4. Event `cancelled`/`completed` → 409 with the reason. Then `now >= coalesce(cancellation_deadline, starts_at)` → `cancellation_window_closed`.
5. The registration update runs through the ActiveModel (`:186-189`, inside `tx`), then `drop_counter` (`:57-74`):

   `UPDATE events SET registered_count = registered_count - 1, updated_at = now() WHERE id = $1 AND registered_count > 0`

   0 rows → `AppError::Internal("registered_count underflow on event id …")`. That closes review-a MINOR-1.

**Rollback on `Internal`.** The `am.update(&tx)` at `:189` happens before `drop_counter` at `:190`, on the same `tx`. The `Err` returns before `tx.commit()` at `:191`, so the transaction is dropped and rolled back, and nothing is committed.

`From<AppError> for loco_rs::Error` (`src/errors.rs:217-219`) logs `Internal` with `tracing::error!` and returns Loco's `InternalServerError`, so no detail reaches the client.

The test `counter_drift_on_cancel_is_a_500_not_event_full` is meaningful. It seeds a `registered` row with counter 0, expects `(500, internal_server_error)`, and then asserts that:
- the registration row is byte-equal to the original, so the status update was not committed;
- the event row is byte-equal to the original.

### 3. Lock order: correct, no deadlock path

Both paths lock `events` and then `event_registrations`. Neither locks `users`, which is consistent with 5.6 (`events → users → event_registrations`, skipping levels that are not needed).

- **Event PATCH/cancel/publish** (`events FOR UPDATE → users FOR SHARE`) serialise with register and cancel on the event row, because both sides take it first.
- **`complete_past_events`** (`src/models/events.rs:177-184`) is a single `UPDATE events …` that never touches registrations, so it cannot close a cycle.
- **The FK check on INSERT** takes an implicit `FOR KEY SHARE` on the `users` row while the event is held. The only transactions that hold `users FOR UPDATE` (suspend, revoke, the speaker approval chain, `AuthEmailWorker`) never wait on `events` or `event_registrations`, so this can block for at most the lock timeout but cannot deadlock.
- **Fan-out inserts into `email_notifications`** take `KEY SHARE` on events while holding only outbox rows, which register never waits on.

### 4. Errors: correct

- The codes and `errors` shapes match 8.7.1, 8.7.2 and 12.2:
  - `already_registered` carries `{"registration_id": "<uuid>"}`;
  - `event_not_open_for_registration` carries `{"reason": …}`;
  - `event_full` and `cancellation_window_closed` have no `errors`.
- `55P03` (lock timeout) → `ServiceUnavailable` through `RETRYABLE_SQLSTATES`. The `ModelError::DbErr` → `From<DbErr>` path is preserved (`src/errors.rs:405`), and the `after_routes` layer adds `Retry-After: 1` to every 503. WS-D owns the lock-timeout test.

### 5. View (`src/views/registrations.rs`): correct

- The keys are exactly the 8.7.1 example (`id, status, registered_at, cancelled_at, can_cancel_until, event{id,title,status,starts_at,ends_at}`) plus `effective_status`. The test pins the sorted key lists for both levels.
- `can_cancel_until = cancellation_deadline.unwrap_or(starts_at)`. Both branches are tested.
- `rfc3339` gives UTC with a `Z` suffix. `cancelled_at` is `Option`, so `null` is present.
- Ids are pids only, and there are no secrets.
- The 201 response carries `Location: /api/v1/me/registrations/{pid}` (tested).
- Neither handler has a body extractor. `register_ignores_any_request_body` shows that both a JSON body and malformed text are ignored.

### 6. Routing: correct

- #32 lives in `registrations::event_routes()` with the `/api/v1/events` prefix. Its path does not collide with any route in `controllers/events.rs`. Axum merges method routers on an equal path, which is the pattern `events.rs` already uses for `""` and `"/{event_id}"`, so WS-C can add `GET` on the same path.
- Non-UUID ids → 404 on both routes (tested).

### 7. Tests: good coverage, small gaps

The suite covers every B2 bullet:

- **Register:** 201 shape and Location; `can_cancel_until` both ways; unknown, malformed and draft events → 404; cancelled, completed, deadline and starts-passed → exact reasons; twice → `registration_id`; full; precedence; re-register keeps the pid and the counter goes back up; speaker and admin (including the owner); 401 with no token or a garbage token; 403 `account_suspended`; body ignored.
- **Cancel:** 200 with counter −1 and the seat reusable; repeat → identical body with no change; TC-AZ-07 for another user **and an admin**, with one shared 404 body for foreign, unknown and malformed ids and both rows unchanged; cancelled or completed event → reason; window closed by the deadline and by the start → 409; 401; drift → 500 with the DB unchanged; a mixed sequence.
- **Assertions:** `assert_invariant` (the 19.3 query) ends every scenario, except the drift test, whose counter is broken on purpose and which asserts byte-equality instead. Status and code are pinned as a pair almost everywhere; see MINOR-1 and MINOR-2 for the gaps.

### 8. Hygiene and ownership: respected

- The files are WS-B's own.
- Two touches go outside them, both needed and in line with the plan:
  - `src/app.rs` gains two `add_route` lines (route wiring, required);
  - `src/models/event_registrations.rs` gains a doc comment, which is the review-a MINOR-4 fix.
- Nothing from WS-C is implemented: no GET routes, and no read-service functions.
- The worker hand-wrote the controller instead of using `cargo loco generate controller`. That deviates from PLAN 1.3 and AGENTS rule 1, but the deviation is recorded and both wiring points (`controllers/mod.rs`, `app.rs`) are present and confirmed by `cargo loco routes`. No action needed.

## Findings

### MINOR-1: one 409 in the mixed-sequence test is not pinned to its code
`tests/requests/registrations_write.rs:679`

`assert_eq!(register(&request, &a, &event).await.status, 409)` checks only the status. At this point user A's own row is `cancelled` and the event is full, so the expected answer is specifically `event_full`. An `already_registered` regression (for example, step 3 treating a cancelled row as registered) would pass this assertion.

**Fix:** `let r = register(&request, &a, &event).await; assert_eq!((r.status, code(&r)), (409, "event_full"));`

### MINOR-2: small coverage gaps on cancel
`tests/requests/registrations_write.rs:322-332`, `:471-496`, `:535-608`

- **R2 step 3 precedence is untested.** An already-cancelled registration should return 200 even when the event is now cancelled or completed, or the window has passed. The worker's notes state this behaviour, but no test pins it. Reordering steps 3, 4 and 5 would still pass the suite.
- **There is no "body ignored" test for #16.** Only #32 has one.
- **`already_registered_wins_over_event_full` does not assert `errors.registration_id`** (`:327-328`).

**Fix:**
- In `cancel_on_a_cancelled_or_completed_event_reports_the_reason` (or a new test), seed a `cancelled` row (with `cancelled_at`) on a cancelled, completed or window-closed event and expect 200 with the row and counter unchanged.
- Add a cancel call with a JSON body and a garbage-text body.
- Assert `reply.body["errors"]["registration_id"]` equals the first registration's id.

### MINOR-3: the step-5 safety net omits `registration_id`
`src/services/registrations.rs:124-128`

When the upsert returns `None`, the code maps it to `AlreadyRegistered { registration_id: None }`. 8.7.1 specifies `errors: {"registration_id": "<uuid>"}` for this code, and review-a's notes for WS-B suggested using the pid from the step-3 lock. Under the event lock this branch is unreachable: a row that was absent or `cancelled` at step 3 cannot become `registered` before step 5. So this matters only if the locking is ever broken. The worker's notes record it.

**Fix (optional):** keep `existing.as_ref().map(|r| r.pid)` from step 3 and pass that, or re-select the pid when `None` is returned.

## Notes for later workstreams

- The window checks use the app clock (`Utc::now()`), the same as Phase 3 (`services/events.rs`). If WS-D tests the window boundaries, use margins of minutes, not seconds.
- The `Internal` log text names the numeric event id (`:70`). It is server-side only, so it is not an API leak, but the other log lines use `event_pid`. Consider switching it for consistency.
- WS-D owns the 503 + `Retry-After` test on a held event row and the `blocked_then` lock proofs for both paths.
