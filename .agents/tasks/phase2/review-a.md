# Review: Phase 2 Workstream A (speaker schema and domain foundation)

**Verdict: CHANGES_REQUESTED** (2 MAJOR, 5 MINOR, 0 BLOCKER)

Scope: commit `01de81d` (`phase2 ws-A: ...`). I checked it against PLAN.md sections 0, 1.1–1.4, 2 and 3 WS-A, design 5.6, 6.4, 6.5, 7.10, 9.3, 12.2 and 19.2, the `## ws-A` section of `verification-notes.md`, and AGENTS.md. I did not change any source.

## Evidence checked

- **Migration vs 19.2** (`migration/src/m20261215_000001_speakers.rs`): the DDL is a character-for-character copy of design 19.2 lines 4307–4350. I also checked the live dev DB (`pg_indexes`, `pg_constraint`, `information_schema.columns`):
  - Column types, nullability and defaults (`'{}'::text[]`, `'[]'::jsonb`, `'pending'`, `now()`) all match.
  - Constraints `uq_speaker_applications_pid`, `ck_speaker_applications_{status,review,rejection_note,lengths}` and `uq_speaker_profiles_user` are present.
  - Indexes `uq_speaker_applications_one_pending ... WHERE status = 'pending'`, `ix_speaker_applications_status_created (status, created_at)` and `ix_speaker_applications_user_created (user_id, created_at DESC)` are present.
  - FK actions: `user_id`/`reviewed_by` are `ON DELETE RESTRICT`, and `source_application_id` is `ON DELETE SET NULL`.
  - `down` drops `speaker_profiles`, then `speaker_applications`, which is the correct FK order. The notes record a `db down`/`db migrate` round trip.
  - Registered in `migration/src/lib.rs` above `// inject-above`.
- **Cargo.toml**: `postgres-array` was added to sea-orm (D1). The only other change is a trailing newline at EOF.
- **Entities**: `expertise: Vec<String>` and `links: Json` (`JsonBinary`) are correct. The only change to `_entities/users.rs` is the new `SpeakerProfiles` has_one relation and its `Related` impl.
- **Models**:
  - `speaker_applications::before_save` sets `pid = Uuid::new_v4()` on insert, overriding any caller value (tested), and sets `updated_at` on update. `speaker_profiles::before_save` sets `updated_at` on update.
  - `ApplicationStatus` has `as_str`, and its `FromStr` returns `AppError::Internal` for an unknown value.
  - Every lock helper uses `.lock_exclusive()`, which SeaORM emits as `FOR UPDATE`: `speaker_applications::find_by_pid_for_update`, `speaker_profiles::find_by_user_id_for_update` and `users::Model::find_by_pid_for_update`. Each one takes a `&DatabaseTransaction`.
- **errors.rs**:
  - The five 409 variants carry the exact 12.2 codes: `already_speaker`, `application_already_pending`, `application_not_pending`, `applicant_not_active` and `invalid_state_transition`.
  - `InvalidStateTransition` puts `{"from","to"}` into `ErrorDetail.errors`, and a unit test covers it.
  - `CONSTRAINT_ERRORS` has the `uq_speaker_applications_one_pending` row.
  - The existing mapping is unchanged: Unauthorized, NotFound and Internal keep their special-casing, and 503 still logs only the detail.
  - `FromStr` errors log only enum values, never user content. DB errors still keep only the SQLSTATE and constraint name.
- **Policies** (`src/authz/policies.rs`): all four functions match PLAN 1.2 and design 7.10 exactly. The tests cover every role, and for `can_change_user_status`, every combination of actor role, target role and same id.
- **ListResponse**: serializes as `{"data":[...],"meta":{"page","page_size","total_pages","total_items"}}`. Loco 1.3.1's `PagerMeta` has no serde renames, and a unit test asserts the exact JSON.
- **PageParams**: defaults are 1/25, `page >= 1` and `page_size` is 1..=100. `to_loco` copies both values.
  - `lenient_u64` is sound. `visit_u64`, `visit_i64` via `try_from` (so negatives are rejected) and `visit_str` via `u64::parse` reject `-1`, `1.5`, the empty string and overflow. Floats from JSON hit serde's default `visit_f64`, which errors.
  - Those failures are `QueryRejection`s, which `ValidQuery` turns into `400 invalid_request` and does not log, so none of them can produce a 500.
