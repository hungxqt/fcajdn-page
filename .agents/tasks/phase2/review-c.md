# Review: Phase 2 WS-C (commit `af64d14`)

**Verdict: APPROVED** (0 BLOCKER, 0 MAJOR, 5 MINOR)

Scope: `git show af64d14` (10 files, +1375/-0) checked against PLAN.md sections 0 (D4/D5/D7/D9), 1.5–1.8, 2, 3 WS-C and 4. Design sections checked: 2.3 FR-SPK-06, 2.7, 5.6, 7.8–7.13, 8.1, 8.8, 11.6, 11.13, 12.2 and 15.3 TC-AZ-09.

## Evidence

- **Test run.** I reran `cargo test --workspace` once: 49 lib unit tests passed, and the integration binary `mod` passed 155, failed 0 (117 s). The other binaries have 0 tests. Exit code 0, which matches the worker's report. This ran after the scratch test had been removed and the file restored.
- **Generated SQL.** I built a scratch crate outside the repo against the locked `sea-query =1.0.2` (`backend-postgres`). It reproduces the service's filter shape: `role` eq, `status` eq, `Condition::any()` of the two `cust_with_values` ILIKE expressions, `ORDER BY`, `LIMIT` and `OFFSET`. The output:
  ```
  SELECT "id" FROM "users" WHERE "role" = $1 AND "status" = $2 AND (("users"."email" ILIKE $3 ESCAPE chr(92)) OR ("users"."name" ILIKE $4 ESCAPE chr(92))) ORDER BY "email" ASC LIMIT $5 OFFSET $6
  Values([String("speaker"), String("active"), String("%k\\s%"), String("%k\\s%"), BigUnsigned(3), BigUnsigned(3)])
  ```
  The scratch crate has been deleted. The source agrees with this output: `sea-query-1.0.2/src/backend/query_builder.rs:473-499` treats `$N` inside a `CustomWithExpr` as an index into that expression's own `values` vector. It renders the value through `prepare_expr`, which pushes it into the shared collector under the next global number. So the two `$1`s become `$3`/`$4` (two separate binds of the same pattern), and nothing collides with the role/status binds or with LIMIT/OFFSET. Loco/SeaORM's paginator count query (`SELECT COUNT(*) FROM (<same select>)`) uses the same builder, so the numbering holds there too.
- **Combined filters, end to end.** I temporarily appended a scratch test to `tests/requests/admin_users.rs` and restored the file byte-for-byte afterwards; `git status` is clean. The test seeded speakers `zed1..zed3` (active), `zed4` (suspended), user `zed5`, speaker `other@` with name "Mr ZED Name", and a non-matching speaker. With `q=zed&role=speaker&status=active&sort=email&page=2&page_size=2` it returned exactly `[zed2, zed3]` with `total_items=4, total_pages=2`. With `sort=-created_at` page 1, `total_items` was 4 and the name-only match appeared. The combination works; the gap is only that no test covers it (MINOR-1).
- **Line endings and churn.** All 9 source/test files in the commit have 0 CR bytes. `git diff --stat ca83fb1 af64d14` shows only additions (+1375/-0), so there is no whole-file churn.
- **Generator leftovers and wiring.** The generator's stub test was replaced. There are no view templates or extra files. The `app.rs` change is one `add_route` line under `// controller routes below`. `controllers/mod.rs`, `services/mod.rs`, `views/mod.rs` and `tests/requests/mod.rs` each gain one line, sorted. Only C-owned files are touched (PLAN 2): `services/admin_users.rs`, `views/admin.rs`, `controllers/admin_users.rs`, `tests/requests/admin_users.rs`, the append-only mod/route files, and verification notes.

## Check results

1. **Transactions and locks: correct.**
   - `suspend` (`src/services/admin_users.rs:169-195`) and `reactivate` (`:202-227`) both run `begin_locking_tx`, then `find_by_pid_for_update` (`lock_exclusive`), then `can_change_user_status(actor, target.id, target.role()?)` on the locked row, then an idempotency check, then the write and commit. `revoke_speaker` (`:234-267`) runs `begin_locking_tx`, then `FOR UPDATE`, then the role check on the locked row, then the update and commit.
   - Revoke calls `require_admin(actor)` before taking the lock. The actor's role comes from the extractor (D7) and does not depend on the target row, so the order makes no difference. Only the target row is locked, which matches 5.6 and 7.10.1 ("Thu hồi Speaker, khóa tài khoản: `SELECT … FROM users WHERE pid = $1 FOR UPDATE` → UPDATE").
   - The idempotent paths (already suspended, already active) return before any write and drop the tx, which rolls back a read-only transaction. No `token_version` bump happens and `updated_at` is untouched; `reactivate_active_user_is_unchanged` asserts `updated_at` and `status_changed_*` are unchanged, and `suspend_twice_is_idempotent` asserts `token_version`, `password_reset_generation`, `status_reason` and `status_changed_at` are unchanged.
   - Suspend reuses `identity::suspend_in_tx`, which re-locks the same row in the same tx (harmless), bumps `token_version` and `password_reset_generation` by 1, and clears `reset_token`/`reset_sent_at` (`src/services/identity.rs:562-583`).
   - Reactivate sets `status`, `status_reason = NULL`, `status_changed_at` and `status_changed_by`, and leaves `token_version` alone (tested).
   - Revoke computes `token_version + 1` from the locked row, sets `role = user`, and never touches `speaker_profiles` (tested: profile count is 1, and a second revoke does not bump again).
