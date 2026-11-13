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