- **ilike_pattern**: escapes `\`, `%` and `_` (each one is prefixed with `\`) and wraps the result in `%…%`. The unit test covers all three characters and multi-byte input.
- **app.rs truncate**: `speaker_profiles`, then `speaker_applications`, then `users`. This is correct for `delete_many` with RESTRICT/SET NULL FKs, and an integration test fills all three tables and then truncates.
- **Tests** (`tests/models/speakers.rs`):
  - Each CHECK is asserted by SQLSTATE `23514` plus the exact constraint name. The status case is isolated from `ck_..._review`.
  - The partial unique index is asserted by `23505` + `uq_speaker_applications_one_pending`, and the test shows that rejected and approved rows coexist with a pending one.
  - `uq_speaker_profiles_user` is asserted by `23505` plus the name.
  - `AppError::from(DbErr)` maps the violation to `ApplicationAlreadyPending` through both raw SQL and `ActiveModel::insert`.
  - SET NULL is checked by reading the row back. RESTRICT is checked by `23503`.
  - The pid and `updated_at` hooks are tested, and so are the array/jsonb round trips.
- **Scope**: no services, controllers or routes were added. Every file touched is a WS-A file under PLAN section 2.
- **Test run**: I re-ran `cargo test --workspace` on `01de81d`: lib 45 passed, integration 108 passed, 0 failed, 92 s. This matches the reported figures. I did not re-run fmt or clippy.

## Findings

### MAJOR-1: The documented lock order contradicts design 5.6 and 9.3

- `.agents/tasks/phase2/verification-notes.md:30` says: "Lock order to document for WS-B: `users` first, then `speaker_applications` / `speaker_profiles`".
- Design 5.6 sets the global order as `speaker_applications` → `events` → `users` → `event_registrations`. Design 9.3 and 7.10.1 have approve/reject lock the application `FOR UPDATE` first and **then** the applicant `FOR UPDATE`. PLAN 1.7 says the same.
- WS-B is told to read this note, so a worker who follows it would lock the user before the application in `approve`. Any transaction that takes the opposite order can then deadlock with it (`40P01` → 503), and TC-SPK-02 / approve-vs-suspend in WS-D would become flaky.
- Related: `src/models/speaker_profiles.rs:39` says only "the `users` row first (design 5.6)". That is right for profiles, but design 5.6 does not list `speaker_profiles` at all. `src/models/speaker_applications.rs:73-78` (`find_by_pid_for_update`) has no lock-order note, although it is the helper that must be called first.

**Fix:**
- Rewrite the note as: "Lock order (design 5.6/9.3): `speaker_applications` → `users` → `speaker_profiles`. Approve/reject lock the application `FOR UPDATE` before the applicant. `speaker_profiles` is not in 5.6; it always comes after `users` (and so after `speaker_applications`)."
- Add to the doc comment of `speaker_applications::Model::find_by_pid_for_update`: "Lock order: take this before any `users` row lock (design 5.6)."
- Make the `speaker_profiles` comment say "after `users` (and after `speaker_applications`); not in design 5.6's list".

### MAJOR-2: Nested `PageParams` validation errors are dropped from the response body

PLAN 1.3 tells WS-B and WS-C to embed `#[serde(flatten)] #[validate(nested)] page: PageParams` in their query structs. With that pattern, a request such as `?page_size=101` or `?page=0` returns `400 validation_failed` with `"errors": {}`, so the response has no field detail.

The cause:
- `validator` 0.20's `#[validate(nested)]` stores child errors as `ValidationErrorsKind::Struct` under the key `page`. See `validator_derive-0.20.1/src/tokens/nested.rs:9` → `merge_self` → `add_nested(field, Struct(..))`.
- `AppError::from_validation_errors` (`src/errors.rs:125-141`) iterates only `errors.field_errors()`, which filters out everything except `ValidationErrorsKind::Field` (`validator-0.20.0/src/types.rs:153-164`). The nested errors are silently discarded.

This violates the design 8.1 and 12.2 wording "Chi tiết theo trường trong `errors`" (per-field details in `errors`), and PLAN 1.5 needs the same mechanism for item-level `expertise` and `links` errors.

The unit test `flatten_out_of_range_fails_validation` (`src/extractors/listing.rs:176-179`) only asserts `validate().is_err()`. It never checks the `AppError` the client receives, so the gap went unnoticed.