2. **Policy: correct.**
   - TC-AZ-09 holds. Suspending another admin or oneself gives `403 forbidden` with no DB change (`suspend_admin_or_self_is_forbidden`). Reactivating another admin (suspended by SQL) or oneself also gives `403` (`reactivate_admin_or_self_is_forbidden_and_unknown_is_404`). This matches 7.9 "Khóa / mở khóa … Không áp dụng cho chính mình hoặc tài khoản admin", 7.13 and 8.8.
   - **Judgement call on revoke-speaker against an admin target (`409 invalid_state_transition {from:"admin", to:"user"}`): I agree, no finding.**
     - `can_change_user_status` (7.10) is the policy for *status* changes (suspend/reactivate; 7.9 row "Khóa / mở khóa"). Revoke is a role transition, and its policy is `can_review_application` (PLAN 1.7, 7.13 "Thu hồi quyền Speaker: Admin ✅", with no "trừ admin" qualifier, unlike the user-management row).
     - FR-SPK-06 makes `role = speaker` a *precondition* with error `invalid_state_transition`. 8.8 says "`409 invalid_state_transition` nếu không phải speaker". An admin is "not a speaker", so 409 is the documented outcome.
     - Nothing leaks: an admin can already see every admin through `GET /admin/users?role=admin`. Self-revoke gives the same 409 (`from:"admin"`), which is consistent.
     - 7.12 ("Admin không có API … khóa admin khác") is not violated, because the 409 path never writes.
