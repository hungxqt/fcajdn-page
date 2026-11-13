# Review: Phase 3 WS-D (commit `27da3c5`)

**Verdict: CHANGES_REQUESTED.** There is 1 MAJOR finding: the publish-vs-revoke race (TC-SPK-CON-01 (c)) is now almost entirely sequential. There are also 5 MINOR findings.

Everything else holds:
- The lock proofs are real. I re-ran the event-lock mutation, and the users-lock proofs hold by reading.
- The lock-timeout test is sound.
- The security tests are mostly strong.
- All six D3 production fixes are minimal, correct and tested.
- The gate is green.

## Evidence (my runs)

| Check | Result |
|---|---|
| Full suite (`cargo test --workspace`) | unit 58 passed, integration 266 passed, 0 failed. 191.4 s of tests, 197 s wall time. |
| New tests, run 1 (`services::event_concurrency` + `security::events`, `--test-threads=1`) | 21 passed in 18.9 s. publish vs revoke **48 / 2**, update vs revoke 19 / 1, create vs revoke 8 / 12, cancel vs publish 12 / 8, capacity 20 won 7 / 8 won 3, reassign 18 / 2 |
| New tests, run 2 | 21 passed in 18.0 s. publish vs revoke **50 / 0**, update 19 / 1, create 8 / 12, cancel vs publish 16 / 4, capacity 7 / 3, reassign 18 / 2 |
| Mutation: `.lock_exclusive()` removed from `src/models/events.rs:132` (the lock behind `find_by_pid_for_update`, which `src/services/events.rs:235` calls) | Exactly 2 tests FAILED, as the worker claimed. **`cancel_waits_for_the_event_row_and_sees_the_publish`** failed at :266 ("never waited on the events lock"). **`capacity_change_is_judged_against_...`** failed at :522 with `500 internal_server_error` (`23514 ck_events_registered_count_range`) instead of 409. All randomised races still passed (publish vs revoke 49 / 1). Restored with `git checkout -- src/models/events.rs`; `git status` shows no source changes. |
| `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings` | Both clean. |
| `git diff --stat b8d044b 27da3c5` | 13 files, all in scope: `src/errors.rs` (test module), `src/services/events.rs`, `src/services/speakers.rs`, `src/views/speakers.rs`, tests, notes. Every file is LF except `tests/security/mod.rs` (see MINOR-5). |

## Check-by-check

### 1. Real concurrency

**What is sound:**
- `together` (`tests/services/event_concurrency.rs:85-102`) releases tokio tasks through one `Barrier` on a 4-worker multi-thread runtime.
- Each service call opens its own transaction on a pool connection.
- `assert_no_server_errors` turns any `40P01` or `55P03` into a failure, because both map to 503.
- Every outcome branch accepts only a serialisable end state, and anything else panics:
  - **publish vs revoke:** either 200 with `published` and `published_at` set, or 403 `forbidden` with `draft` and NULL. In both cases revoke is 200 and the role is `user`.
  - **update vs revoke:** either the new title, or the row is unchanged.
  - **create vs revoke:** either 1 event or 0.
  - **cancel vs publish:** publish is always 200; then either `cancelled` with both timestamps, or 409 `invalid_state_transition` with `published` and no `cancelled_at`.
  - **capacity:** 20 or 8 for the valid pair; the 3 is always 409 and the final capacity is 20.
  - **reassign vs revoke:** either B or the old speaker.
- TC-PUB-CON-01 uses 10 tasks, mixes the speaker and an admin, and asserts the same `published_at` across all of them and the DB.

The cancel-vs-publish, create-vs-revoke and capacity races have no offset and really do split both ways in every run.

**The problem is the sweep** (MAJOR-1).

### 2. Lock proofs

`blocked_then` (`:224-275`) works like this:
1. It holds the row `FOR UPDATE` on its own connection.
2. It polls `pg_stat_activity` for a session with `wait_event_type = 'Lock'` whose `pg_blocking_pids` includes the holder's backend pid.
3. It asserts that the job has not finished.
4. It then mutates the row and commits.

This proves the job is *blocked* on the holder, not just slow, which is what TC-SPK-CON-01 (a) asks for (`:330-351`).

**Event lock.** The run above confirms both tests fail without it.

**Users `FOR SHARE`, by reading.** Without `lock_shared()`:
- publish, update (title) and cancel use a plain `SELECT` on `users`, and their `UPDATE events` does not change `speaker_id`, so there is no RI check. They never wait, and the "never waited" assertion fires.
- create and reassign do run an RI check (`FOR KEY SHARE` on the referenced user), so they *do* block on the holder's `FOR UPDATE`. But they decided eligibility on the stale role, so they answer 201/200 after the commit and fail the 403/400 assertion.

All 4 users-lock tests therefore fail, which matches the worker's claim.

The design TC asks for `FOR UPDATE` on the speaker's row in (a), and that is what the holder takes.

### 3. Lock timeout

