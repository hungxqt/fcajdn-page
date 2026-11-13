# Review: Phase 2 WS-D (commit `22951d9`)

**Verdict: APPROVED** (0 BLOCKER, 0 MAJOR, 5 MINOR)

Scope: `git show 22951d9`, 7 files, +1432/-18. Checked against:
- PLAN.md section 3 WS-D (D1–D4) and section 4;
- design 5.6, 7.10.1, 9.3, 9.8, 15.3 (TC-SPK-01, TC-SPK-02, TC-AZ-09) and 15.4.1 TC-SPK-CON-01;
- the follow-ups listed in `review-c.md`;
- the `## ws-D` worker notes.

The production code under test (`src/services/{speakers,admin_users}.rs`, `identity::suspend_in_tx`) was re-read only to reason about what each test can detect.

## Evidence

- **Run 1: full suite.** `cargo test --workspace`: integration binary `mod` passed 173 and failed 0, in 137.5 s. The other binaries passed with exit code 0. This matches the worker's report.
- **Run 2: new tests only.** `cargo test --test mod -- speaker_concurrency security::speakers --nocapture`: 14 passed, 0 failed, 18.9 s. Race splits:
  - approve vs reject: 14 approved, 6 rejected;
  - approve vs suspend: 3 approve-first, 17 suspend-first.

  Both orders occur in both races, so the requests really overlap.
- **Run 3: approve-vs-suspend alone.** The split was 2/18. The test left its data in the DB, which I then queried:
  ```
  SELECT a.status, count(*), bool_and(a.reviewed_at < u.status_changed_at) FROM speaker_applications a JOIN users u ON u.id = a.user_id GROUP BY a.status;
   approved | 2  | t
   pending  | 18 |
  ```
  This confirms that the stronger assertion proposed in MINOR-1 holds on the correct code.
- **Formatting and lint.** `cargo fmt --all -- --check` is clean. `cargo clippy --workspace --all-targets -- -D warnings` is clean.
- **Line endings.** All new and changed files have 0 CR bytes, except `tests/security/mod.rs`, which has 2 CRs in 2 lines. That file was CRLF before; the new line follows it and there is no churn. Acceptable.
- **Flakes.** None across the three runs.

## Check results

### 1. Real concurrency: yes
- `fire_all` (`tests/services/speaker_concurrency.rs:72-103`) gives each call its own `spawn_local` task on a `LocalSet`. Every task waits on one `Barrier(calls.len())` before sending. The handles are awaited only after all are spawned, so nothing is awaited in sequence before the requests are in flight.
- Each request runs in its own handler with its own `begin_locking_tx` pool checkout (`max_connections: 25`). No connection or transaction is shared.
- `TestServer` is `!Send`, so the `LocalSet` is expected; the DB waits yield, and the mixed outcomes above prove the overlap.
- **What happens if the lock is removed**, test by test:
  - **TC-SPK-01** relies on the partial unique index, not a lock, so there is nothing to remove. The test asserts exactly one `201`, `n-1` × `409 application_already_pending` and one `pending` row.
  - **TC-SPK-02.** Without the application `FOR UPDATE`, both transactions read `pending`. The second UPDATE waits on the row lock, then overwrites, and both return `200`. `count(200) == 1` (`:264`) fails. **Detected.**
  - **Revoke vs suspend.** Without `FOR UPDATE`, both read `token_version = v` and both write `v+1`, because both compute the new value in Rust from the read row (`admin_users.rs:253`, `identity.rs:571`). `== original + 2` (`:471-475`) fails. **Detected.**
  - **Approve vs suspend.** Without the applicant `FOR UPDATE`, approve reads `active`. Its `UPDATE role` (Set columns only) waits behind the suspend and then writes `speaker`. The end state is approved + speaker + suspended + profile, which is the same as the legitimate approve-first state, so the test passes. **Not detected** (MINOR-1).

### 2. Invariants per round: correct
- TC-SPK-01 ends with exactly one `pending` row, and the winner's `id` equals the stored pid.
- TC-SPK-02 ends either approved + `speaker` + 1 profile + unchanged `token_version`, or rejected + `user` + 0 profiles + note. The test also checks that the reply matching the outcome is the `200`.
- Approve vs suspend: suspend always returns `200` with `token_version + 1`. The two branches are as PLAN D1 specifies, and the 409 branch also asserts `reviewed_by IS NULL`.
- Revoke vs suspend: both return `200`, `token_version + 2`, role `user`, `suspended`, profile kept.
- `assert_no_server_errors` runs on every round.

