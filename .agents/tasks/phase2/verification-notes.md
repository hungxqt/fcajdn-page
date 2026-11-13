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
- Lock order (design 5.6/9.3): `speaker_applications` -> `users` -> `speaker_profiles`. Approve/reject lock the application `FOR UPDATE` before the applicant. `speaker_profiles` is not in 5.6; it always comes after `users` (and so after `speaker_applications`).

### Deviations from PLAN.md
- None in the contract. Only the PLAN 1.3 sentence about flatten was rewritten with the verified result (the "repeat the fields" fallback was not needed).
- `ListResponse::from_page` is the mapping fn (name chosen by the worker).

### Open issues
- `ilike_pattern` is unit-tested only for escaping; the actual `ILIKE ... ESCAPE '\'` bind-parameter query is WS-C's (needs a query test against Postgres).

### ws-A review fixes
- Lock order note corrected above (`speaker_applications` -> `users` -> `speaker_profiles`); doc comments on `speaker_applications::find_by_pid_for_update` and `speaker_profiles::find_by_user_id_for_update` state it.
- `AppError::from_validation_errors` now recurses: `Struct` children report under their leaf names (`page`, `page_size`), `List` children under the parent field (`links`, `expertise`), same-field codes merged, `value` param still dropped. Tests: `?page_size=101&page=0` through flatten + nested gives `errors.page_size[0].code == "range"` and `errors.page[0].code == "range"` (and no echo of the value); list-item case in `errors.rs`.
- `lenient_u64`: negative integers saturate to 0, so `page=-1` and `page=0` both give `validation_failed` / `range`. `1.5`, empty, overflow, `1e3` remain type errors (`400 invalid_request`), tested under flatten.
- Line endings: `src/models/users.rs`, `src/authz/mod.rs` restored to LF (as in Phase 1); new files `listing.rs`, `tests/models/speakers.rs` are LF too. Note: `git diff HEAD~1` for those two files shows whole-file churn because 01de81d committed them as CRLF; diff against 6cb175d shows only the real additions. Other Phase 1 CRLF files (`src/data/mod.rs`, `src/initializers/mod.rs`, `tests/security/mod.rs`) were left untouched. git config unchanged.
- `users::find_by_pid_for_update` doc comment fixed.
- Lock-helper test now proves the locks: a second connection `FOR UPDATE NOWAIT` on the application, user and profile rows fails with `55P03` while the first tx holds them.
- Not done (optional): SQLSTATE in `CONSTRAINT_ERRORS` rows; deferred to Phase 3 when a non-23505 row is added.
- Gate: fmt clean, clippy `-D warnings` clean, `cargo test --workspace`: 49 unit passed (was 45), 108 integration passed, 0 failed.

## ws-B

