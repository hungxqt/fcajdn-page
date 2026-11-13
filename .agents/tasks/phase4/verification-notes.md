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
