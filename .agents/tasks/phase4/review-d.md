# Phase 4 review D: concurrency, security, stability (`fd76320`)

**Verdict: APPROVED.** There are no BLOCKER or MAJOR findings. Three MINOR findings follow. Two make existing tests sharper; one corrects a misleading comment. No production bug was found, and the review found none either.

## Evidence

| Check | Result |
|---|---|
| `cargo test --test mod registration_concurrency` (target `mod`), run 1 | 12 passed, 0 failed, 16.45 s |
| same, run 2 (`--nocapture`) | 12 passed; TC-CON-01 1/49/0 peak 50; TC-CON-02 100/200/0 peak 20, 1.02 s; TC-CON-04 163 ok / 15 full / 22 already; TC-CON-05 PATCH 2 / refused 13; races overlap 40/40, 40/40, 20/20, 15/15, 10/10 |
| Lock-removal experiment (2 runs, see 2 below) | 11 passed, 1 failed both times: `register_waits_for_the_event_row_and_sees_what_the_holder_committed` at `:876` |
| Restore | `git checkout -- src/services/registrations.rs`; `git status --short` shows only the untracked `review-{a,b,c}.*` files |
| Full suite after the restore (`cargo test --workspace`) | rc 0; 66 unit + 332 integration passed, 0 failed; integration 236.22 s, wall 268 s (includes the rebuild after the restore) |
| TC-AZ-07 20× (`cargo test --test mod tc_az_07`, my own loop) | 20/20 passed (`tc_az_07_cancelling_somebody_elses_registration_is_404`, about 0.94 s each) |
| `cargo fmt --all -- --check`; `cargo clippy --workspace --all-targets -- -D warnings` | both clean (re-run by me; neither modifies sources) |
| `target/run/loop20.log` | 20 lines `rc=0 … 12 passed; 0 failed`, test times 15.99–16.57 s; matches the notes table |
| `target/run/full3.log` | 3 × (66 unit + 332 integration passed); integration 235.95 / 237.22 / 236.32 s |
| Line endings | `git ls-files --eol` shows `i/lf w/lf` for all 15 changed files; no CR bytes |
| Scope (`git diff --stat 8aebad6 fd76320`) | 15 files: notes, 5 `src/` files (D3 fixes only), 5 existing test files (D3 fixes), 2 `mod.rs` registrations, 2 new test files. Nothing out of scope; no migration, config or design-doc change |

## Checks

### 1. TC-CON-01..05 against design 15.3

| Design 15.3 | Test | Exact? |
|---|---|---|
| TC-CON-01: cap 10, count 9, 50 users via Barrier → exactly 1 ok, 49 `event_full` or some `service_unavailable`, nothing else; counter 10 = COUNT 10 | `:434-460`: `assert_codes_in(["ok","event_full","service_unavailable"])`, `ok == 1`, `counts == (10,10,10)`, peak ≥ 2, invariant | yes |
| TC-CON-02: cap 100, 300 tasks → exactly 100 ok; counter = count | `:471-493`: `ok == 100` **and** `full == 200` (so the allowed set is implicitly `{ok, event_full}` with no 503 tolerated); `(100,100,100)`; invariant | yes (stricter than design) |
| TC-CON-03: 1 user, 20 tasks → exactly 1 `201`, 19 `already_registered`, 1 row, counter +1 | `:499-513`: allowed `{ok, already_registered}`, 1 and 19, `(1,1,1)`, invariant | yes; see MINOR-1 |
| TC-CON-04: N register / M cancel, no `40P01`, counter = count, ≤ capacity | `:521-574`: 10 rounds of 15 new registrants, 10 holder cancels and 5 holder re-registers. Cancels must all be `ok`; registers must be in `{ok, event_full}`; re-registers in `{ok, event_full, already_registered}`. Any 503 (`40P01` / `55P03` / `40001`) fails. counter = registered ≤ 20; invariant per round | yes |
| TC-CON-05: cap 10, 8 registered, PATCH → 8 vs 5 registrations; either the PATCH succeeded and every later registration is `event_full`, or `capacity_below_registrations`; no CHECK state | `:582-625`: PATCH `ok` → capacity 8, 0 ok, `(8,8)`; PATCH `capacity_below_registrations` → capacity 10, exactly 2 ok, `(10,10)`; anything else panics; registers in `{ok, event_full}` (a CHECK leaking as 500 fails) | yes |