### 3. TC-SPK-CON-01(b): correct, with a weakness
- The holder takes `FOR SHARE` on its own pool connection (`ctx.db.begin()`).
- Revoke is a local task, polled through `timeout(500 ms, &mut revoke)`.
- While it waits, the test asserts the role and `token_version` are unchanged. It then commits the holder and asserts `200`, role `user`, `token_version + 1` and the profile kept.
- **Flakiness on a slow host is in the safe direction.** Slowness makes "not finished after 500 ms" more likely, not less. The only failure mode is commit plus reload taking longer than about 2.5 s, past the 3 s `lock_timeout`, which is negligible.
- The weakness is the reverse: on a slow host, the test can pass even if revoke never reached the lock (MINOR-2).

### 4. D3 lock_timeout: correct
- `hold_for_update` holds the row from a separate transaction.
- Both tests assert:
  - `503`;
  - `error == "service_unavailable"`;
  - `Retry-After: 1`;
  - `waited >= 2.5 s`, so the 3 s `lock_timeout` was really hit rather than some fast failure;
  - nothing changed;
  - the same call succeeds after the rollback.
- **Holder release on assertion failure.** A panic drops the `DatabaseTransaction`, which starts a rollback. The per-test runtime then shuts down and closes the pool's sockets, so Postgres ends the backend and frees the lock. `dangerously_recreate` on the next boot cannot hang on a leftover session. No leaked lock is possible across tests.
- Small gaps in the assertions: MINOR-4.

### 5. Security tests: good
- **BOLA.** `foreign.text == missing.text` is compared byte for byte, the error is `not_found`, and the intruder's list is empty with `total_items = 0`.
- **Mass assignment** checks the DB: one row, owned by the caller, still `pending`, with no reviewer fields, an id that is not the supplied one, a pid that is not the supplied one, and no role change for the caller or the victim.
- **Profile PATCH** checks the caller's row and the other speaker's whole row (`other_after == other_before`). The forbidden-fields-only case is weaker (MINOR-5).
- **No echo.** `MARKER = "SECRETTEXT"` is distinctive. It is used in about 35 bad requests: wrong lengths, wrong types, malformed JSON, query strings, path ids, and admin note/reason bodies. The oversize-bio case is exactly 5001 chars, asserts code `length` and a body under 2000 bytes, and checks that no row was written.
- **Secret scan.** It walks every key at any depth for forbidden names, numeric `id`/`*_id`/`reviewed_by` values and non-UUID `id`s, and it checks secret values. Its coverage is incomplete in places (MINOR-3).

### 6. Review-c follow-ups: all closed
| review-c finding | Status |
|---|---|
| MINOR-1: combined filters | `list_combines_search_filters_sort_and_paging` sends upper-case `q=ZED` + `role` + `status` + `sort=email` + `page_size=2`. Its seeds each miss exactly one filter, and one row matches by name only. It asserts exact rows on pages 1, 2, 3 and 4 (empty), `page`/`page_size` on page 2, and `total_items = 5` (also on pages 3 and 4), plus `total_pages = 3`. |
| MINOR-2: pinned codes | `list_validation_errors_carry_pinned_codes` pins `errors[field][0].code` for `invalid_role`, `invalid_status`, `invalid_sort`, `length` and `range` (`page`/`page_size` 0, 101, -1), plus `invalid_request` for `abc` and `1.5`. |
| MINOR-3: reset token | It plants the token through `plant_reset_token`, then asserts `reset_token`/`reset_sent_at` are cleared and the generation is `+1`. The raw link then fails with `400 invalid_token`, and the password is unchanged. |
| MINOR-4: log content | `log_capture::start()` sets the filter to TRACE. `line()` **panics** if the `user_suspended` or `speaker_revoked` line from `event_platform` is missing, so the test cannot pass on an empty capture. It asserts both pids and `reason_len=N` (ASCII, so `len` equals `chars().count()`). Negatively, it asserts neither reason, nor the word `Distinctive`, appears anywhere in the TRACE output (sqlx included). |
| MINOR-5: flatten | `#[serde(flatten)] base: UserView` is declared first, so serialisation writes the 7 `UserView` keys first, then the 4 extras: the same key order as before. The `Option` extras are outside the flattened struct, so they still serialise as `null`. `UserView` itself has no `Option`s. The existing `contains_key`/`null` tests pass unchanged. No snapshot depends on the shape. |

### 7. Runtime and isolation: fine
- All 21 new tests are `#[serial]`. Each boots fresh (`dangerously_recreate`) and seeds its own data, so nothing depends on test order.
- The concurrency file takes about 15 s, of which at least 6 s is the two `lock_timeout` waits. The suite went from 155 to 173 tests and from 117 s to 137 s, which is reasonable.
- `log_capture` installs one global subscriber; it is safe because the tests are serial.

