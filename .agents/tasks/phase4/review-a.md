# Phase 4 WS-A review (commit `7ab4203`)

**Verdict: APPROVED.** There are no BLOCKER or MAJOR findings. Four MINOR findings follow; two of them are hand-offs to WS-B.

## Evidence

- **Tests.** `cargo test --workspace` (my own rerun) gave 66 unit and 277 integration tests passing, 0 failed. That matches the worker's notes.
- **Live catalog.** I compared `\d event_registrations`, `pg_constraint` and `pg_indexes` on `event_platform_development` with 19.2 (~line 4444):
  - every column, type, nullability and default matches;
  - `id` is an identity column (`attidentity = d`);
  - `uq_event_registrations_pid` and `uq_event_registrations_event_user` are UNIQUE constraints;
  - `ck_event_registrations_status` and `ck_event_registrations_cancel` match semantically;
  - both FKs are `ON DELETE RESTRICT`;
  - `ix_event_registrations_user_registered (user_id, registered_at DESC)` and `ix_event_registrations_event_status (event_id, status, registered_at)` are present.
  - `seaql_migrations` lists `m20261225_000001_event_registrations`. `down` runs `DROP TABLE IF EXISTS event_registrations`, which removes the table and every index and constraint on it. The worker's notes record an up/down/up round trip.
- **Hygiene.** `git diff --check e0afa8e 7ab4203` is clean, and every touched file is `i/lf w/lf`. The diff stat is additive; no file is rewritten wholesale. The regenerated `events.rs` and `users.rs` entities only gained `has_many` relations.
- **Task exit code.** Loco 1.3.1 `cli::main` propagates the `run_task` error (`cli.rs:885` `run_task(...).await?`). `src/bin/main.rs` returns `loco_rs::Result<()>`, so an `Err` from the task exits non-zero. I confirmed this by reading the code, not by running it.

## Checklist

1. **Migration.** It matches 19.2 exactly, and `down` reverses it.
2. **Upsert (V4).** `upsert_conflict()` (`src/models/event_registrations.rs:180-188`) emits `ON CONFLICT ("event_id","user_id") DO UPDATE SET status='registered', registered_at=now(), cancelled_at=NULL, updated_at=now() WHERE event_registrations.status = 'cancelled'`, with RETURNING added by `exec_with_returning_many`. A unit test pins this SQL.
   - **Pid on conflict.** The SET list excludes `pid`, so the app-generated pid in VALUES is never applied on conflict. The integration test asserts that the same `id` and `pid` survive reactivation, that `created_at` is unchanged, and that `registered_at` and `updated_at` advance.
   - **Already registered.** A `registered` row returns `None` and the stored row is byte-equal afterwards.
   - **WHERE clause.** The `Expr::cust` WHERE is a constant literal with no user input. The `Expr::value("registered")` is parameterised.
   - **Concurrency.** It is safe given the event lock. Even without the lock, Postgres' speculative insertion makes the second inserter wait on the first, then re-check the latest row version, so the outcome is still one row and `None` for the loser.
   - **Insert defaults.** On the insert path, `registered_at`, `created_at` and `updated_at` are left to `now()`. This is equivalent to the 6.11 `VALUES (..., now())`.
3. **Errors.**
   - The lookup requires `state == code && name == n` (`src/errors.rs:362-365`).
   - The Phase 2 row is kept, and is still covered by `tests/models/speakers.rs:248`, `tests/requests/speaker_applications.rs:247` and `tests/services/speaker_concurrency.rs:201`.
   - The new rows are correct. The four variants have the exact 12.2 codes, all 409.
   - `errors.registration_id` is emitted only when `Some`, and `errors.reason` is always emitted. Unit tests cover the wrong-SQLSTATE negative cases. See MINOR-1 on the 23514 direction.
4. **Model.**
   - Both lock helpers use `lock_exclusive()`, which is `FOR UPDATE`.
   - `find_own_by_pid` filters `pid AND user_id`. It is tested for own, foreign and unknown ids.
   - `effective_status` covers the 6.7 table. Cancelled maps to `cancelled` for every event status. A registered row on a draft event (which cannot happen) maps to `registered`.
   - The hooks match the pattern in `events.rs` and are tested.
5. **Policies.** They match 7.10.
   - `can_view_online_url(manage, false)` at the single caller (`src/views/events.rs:83`) keeps the Phase 3 behaviour.
   - The tests loop over all roles and booleans.
