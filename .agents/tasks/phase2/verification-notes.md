# Phase 2 verification notes

Each workstream appends its own `## ws-X` section: what was built, commands run with their real results, deviations from PLAN.md, open issues.

## ws-A

### Built
- `Cargo.toml`: sea-orm feature `postgres-array` (D1). `Cargo.lock` unchanged (feature only).
- `migration/src/m20261215_000001_speakers.rs` (raw SQL, DDL of design 19.2, names as in the design; `down` drops `speaker_profiles` then `speaker_applications`), registered in `migration/src/lib.rs`.
- Entities regenerated with `cargo loco db entities`: new `speaker_applications.rs`, `speaker_profiles.rs`; `users.rs` only gained the `SpeakerProfiles` has_one relation + `Related` impl (no other change). Generated types: `expertise: Vec<String>`, `links: Json` (`serde_json::Value`, `column_type = "JsonBinary"`). The generator also wrote stub model files; they were replaced by the real ones.
- `src/models/speaker_applications.rs` (`ApplicationStatus` + `FromStr`, `before_save` sets `pid` on insert and `updated_at` on update, `find_by_pid_for_update`, `status_enum`), `src/models/speaker_profiles.rs` (`updated_at` hook, `find_by_user_id`, `find_by_user_id_for_update`), `users::Model::find_by_pid_for_update`.
- `src/errors.rs`: 5 new 409 variants, `InvalidStateTransition` fills `errors {from,to}`, `CONSTRAINT_ERRORS` row for `uq_speaker_applications_one_pending`.
- `src/authz/policies.rs` (4 pure policies, exhaustive role-combination unit tests).
- `src/views/common.rs` (`ListResponse<T>` + `from_page`), `src/extractors/listing.rs` (`PageParams`, `ilike_pattern`, `invalid_sort`).
- `src/app.rs::truncate`: `speaker_profiles`, `speaker_applications`, then `users`.
- `tests/models/speakers.rs`: 9 integration tests.

### Commands and results
- Migration round trip on the dev DB (`cargo loco db migrate`, `db down 1`, `db status` = speakers Pending, `db migrate`, `db status` = all three Applied): all succeeded.
- `docker compose up -d --wait`: healthy.
- `cargo fmt --all -- --check`: clean.
- `cargo clippy --workspace --all-targets -- -D warnings`: clean.
- `cargo test --workspace`: lib unit tests 45 passed (was 30; +15), integration `mod` 108 passed (was 99; +9 in `tests/models/speakers.rs`), 0 failed.

### Findings
- **flatten + urlencoded (PLAN 1.3)**: the concern was real. A plain `u64` field under `#[serde(flatten)]` fails with `invalid type: string "2", expected u64`. Fix: `PageParams` fields use a `lenient_u64` `deserialize_with` (number or numeric string), so flatten works and fields need not be repeated per endpoint. Tests cover flatten, plain `Query<PageParams>`, JSON, defaults, out-of-range, non-numeric, negative. PLAN 1.3 text updated.
- **Constraint name for the partial unique index**: Postgres reports `uq_speaker_applications_one_pending` as the constraint name (`db_constraint`), and `AppError::from(DbErr)` maps it to `ApplicationAlreadyPending` both for raw SQL and for `ActiveModel::insert` (tests prove it).
- Postgres evaluates CHECKs in name order, so a row violating several checks reports `ck_..._review` before `ck_..._status`; the status test sets review columns to isolate the check.
- `truncate_table` FK order verified by a test that fills both tables plus a profile referencing an application, then calls `App::truncate`.
- Lock order to document for WS-B: `users` first, then `speaker_applications` / `speaker_profiles` (speaker_profiles is not in design 5.6's list; treat it as "after users").

### Deviations from PLAN.md
- None in the contract. Only the PLAN 1.3 sentence about flatten was rewritten with the verified result (the "repeat the fields" fallback was not needed).
- `ListResponse::from_page` is the mapping fn (name chosen by the worker).

### Open issues
- `ilike_pattern` is unit-tested only for escaping; the actual `ILIKE ... ESCAPE '\'` bind-parameter query is WS-C's (needs a query test against Postgres).
