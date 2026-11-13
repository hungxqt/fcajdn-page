# Phase 3 report: Event Management

Date: 2026-11-13. Repo `C:\cmd-folder\fcaj-sharing\web-source`, branch `main`, remote `origin` = https://github.com/hungxqt/fcajdn-page.git.

Design: `docs/SYSTEM_DESIGN.md` v1.2. Phase 3 results are in 0.6. Sections 7.10, 8.5.2, 8.5.3 (rule paragraph), 8.6.1, 16 and 18.3 V8 were updated.

## 1. How it was built

Same multi-model workflow as Phase 2:

- **Plan:** Opus wrote `PLAN.md`, with decisions E1–E15.
- **Workstreams:** Sonnet workers built them, one after another.
- **Reviews:** a fresh Opus reviewer checked each workstream.
- **Route check:** Haiku compared the routes with design 8.2.
- **Integration:** done by Opus.

One review was interrupted by an API rate limit and resumed from where it stopped.

| WS | Scope | Commits | Review |
|---|---|---|---|
| A | `events` migration, entity, model, `CapacityBelowRegistrations`, event policies, `complete_past_events` task and scheduler config, `chrono-tz` | `cc10832` | Approved (4 MINOR, closed in WS-D) |
| B | #26–30: create, PATCH, DELETE, publish (`publish_in_tx` split), cancel; `EventView`; `double_option` | `42a3a8e`, `08333c5` | Changes requested (1 MAJOR: unknown `location.type` reported as `errors.kind`), then fixed |
| C | #24, #25, #17, #42; summary view; public speaker profile event clause; `managed_event_count` | `b8d044b` | Approved (4 MINOR, closed in WS-D) |
| D | Event concurrency and security tests; review follow-ups | `27da3c5`, `c9481bf` | Changes requested (1 MAJOR: randomised races were effectively sequential), then fixed |

## 2. Endpoints (Haiku check: all 34 implemented endpoints match design 8.2)

| # | Route | Notes |
|---|---|---|
| 24 | `GET /api/v1/events` | public; published, completed or cancelled (draft → 400); `from`/`to`, `location_type`, `speaker_id`, `q`, `sort`, pagination |
| 25 | `GET /api/v1/events/{id}` | `OptionalUser`; draft only for owner/admin (otherwise 404); `online_url` gated; `viewer` |
| 26 | `POST /api/v1/events` | speaker/admin; 201 + `Location`; draft |
| 27 | `PATCH /api/v1/events/{id}` | absent vs null; per-status rules; `capacity_below_registrations` |
| 28 | `DELETE /api/v1/events/{id}` | draft only, 204 |
| 29 | `POST …/publish` | idempotent; `speaker_required` / `speaker_not_eligible` / `starts_in_past` / `registration_closes_in_past`; no outbox yet |
| 30 | `POST …/cancel` | idempotent; draft or completed → 409 |
| 17 | `GET /api/v1/me/events` | speakers only |
| 42 | `GET /api/v1/admin/events` | everything, including drafts |

## 3. Verification

| Check | Result |
|---|---|
| fmt, clippy `-D warnings` | clean |
| `cargo test --workspace` (orchestrator, HEAD `c9481bf`) | 58 unit + 266 integration passed (195 s). Workers ran it 3× and 2×, and reviewers 1–2× each; no flakes. Phase 2 baseline was 49 + 173. |
| GitHub Actions CI (first run, Linux, commit `27da3c5`) | pass: Format, Clippy, Dependency audit, Test |
| Acceptance (design 16) | TC-AZ-01, 02, 03, 04, 05, 06, 08; TC-PUB-01, 03; TC-SPK-CON-01 (a), (c) (event/role part); TC-PUB-CON-01 (event part); every `events` CHECK rejects bad direct inserts |
| Lock proofs | Deterministic `blocked_then` tests with `pg_blocking_pids`. Hand removal: without the event `FOR UPDATE` 2 tests fail (the reviewer reproduced this), without the users `FOR SHARE` 4 tests fail. The users lock is proven to be `FOR SHARE`, not `FOR KEY SHARE`. |
| Randomised races (really overlapping) | publish vs revoke about 17/33, update vs revoke about 17/33, reassign vs revoke about 12/38, create vs revoke, cancel vs publish, and capacity races. Both orders occur; end states are always serialisable; no `40P01`, no 5xx. |
| Security | BOLA: a single 404 body across every route and actor; mass assignment ignored; no echo of input; no secrets or numeric ids in views; `online_url` never in lists |
| Lock timeout | 503 + `Retry-After: 1`, DB unchanged |
| `complete_past_events` on dev DB | past published event → completed (1), then 0 on rerun. `cargo loco scheduler --list` shows the job. |
| Live smoke test (server + Mailpit) | create draft → guest gets 404 → not in public list → publish → publish again with the same `published_at` → guest sees no `online_url` and `viewer` null → list shows no description → `/me/events` → PATCH capacity → DELETE published 409 → revoke → revoked speaker publishing own draft 403 → admin publish 400 `speaker_not_eligible` → public profile 200 `is_active_speaker: false` → `managed_event_count` 2 → admin cancel → admin draft list. All as designed. |

## 4. Recorded in the design (0.6)

- The ex-speaker write exception: 403 on writes, 404 on GET (7.10).
- The validation rule: a value that can't be parsed is `invalid_request`; a rule violation is `validation_failed`; nested errors are reported under the leaf name (8.5.3).
- `NULLS LAST` on `published_at` sorts, and `/me/events` restricted to speakers (8.6.1).
- `is_active_speaker` requires an active account (8.5.2).
- Scheduler: the `run every 10 minutes` syntax is accepted, but no scheduled run has been observed yet (V8).

## 5. Deferred / open

- **Phase 4:** registrations. That includes the `viewer.registration_*` fields, `online_url` for registered users, `seats_remaining` changing, and #14–16, #31–32. Admin user detail will also get its registration count.
- **Phase 5:** outbox in `publish_in_tx` (`after_publish_commit` is the hook), TC-SPK-CON-01 / TC-PUB-CON-01 outbox parts, and a scheduler run.
- **Minor:** stray whitespace in the `complete_past_events` SQL string (review-a MINOR-3); no query-count test for N+1 (holds by construction).
- **CI annotations:** `actions/checkout@v4` runs on deprecated Node 20, and `ubuntu-latest` moves to Ubuntu 26. Neither breaks anything yet.