### 8. Hygiene: clean
- There is one change in `src/`: the `AdminUserView` refactor, which review-c asked for as optional follow-up 5.
- Nothing else is out of scope.
- The commit message says no production bug was found and lists every test file.

## Findings

### MINOR-1: the approve-vs-suspend race cannot detect a missing applicant lock
`tests/services/speaker_concurrency.rs:348-353`.

**What happens if the applicant `FOR UPDATE` in `approve` is replaced by a plain read:**
1. Suspend locks the user first.
2. Approve reads `active`, because the suspend has not committed yet.
3. Approve's `UPDATE users SET role` waits, then applies.

That approves an already-suspended applicant, which is the exact bug 9.3 guards against. The final row is approved + speaker + suspended + profile, the same as a legitimate approve-then-suspend, so the test passes.

**Fix:** in the `approve.status == 200` branch, add:
```rust
assert!(app.reviewed_at.unwrap() < user.status_changed_at.unwrap(), "round {round}: approve committed before the suspend");
```
Both stamps are taken in Rust after the locks are acquired. In a correct approve-first history, approve commits before suspend gets the user lock, so `reviewed_at < status_changed_at`. With the bug, suspend stamps first. This holds on the current code: 2/2 approved rows, verified by query (see Evidence).

### MINOR-2: TC-SPK-CON-01(b) proves "not finished", not "blocked on the lock"
`tests/services/speaker_concurrency.rs:411-416`.

On a slow host, the revoke request may still be in routing, JWT checks or `BEGIN` when 500 ms runs out. The test would then pass without revoke ever waiting on the `FOR SHARE` row. It would not catch a revoke that takes no lock and has not reached its UPDATE yet.

**Fix:**
1. Before (or instead of only) the 500 ms timeout, poll with up to about 2 s of short sleeps until the holder's backend has a waiter:
   ```sql
   SELECT count(*) FROM pg_stat_activity WHERE $1 = ANY(pg_blocking_pids(pid))
   ```
   with `$1 = holder`'s `pg_backend_pid()`, read through the holder transaction.
2. Assert that the count is 1.
3. Then keep the 500 ms "still not finished" check.

### MINOR-3: gaps in the secret scan's coverage
`tests/security/speakers.rs:503-518`, `:544-549`, `:561-579`.

- Secret values are planted and listed only for the speaker's row. The applicant and the reviewer are embedded in the admin application views, but their `password` and `api_key` are not in `secrets`, and they have no secret columns filled. A leak under an innocuous key name would therefore go unnoticed.
- `admin applications (approved)` returns an empty list, so that scan is vacuous.
- The approve, revoke, reactivate, submit (`201`) and PATCH-profile results are not scanned. Their types are covered by other views, but a handler that returned a different view would not be caught.

**Fix:**
- Run the same `UPDATE … reset_token = …` on the applicant, and add the applicant's and reviewer's `password`/`api_key` to `secrets`.
- Seed one `approved` application.
- Push the responses of approve, revoke-speaker, reactivate, submit and PATCH `/me/speaker-profile` into `views`.
- Accept `201` for submit in the status check.

### MINOR-4: gaps in the D3 assertions
`tests/services/speaker_concurrency.rs:527-534` and `:565-575`.

- The suspend case does not check for a leaked SQLSTATE or database message.
- The approve case checks only `55P03`, not the Postgres message text (`lock timeout`/`canceling statement`).
- The approve "nothing changed" check does not cover `reviewed_by`/`reviewed_at` or the profile count.

**Fix:**
- For both tests, assert that the body contains none of `55P03`, `lock timeout` or `canceling`.
- For approve, also assert `reviewed_by.is_none()` and `profile_count(&ctx, applicant.id) == 0` before the rollback.

### MINOR-5: the forbidden-fields-only PATCH checks only two columns
`tests/security/speakers.rs:250-260`.

The comment says "nothing changes at all", but the test asserts only `user_id` and `source_application_id`.

**Fix:** reload the profile just before the second PATCH and use `assert_eq!(again, that_snapshot)`. PLAN 1.5 says an empty effective patch is "no change", so `updated_at` should also stay the same; if the service touches `updated_at`, either fix that or exclude it explicitly.

## Observations (no action needed)

- `tests/security/mod.rs` stays CRLF, and the appended line matches. This is acceptable to avoid churn, as the brief allows.
- The revoke `reason` is still not persisted (D4 design gap). The worker carried this forward for the integration step.