**Fix:**
- In `from_validation_errors`, recurse into `ValidationErrorsKind::Struct` and merge the child field errors at the top level under their leaf names (`page`, `page_size`), because flatten puts them at the top level on the wire.
- Add `ValidationErrorsKind::List` handling now, or leave a note for WS-B, so that item errors land under the parent field name per PLAN 1.5.
- Add a unit test that builds the flatten query struct with `page_size=101`, converts it through `AppError::from_validation_errors`, and asserts `errors.page_size[0].code == "range"`, plus the same for `page=0`.

### MINOR-1: Line-ending churn in two Phase-1 files

The commit converted `src/models/users.rs` and `src/authz/mod.rs` from LF to CRLF (`git ls-files --eol`: `i/crlf`). As a result the diff shows about 500 rewritten lines for what are 16 and 2 real added lines (`git diff --ignore-cr-at-eol` shows only those). This hurts `git blame` and later reviews. The new files `src/extractors/listing.rs` and `tests/models/speakers.rs` were also committed with CRLF, while most of `src/` is LF.

**Fix:** restore LF in those two files and in the new files, for example with `dos2unix` or by committing them with `git add --renormalize` after adding a `.gitattributes` entry `*.rs text eol=lf`. Recording the decision in the notes is enough.

### MINOR-2: Misleading doc comment on `users::Model::find_by_pid_for_update`

`src/models/users.rs:155` says "`None` when the pid is not a UUID or unknown". The parameter is already a `Uuid`, so the case "not a UUID" cannot happen here; the caller has to handle it, and PLAN 1.8 requires a malformed id to return 404.

**Fix:** "`None` when no user has this pid. Parsing a path id into a `Uuid` (malformed → `NotFound`) is the caller's job."

### MINOR-3: The lock helper test does not prove a lock is taken

`tests/models/speakers.rs:436` (`lock_helpers_find_rows_by_pid_and_owner`) checks only that rows are found inside a transaction. If `.lock_exclusive()` were removed, the test would still pass. The code itself is correct.

**Fix:** have a second connection run `SELECT ... FOR UPDATE NOWAIT` on the same row while the first transaction holds it, and expect `55P03`. A WS-D concurrency test could cover this instead.

### MINOR-4: `lenient_u64` edge cases are not covered by tests

The behaviour is correct, but the tests only cover `abc` (urlencoded) and `-1` (JSON). Under flatten/urlencoded, `-1`, `1.5`, the empty value (`page=`) and `99999999999999999999` are untested, and nothing checks that `ValidQuery` maps them to `400 invalid_request` rather than 500.

Note also that `page=-1` returns `invalid_request` while `page=0` returns `validation_failed`. D9 says that an out-of-range value gives `validation_failed`. Both are 400, so the inconsistency is acceptable, but it should be written down.

**Fix:** add these cases to `listing.rs`, and record in the notes that negative and non-numeric values are a type error (`invalid_request`). Alternatively, deserialize as `i64` and validate `range(min = 1)` so that negatives also become `validation_failed`.

### MINOR-5: The `CONSTRAINT_ERRORS` lookup does not check the SQLSTATE

`src/errors.rs:292-295` matches the constraint name for any SQLSTATE. Constraint names are unique per schema, so this is harmless today. Phase 3 will add a `23514` row (`ck_events_registered_count_range` → `event_full`), and the table would be clearer if each row also carried the expected SQLSTATE.

**Fix:** optional. Extend `ConstraintError` to `(&str /*sqlstate*/, &str /*name*/, fn() -> AppError)` when Phase 3 adds its rows.

## Re-check requested

After the fixes, confirm the following:
1. The corrected lock-order note and doc comments.
2. The `from_validation_errors` recursion and its unit test, which must show `errors.page_size` for the flatten pattern.
3. The full gate (`fmt`, `clippy -D warnings`, `cargo test --workspace`) is green.

## Re-check by orchestrator (0a5e3d4)

Both MAJOR findings fixed: lock-order docs corrected (notes + model doc comments); `from_validation_errors` recurses into Struct/List with tests for `page_size` range and list items. MINOR 1–4 fixed (LF restored: `git diff --stat 6cb175d HEAD` shows only +2/+17 for authz/mod.rs and users.rs; doc comment; lenient_u64 edge tests; NOWAIT lock proof). MINOR 5 deferred to Phase 3. Gate: 49 unit + 108 integration passed (worker run). Verdict after fixes: APPROVED.