The 19.3 invariant (`registration_counter_mismatches` empty) runs after every scenario and every round. The one exception is the registration-row lock proof, which repairs a counter it breaks on purpose before calling it (`:965-970`), and that is documented.

### 2. TC-CON-02 semaphore and the lock-removal experiment

**Semaphore of 20.** The permit is taken after the barrier and held until the call answers (`:97-105`). The measured peak is 20 in flight, all on the same event row, so contention on the event lock is real. The bound only removes the 25-connection pool / `acquire_timeout` queue as a source of nondeterminism. The plan explicitly allowed sizing the test ("size the test or pool so it is deterministic, and record why"), and the notes record the unbounded measurement: 3 runs, peak 300, exactly 100/200. Design 15.3 says "300 task song song". The 300 tasks are still spawned and released from one barrier; only the in-flight count is capped. I accept this.

**Experiment.** In `register`, I replaced `events::Model::find_by_pid_for_update(&tx, pid)` with `events::Entity::find().filter(Pid.eq(pid)).one(&tx)`, so step 1 takes no lock. I did not touch the model helper, because `services/events.rs::lock_and_guard` shares it, and editing it would also unlock event PATCH/cancel and confound TC-CON-05. Then I ran `registration_concurrency` twice:

| Test | Without the register event lock |
|---|---|
| `register_waits_for_the_event_row_and_sees_what_the_holder_committed` | **FAILED** both runs at `:876`. The 2nd sub-case returns `ok` (a registration on an event the holder had cancelled) where `event_not_open_for_registration` is expected. The 1st sub-case (`event_full`) still passed: the call blocks on the holder's row at the counter `UPDATE`, then the CHECK rejects 2 > 1. |
| TC-CON-01 | pass, 1 / 49 `event_full`. Every caller reads count 9, inserts, and queues on the counter `UPDATE`. The first commits 10; the rest re-evaluate under READ COMMITTED and hit `ck_events_registered_count_range` (23514), which maps to `event_full`. Their inserts roll back. Counter and invariant correct. |
| TC-CON-02 | pass, 100 / 200, same mechanism (CHECK safety net). |
| TC-CON-03 | pass, 1 / 19. The unique index `uq_event_registrations_event_user` makes later inserts wait. `ON CONFLICT … WHERE status='cancelled'` then returns no row, and the step-5 fallback yields `already_registered` with `registration_id: None`, because step 3 saw no row. See MINOR-1. |
| TC-CON-04 | pass both runs, with no deadlock observed. The split shifted from 22 to 46–49 `already_registered`. |
| TC-CON-05 | pass. The split shifted from "PATCH applied 0–5 of 15" to 14 of 15 (not asserted). |
| `register_races_event_cancel` | **pass**, 38 and 39 of 40 rounds "registered first". Most of those registered *after* the cancel committed (the counter `UPDATE` waited on the cancel's lock), but the end state looks the same as register-then-cancel. See MINOR-2. |
| `register_on_a_locked_event_is_503_with_retry_after` | pass. The call times out on the counter `UPDATE` instead of the `SELECT … FOR UPDATE`; it is still 503 with the DB unchanged. |
| all others | pass |

**Conclusion.** The suite fails without the event `FOR UPDATE`, so the lock is guarded, but by a single deterministic test. TC-CON-01/02 pass without it because of the CHECK constraint, and TC-CON-03 passes because of the unique index plus the `ON CONFLICT … WHERE` fallback. In all three the counter invariant held and the error codes were the correct ones, so per the brief that is acceptable. With the lock gone, the semantic damage, a registration landing on an already-cancelled event, is caught only by `blocked_then`. MINOR-1 and MINOR-2 each add a cheap second detector.

**Restored:** `git checkout -- src/services/registrations.rs`; `git diff --stat` is empty and `git status --short` lists only the untracked review files.

### 3. Real concurrency

- `many()` (`:90-128`) releases every job from one `Barrier(jobs.len())` on its own task and measures the peak number of calls in flight. Ends sort before starts, so touching intervals do not count as overlap.
- `race()` (`:151-176`) uses one `Barrier(2)` with an alternating `spin` offset of 0–2.9 ms (yield-based busy-wait, as in Phase 3) and measures latest-start < earliest-end.
- `Overlap::finish` asserts a 40 % floor and prints the split without asserting it (HANDOFF §2.4). Both runs: 100 % overlap.
- `blocked_then` (`:790-841`) holds the row on its own pooled connection and polls `pg_stat_activity` with `wait_event_type='Lock' AND holder = ANY(pg_blocking_pids(pid))` (60 × 50 ms). It asserts both `blocked > 0` and `!handle.is_finished()` before mutating and committing.
- It is used for register on the event row (`:847`), cancel on the event row (`:887`, cancelled event, and deadline moved into the past) and cancel on the registration row (`:937`). The worker's note about the inverted-order deadlock in an early version of `:937` is correct: the holder must not touch `events` while holding the registration row.

### 4. Register vs `complete_past_events`

DDL (`migration/src/m20261220_000001_events.rs:43,49-51`): `ck_events_time_range` is `ends_at > starts_at`, and `ck_events_deadlines` is `registration_closes_at IS NULL OR registration_closes_at <= starts_at`. Register closes at `coalesce(registration_closes_at, starts_at)` with `now >= closes_at`. The sweep (`src/models/events.rs:177-183`) completes only `status='published' AND ends_at < now()`. So `closes_at <= starts_at < ends_at < now`, and every event the sweep can touch is already closed for registration. The reasoning is sound. The only caveat is app-clock vs DB-clock skew larger than the event's duration, which is irrelevant in practice.

The test (`:735-781`) still asserts useful things:

- no deadlock or stall between the sweep's `UPDATE` and register's `FOR UPDATE` on the same row;
- the refusal reason is `registration_closed` or `completed` and nothing else;
- no row and counter 0 on the ended event;
- the sweep leaves an open event `published`, and the concurrent registration on it succeeds.

It would also catch a future relaxation of either CHECK. The skipped "`ends_at` passes mid-call" variant races the clock, not a lock, and skipping it is justified.

### 5. Lock-timeout test (`:1002-1055`)

- The holder takes `FOR UPDATE` on the event row in its own transaction. The HTTP call takes ≥ 2.5 s (`lock_timeout` is `3s` via `begin_locking_tx`, `src/services/mod.rs:22`).
- The result is 503 with `error = service_unavailable`, only the `error`/`description`/`errors` keys, and no `55p03`/`sqlstate`/`lock_timeout`/`postgres`/`sqlx`/`select` in the body. The `Retry-After` header is exactly `"1"`.
- The DB is unchanged: the whole event row is compared for equality, `updated_at` included, and the registration count is 0.
- After `holder.rollback()` the same call returns 201 with no `Retry-After`, and the counter is 1 with the invariant intact.
- **Release on panic.** There is no explicit guard, but SeaORM 2.0.4 `impl Drop for DatabaseTransaction` calls `start_rollback()` (`sea-orm-2.0.4/src/database/transaction.rs:402-405`). A panicking test also tears down its runtime and pool, which closes the socket, so Postgres aborts the backend. The next test's `boot_test` truncate cannot inherit the lock. The same holds for `blocked_then`. Acceptable.

### 6. Security tests (`tests/security/registrations.rs`)

- **One 404 body.** `:121-187` uses three askers (user, speaker, admin) × (GET #15, POST #16 cancel). The foreign id must equal the body for `UNKNOWN` and for `not-a-uuid`. A `BTreeSet` of all six foreign bodies has size 1, the id is not echoed, a positive control (the holder gets 200) is in place, and registrations plus the event row are byte-equal before and after.
- **#31.** `:194-235` gives one 404 body (draft / unknown / malformed × other speaker and plain user) and one 403 body (other speaker and plain user), and a guest gets 401. A positive control covers the owner on the published event and on the draft.
- **Email.** `:245-295`:
  - The admin sees it. This is the positive control, so the marker is not vacuous.
  - The owner speaker gets the attendee with `email: null`, which is the owner path.
  - The marker `attendee-secret` appears in none of 11 authenticated routes (#31 as owner, other speaker and attendee; event detail; lists; `me/events`; #14; #15; `/me` as owner) or in the guest event routes.
  - `:301-336` asserts the service-level policy directly: `AttendeeRow.email` is `None` for the owner actor and `Some` for the admin actor, and the `Debug` output does not contain the address.
- **No echo.** `SECRETTEXT` (as in Phase 3's `tests/security/events.rs:22`) is a distinctive token that appears in no fixture. It is checked case-insensitively over 12 inputs: query values, path ids, junk JSON bodies on register and cancel, and the #31 query.
- **Mass assignment.** `:544-598` checks the DB: one row, `user_id` = caller, `event_id` = path event, `registered`, `cancelled_at` null, server pid ≠ forged, `registered_at` = server time, and the other event's counter 0. `:604-648` checks that the victim's row stays `registered` and the counter is 1, with the invariant intact.
- **Numeric-id / secret scan.** `assert_clean` (`:347-382`) walks the whole JSON tree recursively. It rejects secret-like and internal keys (`password`, `api_key`, tokens, `user_id`, `event_id`, `speaker_id`, `created_by`, `pid`) and requires every `id`/`*_id` to be a UUID or null. It runs over #32, #14, #15, #31 (owner and admin) and #16, each asserted 200. These views certainly contain `id`, `event.id` and `attendee.id`, so the scan is not vacuous. It does not count how many ids it checked; that is optional hardening and not a finding.

### 7. D3 fixes

| Item | Status |
|---|---|
| review-c MINOR-1: email policy in the service | `src/services/registrations.rs:444-457` computes `can_view_attendee_email(actor.role)` and fills `AttendeeRow.email` only when allowed; `:465-472` holds `AttendeeRow`. The controller (`src/controllers/registrations.rs:84-86`) has no policy import or logic. The only caller is the controller (grep). `users::Model` no longer leaves the service, so no other caller can get emails without the check. The view imports a service type (`src/views/registrations.rs:13`), which has a precedent in `views/auth.rs:4`. |
| review-c MINOR-3 | `tc_az_08_online_url_for_managers_and_not_for_unregistered` renamed, with the comment reflowed. `registration_count` asserted absent in the list and suspend responses (`tests/requests/admin_users.rs:399,409`). A demoted owner on a published event gets 403 (`tests/requests/registrations_read.rs:695-705`). The garbage-body cancel case now uses a real own registration and expects 200 (`tests/requests/registrations_write.rs:754-765`). |
| review-c MINOR-4 | `RegistrationStatus::Registered.as_str()` in `src/views/events.rs:86-87` and `src/services/admin_users.rs:184`. No other `"registered"` literal remains in `src/` outside the model. |
| review-a MINOR-2 | `tests/models/event_registrations.rs:405-441`: each helper runs in its own transaction; `probe` (`:445-455`) uses a separate transaction with `FOR UPDATE NOWAIT` → `55P03` while held and `None` after commit. |
| review-a MINOR-3 | `tx.rollback().await.unwrap()` at `:81`. |
| review-b MINOR-3 | `src/services/registrations.rs:115,131`: `existing` is kept, and the fallback carries `existing.map(\|r\| r.pid)`. This is minimal and correct. It is still `None` when step 3 saw no row; that branch is unreachable while the lock holds, and the experiment confirms it is exactly what TC-CON-03 hits without the lock (MINOR-1). |

All the fixes are minimal and introduce no behaviour change beyond the planned ones.

### 8. Stability and runtime

- The 20× table is plausible and corroborated by the raw log `target/run/loop20.log`: 20 × `rc=0`, `12 passed; 0 failed`, 15.99–16.57 s. My own 2 baseline runs: 16.45 s and 16.50 s.
- The full suite in `full3.log`: integration 236–237 s per run, against 240–255 s wall time including compilation. My run: 236.22 s of test time and 268 s wall time, the extra being the recompile after the experiment's restore. The concurrency file adds about 16 s, of which 3 s is the deliberate `lock_timeout` wait. Nothing is excessive.
- TC-AZ-07 is in the design-16 acceptance but was not in the worker's loop. I ran it 20× myself: 20/20 green (see Evidence). Integration should record this in REPORT.md.

### 9. Hygiene

LF everywhere; the scope is as planned (see Evidence). I re-ran `fmt --check` and `clippy -D warnings`; both are clean.

## Findings

### MINOR-1: TC-CON-03 does not pin `errors.registration_id`, so it passes without the event lock
`tests/services/registration_concurrency.rs:507-509`

The 19 losers are counted by code only. With the event lock removed, they become `AlreadyRegistered { registration_id: None }` from the step-5 fallback, and the test still passes. 8.7.1 specifies `errors.registration_id` for this code. With the lock in place, every loser goes through step 3 and carries the winner's pid.

**Fix:** take the winner's pid from the single `Ok(Some(pid))`, then assert that every `Err` matches `AppError::AlreadyRegistered { registration_id: Some(p) }` with `p.to_string() == winner`. This pins the API contract and makes TC-CON-03 a second detector of a lost event lock.

### MINOR-2: `register_races_event_cancel` cannot tell "registered before the cancel" from "registered after it committed"
`tests/services/registration_concurrency.rs:385-396`, `:645-661`

Without the register event lock, 38–39 of 40 rounds took the `Ok` branch, and most of them registered after the event cancel had committed. The end state (registered row, counter 1, event cancelled) is identical, so the test passes. Today this is only a Phase 4 semantic error. In Phase 5, the cancel's notification fan-out would miss such a registrant.

**Fix:** have `cancel_event` return the `registered_count` of the `Model` returned by `events::cancel`, which is read under its lock. In the `Ok` branch, assert that it is 1: the cancel saw the registration, so the registration really serialised first. Then assert 0 in the refused branch.

### MINOR-3: misleading comment in the service-level email test
`tests/security/registrations.rs:325`

The comment reads "An owner whose role is admin is an admin: the decision is the actor's role", but the code builds the owner as `Role::User` and asserts that `list_attendees` is denied.

**Fix:** reword it as "An owner demoted to user can no longer list attendees: `can_manage` uses the actor's current role." Optionally, add a case with an admin actor who is not the event's speaker and assert `email.is_some()`, which is what the current wording suggests.

## Notes for integration

- TC-AZ-07 is required 20× by design 16 but was not in the ws-D loop. I ran it 20/20 green; record that in REPORT.md, because no worker log covers it.

- The 503 test proves the 503 + `Retry-After` mapping on a held event row, but the experiment shows it would also pass without the register `FOR UPDATE` (the counter `UPDATE` would time out instead). The lock itself is proven by the `blocked_then` test only.
- The TC-CON-02 bound (20 in flight) is a documented deviation from "300 task song song". Mention it in REPORT.md if the design wording is updated.
- No production code needs changing.
