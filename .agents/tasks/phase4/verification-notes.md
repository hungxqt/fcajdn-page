# Phase 4 verification notes

Each workstream appends its own `## ws-X` section: what was built, commands run with their real results, deviations from PLAN.md, open issues.
## ws-A

### Built
- Migration `migration/src/m20261225_000001_event_registrations.rs`: the 19.2 DDL verbatim (all constraint and index names), raw SQL, with `down` (`DROP TABLE IF EXISTS`). Registered in `migration/src/lib.rs`.
- Entities regenerated with `cargo loco db entities` (`src/models/_entities/event_registrations.rs`; `events`/`users` gained `has_many` relations). Generated `Model`: `id: i64, pid: Uuid, event_id: i64, user_id: i64, status: String, registered_at / cancelled_at (Option) / created_at / updated_at: DateTimeWithTimeZone`. `uq_event_registrations_event_user` appears as `unique_key` on `event_id` + `user_id`.
- `src/models/event_registrations.rs`: `RegistrationStatus` (+FromStr), `effective_status(RegistrationStatus, EventStatus) -> &'static str`, `before_save` (pid on insert, `updated_at` on update), `find_for_update(tx, event_id, user_id)`, `find_by_pid_for_update(tx, pid)`, `find_own_by_pid(db, pid, user_id)`, `upsert_registered(tx, event_id, user_id) -> Option<Model>`.
- `src/errors.rs`: `AlreadyRegistered { registration_id: Option<Uuid> }`, `EventFull`, `EventNotOpenForRegistration { reason: &'static str }`, `CancellationWindowClosed` (all 409; `errors.registration_id` / `errors.reason` filled). `CONSTRAINT_ERRORS` rows are now `(sqlstate, constraint, builder)`; the lookup matches on both. Rows: pending application (23505), `uq_event_registrations_event_user` (23505, `AlreadyRegistered{None}`), `ck_events_registered_count_range` (23514, `EventFull`).
- `src/authz/policies.rs`: `can_view_online_url(can_manage, has_registered_registration)`, `can_view_registration`, `can_view_attendees`, `can_view_attendee_email`, with exhaustive tests. The only caller (`src/views/events.rs`) passes `false` for now.
- `events::Model::registration_counter_mismatches(db) -> Vec<(Uuid, i32, i64)>` (19.3 query, ordered by id) and task `check_registration_counters` (`src/tasks/`, registered in `src/app.rs`). `App::truncate` clears `event_registrations` first.
- Tests: `tests/models/event_registrations.rs` (9), `tests/tasks/check_registration_counters.rs` (2), add-only helper `registration_insert_sql` in `tests/support/mod.rs`, new unit tests in `errors`, `policies`, `models::event_registrations`.

### Commands and results
- Migration round trip on the dev DB: `cargo loco db migrate` (applied), `cargo loco db down` (rolled back `m20261225_000001_event_registrations`), `cargo loco db migrate` (applied again). DB left migrated.
- `cargo fmt --all -- --check`: OK.
- `cargo clippy --workspace --all-targets -- -D warnings`: clean.
- `cargo test --workspace`: 66 unit passed (baseline 58, +8), 277 integration passed (baseline 266, +11), 0 failed.
- `cargo loco task check_registration_counters` on the dev DB: prints `Registration counter mismatches: 0`.

### V4 result
Yes. sea-query 1.0.2 `OnConflict::action_and_where(Expr)` expresses `DO UPDATE ... WHERE`; no raw `Statement` is needed. Emitted SQL (asserted in the unit test `upsert_emits_do_update_where`):
`ON CONFLICT ("event_id", "user_id") DO UPDATE SET "status" = 'registered', "registered_at" = now(), "cancelled_at" = NULL, "updated_at" = now() WHERE event_registrations.status = 'cancelled'`
The WHERE is `Expr::cust("event_registrations.status = 'cancelled'")`, qualified with the table name so it is not ambiguous with `EXCLUDED`. `exec_with_returning_many` returns an empty Vec when the WHERE filters the row (a `registered` row), which becomes `None`. `Insert` does not run `before_save`, so `upsert_registered` sets the pid itself. For the INSERT, `registered_at`/`created_at`/`updated_at` are left unset, so the DB defaults to now().

### Task mismatch signalling
Loco tasks cannot set an exit code directly. The task prints the count and each event pid (`registered_count` and actual only, no personal data) and returns `Err(Error::string("registration counter mismatch on N event(s)"))`, so `cargo loco task` exits non-zero. Tested through `run_task` (the error is returned). I did not test the process exit code of the failing case on the dev DB, since it has no mismatches.

