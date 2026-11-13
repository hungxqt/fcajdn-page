# Phase 3 verification notes

Each workstream appends its own `## ws-X` section: what was built, commands run with their real results, deviations from PLAN.md, open issues.

## ws-A

Schema, model, errors, policies and the `complete_past_events` task. No services, controllers or routes.

### Built
- `Cargo.toml`: `chrono-tz = "0.10.4"` (resolved v0.10.4, plus phf 0.12.1, phf_shared 0.12.1, siphasher 1.0.4). Builds and passes clippy on msvc (A1).
- `migration/src/m20261220_000001_events.rs`: the 19.2 `events` DDL, copied verbatim from the design doc (all constraint and index names), raw SQL; `down` = `DROP TABLE IF EXISTS events`. Registered in `migration/src/lib.rs`.
- `src/models/_entities/events.rs` regenerated with `cargo loco db entities` (sea-orm-codegen 2.0). Types: `id i64`, `pid Uuid`, `title/description/timezone/location_type/status String`, `venue_name/venue_address/online_url Option<String>`, `capacity/registered_count i32`, `starts_at/ends_at/created_at/updated_at DateTimeWithTimeZone`, `registration_closes_at/cancellation_deadline/published_at/cancelled_at/completed_at Option<DateTimeWithTimeZone>`, `speaker_id Option<i64>`, `created_by i64`, `cancellation_reason Option<String>`. Relations are generated as `Users2` (created_by) and `Users1` (speaker_id). Existing entities came out byte-identical.
- `src/models/events.rs`: `EventStatus`, `LocationType` (`as_str`/`FromStr`, unknown value -> `AppError::Internal`), hooks (`pid` on insert, `updated_at` on update), `Model::status_enum`, `Model::location_type_enum`, `Model::find_by_pid_for_update`, and `Model::complete_past(db) -> ModelResult<u64>` (the task's single UPDATE; fat model).
- `src/models/users.rs`: `Model::find_by_ids_for_share(tx, &[i64]) -> ModelResult<Vec<Model>>` (dedup, `ORDER BY id`, `lock_shared()`, empty input -> empty without a query).
- `src/errors.rs`: `AppError::CapacityBelowRegistrations` -> 409 `capacity_below_registrations`. Field-level codes (1.3) are not enum variants; WS-B uses `AppError::validation`.
- `src/authz/policies.rs`: `can_create_event`, `can_manage_event`, `can_view_event(EventStatus, bool)`, `can_view_online_url(bool)`, `can_assign_speaker`, `is_eligible_speaker`, with exhaustive unit tests (role x status x ownership). `authz` imports only the `EventStatus` enum from the model, no DB access.
- `src/app.rs`: `truncate` now clears `events` first; `complete_past_events` registered in `register_tasks`.
- `src/tasks/complete_past_events.rs`: logs the count, prints `Completed N past event(s)`.
- `config/{development,production}.yaml`: `scheduler:` block with only `complete_past_events`, `run every 10 minutes`, `output: stdout` (matches the design 13.4 block). The last line of each file lost a stray CR (now LF).
- Test helpers added to `tests/support/mod.rs` (additive only): `event_insert_sql(created_by, overrides)` (raw INSERT with defaults) and `make_speaker(ctx, user_id)`.
- Tests: `tests/models/events.rs` (6), `tests/tasks/complete_past_events.rs` (1).

### Migration round trip (dev DB `event_platform_development`)
- `cargo loco db migrate`: `Applying migration 'm20261220_000001_events'` ... `has been applied`.
- `cargo loco db entities`: written, see above.
- `cargo loco db down` (rolls back 1): `Rolling back migration 'm20261220_000001_events'`; `information_schema.tables` count for `events` = 0.
- `cargo loco db migrate`: applied again; count = 1; `pg_constraint` rows for `events` = 13 (pkey, 2 FKs, `uq_events_pid`, 9 CHECKs); indexes `events_pkey`, `ix_events_created_by`, `ix_events_published_ends_at`, `ix_events_speaker_starts_at`, `ix_events_status_starts_at`, `uq_events_pid`.

### Scheduler (design V8, scheduler part)
Loco 1.3.1 has no `src/cli.rs` in this app; the CLI is the framework's. Listing:

```
> cargo loco scheduler --list
#      job_name       run_on_start      schedule               tags               run
1      complete_past_events false        run every 10 minutes   -                  "complete_past_events"
```

The `run every 10 minutes` English syntax is accepted (the job is listed with it). It is a list only, no scheduled run was waited for. Running the scheduler: `cargo loco scheduler` (scheduler only) or `cargo loco start --all` (server + worker + scheduler); I did not change how the dev server is started and did not start it. The task itself: `cargo loco task` lists it; `cargo loco task complete_past_events` printed `Completed 0 past event(s)` on the dev DB (no events). `LOCO_ENV=production cargo loco scheduler --list` could not be checked: production.yaml needs required env vars (`HOST`, ...), so it fails in Tera before reaching the scheduler block; the block is identical to development.

### Gate
- `cargo fmt --all -- --check`: clean.
- `cargo clippy --workspace --all-targets -- -D warnings`: clean.
- `cargo test --workspace`: unit 55 passed (49 + 6 new policy tests); integration 180 passed (173 + 6 model + 1 task); 0 failed.

### Test-writing finding
Postgres reports the first failing CHECK in constraint-name order, so a row built to violate one constraint can trip an earlier-named one (`ck_events_location_fields` before `ck_events_location_type`; `ck_events_speaker_required` before `ck_events_status`). The tests build rows that satisfy the alphabetically earlier constraints.

### Deviations from PLAN.md
- `can_view_event` takes the `EventStatus` enum (allowed by 1.4); no `EventStatusLike` type.
- Policy signatures are exactly as in 1.4. No contract change; PLAN.md unchanged.
- `complete_past` lives on the model (`events::Model::complete_past`) and the task calls it, so tests and WS-D can reuse it. Still one UPDATE.
- The `scheduler.output` is `stdout` (as in design 13.4), not `silent`.
- `cargo loco db entities` also created a stub `src/models/events.rs` and appended `pub mod events;` to `src/models/mod.rs`; both were replaced by hand-written code.

## ws-B

Event write API, endpoints #26-30. No read endpoints.

### Built
- `src/services/events.rs` (write side): `create`, `update`, `delete`, `publish` (= `publish_in_tx` + no-op `after_publish_commit` with the Phase 5 comment, E1), `cancel`, plus `speaker_of` (speaker user + profile for the view). All use `begin_locking_tx`. Create locks only `users` (actor + requested speaker, ascending). The others lock the event `FOR UPDATE`, then `users` `FOR SHARE` ascending (actor, event speaker, new speaker) through `lock_and_guard`, which runs the policy (E10: not viewable 404, viewable but not manageable 403) on the locked rows before any state or validation rule. Several field errors are reported together (`FieldErrors`).
- `src/views/events.rs`: `EventView` (8.6 key set, nested `location`, `seats_remaining`, `speaker {id,name,headline}|null`, `viewer {registration_id:null, registration_status:null, can_manage}|null` with Phase 4 comments, RFC 3339 `Z`, `online_url` only when `can_view_online_url`), `SpeakerBrief`. `rfc3339` added (pub) to `src/views/common.rs`.
- `src/controllers/events.rs` (generated with `cargo loco generate controller events --auth`, stubs and the generated test file removed): DTOs `CreateEventParams`, `UpdateEventParams`, `LocationParams`, `CancelParams`; handlers #26-30. `201` has `Location: /api/v1/events/{id}`; DELETE is `204` with an empty body. Timezone via `chrono_tz::Tz::from_str` (code `invalid_timezone`).
- `src/extractors/valid_json.rs`: `double_option` (absent / null / value), `present` and `trimmed_present` (absent allowed, explicit `null` is a serde error, so `invalid_request`), `trimmed_nonempty_opt` (moved up from the applications controller's private copy, which is left alone); 3 unit tests, including that `validator` runs on the inner value of `Option<Option<String>>` only when present.
- `src/controllers/speaker_applications.rs`: `https_required` made `pub` (reused for `online_url`; one word changed).
- `tests/support/mod.rs`: added `valid_event_body()` (additive). `tests/requests/events_write.rs`: 32 tests.

### `cargo loco routes` (events part)
```
├─ /events
│  ├─ POST                                   /api/v1/events
│     ├─ PATCH                               /api/v1/events/{event_id}
│     ├─ DELETE                              /api/v1/events/{event_id}
│     ├─ /cancel POST                        /api/v1/events/{event_id}/cancel
│     └─ /publish POST                       /api/v1/events/{event_id}/publish
```

### Gate (real results)
- `cargo fmt --all -- --check`: clean.
- `cargo clippy --workspace --all-targets -- -D warnings`: clean.
- `cargo test --workspace`: unit 58 passed (55 + 3 new), integration 212 passed (180 + 32 new), 0 failed.
- Coverage of PLAN B3: create (speaker, admin with/without speaker, every rule, missing/null/malformed fields, normalisation: UTC offsets, trimming, NULL for non-applicable location fields, default `UTC`, `speaker_not_eligible` for unknown/malformed/user/suspended/admin); TC-AZ-01, 02, 03, 04, 06; PATCH (draft all fields, published content/time/location/capacity/deadlines, speaker key by a speaker 403 for string/own/null, admin reassign/ineligible/null on published/null on draft, capacity below `registered_count`, cancelled/completed 409, merged time validation, absent vs null, location replaced whole, description-only edit of a running published event); DELETE; publish (TC-PUB-01, TC-PUB-03, no speaker, speaker revoked by SQL: admin 400 / speaker 403, `starts_in_past`, `registration_closes_in_past`); cancel; non-UUID/unknown id 404 on every route; no token 401; suspended 403; plain user 403. DB state is asserted after every write; rejected requests are compared against the untouched row.

### Deviations and decisions
- **404 vs 403 for an ex-speaker on their own draft.** E10 taken literally gives 404 (a revoked speaker cannot view a draft), but PLAN B3 and design 8.6.6/7.10.1 require 403 for "speaker revoked, then publishes". `lock_and_guard` treats "the event still names me as speaker" as knowing the event exists: 404 only when the actor can't view it and is not its recorded speaker. WS-C's read path should decide separately (E2: owner = speaker_id AND currently an active speaker; an ex-speaker is not an owner for GET). No contract signature changed; PLAN.md unchanged.
- Request-DTO validation (title, capacity, timezone, location shape, https) runs in the extractor, before the service. So an invalid body on someone else's event is `400`, not `404/403`. The 404/403/409 order from E10 holds for everything the service decides (time rules, state, speaker rules, capacity).
- A malformed RFC 3339 value, a fractional/string capacity and a missing `location.type` are serde errors: `400 invalid_request` (the app-wide rule). `location.type` with an unknown string is `validation_failed` (`invalid_location_type`, reported under `kind`, the DTO field name).
- `online_url` is validated (https, length) even when the type is `in_person` (then it is discarded, not stored).
- `speaker_id` is a user pid. A malformed pid is treated like an unknown one (`speaker_not_eligible`) and is never echoed. PATCH `speaker_id` by a non-admin is 403 even when it equals their own pid or is `null`.
- Write responses read the speaker and profile after commit (`speaker_of`), so the speaker card can in theory lag a concurrent profile edit; the event row itself is the committed one.
- `capacity` is parsed as `i64` so 0 and 100001 are `validation_failed` (`range`), and only non-integers are `invalid_request`.

### Notes for WS-C / WS-D
- WS-C: reuse `EventView::new(event, speaker_brief, viewer_can_manage)`: pass `None` for a guest (no `viewer`, no `online_url`). Add the summary view next to it. Use `services::events::speaker_of` or batch-load. Add the GET routes to `controllers::events::routes()` (same prefix, `""` get and `"/{event_id}"` get; the path already has patch/delete). `views::common::rfc3339` is public now. Test helpers `insert_event(...)` in `tests/requests/events_write.rs` are local; consider moving them to `tests/support` if you need them.
- WS-D: the lock steps are in `lock_and_guard` (event, then the `users` rows through one `find_by_ids_for_share` call) and in `create` (users only). `publish_in_tx` is the pub entry for the TC-SPK-CON-01 tests. The publish of an already-published event still takes the locks (it returns the row unchanged).

### ws-B review fixes

Response to `review-b.md` (CHANGES_REQUESTED on `42a3a8e`).

- **MAJOR-1 (fixed).** An unknown `location.type` is now `400 validation_failed` under `errors.type` (code `invalid_location_type`), on create and PATCH. The `kind` validator is gone; `LocationParams::into_input` returns `AppError::validation("type", ...)`. Tests: the create case pinned at `type`, a new PATCH case, and a check that no `kind` key appears.
- **MINOR-2 (fixed, per coordinator).** Fields that don't apply to the type are ignored without validation, then stored NULL. `LocationParams` now implements `Validate` by hand through a private `ApplicableLocation` struct that only carries the applicable fields. Test: `in_person` with `online_url: "http://x"` gives 201 and NULL; online with a 500-char venue name gives 201; PATCH with `ftp://x` gives 200.
- **MINOR-3 (no code change).** `invalid_request` stays for values that can't be parsed into the field type. Already pinned by `create_missing_null_or_malformed_fields_are_invalid_request` (malformed RFC 3339, `1.5`, `"10"`).
- **MINOR-4 (doc only).** The `lock_and_guard` doc comment now states the ex-speaker 403 exception and that GET returns 404 (E2). Design 7.10 update is left to integration.
- **MINOR-5 (fixed).** `normalized_email` has its doc comment back; the new helpers have their own docs with `# Errors`.
- **MINOR-6 (fixed).** `speaker_applications.rs` uses the shared `trimmed_nonempty_opt`; `views/admin.rs` and `views/speakers.rs` use `views::common::rfc3339`. No existing test changed.
- **MINOR-7 (fixed).** PATCH `speaker_id` goes through the new `trimmed_double_option` (absent / null / trimmed value). Test: a padded pid is accepted.
- **MINOR-8 (fixed).** `starts_at > now` on PATCH only applies when the value differs from the stored one. Test: resending the stored `starts_at` with a description edit on a running published event gives 200.
- **MINOR-9 (tests added, all in `tests/requests/events_write.rs`).** (a) PATCH `invalid_location_type`; (b) an invalid body on someone else's draft is the same 400 as for an unknown id (also cancel with an empty reason); (c) admin edits, reassigns and cancels published events whose speaker was revoked, all 200; (d) the ex-speaker gets 403 for publish and cancel of an already-published event; (e) timezone longer than 64 characters gives `validation_failed` / `invalid_timezone` on create and PATCH.
- Not done: the nit about skipping the UPDATE on an empty PATCH.

Gate (real results): `cargo fmt --all -- --check` clean; `cargo clippy --workspace --all-targets -- -D warnings` clean; `cargo test --workspace`: unit 58 passed, integration 218 passed (212 + 6 new), 0 failed.

## ws-C

Event read API (#24, #25, #17, #42), E12 and E13. No write-side behaviour changed.

### Built
- `src/services/events.rs` (read side appended): `EventFilter::parse(ListScope, RawEventFilter)` (E11 rules; `ListScope::Public` rejects `status=draft`, defaults status to published and `from` to now only for published; `Own` has no defaults), `EventSort`, `list_public`, `list_mine` (role != speaker gives 403), `list_admin`, `get_for_viewer(ctx, Option<&Actor>, pid) -> EventWithContext { event, speaker, viewer_can_manage: Option<bool> }`. No locks. Lists use `fetch_page`, constant-SQL ILIKE on `title`, `speaker_id` as an `IN (SELECT id FROM users WHERE pid = $)` subquery (unknown pid gives an empty list, one query), `id` tiebreak in the sort direction. Speakers and profiles of a page load in two queries (users, profiles), no N+1.
- `src/views/events.rs`: `EventSummaryView` (no `description`, no `viewer`, `online_url` always null).
- Controllers: `#24`/`#25` added to `controllers::events::routes()`; shared `EventListQuery` (`#[validate(nested)]` page, q 2-100) and `summary_list`; `src/controllers/me_events.rs` (#17, `CurrentUser`) and `src/controllers/admin_events.rs` (#42, `RequireAdmin`), generated with `cargo loco generate controller ... --auth`, stubs and generated test files removed.
- E12: `speakers::public_profile` now 200 when profile exists and (role speaker or speaker of a non-draft event). E13: `admin_users::get_detail` + `AdminUserDetailView { #[serde(flatten)] base, managed_event_count }`, used by `GET /admin/users/{id}` only.
- Tests: `tests/requests/events_read.rs` (23 tests), one new test each in `speakers.rs` (E12) and `admin_users.rs` (E13). `insert_event` and `row` moved from `events_write.rs` to `tests/support/mod.rs` (signatures unchanged; `events_write.rs` imports them).

### `cargo loco routes`
```
/api/v1/admin/events GET        /api/v1/events GET, POST
/api/v1/events/{event_id} GET, PATCH, DELETE   (+ /cancel POST, /publish POST)
/api/v1/me/events GET           /api/v1/speakers/{user_id} GET
```

### Gate (real results)
- `cargo fmt --all -- --check`: clean.
- `cargo clippy --workspace --all-targets -- -D warnings`: clean.
- `cargo test --workspace`: unit 58 passed, integration 242 passed (218 + 24 new), 0 failed. The first run caught a real bug (a speaker with several events in one page lost the card after the first, because the batch map used `remove`); fixed with `get().cloned()` and covered by `public_list_loads_speaker_cards_for_the_whole_page`.

### Decisions and deviations
- GET of an ex-speaker's own draft is 404 (E2); published events show `can_manage: false` for them. Tested.
- `/me/events` is 403 for admins too (role must be speaker). A role changed by SQL without a token bump gives 403, not an empty list.
- Invalid list values are `validation_failed` with codes `invalid_status`, `invalid_datetime` (from/to, RFC 3339 required, `+` offsets must be percent-encoded), `invalid_location_type`, `invalid_speaker_id`, `invalid_sort`, `length` (q), `range` (paging). `q` is trimmed, so a single character plus spaces is a 400.
- `get_for_viewer` returns `viewer_can_manage: Option<bool>` instead of `bool` (None = guest). PLAN 1.5 text said "can_manage"; no other signature change, PLAN.md not edited.
- N+1 is guaranteed by construction (two batch queries), not asserted by a query-count test.

### Notes for WS-D
- Test helpers now in `tests/support`: `insert_event(ctx, created_by, speaker_id, status, extra)`, `row(ctx, pid)`.
- Read paths take no locks, so concurrency tests there are about consistency only. A bad `Authorization` header on #25 is 401 (OptionalUser), covered.
- Security checks already in events_read: draft 404 body identical to unknown id; no `speaker_id`/`created_by`/email in views; `online_url` null in every list for owner and admin.

## ws-D

Concurrency, security and hardening tests for events, plus the small fixes from the A and C reviews. No production bug was found by the new tests.

### Test inventory
- `tests/services/event_concurrency.rs` (14 tests; services called directly with an `Actor`, so a revoked speaker's stale token cannot intervene).
  - Deterministic, via `blocked_then`: a test transaction holds a row `FOR UPDATE` on its own connection, the call is proven blocked with `pg_blocking_pids`, the holder applies the mutation and commits, and the call must act on the committed row.
    - TC-SPK-CON-01 (a): publish waits on the speaker's `users` row, the holder revokes (`role='user'`, `token_version + 1`), publish gives 403 `forbidden`, the event is still draft, `published_at` is NULL.
    - Update and cancel of a published event, same shape: 403, row unchanged.
    - Create by a speaker: 403 and no event. Create by an admin naming the revoked speaker: 400 `speaker_not_eligible`, no event.
    - Admin reassign to a speaker who is revoked while it waits: 400 `speaker_not_eligible`, the event keeps the old speaker.
    - Cancel waits on the event row while the holder publishes the draft: cancel then answers 200 and the event is cancelled.
    - Capacity patch to 8 waits on the event row while the holder raises `registered_count` to 9 (capacity 10): 409 `capacity_below_registrations`, row unchanged.
  - Randomised (Barrier, one pool connection per call; the revoke is offset by a sweep of 0..N ms so both orders occur):
    - TC-SPK-CON-01 (c): 50 rounds of publish vs revoke.
    - TC-PUB-CON-01 (event part): 10 concurrent publishes (5 speaker, 5 admin), all 200 with the same `published_at`, status published.
    - Update vs revoke (20), create vs revoke (20), cancel vs publish (20), two capacity updates (20), reassign vs revoke of the new speaker (20).
  - Lock timeout, over HTTP: event held `FOR UPDATE`, publish gives 503 with `Retry-After: 1` after at least 2.5 s, an `ErrorDetail` body with no SQLSTATE/SQL/table names, the row unchanged, then publish gives 200 after the release.
- `tests/security/events.rs` (7 tests).
  - A foreign draft gives the same status and body as an unknown id for GET, PATCH, DELETE, publish and cancel, for a different speaker and a plain user (and a guest on GET), with an owner positive control and an unchanged row.
  - A foreign published event gives 403 on the four write routes.
  - `status`, `registered_count`, `published_at`, `cancelled_at`, `completed_at`, `cancellation_reason`, `created_by`, `id` and `pid` are ignored in create and in PATCH (draft and published), checked in the DB.
  - A marker string is never echoed by 10 kinds of rejected value on create and PATCH, cancel, a truncated JSON body, malformed ids and every list filter.
  - `EventView`, the create response, the summary lists and the admin user detail contain no secret-looking key, no numeric id (ids are UUID strings), no `created_by`, no other user's email, no password hash.
  - `online_url` never appears in any list (public, speaker, admin, `/me`, every status), nor in the detail for a guest or plain user, and does for the owner and admin.
- D3 additions: `tests/requests/speakers.rs` (suspended speaker), `tests/requests/events_read.rs` (NULLS LAST), `tests/tasks/complete_past_events.rs` (running event), `tests/models/events.rs` (FOR SHARE probe, extends the existing test, no new count).

Counts: integration 242 -> 266 (14 + 7 + 3 new).

### Lock mutation check
I removed each lock by hand, confirmed the deterministic tests fail, then restored the code (no diff in `src/models`):
- no `lock_exclusive()` in `events::find_by_pid_for_update`: `cancel_waits_for_the_event_row_and_sees_the_publish` and `capacity_change_is_judged_against_...` FAILED.
- no `lock_shared()` in `users::find_by_ids_for_share`: the four users-lock tests (`publish_waits_...`, `update_and_cancel_wait_...`, `create_waits_...`, `reassign_waits_...`) FAILED.

The randomised rounds alone cannot prove the locks: without a lock the stale read is just another valid-looking order. That is why each lock has a deterministic test. The randomised rounds prove "no 5xx, no 40P01, every round ends in a serialisable state".

### Race outcome splits (three full runs)
| Race | Run 1 | Run 2 | Run 3 |
|---|---|---|---|
| publish vs revoke (50): published first / refused 403 | 48 / 2 | 48 / 2 | 48 / 2 |
| update vs revoke (20): updated / refused 403 | 18 / 2 | 18 / 2 | 19 / 1 |
| create vs revoke (20): created / refused 403 | 10 / 10 | 14 / 6 | 7 / 13 |
| cancel vs publish (20): publish first (cancel 200) / cancel first (cancel 409) | 9 / 11 | 11 / 9 | 7 / 13 |
| reassign vs revoke (20): assigned / refused 400 | 18 / 2 | 17 / 3 | 18 / 2 |
| capacity 20 vs 8 (10 valid-pair rounds): final 20 / final 8 | 5 / 5 | 8 / 2 | 9 / 1 |

The other 10 capacity rounds (20 vs 3): the 3 is always 409 `capacity_below_registrations`, the final capacity is always 20. The revoke is offset by 0 to 49 ms (publish) or 0 to 19 ms (update, reassign); without the offset the revoke won every round because it is one cheap statement.

### D3 fixes (all small, each with a test)
- review-c MINOR-1: `is_active_speaker = role == speaker && status == active` (`src/views/speakers.rs`). A suspended speaker's profile is still 200. Test `public_profile_of_a_suspended_speaker_is_shown_as_not_active`.
- review-c MINOR-2: `published_at` and `-published_at` use `order_by_with_nulls(..., NullOrdering::Last)` (`src/services/events.rs`). Test `published_at_sorts_put_drafts_last_in_both_directions` (`/me/events` and `/admin/events`, both directions).
- review-c MINOR-3: `has_non_draft_event` selects only `id` (`select_only().column(Id).into_tuple::<i64>().one()`), no row load.
- review-a MINOR-1: `CapacityBelowRegistrations` row in `status_and_code_per_variant` (`src/errors.rs`).
- review-a MINOR-2: `FOR NO KEY UPDATE NOWAIT` on both locked users gives `55P03` in `tests/models/events.rs` (it would pass with `FOR KEY SHARE`, so FOR SHARE is now pinned).
- review-a MINOR-4: `a_running_published_event_is_left_alone` in `tests/tasks/complete_past_events.rs`.
- Not done: review-a MINOR-3 (whitespace in the task SQL, not in the WS-D list), review-c MINOR-4 (query-count test for N+1; it holds by construction).

### Production bugs found by the WS-D tests
None. Every deterministic and randomised test passed against the existing code on the first run. The only failure was a test-side error (the users CHECK `ck_users_status_reason` needs a `status_reason` when a test suspends a user).

### Gate (real results)
- `cargo fmt --all -- --check`: clean.
- `cargo clippy --workspace --all-targets -- -D warnings`: clean.
- `cargo test --workspace`, three consecutive runs, all green:
  - run 1: unit 58 passed; integration 266 passed, 0 failed (205.4 s)
  - run 2: unit 58 passed; integration 266 passed, 0 failed (207.6 s)
  - run 3: unit 58 passed; integration 266 passed, 0 failed (209.8 s)
- No flaky test seen. The `panicked at tests\requests\errors.rs:318` line in the output is the deliberate `boom()` panic of `v12_rejection_paths_table`; the test passes.

### ws-D review fixes

Response to `review-d.md` (CHANGES_REQUESTED on `27da3c5`: 1 MAJOR, 5 MINOR). Test-only changes; no production code touched.

- **MAJOR-1 (fixed).** The 0-49 ms `tokio::time::sleep` offset made the races sequential (publish commits in about 1 ms). Replaced by `race(round, a, b, staggered)` in `tests/services/event_concurrency.rs`:
  - both jobs are released by one `Barrier`; the offset is a busy-wait (`yield_now` loop on `Instant`), 0 to 2.9 ms in 120 us steps, applied to alternate sides (even rounds delay the second job, odd rounds the first);
  - the stagger is used for the three races where the revoke would otherwise always win (publish, update, reassign vs revoke); create vs revoke, cancel vs publish and the capacity race start at the barrier with no offset;
  - each job records `Instant` start (after its own offset) and end; a round "overlaps" when the latest start is before the earliest end. `Overlap::finish` logs the split and the overlap count and asserts at least 40% of rounds overlap. It never asserts that both outcome branches occur. Only serialisable end states are asserted, as before;
  - update vs revoke and reassign vs revoke now run 50 rounds (the offset range needs them); publish vs revoke stays at 50; the others stay at 20;
  - the `:556` assertion message now says "revoke always succeeds", and the `:104-106` comment no longer calls revoke a cheap statement.
- **MINOR-1 (fixed).** The doc comments of the 10-concurrent-publish test and the capacity race say they check end-state invariants and pass without the event lock; `blocked_then` tests prove the lock.
- **MINOR-2 (fixed).** BOLA collects every 404 body (all routes, speaker and plain user, unknown ids, guest GET) into a `BTreeSet` and asserts one distinct body; the foreign-published test does the same for the 403 body.
- **MINOR-3 (fixed).** The two no-echo probes `.../SECRETTEXT/publish` and `/cancel` are now POSTs (400 or 404, marker absent); the GET probes assert 404.
- **MINOR-4 (fixed).** The `online_url` list scan asserts the lists hold the seeded events (2 published, 1 each completed/cancelled/draft; public `status=draft` is asserted to be 400).
- **MINOR-5 (fixed).** `tests/security/mod.rs` normalised to LF.

Real results (overlap = rounds whose two requests overlapped in time; split = first outcome / second outcome).

| Race | Rounds | Standalone run A | Standalone run B | Full run 1 | Full run 2 |
|---|---|---|---|---|---|
| publish vs revoke: published first / refused | 50 | 15/35, overlap 50 | 18/32, overlap 50 | 17/33, 50 | 18/32, 50 |
| update vs revoke: updated / refused | 50 | 16/34, 50 | 18/32, 50 | 17/33, 50 | 18/32, 50 |
| reassign vs revoke: assigned / refused | 50 | 13/37, 50 | 11/39, 50 | 14/36, 50 | 10/40, 50 |
| create vs revoke: created / refused | 20 | 11/9, 20 | 8/12, 20 | 9/11, 20 | 7/13, 20 |
| cancel vs publish: publish first / cancel first | 20 | 12/8, 20 | 10/10, 20 | 6/14, 20 | 6/14, 20 |
| capacity (valid pair): 20 won / 8 won | 20 | 5/5, 20 | 6/4, 20 | 8/2, 20 | 4/6, 20 |

The overlap counter measures request-interval overlap (start to answer), which is a weak definition for the race with the stagger; the real evidence that the order is contended is the split, where both orders now occur in every run of publish, update and reassign (earlier the split was 48/2 or 50/0).

Gate (real results):
- `cargo fmt --all -- --check` clean; `cargo clippy --workspace --all-targets -- -D warnings` clean (it asked for `is_multiple_of`).
- `cargo test --test mod -- event_concurrency` twice on its own: 14 passed each time (13.8 s, 13.6 s).
- `cargo test --workspace` twice: run 1 unit 58, integration 266 passed (194.4 s); run 2 unit 58, integration 266 passed (195.2 s); 0 failures.
