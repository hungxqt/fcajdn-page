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
