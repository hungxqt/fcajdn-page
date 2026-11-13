# Review: Phase 3 WS-A (commit `cc10832`)

**Verdict: APPROVED** (no BLOCKER or MAJOR findings; 4 MINOR findings, all test or cosmetic gaps, none affects shipped behaviour)

Scope reviewed: `git show cc10832` (23 files, +1155/-6), PLAN.md section 0 (E1-E15), 1.1-1.4, 2, 3 WS-A, design 2.4 (Owner), 5.6, 7.10, 7.10.1, 10.1, 13.4, 19.2, the `## ws-A` notes, AGENTS.md and HANDOFF 2.3.

## Evidence

| Check | Result |
|---|---|
| Migration vs 19.2 | `migration/src/m20261220_000001_events.rs:14-61` is byte-for-byte the DDL at `docs/SYSTEM_DESIGN.md:4372-4419` (columns, types, defaults, nullability, 9 CHECKs, `uq_events_pid`, both FKs `ON DELETE RESTRICT`, 4 indexes incl. the partial `ix_events_published_ends_at ... WHERE status = 'published'`). |
| Live catalog | `\d events` on `event_platform_development`: every column/type/default/nullability matches; `pg_constraint` lists exactly 9 `ck_events_*`, `events_pkey`, `uq_events_pid`, `events_created_by_fkey` and `events_speaker_id_fkey` (both `ON DELETE RESTRICT`); indexes `ix_events_status_starts_at (status, starts_at)`, `ix_events_speaker_starts_at (speaker_id, starts_at DESC)`, `ix_events_created_by`, `ix_events_published_ends_at (ends_at) WHERE status = 'published'`. `seaql_migrations` contains `m20261220_000001_events`. |
| `down` | `DROP TABLE IF EXISTS events` reverses `up` completely (the indexes and constraints go with the table). Round trip up/down/up is recorded in the notes. |
| Hooks | `src/models/events.rs:84-97`: `pid = Uuid::new_v4()` on insert, `updated_at = now` on update, same pattern as `users`. Tested in `tests/models/events.rs` `event_hooks_set_pid_and_updated_at` (caller pid replaced, v4; `updated_at` strictly increases; the test would fail without the hook, because the ActiveModel's `updated_at` is `Unchanged`). |
| Enums | `EventStatus` (4) and `LocationType` (3) with `as_str`/`FromStr`; unknown value -> `AppError::Internal`. Round-trip test present. |
| `find_by_pid_for_update` | `.lock_exclusive()` -> sea-query `LockType::Update` = `FOR UPDATE`. Proven by the `FOR UPDATE NOWAIT` -> `55P03` probe. |
| `find_by_ids_for_share` | `src/models/users.rs:175-191`: `sort_unstable` + `dedup`, empty slice returns early with no query, `order_by_asc(id)`, `.lock_shared()`. Checked sea-query 1.0.x `query_builder.rs:1847`: `LockType::Share => "FOR SHARE"` (not `FOR KEY SHARE`), as design 7.10.1 (line 1422) requires. |
| Policies | `src/authz/policies.rs:32-77` match 1.4/E2/7.10 exactly: `can_create_event` = active and speaker/admin; `can_manage_event` = active and (admin, or speaker with `event_speaker_id == Some(actor_id)`); `can_view_event` = `!= Draft \|\| can_manage`; `can_view_online_url` = `can_manage` with the Phase 4 comment; `can_assign_speaker` = admin; `is_eligible_speaker` = speaker and active. `authz` imports only the `EventStatus` enum (no DB). Tests cover 3 roles x 2 statuses (x 3 ownership cases for manage), 4 event statuses x 2 for view. |
| Error | `CapacityBelowRegistrations` -> `409` / `capacity_below_registrations`, plus a Vietnamese description (`src/errors.rs:39-40, 65, 88, 112`). Matches design 12.2 (line 3408). The unit test was **not** extended (MINOR-1). |
| Task | One statement: `UPDATE events SET status='completed', completed_at=now(), updated_at=now() WHERE status='published' AND ends_at < now()` (`src/models/events.rs:143-150`). It satisfies `ck_events_status_timestamps` because published rows already carry `published_at` (they are guaranteed by the same CHECK), and `speaker_required` still holds. It is idempotent: the second run matches 0 rows, and under READ COMMITTED a concurrent run re-checks `status` after waiting on the row lock. It logs `tracing::info!(completed = count, ...)` with a fixed message and no row data. Registered in `src/app.rs:97`; the test calls it through `run_task::<App>`, which also proves the registration. |
| Scheduler | Both YAMLs have `scheduler: {output: stdout, jobs: {complete_past_events: {run: "complete_past_events", schedule: "run every 10 minutes"}}}`, identical to that job's entry in design 13.4 (line 3584-3595). I reran `cargo loco scheduler --list`: `1 complete_past_events false run every 10 minutes - "complete_past_events"`. The notes say honestly that this was a list only, that production could not be listed (Tera env vars), and that the scheduler runs via `cargo loco scheduler` / `start --all`. |
| CHECK tests | `check_constraints_reject_bad_rows` asserts SQLSTATE `23514` **and** the exact constraint name for every CHECK: status, location_type, time_range (= and <), capacity (0 and 100001), registered_count_range (-1 and > capacity), location_fields (both branches, 2 rows each), deadlines (both columns), speaker_required, status_timestamps (draft, published, cancelled x2, completed x2). I traced each row against PG's name-ordered CHECK evaluation, and each one trips only the intended constraint. The `valid_rows_of_every_status_insert` test is the positive control (6 valid rows, all statuses and location types). The table-empty assertion at the end confirms no row slipped through. |
| Lock proof | `FOR UPDATE NOWAIT` on the event and on both users -> `55P03`, and `FOR SHARE NOWAIT` succeeds. That proves a share-class lock on the users, but it does not tell FOR SHARE apart from FOR KEY SHARE (MINOR-2). |
| Truncate | `src/app.rs:103`: `events` is deleted first, before `speaker_profiles`, `speaker_applications` and `users`. Covered by `truncate_hook_clears_events_before_users`, which would fail on the FK otherwise. |
| Line endings / churn | `git diff --stat fbcae9b cc10832` has the same 23 files and no whole-file rewrites. All new files are LF (`git ls-files --eol`: `i/lf w/lf`). The only CR change is the last line of `config/development.yaml` and `config/production.yaml` (`30\r\n` -> `30\n`), a one-line fix that the notes record. |
| Scope | No services, controllers, views or routes. `tests/support/mod.rs` is additive only (`event_insert_sql`, `make_speaker`). |
| `chrono-tz` | `0.10.4` with default features (`default = ["std"]`, no `serde`/`case-insensitive`/`filter-by-regex`, so no `chrono-tz-build` at build time). Lock adds only `phf 0.12.1`, `phf_shared`, `siphasher`. Lean. (Unused until WS-B, as planned in A1.) |
| Test run | `cargo test --workspace`: reran by the reviewer: unit 55 passed, integration 180 passed (144.8 s), 0 failed, exit 0. This matches the worker's report. | |

## Findings

### MINOR-1: `status_and_code_per_variant` not extended for the new variant
`src/errors.rs:456` (case list of `status_and_code_per_variant`, test at line 401). Phase 2 added a row for each of its five new 409 variants. `CapacityBelowRegistrations` has no row, so a typo in its code or status would not be caught until a WS-B request test.
**Fix:** add `(AppError::CapacityBelowRegistrations, StatusCode::CONFLICT, "capacity_below_registrations"),` after the `ApplicantNotActive` case.

### MINOR-2: the users lock probe does not tell FOR SHARE apart from FOR KEY SHARE
`tests/models/events.rs:358-381`. `FOR UPDATE NOWAIT` conflicts with `FOR KEY SHARE` too, and `FOR SHARE NOWAIT` is compatible with both. If someone changed `find_by_ids_for_share` to `lock_key_shared()`, which design 7.10.1 (line 1422) explicitly calls insufficient, this test would still pass. The code itself is correct today (`lock_shared()` -> `FOR SHARE`).
**Fix:** add a probe on a user row with `SELECT 1 FROM users WHERE id = {a} FOR NO KEY UPDATE NOWAIT` (or `UPDATE users SET role = role WHERE id = {a}` under `SET LOCAL lock_timeout = '50ms'`) and expect `55P03`. `FOR NO KEY UPDATE` is exactly the lock the revoke-speaker `UPDATE` takes, and it conflicts with `FOR SHARE` but not with `FOR KEY SHARE`.

### MINOR-3: stray whitespace inside the task SQL literal
`src/models/events.rs:146`: `"... updated_at = now()                  WHERE status = ..."` has 18 embedded spaces, probably left over from a lost `\` line continuation. The SQL is valid, but it is untidy and shows up in `pg_stat_statements` and logs.
**Fix:** use `"UPDATE events SET status = 'completed', completed_at = now(), updated_at = now() \` + newline + `WHERE status = 'published' AND ends_at < now()"` (a backslash continuation strips the leading whitespace), or a single space.

### MINOR-4: no in-progress case in the task test
`tests/tasks/complete_past_events.rs:37-70`. The untouched cases are future-published, draft, cancelled and completed. There is no published event with `starts_at < now < ends_at` (running), which is the case that tells `ends_at < now()` apart from a mistaken `starts_at < now()`.
**Fix:** add a `running_published` case with `starts_at = now() - interval '1 hour'`, `ends_at = now() + interval '1 hour'` and assert that it is unchanged.

## Observations (no action required)
- The policy tests compute `expected` with the same boolean formula as the implementation. They are exhaustive over the domain, but a hand-written truth table, or a few explicit named asserts (suspended admin -> false, speaker with `None` -> false, active admin with `None` -> true), would guard against a shared misreading. The current form is consistent with Phase 2's style.
- `src/tasks/complete_past_events.rs:24` also `println!`s a fixed count line. That is harmless, matches `create_admin`'s CLI UX, and has no row data.
- Entity relations are generated as `Users1` (speaker_id) and `Users2` (created_by). WS-C may want named `RelationDef` helpers when it batch-loads speakers; that is not needed for WS-A.