`publish_on_a_locked_event_is_503_with_retry_after` (`:867-922`) checks:
- a 503 after at least 2.5 s, with `Retry-After: 1`;
- an `ErrorDetail` body with only the allowed keys and none of 10 leak words (SQLSTATE, `lock_timeout`, table names, etc.);
- the row equal to before and the role unchanged;
- then 200 after `rollback`, with no `Retry-After` on that 200.

The holder is a `DatabaseTransaction`. On a panic it is dropped (rollback on drop), and the per-test pool or runtime teardown closes the socket, so Postgres releases the lock either way. The same applies to `blocked_then`.

Note that the test still passes with the event `FOR UPDATE` removed: the publish `UPDATE` then hits the timeout. That is fine, because this test is about the 503 mapping, not the lock.

### 4. Security tests

- **BOLA.** Foreign vs unknown id gives the same status and the same bytes for GET, PATCH, DELETE, publish and cancel. This is checked for an intruder speaker and a plain user, plus a guest on GET, with an owner positive control and the row unchanged. The bodies are identical by construction (`AppError::NotFound` has a fixed description, `src/errors.rs:107`), but the test does not assert that one body is shared across routes and actors (MINOR-2).
- **Mass assignment.** Nine privileged keys in create and in PATCH (on a draft and a published event) are checked **in the DB**: status, counts, the three timestamps, the reason, `created_by` = actor, and `pid` not forged.
- **No echo.** The marker `SECRETTEXT` is distinctive and matched case-insensitively. It covers 10 rejection kinds × {PATCH draft, PATCH published, create by speaker, create by admin}, plus cancel, a truncated JSON body, malformed path ids and 12 list filters. Each variant asserts ≥ 400, and the published row is checked at the end. However, two path probes cannot reach a handler (MINOR-3).
- **Secrets and numeric-id scan.** This is not vacuous:
  - The forbidden values are real DB values (three seeded emails and `lan.password`, the stored hash).
  - The lists assert non-empty `data`.
  - `id`/`*_id`/`*_by` keys must be UUID strings or null, applied recursively to the detail for 4 actors, the draft for 2 actors, the create response, 4 lists and the admin user detail.
  - The extra text check `:{n},` is narrow (it misses `:{n}}` and `:{n}]`), but the key rule covers the realistic leaks.
- **`online_url`.** There are 5 seeded events with the marker URL, 6 list/actor pairs × 4 statuses, and a detail with a negative control (guest, user) and a positive one (owner, admin). However, the lists are never asserted to contain the seeded events (MINOR-4).

### 5. D3 production fixes

All six are minimal and correct.

| Fix | Assessment |
|---|---|
| `is_active_speaker` (`src/views/speakers.rs:136`) | Now `role == "speaker" && status == "active"`. This is the only place it is computed. Tested by `public_profile_of_a_suspended_speaker_is_shown_as_not_active` (true → suspended → false, and the profile is still 200). Record the decision at integration, as review-c asked. |
| `NULLS LAST` (`src/services/events.rs:888,891`) | `order_by_with_nulls(..., NullOrdering::Last)` in both directions. sea-query's Postgres builder emits `NULLS LAST` natively. The test proves it for DESC (Postgres's default there would put drafts first). For ASC, `NULLS LAST` is already the default, so the test pins behaviour, not emission, which is enough. The tie-break by id is correct in both directions. |
| `has_non_draft_event` (`src/services/speakers.rs:274-279`) | `select_only().column(Id).into_tuple::<i64>().one()` becomes `SELECT id ... LIMIT 1`. Behaviour is unchanged and the existing profile tests cover it. |
| errors row (`src/errors.rs:460-464`) | Added. |
| `FOR NO KEY UPDATE NOWAIT` probe (`tests/models/events.rs:376-387`) | Gives `55P03` on both users, and the existing `FOR SHARE NOWAIT` succeeds. Together these pin exactly FOR SHARE: FOR KEY SHARE would pass the NO KEY UPDATE probe, and FOR UPDATE would fail the share probe. |
| Running-event task case (`tests/tasks/complete_past_events.rs:116-147`) | `starts_at < now < ends_at` leaves the row byte-identical. |

Not done, and acceptable because neither was in the WS-D list: review-a MINOR-3 (whitespace) and review-c MINOR-4 (N+1 query-count test). Both should be carried in HANDOFF.

### 6. Runtime and isolation

- Every new test is `#[serial]` and builds its own world through `boot_test` / `request`, so none depends on test order.
- The new files take about 19 s in total. The largest cost is the 3 s lock-timeout wait plus about 1.2 s of sleeps in the publish sweep.
- The full suite takes 191 s, which is not excessive.

### 7. Hygiene

Scope is clean. One LF issue: MINOR-5.

## Findings

### MAJOR-1: the publish-vs-revoke sweep makes TC-SPK-CON-01 (c) almost entirely sequential

**Where:** `tests/services/event_concurrency.rs:547`, also `:104-117`; the same pattern is at `:637` and `:812`.

**What happens.** The revoke is delayed by `round` ms (0 to 49 ms). The outcome splits show that publish wins as soon as the delay is at least about 1 ms, i.e. publish commits in about 1 ms:
- the worker's runs: 48 / 2, three times;
- my run 1: 48 / 2;
- my run 2: **50 / 0**;
- with the event lock removed: 49 / 1.