3. **ILIKE: correct and injection-free.**
   - The SQL text is built only from the literal column names `"email"`/`"name"` (`:124-130`); `q` reaches the database only as a bind value, as the SQL output above shows. The escape uses `chr(92)` because the custom-SQL tokenizer mangles a literal backslash. That is equivalent to `ESCAPE '\'`, which is also Postgres's default escape. `ilike_pattern` escapes `\`, `%` and `_` (11.6).
   - `list_search_treats_wildcards_literally` really exercises all three characters:
     - `00%r` must not match `100xreal`.
     - `e_c` must not match `snakexcase`.
     - `%%` and `__` must match nothing; each seeded row contains at most one of those characters.
     - `k\s` must match the name `back\slash`. If `\` were not escaped, the pattern would become `k` followed by a literal `s`, the positive assertion would get an empty result, and the test would fail.
   - The `backXslash` decoy cannot catch anything the positive assertion misses. It is redundant but harmless.
4. **Validation: correct.**
   - `q` is trimmed (`trimmed_opt`). Lengths 2–100 pass; `""`, whitespace-only, 1 char and 101 chars give `validation_failed` with `errors.q[0].code = "length"`.
   - Unknown `role` or `status` gives `validation_failed` on that field (`invalid_role`/`invalid_status`). Unknown `sort` gives `invalid_sort`.
   - `page=0`, `page_size=0` and `page_size=101` give 400 `validation_failed` (D9).
   - `reason` is trimmed and must be 1–1000 chars. Missing, null or non-string gives `invalid_request`; empty, whitespace-only or 1001 chars gives `validation_failed` with code `length`, and the input is not echoed. 1000 chars is accepted. All of this is tested.
5. **Views: correct.**
   - `AdminUserView` (`src/views/admin.rs:16-29`) has all 7 `UserView` fields plus `status_reason`, `status_changed_at`, `last_login_at` and `email_verified_at`.
   - Times are RFC 3339 UTC with `Z`, and `Option` serialises as `null` (tested via `contains_key`).
   - There are no secrets (7.12); the test checks for both secret values and secret keys.
   - There are no counts (D5).
6. **Logging (11.13): correct in code.** `user_suspended` and `speaker_revoked` log `actor_pid`, `target_pid` and `reason_len` only; `user_reactivated` logs pids only. No email and no reason text is logged. `suspend_in_tx` does not log. No test asserts the log content (MINOR-4).
7. **Authorization: correct.** All five handlers take `RequireAdmin`. Every service calls a policy on its own: `require_admin` for list/get/revoke, and `can_change_user_status` for suspend/reactivate. User and speaker callers get `403 forbidden` and anonymous callers get `401 unauthorized` on all five routes, with no DB change (tested). Malformed or unknown ids give `404 not_found` on detail, suspend, reactivate and revoke (tested).
8. **Tests: good.** There are 20 tests and they assert DB state (`reload`), not only status codes. They cover the whole PLAN C2 list, including old token → 401, login → `403 account_suspended`, reactivate → login works, revoke → `/me/speaker-profile` 403, public profile 404 (D6), and the revoked user re-applying (201 plus one pending row). The gaps are listed below.
9. **Hygiene: clean** (see Evidence).

## Findings

### MINOR-1: no test covers the combined list filters
`tests/requests/admin_users.rs:208`. The ILIKE uses hand-written SQL with `$1`. It relies on sea-query renumbering a `CustomWithExpr`'s local placeholders. That works in 1.0.2 (verified above), but nothing pins it against a sea-query/SeaORM upgrade. No test combines `q` with `role`, `status`, a sort and page ≥ 2, and none checks `total_items` (count query) under `q`.
**Fix:** add a test like the reviewer's scratch case. Seed speakers `zed1..3` (active), `zed4` (suspended), user `zed5`, speaker `other@` named "Mr ZED Name", and one non-matching speaker. Request `q=zed&role=speaker&status=active&sort=email&page=2&page_size=2`, then assert `emails == [zed2, zed3]`, `total_items == 4` and `total_pages == 2`.

### MINOR-2: role, status and page error codes are not pinned
`tests/requests/admin_users.rs:108-113` and `:266-270`. The tests assert `errors.role`/`errors.status` *is an array* but not `[0].code == "invalid_role"`/`"invalid_status"`. The page bound cases assert only `error == "validation_failed"`, not the field key (`page_size`/`page`) or its code. `invalid_sort`, by contrast, is pinned.
**Fix:** assert `body["errors"][name][0]["code"]` for the enum cases, and assert the field key and code for the page cases.

### MINOR-3: the suspend endpoint test does not check that the reset token is cleared
`tests/requests/admin_users.rs:374`. FR-ADM-02 requires suspend to "xóa reset token". The endpoint test asserts `password_reset_generation + 1` but never seeds a `reset_token` and asserts it is gone. The helper's behaviour is covered elsewhere (`tests/requests/jwt.rs:182-196`), so this is a coverage gap, not a defect.
**Fix:** in `suspend_revokes_sessions_and_blocks_login`, seed `reset_token`/`reset_sent_at` by SQL before the call, then assert both are `None` after it.

### MINOR-4: no test asserts the content of the three log lines
`src/services/admin_users.rs:188-193`, `:225`, `:260-265`. The code is correct: it logs pids and `reason_len` only. But no test stops a future change from adding `reason = %reason` or the target email (11.13). The worker already flagged this as open.
**Fix (WS-D or a follow-up):** capture `tracing` output (e.g. `tracing-subscriber` with a test writer, or `tracing_test` if it is already a dev-dependency). Suspend and revoke with a distinctive reason such as `"SECRET-REASON-xyz"` against `target@example.com`. Assert that the line contains `reason_len=` and the pids, and contains neither the reason text nor the email.

### MINOR-5: `AdminUserView` copies `UserView` instead of reusing it
`src/views/admin.rs:9-46`. The 7 `UserView` fields and the RFC 3339 formatting are duplicated. PLAN 1.6 says "every `UserView` field … reuse the `UserView` formatting". If `UserView` gains a field later, the admin view will silently drift away from that contract.
**Fix:** `#[serde(flatten)] pub user: UserView` plus the four extra fields, built with `UserView::new(user)` (the JSON shape stays identical). Or at least share one `rfc3339` helper between the views and add a test that the admin view's keys are a superset of `UserView`'s.

## Observations (no action needed)

- `require_admin` in list/get uses `policies::can_review_application`, whose name is about speaker applications. It is semantically correct (role = admin) but reads oddly. A `can_manage_users(actor)` policy would be clearer, but the PLAN does not ask for one.
- `revoke_speaker` takes `reason: &str` instead of the PLAN's `String`. PLAN 1.7 allows shape adjustments, and the semantics are unchanged.
- In the ILIKE closure, `format!` only interpolates the literal column names, never user input, so it does not break the 11.6 ban on formatting values into SQL.
