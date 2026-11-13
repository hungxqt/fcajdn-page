# Review: Phase 2 WS-B (commit `3e4d0a6`)

**Verdict: CHANGES_REQUESTED** (1 MAJOR, 5 MINOR)

Scope reviewed: `git show 3e4d0a6` (16 files, +2441/-1) against PLAN.md sections 0, 1.5–1.8, 2, 3 WS-B, and design 2.3, 5.6, 7.10–7.13, 8.1, 8.5, 9.3, 12.2, 19.3.

## Evidence

- Test run: `cargo test --workspace` (reviewer rerun): 49 lib unit tests and 132 integration tests passed, 0 failed (integration binary took 103 s). This matches the worker's report.
- Line endings: every file in the commit has 0 CR bytes (`git show 3e4d0a6:<f> | tr -cd '\r' | wc -c`). `git diff --stat 0a5e3d4 3e4d0a6` shows no whole-file churn. `tests/requests/mod.rs` is `+4/-1`: the old last line was `mod me;\r\n` and is now LF.
- Generator leftovers: the commit touches only the 16 files listed. There are no stub tests, `snapshots/` dirs, `insta` files or view templates, and `git status` shows no untracked source files. In `app.rs` the three `add_route` calls sit under `// controller routes below`, and `controllers/mod.rs` has three new lines. Clean.
- File ownership: B files only. `models/users.rs` gets one new query helper (`find_by_id_for_share`), which PLAN 2 allows. `services/mod.rs`, `views/mod.rs`, `controllers/mod.rs` and `app.rs` are append-only. `tests/support` is add-only. Nothing from WS-C scope (`admin_users`, `AdminUserView`, #37–41) is present.

## Check results

1. **Transactions and locks.** These match the plan.
   - `approve` (`src/services/speakers.rs:364`) works in this order: `begin_locking_tx`, then the application `FOR UPDATE` by pid, then a status switch, then the applicant `FOR UPDATE`, then the policy check on the locked row (`status == active && role == user`). Next come the application update, the user `role = speaker` update (`token_version` is not touched; comment at :407), and the profile `Entity::insert(..).on_conflict(OnConflict::column(UserId).update_columns([headline, bio, expertise, links, source_application_id, updated_at]))`. That is a real `INSERT … ON CONFLICT (user_id) DO UPDATE`, backed by `uq_speaker_profiles_user`. `created_at` is preserved, and the test at `admin_speaker_applications.rs` `re_approval_after_revocation_upserts_the_existing_profile` checks this. Everything commits once.
   - `reject` locks the application only and leaves users alone.
   - `submit_application` and `update_my_profile` lock the user row `FOR SHARE` and evaluate role/status on that locked row.
   - There is no `perform_later`, mailer or network call in any of these paths.
   - The early returns (idempotent approve/reject, empty patch) drop the tx and roll back a read-only transaction. This is equivalent to the plan's "commit".
2. **Idempotency and errors.** These match 8.1 and 9.3.
   - Approve of an approved application: `200`, no changes. Approve of a rejected one: `409 application_not_pending`.
   - Reject of a rejected application: `200`, no changes. Reject of an approved one: `409 application_not_pending`.
   - Applicant suspended or `role != user`: `409 applicant_not_active`.
   - The codes match 12.2.
   - Submit has no pre-check SELECT. The pending guarantee comes from the `INSERT` hitting `uq_speaker_applications_one_pending`, which maps through `CONSTRAINT_ERRORS` (the WS-A test proves it). `second_pending_is_a_conflict…` covers it end-to-end.
3. **Validation.** The PLAN 1.5 rules are all enforced and tested at their boundaries:
   - https-only links, through `url` plus the custom `https_required` check. `http:` and `javascript:` are rejected.
   - Label 1–50, URL ≤ 2048, links ≤ 5.
   - Expertise has 1–10 items of 2–50 characters after trim.
   - Headline and bio lengths are character counts.
   - Motivation is trimmed, and an empty result becomes `None`.
   - Unknown fields are ignored, so there is no mass assignment. The tests check the DB for this.

   The `reject` missing-note judgement call is covered under MINOR-3.
4. **Approve body.**
   - Malformed JSON returns `400 invalid_request` in `ErrorDetail` shape, because `AppError::InvalidRequest` hides the serde detail. That means no input echo.
   - An empty or whitespace body means no note.
   - Oversize bodies are still limited: axum's `Bytes` extractor honours Loco's `DefaultBodyLimit` layer. However, the rejection is axum's plain-text `413`, and any content type is accepted. See MINOR-2.
5. **Authorization and BOLA.**
   - `RequireAdmin` is on #33–36, and `require_reviewer(actor)` runs at the start of every admin service.
   - Another user's application returns `404`, because the query filters on `user_id = actor.id`. A malformed UUID also returns `404` (`parse_pid`).
   - `/me/speaker-profile` as a user returns `403`.
   - The public profile follows D6 (profile exists and the user's role is `speaker`) and carries the `// Phase 3:` comment.
   - `PublicSpeakerView` has 7 keys, with no email and no numeric id. The only place an email appears is the admin `applicant.email`, which is allowed. No view has `user_id`, `reviewed_by` as an internal id, `source_application_id` or secrets.
6. **Views.**
   - The shapes match PLAN 1.6 and the 8.5.1 example. Nulls are present, timestamps are `to_rfc3339_opts(Secs, true)` (giving `Z`), and lists use `{data, meta}`.
   - #18 returns `201` with `Location: /api/v1/me/speaker-applications/{pid}`.
   - **Exception:** the admin list's `reviewed_by` is always `null`. See MAJOR-1.
7. **Pagination and sort.**
   - `services::fetch_page` keeps `DbErr`, so `55P03` still becomes `503`.
   - `page_size` is validated to ≥ 1 before `paginate`, so there is no division by zero.
   - The `id` tiebreak is present in both the admin and the own lists.
   - An invalid `sort` returns `400 validation_failed/invalid_sort`, and an invalid `status` returns `400 validation_failed/invalid_status`. Both are tested.
8. **Generated files:** clean (see Evidence).
9. **Tests.** The 24 new tests assert DB state, not just status codes, and cover almost all of the B3 list, including the 19.3 query and the "old token still works" check after approval. The gaps are under MINOR-4.
10. **Hygiene:** fine (see Evidence).

## Findings

### MAJOR-1: admin queue reports `reviewed_by: null` for reviewed applications
- `src/controllers/admin_speaker_applications.rs:72`, `src/services/speakers.rs:307`
- `index` builds every row with `AdminSpeakerApplicationView::new(&app, &applicant, None)`. `GET /admin/speaker-applications?status=approved` (or `rejected`) therefore returns rows where `reviewed_at` is set and `reviewed_by` is `null`. Per PLAN 1.6 and 8.1, `null` means "no value", so this is incorrect data in a contracted field, not an omission. An admin UI that shows "reviewed by" in the approved/rejected tabs would show it empty. The test at `tests/requests/admin_speaker_applications.rs:552` only checks the pending case, where `null` happens to be correct, and `:560` (`status=rejected`) does not look at `reviewed_by`.
- **Fix:** in `admin_list_applications`, build the id set from both `user_id` and `reviewed_by` (`rows.page.iter().flat_map(|a| once(a.user_id).chain(a.reviewed_by))`) and keep the single `is_in` query. Return `PageResponse<ApplicationDetail>` (`(app, applicant, Option<reviewer>)`), and have the controller pass `reviewer.as_ref()`. Add assertions to `admin_list_filters_sorts_and_embeds_the_applicant` that `?status=rejected` rows have `reviewed_by.id == admin.pid` and no `email`.
- An acceptable alternative is a distinct list view without the `reviewed_by` key, which matches 8.5.3's list column literally. That changes PLAN 1.6, though, so the fix above is preferred.

### MINOR-2: approve body bypasses the `ValidJson` conventions verified in Phase 1 (8.1 V12)
- `src/controllers/admin_speaker_applications.rs:48-58, 98`
- With `body: Bytes`:
  - **(a)** A body over `limit_payload` is rejected by axum's `BytesRejection` before the handler runs. The client gets `413` with the plain-text body `Failed to buffer the request body: length limit exceeded`, not `ErrorDetail`. This is confirmed in `axum-core-0.5.6/src/extract/rejection.rs`. Design 8.1 lists only three paths without `ErrorDetail` (unknown route, `405`, `408`), and `ValidJson` maps 413 into `ErrorDetail` (`tests/requests/errors.rs:156-173`).
  - **(b)** Any `Content-Type` is accepted, so `text/plain` and form bodies are parsed as JSON. Phase 1 rejects these as `400 invalid_request` (`tests/requests/errors.rs:113-128`).
- The impact is low (admin-only, >1 MB body), but the endpoint adds an undocumented exception.
- **Fix:**
  - Take `body: Result<Bytes, axum::extract::rejection::BytesRejection>`. Map `Err(r)` the same way `json_rejection` does: keep the status and use `ErrorDetail::new("invalid_request", …)`. A small `pub(crate)` helper in `extractors/valid_json.rs` could be shared, or the logic could be reused.
  - When the body is non-empty, require a JSON content type, mirroring axum's `json_content_type` check, or return `400 invalid_request`.
  - A cleaner alternative is `impl OptionalFromRequest for ValidJson<T>` (axum 0.8), so the handler takes `Option<ValidJson<ApproveParams>>`. Note that axum's `Json` returns `None` only when the `Content-Type` header is absent.
  - Add a test for the malformed, `text/plain` and empty cases on approve that asserts `error == "invalid_request"`.

### MINOR-3 (judgement call): reject without `note`, or with `note: null`, returns `400 invalid_request`, not `validation_failed`
- `src/controllers/admin_speaker_applications.rs:41-45`, `tests/requests/admin_speaker_applications.rs:384-390`
- **Decision: acceptable as implemented. Do not special-case reject.** Reasons:
  - 12.2 defines `invalid_request` as "JSON/query hỏng, sai kiểu" (broken JSON or query, wrong type).
  - Phase 1 already set and tested this convention app-wide: a missing required field is `invalid_request` (`tests/requests/errors.rs:103-109`, `tests/requests/auth.rs:125, 602`). Making only reject return `validation_failed` would make the API inconsistent.
  - Both are `400`, and 8.1 tells clients to treat any unrecognised `400` as `invalid_request`.
  - An empty or whitespace note (`""`, `"   "`) already returns `validation_failed`, and that is the case a UI actually produces.
- **Required follow-ups:**
  - **(a)** The test must pin exact codes instead of accepting either. `{}` and `{"note": null}` should give `invalid_request`. `""`, `"   "` and 1001 characters should give `validation_failed`, with `errors.note[0].code == "length"`. As written, the assertion would still pass if the 1001-character case regressed to `invalid_request`.
  - **(b)** The integration step should record a design clarification (8.5.3, FR-SPK-05 and 12.2): "a missing/`null` required field is `invalid_request`; rule violations are `validation_failed`".
- If the orchestrator wants literal 8.5.3 compliance, do it once, app-wide, in `ValidJson`. For example, map serde `missing field`/`null` data errors to `validation_failed` with `{field: [{code: "required"}]}`. Do not use per-DTO `Option<String>` plus `required`, and do it as a separate change that also updates the Phase 1 tests.

### MINOR-4: test gaps
- `tests/requests/admin_speaker_applications.rs:202`: the malformed-JSON approve case checks only `400`, not `error == "invalid_request"` or the `ErrorDetail` shape.
- `tests/requests/speakers.rs:139`: the invalid-PATCH loop checks only the status. Assert `validation_failed` and the field/code per case (`{"headline": null, "bio": 5}` is `invalid_request`).
- There is no test for a speaker without a profile row: `GET` and `PATCH /me/speaker-profile` should return `404 not_found` (`services/speakers.rs` `get_my_profile`/`update_my_profile`). `create_with_role(…, "speaker")` already gives this setup.
- There is no test for `reviewed_by` in non-pending list rows (MAJOR-1) or for approve with a wrong content type or an oversize body (MINOR-2).

### MINOR-5 (documentation): `users FOR SHARE` taken before writing `speaker_applications` and `speaker_profiles`
- `src/services/speakers.rs:127-131` (submit), `:220-232` (profile update)
- The global order in 5.6 is `speaker_applications → … → users`. Submit locks `users` (`FOR SHARE`) and then `INSERT`s into `speaker_applications`. I checked that this is deadlock-free with the current code:
  - The INSERT can only wait on an uncommitted writer of a conflicting `pending` tuple.
  - `approve` writes the pending row only after it holds the user `FOR UPDATE`, so submit cannot hold `FOR SHARE` at the same time.
  - `reject` writes it without taking any user lock.
  - Revoke and suspend lock only `users`.
  - The FK check's `FOR KEY SHARE` is compatible with the tx's own `FOR SHARE`.
- So there is no cycle. But this is an exception to 5.6 that future work (Phase 3 event transactions) must respect. The worker's note covers it only partly.
- **Fix:** at the integration step, add to 5.6 that "submit: `FOR SHARE` user → `INSERT` application (guarded by the partial unique index)" and "profile update: `FOR SHARE` user → `FOR UPDATE` profile". In the `submit_application` doc comment, add one line explaining why this order cannot deadlock.

## Not findings (checked and fine)

- `get_my_profile` uses `Actor.role` for a read. The plan allows this, and writes re-read the role on the locked row.
- `PATCH` with `{"headline": null}` is treated as no change. This is consistent with "all `Option`".
- An empty approve note after trim is stored as `NULL`.
- A malformed admin path id from a non-admin gets `403`, not `404`, because `RequireAdmin` runs first. That is fine.
- An empty `is_in(vec![])` in the admin list renders `1 = 2` in SeaQuery. It is covered by the `?status=approved` empty case.
- Log lines carry pids only, never free text (11.13).

## Re-check by orchestrator (ca83fb1)

MAJOR fixed: admin list batches applicants and reviewers in one `is_in` query (src/services/speakers.rs:323) and tests assert `reviewed_by {id,name}`. MINOR fixed: `OptionalValidJson<T>` (JSON content type required for non-empty bodies, 413 keeps ErrorDetail shape) with tests; reject-note codes pinned (missing/null = invalid_request, rule violation = validation_failed, app-wide rule); test gaps closed; lock-order doc comments added. Gate (worker run): 49 unit + 135 integration passed. Verdict after fixes: APPROVED.
