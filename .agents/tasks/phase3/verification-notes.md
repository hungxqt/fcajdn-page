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