### Built
- `src/services/speakers.rs`: `submit_application`, `list_my_applications`, `get_my_application`, `get_my_profile`, `update_my_profile`, `public_profile`, `admin_list_applications`, `admin_get_application`, `approve`, `reject`, plus `NewApplication`, `ProfilePatch`, `ApplicationSort`, `parse_status_filter`. Every service checks its policy itself; writes use values from locked rows.
- Lock order as in 5.6: application `FOR UPDATE` -> applicant `FOR UPDATE` -> profile upsert. Submit and profile update take the user row `FOR SHARE` (new `users::Model::find_by_id_for_share`) before touching `speaker_applications` / `speaker_profiles`; this adds no `speaker_applications -> users` inversion because submit only inserts and approve/reject take the application lock first.
- Approve is one tx: application approved (+ `reviewed_by/at`, note), user role `speaker` (no `token_version` change), profile `INSERT ... ON CONFLICT (user_id) DO UPDATE` (headline, bio, expertise, links, `source_application_id`, `updated_at`; `created_at` preserved). Re-approve = 200 no-op; approve of rejected = 409 `application_not_pending`; applicant suspended or role != user = 409 `applicant_not_active`. Reject mirrors it.
- `src/services/mod.rs`: `fetch_page` helper (ordered `Select` -> `PageResponse`, errors stay `DbErr` so 55P03 still maps to 503; `loco_rs::model::query::paginate` returns a `loco_rs::Error` and would lose that). WS-C can reuse it.
- `src/views/speakers.rs`: `SpeakerApplicationView`, `AdminSpeakerApplicationView` (flatten + `applicant {id,name,email}` + `reviewed_by {id,name}|null`), `SpeakerProfileView`, `PublicSpeakerView`.
- Controllers (generated with `cargo loco generate controller <name>`, bodies replaced; the generator in 1.3.1 has `--auth` but no `--api`): `speaker_applications.rs` (#18-20, also owns the shared DTO rules `LinkParam`, `expertise_rules`, `trimmed_vec*`), `speakers.rs` (#21-23), `admin_speaker_applications.rs` (#33-36). Wired in `src/app.rs` and `controllers/mod.rs`.
- Public profile (D6): 200 iff profile exists and user currently has role `speaker`; `// Phase 3:` comment at the spot. `is_active_speaker` is `role == speaker` (always true in Phase 2).
- Tests: `tests/requests/{speaker_applications,speakers,admin_speaker_applications}.rs` (24 tests). Helpers added to `tests/support/mod.rs`: `create_with_role`, `create_admin`, `create_speaker`, `valid_application`.

### Routes (`cargo loco routes`)
```
GET    /api/v1/admin/speaker-applications
GET    /api/v1/admin/speaker-applications/{id}
POST   /api/v1/admin/speaker-applications/{id}/approve
POST   /api/v1/admin/speaker-applications/{id}/reject
GET    /api/v1/me/speaker-applications
POST   /api/v1/me/speaker-applications
GET    /api/v1/me/speaker-applications/{application_id}
GET    /api/v1/me/speaker-profile
PATCH  /api/v1/me/speaker-profile
GET    /api/v1/speakers/{user_id}
```

### Commands and results
- `docker compose up -d --wait`: healthy.
- `cargo fmt --all -- --check`: clean.
- `cargo clippy --workspace --all-targets -- -D warnings`: clean.
- `cargo test --workspace`: lib unit 49 passed, integration `mod` 132 passed (was 108; +24), 0 failed.
- First run of the new request tests had one failure (my test expected `validation_failed` for a missing/null `note`; serde rejects those as `invalid_request`, same as everywhere else in the app). Test relaxed to accept both codes for that case.

### Findings and decisions
- `use loco_rs::prelude::*` in a controller makes `.validate()` ambiguous (loco `ValidatorTrait` vs `validator::Validate`) as soon as a DTO uses `#[validate(nested)]` or a derived `Validate`. The new controllers import prelude items by name instead.
- The approve body is optional (`{}` or no body). `ValidJson` rejects an empty body, so the handler takes `Bytes` and parses/validates itself (`optional_body`); an empty or whitespace body = no note. Malformed JSON = 400 `invalid_request`. An empty note after trim is stored as NULL.
- Missing or `null` required fields (for example reject without `note`) are 400 `invalid_request` (serde), rule violations are 400 `validation_failed`. Both are 400.
- Validation codes: counts `length`, expertise item `item_length`, non-https link `https_required`, malformed link `url`. Item errors are reported under `expertise` / `links`.
- Admin list `status` and `sort` unknown values: 400 `validation_failed` (`invalid_status`, `invalid_sort`). Admin default sort is `created_at` ascending (design 8.5.3); the queue's second key is `id`.
- `tests/requests/mod.rs` was committed with mixed CRLF/LF endings by the generator step of an earlier phase; it is LF now.

### Deviations from PLAN.md
- None in contract signatures. `admin_list_applications` takes `ApplicationStatus` and `ApplicationSort` (parsed by the controller via `parse_status_filter` / `ApplicationSort::parse`), which the plan allowed ("exact shapes may be adjusted").
- `get_my_profile` uses `Actor.role` (extractor value) for the 403 check since it is a read; writes re-read the role on the locked row.

### Open issues
- For the reviewer: `submit_application` locks the user row `FOR SHARE`, which waits behind a concurrent revoke/suspend/approve of that user; that is intended (7.10.1) but TC-SPK-01 style tests are WS-D's.
- For WS-C: reuse `services::fetch_page` and `extractors::listing::{ilike_pattern, invalid_sort}`; do not import `loco_rs::prelude::*` into a controller that uses `#[validate(nested)]` (see above). `AdminListQuery` in `admin_speaker_applications.rs` is a template for filter + `#[serde(flatten)] #[validate(nested)] page`.
- Revoked speaker + public profile: 404 (D6). `is_active_speaker` will only become meaningful (false) in Phase 3.

### ws-B review fixes
- MAJOR-1 (admin list `reviewed_by` always null): `admin_list_applications` now collects `user_id` and `reviewed_by` ids of the page into one `is_in` query (no N+1) and returns `PageResponse<ApplicationDetail>` = `(app, applicant, Option<reviewer>)`; the controller passes `reviewer.as_ref()`. `admin_list_filters_sorts_and_embeds_the_applicant` asserts `reviewed_by {id, name}` (no email) for `status=rejected` and `status=approved` rows.
- MINOR-2 (approve body): new `OptionalValidJson<T>` in `src/extractors/valid_json.rs` (T: Default). Empty or whitespace body gives `T::default()`; a non-empty body needs a JSON content type (else 400 `invalid_request`); body-read failures (413) keep their status with the `ErrorDetail` shape. The approve handler uses it. New tests: `approve_body_follows_the_json_conventions` (text/plain, form, empty body with JSON type, `{}`, `{"note"}`) and `approve_body_over_the_limit_is_413_invalid_request` (via `mock_server`, 2.5 MB). The malformed-JSON case now asserts `invalid_request` and that the input is not echoed.
- MINOR-3: reject test pins codes: `{}` and `{"note": null}` give `invalid_request`; `""`, `"   "`, 1001 chars give `validation_failed` with `errors.note[0].code == "length"`. Integration step should record the clarification: missing/null required field = `invalid_request`, rule violation = `validation_failed` (design 8.5.3, FR-SPK-05, 12.2).
- MINOR-4: invalid-PATCH loop asserts error code and field per case; new test `a_speaker_without_a_profile_row_gets_404` (GET and PATCH `/me/speaker-profile`, set up by SQL).
- MINOR-5 (lock order, for design 5.6): doc comments added on `submit_application` and `update_my_profile`. Text for the design: "submit: `users` FOR SHARE, then INSERT `speaker_applications` (guarded by the partial unique index); profile update: `users` FOR SHARE, then `speaker_profiles` FOR UPDATE". No deadlock because the INSERT can only wait on an uncommitted writer of a conflicting pending row; approve writes that row only after holding the user FOR UPDATE (incompatible with our FOR SHARE), reject takes no user lock, revoke/suspend lock only `users`; the FK check's KEY SHARE is compatible with FOR SHARE. Future transactions (Phase 3 events) must not hold a `speaker_applications` lock while waiting for a `users` lock in a submit-like path.
- Gate: `cargo fmt --all -- --check` clean; `cargo clippy --workspace --all-targets -- -D warnings` clean; `cargo test --workspace`: 49 unit passed, 135 integration passed (was 132; +3), 0 failed.

## ws-C

Admin user management, endpoints #37-41.

### Built
- `src/services/admin_users.rs`: `list` (filters role/status/q, sort `UserSort`, `fetch_page`), `get`, `suspend` (reuses `identity::suspend_in_tx`), `reactivate`, `revoke_speaker`. Every function calls the policy itself on the locked target row (`find_by_pid_for_update`); only the target row is locked (D7).
- `src/views/admin.rs`: `AdminUserView` (UserView fields + `status_reason`, `status_changed_at`, `last_login_at`, `email_verified_at`; times RFC 3339 `Z`, absent = `null`).
- `src/controllers/admin_users.rs` (generated with `cargo loco generate controller admin_users --auth`, body replaced, stub test replaced): `UserListQuery` (`q` trimmed, 2-100, `#[serde(flatten)] #[validate(nested)] PageParams`), `SuspendParams`, `RevokeSpeakerParams` (`reason` trimmed 1-1000). Imports are by name (no prelude glob).
- Wiring: `controllers/mod.rs`, `services/mod.rs`, `views/mod.rs`, `app.rs` routes, `tests/requests/mod.rs` (generator appended `pub mod admin_users;` at the end of both mod files; re-sorted into the existing list).
- `tests/requests/admin_users.rs`: 20 tests.

### Routes (`cargo loco routes`)
```
GET                                 /api/v1/admin/users
GET                              /api/v1/admin/users/{id}
/reactivate POST                 /api/v1/admin/users/{id}/reactivate
/revoke-speaker POST             /api/v1/admin/users/{id}/revoke-speaker
/suspend POST                    /api/v1/admin/users/{id}/suspend
```

### Finding: sea-query `ilike(LikeExpr)` is unusable on Postgres
`Expr::col(c).ilike(LikeExpr::new(p).escape('\'))` renders `"email" ILIKE ('%ab%' ESCAPE E'\')`, which Postgres rejects (42601), giving a 500. Fix: constant SQL text through `Expr::cust_with_values("\"users\".\"email\" ILIKE $1 ESCAPE chr(92)", [pattern])`. `q` is still a bind value, the SQL text contains no user input. Two more traps found on the way: the custom-SQL tokenizer drops a literal `\` (hence `chr(92)` instead of `'\'`), and its placeholder on Postgres is `$1`, not `?`.

### Behaviour notes
- `reactivate` takes no body (an empty POST works; a `{}` body is ignored).
- `suspend` on an already suspended user keeps the first `status_reason`, `status_changed_at` and `token_version` (test pins this).
- `revoke-speaker` on an admin target returns `409 invalid_state_transition` with `from: "admin"` (it is a state error, not a 403; the policy used is `can_review_application` as in PLAN 1.7).
- Blank `q` (`?q=` or whitespace) is `400 validation_failed` (`errors.q[0].code = length`).
- The `reason` is not stored for revoke (D4); the log lines `user_suspended`, `user_reactivated`, `speaker_revoked` carry actor pid, target pid and `reason_len` only. No test asserts the log content (not covered; open for WS-D / reviewer).

### Commands run
| Command | Result |
|---|---|
| `cargo loco generate controller admin_users --auth` | added controller, test stub, injected 3 mod/route lines |
| `cargo test --test mod admin_users` (first run) | 15 passed, 5 failed: 2 test-data problems (`ck_users_status_reason`, `ck_users_email_lowercase`) and the ILIKE 500 above |
| `cargo test --test mod admin_users` (after fixes) | 20 passed, 0 failed |
| `cargo fmt --all -- --check` | clean |
| `cargo clippy --workspace --all-targets -- -D warnings` | clean |
| `cargo loco routes` | the 5 lines above present |
| `cargo test --workspace` | unit 49 passed; integration `mod` 155 passed, 0 failed (114.7 s); other binaries 0 tests |

### Deviations
None from the PLAN contract. (PLAN 1.8 says `--api`; this Loco has `--auth`, as the task instructions said. No PLAN signature changed.)

### Open issues
- No test for log content of the three new log lines.
- WS-D: suspend vs revoke vs approve concurrency all go through `find_by_pid_for_update` / `suspend_in_tx` (which re-locks the same row in the same tx); `suspend` and `reactivate` lock the target only, and the admin row is never locked.

## ws-D

Concurrency, security and hardening tests. No production bug was found; one small refactor (AdminUserView) in `src/`.

### Test inventory (+18 integration tests: 155 -> 173)
`tests/services/speaker_concurrency.rs` (10 tests, ~15 s; own connection per request, `Barrier` + `LocalSet`, every reply must be < 500, every round asserts DB state):
- `two_concurrent_submissions_create_one_pending_application`, `ten_concurrent_submissions_...` (TC-SPK-01): exactly one 201, the rest 409 `application_already_pending`, one `pending` row, winner id = stored pid.
- `approve_and_reject_race_has_one_winner_per_round` (TC-SPK-02, 20 rounds, two admins): exactly one 200 and one 409 `application_not_pending`; final state (approved + role speaker + profile) or (rejected + role user + no profile + note). Both outcomes occurred (10/10 in a sample run).
- `approve_and_suspend_applicant_race_ends_in_a_serialisable_state` (20 rounds): suspend always 200, `token_version`+1; either approve 200 (approved, speaker, profile, suspended) or approve 409 `applicant_not_active` (pending, role user, no profile). Sample run: 3 approve-first / 17 suspend-first.
- `revoke_waits_for_a_for_share_lock_on_the_speaker_then_succeeds` (TC-SPK-CON-01 b): test tx holds `FOR SHARE`; revoke unfinished after 500 ms with nothing written; after commit 200, role user, `token_version`+1, profile kept.
- `revoke_and_suspend_race_both_succeed_and_bump_the_token_version_twice` (10 rounds): both 200, `token_version` = original + 2, role user, suspended.
- D3 `approve_on_a_locked_application_is_503_with_retry_after` and `suspend_on_a_locked_user_is_503_with_retry_after`: row held `FOR UPDATE` by a test tx; 503 `service_unavailable`, `Retry-After: 1`, waited >= 2.5 s, no SQLSTATE in body, nothing changed, the same call succeeds after rollback.

`tests/security/speakers.rs` (5 tests): BOLA on #20 (foreign id and unknown id give identical 404 bodies, not in the other user's list); mass assignment on submit (`status`, `user_id`, `reviewed_by`, `reviewed_at`, `id`, `pid`, `review_note`, `role` ignored; one pending row owned by the caller, victim and role untouched); PATCH profile with `user_id`/`source_application_id`/`id`/`created_at` changes neither (also for a body with only those fields; other speaker's profile unchanged); oversize bio (5001) gives 400 `validation_failed`/`length` with no echo; `error_bodies_never_contain_submitted_free_text` (about 35 bad requests: submit, profile PATCH, approve/reject/suspend/revoke bodies, query strings, path ids, malformed JSON, wrong JSON types; a marker string never appears); `views_carry_no_secrets_and_no_numeric_ids` (public, own, admin-application, admin-user views and write results: no forbidden keys at any depth, no numeric `id`/`*_id`/`reviewed_by`, `id`s are UUIDs, no secret values, public view has no email).

`tests/requests/admin_users.rs` (+4, review-c follow-ups): `list_combines_search_filters_sort_and_paging` (q+role+status+sort+page=2&page_size=2, exact rows and meta, pages 1, 3, 4; guards the hand-written `$1`), `list_validation_errors_carry_pinned_codes` (`invalid_role`, `invalid_status`, `invalid_sort`, `length`, `range` on `page`/`page_size`, `invalid_request` for non-numbers), `suspend_clears_the_pending_reset_token_and_bumps_the_generation` (also: the old reset link then fails with `invalid_token`), `suspend_and_revoke_log_pids_and_reason_length_but_not_the_reason` (uses `log_capture` at TRACE: actor/target pid and `reason_len` present, reason text absent from all logs).

Optional follow-up 5 done: `AdminUserView` is now `#[serde(flatten)] base: UserView` + 4 extra fields (`src/views/admin.rs`); field order and wire shape are unchanged, existing tests pass untouched.

### Gate (real results)
- `docker compose up -d --wait`: healthy.
- `cargo fmt --all -- --check`: clean. `cargo clippy --workspace --all-targets -- -D warnings`: clean.
- `cargo test --workspace` x3 consecutively: run 1 unit 49 + integration 173 passed, 0 failed (136.8 s); run 2 49 + 173, 0 failed (136.6 s); run 3 49 + 173, 0 failed (137.9 s). No flake observed.

### Bugs found
None in production code. Probes that could have exposed bugs and passed: no deadlock or 5xx in 20+20+20+10 contended rounds; serde type errors and malformed JSON do not echo input; the suspend/approve and revoke/suspend interleavings serialise; FOR SHARE blocks revoke as designed.

### Not done / notes
- Concurrency tests assert the invariants of every possible interleaving, not a forced order, so which order wins varies by run (both orders were observed for approve-vs-suspend and approve-vs-reject).
- `tests/security/mod.rs` keeps its CRLF endings (new line appended as CRLF) to avoid churn; all new files are LF.
- The revoke reason is still not persisted (PLAN D4, design gap for the integration step).

### ws-D review fixes
All five MINOR findings of review-d closed (tests only, no `src/` change):
1. Approve vs suspend: the approve-200 branch asserts `reviewed_at < status_changed_at`, so a missing applicant `FOR UPDATE` (which yields the same end state otherwise) is detectable.
2. TC-SPK-CON-01(b): before the 500 ms check the test polls `pg_stat_activity` / `pg_blocking_pids` (up to 5 s) until a backend waits on the holder's pid, proving revoke is blocked on the lock; the post-commit 200 assertion is kept.
3. Secret scan: every involved user (admin, two speakers, applicant, approvee, submitter, suspendee) gets `reset_token`, `email_verification_token`, an `api_key` marker, `failed_login_attempts = 3` and `locked_until`; the approved list is non-empty (asserted); submit, PATCH profile, approve, reject, suspend, reactivate and revoke responses are scanned as well as all reads.
4. Lock-timeout tests: new `assert_service_unavailable_body` (ErrorDetail keys only, `error = service_unavailable`, no SQLSTATE or database wording). After the approve timeout: `reviewed_by`, `reviewed_at`, `review_note` NULL and 0 profiles. After the suspend timeout: status, `token_version`, `password_reset_generation`, `status_reason`, `status_changed_at` unchanged.
5. PATCH with only forbidden fields compares the whole profile row (all columns, `updated_at` included) before and after.

Gate: fmt clean, clippy `-D warnings` clean, `cargo test --workspace` x2: 49 unit + 173 integration passed, 0 failed, both runs (135.2 s, 135.1 s). The 14 speaker_concurrency + security::speakers tests passed in 19 s on their own. No flake.