So for roughly 47 to 50 of the 50 rounds, the revoke *starts after publish has already committed*. Those rounds are a sequential publish-then-revoke test. In run 2 the revoke-first branch never happened at all.

Before the sweep, the revoke won every round. That is likely a genuinely contended order, with publish's `FOR SHARE` waiting on revoke's `FOR UPDATE`. The sweep traded that for mostly non-overlapping rounds. It did not centre the rounds on the crossover.

**Why it matters.** The design asks for 50 rounds of publish and revoke "chạy đồng thời sau `Barrier`" (running concurrently after a `Barrier`). The brief also says the test must not become sequential. The update-vs-revoke (19 / 1) and reassign-vs-revoke (18 / 2) races have the same shape, over 0 to 19 ms.

**Mitigation that already exists.** Correctness is still covered by the deterministic `blocked_then` tests. This finding is about the randomised test doing what it claims.

**Fix:**
1. Sweep only the overlap window, in sub-millisecond steps. `tokio::time::sleep` has 1 ms granularity (coarser on Windows), so use a short busy-wait or `yield_now` loop instead. For example, spin `round * 40 µs` (0 to 2 ms over 50 rounds), or calibrate the step from one measured uncontended publish.
2. Alternate which side gets the offset (even rounds delay revoke, odd rounds delay publish), so that both orders arise from contention.
3. Record an `Instant` start and end for each job and count the rounds whose intervals overlap. Assert a floor, e.g. at least 25 of 50 overlapping rounds, so the test cannot silently drift back to sequential. Keep printing the outcome split.
4. Apply the same change to `:637` and `:812`.

Smaller points in the same test:
- The assertion message at `:556` says "revoke always wins" but the assertion checks that revoke always *succeeds*.
- The comment at `:104-106` calls revoke "one cheap statement". It is a locking transaction (`find_by_pid_for_update` + update + commit).

### MINOR-1: TC-PUB-CON-01 and the capacity race are not lock-sensitive

**Where:** `tests/services/event_concurrency.rs:588-616`, `:747-790`.

Both pass with the event `FOR UPDATE` removed (confirmed above). This is acceptable, because the deterministic tests own the lock proofs, as the worker's notes say.

**Fix:** state it in the doc comments, so that nobody later treats these tests as lock coverage.

### MINOR-2: BOLA does not assert one shared 404 body across routes and actors

**Where:** `tests/security/events.rs:120-143`, `:149-175`.

Each foreign response is compared only with the unknown-id response for the same route and actor. The doc comment at `:149-150` says the 403s have "the same body as for any forbidden write", but only `error == "forbidden"` is checked.

**Fix:**
1. Collect every 404 body (all routes × speaker, user and guest) into a `BTreeSet` and assert `len() == 1`.
2. Do the same for the 403 bodies in the published-event test.

### MINOR-3: two no-echo path probes never reach a handler

**Where:** `tests/security/events.rs:378-386`.

`GET /events/SECRETTEXT/publish` and `GET /events/SECRETTEXT/cancel` hit POST-only routes, so the router answers 405 and the pid parser is never exercised.

**Fix:** send those two as `POST` with an admin token (and `{"reason": "x"}` for cancel), and assert 400 or 404.

### MINOR-4: the `online_url` list scan could pass on empty lists

**Where:** `tests/security/events.rs:587-621`.

Nothing asserts that the lists return the seeded online/hybrid events. If a filter regression returned `data: []`, the test would still pass. The detail positive control proves the marker is stored, but not that the lists are scanned.

**Fix:** for `(BASE, published)`, `(ME, each status)` and `(ADMIN_EVENTS, each status)`, assert that `data` is non-empty, ideally with the exact seeded count per status.

### MINOR-5: `tests/security/mod.rs` now has mixed line endings

**Where:** `tests/security/mod.rs:1-3`.

The new `mod events;` line is LF, while the two existing lines are CRLF (pre-existing). `git ls-files --eol` reports `i/mixed`.

**Fix:** normalise the file to LF.

## Summary for the worker

Fix MAJOR-1:
1. Use a sub-ms busy-wait sweep across the overlap window, alternating sides.
2. Add an overlap-count floor, applied at `:547`, `:637` and `:812`.
3. Correct the `:556` message and the `:104-106` comment.

The MINORs are optional, but each is a few lines.

## Re-check by orchestrator (c9481bf)

MAJOR-1 fixed: races released from one Barrier with a sub-ms alternating busy-wait offset; per-round overlap measured and asserted (>= 40%); both outcome branches now occur in every race (e.g. publish vs revoke 15-18 / 32-35 of 50, previously 48/2 or 50/0). MINOR 1-5 fixed (doc comments, single shared 404/403 body sets, POST no-echo probes, seeded-list presence asserted, LF mod.rs). Tests only. Gate (worker run): 58 unit + 266 integration passed twice. Verdict after fixes: APPROVED.