6. **Reconciliation.**
   - The SQL is the 19.3 query, selecting `e.pid` instead of `e.id` (R9, no numeric ids) and adding `ORDER BY e.id`. `GROUP BY e.id` is valid through the functional dependency on the primary key.
   - The task prints only the count, the pids and the two numbers, and returns `Err` on a mismatch.
   - The tests cover a clean case (including a cancelled row being ignored), a broken case reported as `(pid, 3, 2)`, and a task failure whose text contains no email.
7. **CHECK tests.** They are non-vacuous: each one asserts both the SQLSTATE and the constraint name, and both branches of `ck_event_registrations_cancel` are covered.
   - **The workaround is acceptable.** Every status outside the set also fails `ck_event_registrations_cancel`. That expression can never be NULL because `status` is NOT NULL, and Postgres evaluates CHECKs in name order. So `ck_event_registrations_status` cannot be reached by name on the real table.
   - Dropping the other CHECK inside a rolled-back transaction is transactional DDL. The tests run under `#[serial]`, so it does not affect other tests. See MINOR-3.
8. **Hygiene.**
   - `App::truncate` clears `event_registrations` first, and there is a test for it.
   - The `tests/support` helper is add-only, and no existing signatures changed.
   - There is no out-of-scope code.

## Findings

### MINOR-1: `ck_events_registered_count_range` maps every 23514 to `event_full`, including underflow and capacity-below-count
`src/errors.rs:296`; pinned by `tests/models/event_registrations.rs:225-235`.

The CHECK is `registered_count >= 0 AND registered_count <= capacity`, so it has three failure modes:

- an increment past capacity, which really is `event_full`;
- a decrement below 0 on cancel;
- a capacity PATCH below the count. Before this commit that surfaced as a 500.

The error does not say which bound broke. A counter drift would therefore appear to a user cancelling a registration (or to an admin patching capacity) as a 409 "event is full". That is a misleading message, and it hides at `info` level a bug that should be logged at `error`.

**Severity: MINOR.** Two reasons:

- 12.3 explicitly sanctions this row as the increment safety net.
- Both the decrement and the PATCH run under the event `FOR UPDATE` lock after a service-level guard. They can only fail after counter corruption, which `check_registration_counters` detects.

**Fix:** keep the row as the safety net for the increment path; one constraint name cannot be narrowed by direction. WS-B should give the counter changes context. For example, add `events::Model::adjust_registered_count(tx, id, delta)`, which runs `registered_count = registered_count + $delta`. When `delta < 0` and the result is `AppError::EventFull`, it should re-map to `AppError::Internal("registered_count underflow on event …")` so the drift is logged at `error` and returns a 500. Optionally, apply the same re-mapping to the capacity PATCH update in `src/services/events.rs`.

### MINOR-2: `lock_helpers_really_lock` does not prove that `find_by_pid_for_update` locks on its own
`tests/models/event_registrations.rs:402-430`.

Both helpers run in the same transaction on the same row, so the `NOWAIT` probe would pass even if `find_by_pid_for_update` took no lock. The code is correct (`lock_exclusive()` at `src/models/event_registrations.rs:116-125`); only the test is weak.

**Fix:** call each helper in its own transaction, probe with `FOR UPDATE NOWAIT` from a second transaction after each one, and commit before the next.

### MINOR-3: the transaction holding `ALTER TABLE ... DROP CONSTRAINT` is released by `drop(tx)` rather than an explicit rollback
`tests/models/event_registrations.rs:63-78`.

The rollback is queued and only flushed when sqlx returns the connection to the pool, which happens in a spawned task. Until then, the next statement on another pooled connection waits on the `ACCESS EXCLUSIVE` lock. The result stays correct, but this is an avoidable source of timing coupling.

**Fix:** replace `drop(tx)` with `tx.rollback().await.unwrap()`.

### MINOR-4 (note for WS-B): `find_by_pid_for_update` is not scoped to the owner
`src/models/event_registrations.rs:116`.

This matches the contract signature. R2 and 9.7 make ownership safe by requiring a `find_own_by_pid` pre-read first; `user_id` never changes, so there is no TOCTOU. However, the doc comment does not warn callers about this.

**Fix:** add "callers must establish ownership first (`find_own_by_pid`); this helper does not check BOLA" to the doc comment. Alternatively, have WS-B lock by the `id` from the pre-read, as 9.7 shows.

## Notes for WS-B

- `upsert_registered` does not bump the counter. Do the `+1` through an SQL expression in the same transaction, after the upsert returns `Some`.
- Map `None` to `AlreadyRegistered { registration_id: <existing pid from the step-3 lock> }`.
- See MINOR-1 for the decrement path.
