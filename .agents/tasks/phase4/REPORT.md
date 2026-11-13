# Phase 4 report: Event Registration

Dates: 2026-11-13 to 2026-11-14. Repo `C:\cmd-folder\fcaj-sharing\web-source`, branch `main`, remote `origin` (https://github.com/hungxqt/fcajdn-page.git).

Design reference: `docs/SYSTEM_DESIGN.md` v1.2. Phase 4 results are in section 0.7. Section 16 (status) and 18.3 (V4 verified) were also updated.

## 1. How it was built

Same workflow as Phases 2–3:
- Opus wrote `PLAN.md`, with decisions R1–R11.
- A Sonnet worker built each workstream.
- A fresh Opus reviewer checked each workstream.
- Haiku checked the routes.
- Opus did the integration step.

One review stopped on an Opus rate limit and was resumed after the reset.

| WS | Scope | Commits | Review |
|---|---|---|---|
| A | `event_registrations` migration, entity and model; upsert (V4); 4 new 409 errors; SQLSTATE-aware `CONSTRAINT_ERRORS`; policies; `check_registration_counters` task | `7ab4203` | Approved (4 MINOR, closed in B and D) |
| B | #32 register, #16 cancel; `RegistrationView`; decrement guard (drift → 500) | `bdc4289` | Approved (3 MINOR, closed in C and D) |
| C | #14, #15, #31; R8 placeholders (`viewer.registration_*`, `online_url` for registered viewers, `registration_count`) | `8aebad6` | Approved (4 MINOR, closed in D) |
| D | TC-CON-01..05 and other races; security; 20× stability; email policy moved into the service | `fd76320`, `6df00ce` | Approved (3 MINOR, closed) |

Also committed in this phase: the user's UI style reference, `docs/UI_DESIGN/` (`e336e00`).

## 2. Endpoints (Haiku check: all 39 implemented endpoints match design 8.2)

| # | Route | Notes |
|---|---|---|
| 32 | `POST /api/v1/events/{id}/registrations` | 201 + `Location`. Errors: 404 for a draft or unknown event; 409 `event_not_open_for_registration` (with `reason`), `already_registered` (with `registration_id`), `event_full`; 503 on lock timeout |
| 16 | `POST /api/v1/me/registrations/{id}/cancel` | Idempotent. 404 if not your registration (TC-AZ-07). 409 `event_not_open_for_registration` or `cancellation_window_closed` |
| 14 | `GET /api/v1/me/registrations` | Filters: `status`, `time`. Sorts and pagination; `effective_status` |
| 15 | `GET /api/v1/me/registrations/{id}` | Your own registrations only |
| 31 | `GET /api/v1/events/{id}/registrations` | Owner or Admin; `attendee.email` is shown to Admin only |

## 3. Verification

| Check | Result |
|---|---|
| fmt, clippy `-D warnings` | clean |
| `cargo test --workspace` (orchestrator, HEAD `6df00ce`) | 66 unit + 332 integration passed (240 s). Phase 3 baseline was 58 + 266. |
| Acceptance (design 16) | The `registration_concurrency` file passed 20 runs in a row (12 tests each), and the reviewer ran it twice more. TC-AZ-07 passed 20/20. No `40P01`. |
| TC-CON-01..05 | 01: 1 success, 49 `event_full`. 02: exactly 100 successes and 200 `event_full` (at most 20 calls in flight, below the 25-connection pool). 03: 1 success, 19 `already_registered`, all carrying the winner's `registration_id`. 04: counter matches the row count, never above capacity. 05: either the capacity PATCH applies or it gets 409 `capacity_below_registrations`; never a 500. |
| Lock proofs | Deterministic `blocked_then` tests use `pg_blocking_pids` for register and for cancel. With the event lock removed by hand, the `blocked_then` test fails (the reviewer saw this), and TC-CON-03 fails too (the orchestrator re-checked this at integration). The CHECK constraint and unique index keep the counter correct even then. |
| Counter invariant (19.3) | Checked after every concurrency scenario. `check_registration_counters` on the dev DB reports 0 mismatches. |
| Security | One shared 404 body (foreign or unknown ids) and one shared 403 body. Attendee email is never shown to a non-admin, including the owner speaker. Mass assignment is ignored. Input is never echoed. No secrets or numeric ids in responses. |
| Live smoke (server + Mailpit) | Registration flow, from `online_url` before and after registering through `effective_status = event_cancelled` and the 0-mismatch counter check, behaved as designed. |

## 4. Recorded in the design (section 0.7)

- V4 is verified.
- The status check runs before the deadline check.
- Cancelling an already-cancelled registration returns 200 first, before any other check.
- Decrement guard: counter drift returns a 500.
- `CONSTRAINT_ERRORS` now matches on SQLSTATE as well as the constraint name.
- TC-CON-02 is bounded to 20 in-flight calls.
- An event that `complete_past_events` can complete always has registration closed already.

## 5. Deferred / open

- **Phase 5 (notifications):** outbox in `publish_in_tx`, the workers, the sweeps, the scheduler, and endpoints #11–13 and #43–45.
- **Event write responses (#26–30):** `viewer.registration_*` is still `null`. R8 allows this.
- **Phase 6:** the design's load-test target for registration contention (6.11, Q1).
- **Runtime:** the full suite now takes about 240 s, and the concurrency file about 16 s.