### Deviations
- `ck_event_registrations_status` cannot be reached by name on the real table: any bad status also fails `ck_event_registrations_cancel`, and Postgres evaluates CHECKs in name order, so `cancel` wins. The test proves the status CHECK inside a transaction that drops the cancel CHECK and is rolled back, and asserts on the real table only the 23514 SQLSTATE.
- `ck_events_registered_count_range` maps to `EventFull` for any 23514, including a decrement below 0 (tested). WS-B must only decrement with the row lock held, so this cannot occur.
- No contract signature changed; PLAN.md is untouched.

## ws-B

### Built
- `src/services/registrations.rs`: `register` (R1 step order, one `begin_locking_tx`) and `cancel` (R2). Both return `(registration, event)`; the event copy has `registered_count` adjusted locally after commit. The counter changes by SQL expression (`update_many` with `Expr::col(..).add(1)` / `.sub(1)`, `updated_at = now()`).
- `src/views/registrations.rs`: `RegistrationView` (R5) with `effective_status` in every response.
- `src/controllers/registrations.rs`: #32 under the `/api/v1/events` prefix (`event_routes`), #16 under `/api/v1/me/registrations` (`me_routes`); both registered in `src/app.rs`. Neither reads a body. 201 carries `Location: /api/v1/me/registrations/{id}`. Written by hand rather than with the generator (the generator would only have added stubs to delete).
- `tests/requests/registrations_write.rs` (19 tests), registered in `tests/requests/mod.rs`. Each scenario ends with `registration_counter_mismatches` empty (except the deliberate drift test, which checks the DB is unchanged instead).

### review-a items closed
- MINOR-1: cancel decrements with a guarded `UPDATE ... SET registered_count = registered_count - 1 WHERE id = $1 AND registered_count > 0`; 0 rows affected returns `AppError::Internal` (error-level log, 500). Test `counter_drift_on_cancel_is_a_500_not_event_full` inserts a registered row by SQL with counter 0, expects 500 `internal_server_error`, and asserts the registration and event rows are byte-equal afterwards. The register increment keeps the `event_full` mapping of the CHECK.
- MINOR-4: cancel pre-reads with `find_own_by_pid`, locks the event by the pre-read row's `event_id`, then locks the registration by the pre-read row's pid and re-checks `user_id == actor.id`. `find_by_pid_for_update` now documents that callers must check ownership first.
- MINOR-2 and MINOR-3 are WS-A test items; not touched.

### `cargo loco routes` (registration lines)
```
      │     └─ /registrations POST                 /api/v1/events/{event_id}/registrations
      │  │  └─ /{registration_id}/cancel POST      /api/v1/me/registrations/{registration_id}/cancel
```
No route conflicts (the app boots and all 296 integration tests pass).

### Commands and results
- `cargo fmt --all -- --check`: OK.
- `cargo clippy --workspace --all-targets -- -D warnings`: clean.
- `cargo test --workspace`: 66 unit passed, 296 integration passed (baseline 277, +19), 0 failed.

### Deviations / notes for later workstreams
- No contract signature changed; PLAN.md is untouched.
- Registration window check: `registration_closes_at` if set, else `starts_at`, compared with the app clock (`Utc::now()`); event status is always checked first, so a cancelled event reports `cancelled` even when its window has passed. The `reason` for a published-but-closed event is `registration_closed`.
- Register on a draft event is 404 for every actor, including the owner.
- Cancel of an already-cancelled registration returns 200 even if the event is cancelled/completed or the window has passed (R2 step 3 before 4/5).
- WS-D: the `already_registered` safety net at step 5 (upsert returns `None`) carries `registration_id: None`; it is unreachable under the event lock. Lock order in cancel is event (by id) then registration, same as register.
- WS-C: `RegistrationView::new(&registration, &event)` is reusable for #14/#15.

## ws-C

### Built
- `src/services/registrations.rs` (read part appended): `list_mine` (#14; inner join to events for the `time` filter and the `event_starts_at` sorts, `id` tiebreak, events of the page batch-loaded), `get_mine` (#15, `find_own_by_pid`, shared `NotFound`), `list_attendees` (#31; no locks, `can_manage` from the viewer's current row, 404 if not viewable, 403 if not manageable, attendees batch-loaded), `find_for_viewer` (own registration of an event, any status). Parsed filters: `MyRegistrationFilter` (`invalid_status`, `invalid_time`, `invalid_sort`), `AttendeeFilter`.
- `src/views/registrations.rs`: `AttendeeView` / `AttendeeBrief` (`email` only when `can_view_attendee_email`).
- `src/controllers/registrations.rs`: #31 added to `event_routes()`, #14 and #15 to `me_routes()`. Query structs use `#[serde(flatten)] #[validate(nested)] PageParams`, so bad paging gives `range`.
- R8: `EventView::new(event, speaker, viewer_can_manage, registration: Option<&event_registrations::Model>)` fills `viewer.registration_id/registration_status` and passes the real `has_registered` to `can_view_online_url`. `EventWithContext.viewer_registration` is loaded in `get_for_viewer` (#25). `GET /admin/users/{id}` gains `registration_count` (`get_detail` returns `(user, managed, registrations)`; `AdminUserDetailView::new` has a third argument). All `// Phase 4` markers are gone.
- Tests: `tests/requests/registrations_read.rs` (14 tests; registered in `mod.rs`). Existing event tests still pass unchanged (their viewers have no registration); `admin_users.rs` detail test asserts `registration_count` 0.
- review-b MINORs closed in `registrations_write.rs`: `event_full` code pinned; `errors.registration_id` asserted; already-cancelled cancel returns 200 for cancelled, completed, deadline-passed and started events with the row unchanged; cancel ignores any body (+2 tests).

### `cargo loco routes`
```
      │     └─ /registrations
      │        ├─ GET                              /api/v1/events/{event_id}/registrations
      │        └─ POST                             /api/v1/events/{event_id}/registrations
      │  ├─ /registrations
      │  │  ├─ GET                                 /api/v1/me/registrations
      │  │     ├─ GET                              /api/v1/me/registrations/{registration_id}
      │  │     └─ /cancel POST                     /api/v1/me/registrations/{registration_id}/cancel
```

### Commands and results
- `cargo fmt --all -- --check`: OK.
- `cargo clippy --workspace --all-targets -- -D warnings`: clean.
- `cargo test --workspace`: 66 unit passed, 312 integration passed (296 + 16 new: the read file plus 2 write tests), 0 failed.

### Deviations / notes
- No contract signature in PLAN.md section 1 changed (`EventView::new` and `get_detail` are not in the contract).
- Write responses #26-30 keep `registration_id/registration_status` null (`manager_view` passes `None`); the actor is a manager there, so `online_url` is unaffected.
- The `time` boundary (`starts_at == now`) is not tested exactly; tests use margins of an hour.
- WS-D: #31 and #15 never reveal whether a foreign id exists (shared 404); attendee emails are admin-only (tested at request level).

## ws-D

### Built
- `tests/services/registration_concurrency.rs` (12 tests, registered in `tests/services/mod.rs`): the race harness of `event_concurrency` (`Barrier`, sub-ms alternating busy-wait offset in the 2-sided `race`, per-round overlap with a 40% floor, `blocked_then` + `pg_blocking_pids`), plus `many()` for N-way batches (one Barrier, measures the peak number of calls in flight). Users are created in bulk by one `INSERT ... SELECT generate_series` sharing one precomputed Argon2 hash. Services are called directly with an `Actor`. Every scenario ends with `registration_counter_mismatches` empty (19.3).
- `tests/security/registrations.rs` (8 tests, registered in `tests/security/mod.rs`).
- D3 fixes (see below).

### Test inventory
`registration_concurrency` (12):

| Test | What it proves |
|---|---|
| `tc_con_01_one_seat_left_fifty_users` | capacity 10, 9 seeded registered rows, 50 users: exactly 1 ok, the rest `event_full` or `service_unavailable`; counter 10 = rows 10 |
| `tc_con_02_capacity_hundred_three_hundred_users` | capacity 100, 300 users: exactly 100 ok, 200 `event_full`; counter 100 = rows 100 |
| `tc_con_03_same_user_twenty_registrations` | 1 ok, 19 `already_registered`, 1 row, counter 1 |
| `tc_con_04_registers_interleaved_with_cancels` | 10 rounds x 30 calls (15 registers, 10 holder cancels, 5 holder re-registers); no 503 (so no 40P01 or 55P03); counter = registered rows <= capacity |
| `tc_con_05_capacity_patch_races_registrations` | 15 rounds; PATCH 10 -> 8 vs 5 registrations; end state is (capacity 8, 0 ok, counter 8) or (`capacity_below_registrations`, capacity 10, exactly 2 ok, counter 10); never a 500 |
| `register_races_event_cancel` | 40 rounds; (registered, counter 1) or (`event_not_open_for_registration` reason `cancelled`, counter 0); the event cancel is always ok |
| `cancel_registration_races_event_cancel` | 40 rounds; (registration cancelled, counter 0) or (refused with reason `cancelled`, still registered, counter 1) |
| `register_races_complete_past_events` | 20 rounds, see the reasoning below |
| `register_waits_for_the_event_row_and_sees_what_the_holder_committed` | blocked register sees a seat taken (`event_full`) and a cancelled event |
| `cancel_waits_for_the_event_row_and_sees_what_the_holder_committed` | blocked cancel sees a cancelled event and a deadline moved into the past |
| `cancel_waits_for_the_registration_row_and_does_not_decrement_twice` | blocked on the registration row; sees it already cancelled; ok, counter untouched |
| `register_on_a_locked_event_is_503_with_retry_after` | HTTP: 503 + `Retry-After: 1`, clean body, waited >= 2.5 s, DB unchanged; 201 after release |

`security::registrations` (8):
- shared 404 body for foreign, unknown and malformed ids on #15 and #16 (user, speaker, admin; nothing changes);
- #31: one 404 body (draft, unknown, malformed) and one 403 body (user and other speaker), guest 401;
- attendee email admin-only (the owner gets `null`; no leak over 11 routes plus guest routes);
- service-level `list_attendees` email policy;
- no numeric ids or forbidden keys in #32/#14/#15/#16/#31 (`id` and `*_id` are UUIDs);
- no echo of the marker over 12 bad inputs;
- mass assignment on register and on cancel.

### register vs `complete_past_events`: what is possible
`ck_events_deadlines` forces `registration_closes_at <= starts_at` and `ck_events_time_range` forces `starts_at < ends_at`, so an event with open registration cannot have ended. The sweep (`ends_at < now`) only touches events whose registration is already closed, so a registration can never succeed on a sweepable event, whatever the order. The test races register against the sweep on an ended-but-published event and asserts `event_not_open_for_registration` with reason `registration_closed` (register first) or `completed` (sweep first), no row, counter 0, event `completed`. A still-open event and its registration run in the same batch and must be untouched (the sweep leaves it `published`, the registration is ok).

### TC-CON results and splits (over the 20 loop runs; splits are printed, never asserted)
- TC-CON-01: every run 1 ok / 49 `event_full` / 0 `service_unavailable`, peak 50 calls in flight.
- TC-CON-02: every run 100 ok / 200 `event_full`, 0 other, 0.88-0.99 s.
- TC-CON-03: 1 ok / 19 `already_registered` (asserted).
- TC-CON-04: 148-171 registrations ok, 6-17 `event_full`, 20-38 `already_registered` over 10 rounds; overlap 10/10 every run.
- TC-CON-05: PATCH applied in 0-5 of 15 rounds, refused in the rest; overlap 15/15 every run.
- register vs event cancel: registered first 18-21 of 40, refused 19-22; overlap 40/40.
- cancel registration vs event cancel: registration first 4-10 of 40, event cancel first 30-36; overlap 40/40.
- register vs complete_past: refused as `registration_closed` 0-2 of 20, as `completed` 18-20; overlap 20/20.
- No 5xx, no 503, no deadlock in any run.

Overlap here is the per-round peak number of calls in flight >= 2 for the N-way batches, and latest-start < earliest-end for the 2-sided `race`.

### TC-CON-02 approach
Measured first. Unbounded (all 300 calls released from the barrier, peak 300 in flight, three runs) the test passes on this machine in 0.83-0.96 s with exactly 100 ok and 200 `event_full`. The pool (25 connections, `acquire_timeout` 10 s) and the 3 s `lock_timeout` are not reached here, but that headroom depends on machine speed: a slower CI box would queue 275 calls for pool connections. The committed test therefore bounds the calls in flight with a semaphore of 20, below the pool size (the permit is taken after the barrier and held until the call answers). The 20 callers still all contend for the one event row lock, so the contention is real; only the pool and acquire queue is removed as a source of nondeterminism. The result is exactly 100 / 200 in all 20 loop runs.

### 20x loop of `registration_concurrency`
Command: `cargo test --test mod registration_concurrency -- --nocapture` (target `mod`; 12 tests per run; the `serial` attribute serialises them). Raw log: `target/run/loop20.log`.

| Run | Result | Wall time (incl. cargo start) | Test time |
|---|---|---|---|
| 1, 2, 3, 4, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20 | pass, 12 passed, 0 failed | 18 s each | 15.99-16.50 s |
| 5 | pass, 12 passed, 0 failed | 19 s | 16.57 s |

All 20 passed; no retry was used.

### Full suite x3
`cargo test --workspace`, run back to back (raw log `target/run/full3.log`):

| Run | Result | Wall time |
|---|---|---|
| 1 | 66 unit passed; 332 integration passed (312 baseline + 12 concurrency + 8 security); 0 failed | 255 s |
| 2 | 66 unit passed; 332 integration passed; 0 failed | 242 s |
| 3 | 66 unit passed; 332 integration passed; 0 failed | 240 s |

Also green before the runs: `cargo fmt --all -- --check` and `cargo clippy --workspace --all-targets -- -D warnings`.

### Fixes (D3)
- review-c MINOR-1: `list_attendees` now returns `PageResponse<AttendeeRow>` (`registration`, `attendee_pid`, `name`, `email: Option<String>`) and applies `can_view_attendee_email(actor.role)` itself. The controller does no policy check; `AttendeeView::new(AttendeeRow)`. Tests: `list_attendees_applies_the_email_policy_itself` plus the request-level tests.
- review-c MINOR-3:
  - `tc_az_08_online_url_is_for_managers_only` renamed to `tc_az_08_online_url_for_managers_and_not_for_unregistered`, with a fixed doc comment;
  - `registration_count` asserted absent from the admin list and the suspend response;
  - a demoted owner on a published event gets 403 on #31 (added to `attendees_owner_of_a_draft_and_a_demoted_owner`);
  - the garbage-body cancel case now registers again and cancels a real own registration with a non-JSON text body (200).
- review-c MINOR-4: `RegistrationStatus::Registered.as_str()` replaces `"registered"` in `src/views/events.rs` and `src/services/admin_users.rs`.
- review-a MINOR-2: `lock_helpers_really_lock` runs each helper in its own transaction and probes with `FOR UPDATE NOWAIT` from a separate transaction rolled back explicitly (`probe`).
- review-a MINOR-3: `tx.rollback().await.unwrap()` replaces `drop(tx)` after the `DROP CONSTRAINT`.
- review-b MINOR-3: the unreachable step-5 fallback in `register` now carries the `registration_id` of the step-3 row when one exists.

### Production bugs found
None. The only deadlock seen was in my own first version of a deterministic test: the holder touched `events` while holding a registration row, the reverse of the production lock order (event, then registration). Postgres broke it (`40P01`, mapped to 503) exactly as designed. The test was changed so the holder never touches `events`; it marks the registration cancelled only, the call must leave the counter alone, and the counter is repaired by hand before the invariant check.

### Flakes
None observed in 20 runs of the concurrency file or 3 full runs.

### Skipped / not done
- A timing variant of register vs `complete_past_events` (an event whose `ends_at` passes during the call) is not tested: it would race the clock, not a lock, and the sweep only applies after `ends_at`, i.e. after registration closed.
- Register vs capacity PATCH goes through the service (`events::update`), not over HTTP.
- No separate smoke test that #31 does not block on a held event row (optional in review-c; reads take no locks).

### ws-D review fixes
review-d (APPROVED, 3 MINOR) closed; all three are test-only, no production change.
- MINOR-1 (TC-CON-03): the winner's registration pid is taken from the single success, and every `already_registered` must be `AlreadyRegistered { registration_id: Some(winner) }`. Without the event lock the losers reach the step-5 fallback, which cannot know the pid, so this is a second detector of a lost event lock.
- MINOR-2 (`register_races_event_cancel`): the `cancel_event` job now returns the `registered_count` of the event returned by `events::cancel` (read under its event lock). A successful registration requires the cancel to have seen 1; a refused one requires 0. This tells "registered before the cancel" from "registered after the cancel committed".
- MINOR-3: the comment in `list_attendees_applies_the_email_policy_itself` now says an owner demoted to user can no longer list attendees. I did not add the optional admin-not-the-speaker case.

Results:
- `cargo fmt --all -- --check`: clean. `cargo clippy --workspace --all-targets -- -D warnings`: clean.
- `cargo test --test mod registration_concurrency` x5: all pass, 12 passed each (test time 16.65, 16.13, 16.29, 16.27, 16.20 s; wall 38 s for the first run including the rebuild, 18-19 s for the others).
- `cargo test --workspace` x1: 66 unit + 332 integration passed, 0 failed (integration 236.79 s, wall 241 s).
- I did not re-run the lock-removal experiment, so the new assertions' sensitivity is as argued by the reviewer, not demonstrated by me.
