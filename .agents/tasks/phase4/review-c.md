# Phase 4 WS-C review (commit `8aebad6`)

**Verdict: APPROVED.** There are no BLOCKER or MAJOR findings. Four MINOR findings follow. They cover layering, an optional R8 fill on write responses, test gaps, and string literals.

## Evidence

- **Tests (my own rerun).** `cargo test --workspace`: 66 unit and 312 integration tests passed, 0 failed (integration run 217.4 s). This matches the worker's notes (296 after WS-B + 16 new).
- **Diff.** `git diff --stat bdc4289 8aebad6` shows 15 files, +1473/−35.
  - The deletions are all signature or placeholder lines (`// Phase 4` markers, `EventView::new` / `get_detail` / `AdminUserDetailView::new` arities) plus the two tightened assertions in `registrations_write.rs`.
  - There is no reformat churn.
  - The `src/services/registrations.rs` diff above line 203 touches imports only. The read side is appended (`:207-473`), so register/cancel are byte-identical apart from imports.
- **Hygiene.**
  - `git diff --check bdc4289 8aebad6` is clean.
  - Every touched file is `i/lf w/lf`.
  - `grep -rn "Phase 4" src/` returns nothing (the placeholders are gone).
- **Placeholder numbering (check 4).**
  - No new query uses `Expr::cust_with_values`. The only two users are still `services/admin_users.rs:125` and `services/events.rs:877` (Phase 2/3, unchanged).
  - Every new filter is a typed `ColumnTrait` expression, so sea-query numbers the placeholders itself.
  - Not applicable.
- **Design read.** I compared against 2.5 FR-REG-03, 6.7 (effective status), 7.10 (policy table and the BOLA paragraph), 7.13 (attendee row, `online_url` row), 8.1 (nulls, ids), 8.6 `EventView`, 8.6.2, 8.6.8, 8.7.3, 8.8 (`GET /admin/users/{id}`) and 15.3 TC-AZ-08.

## Checklist

### 1. #31 attendees (`src/services/registrations.rs:397-455`, `src/controllers/registrations.rs:78-91`): correct

**`can_manage` and the 404/403 split.**
- `can_manage` comes from `policies::can_manage_event(actor.id, actor.role, actor.status, event.speaker_id)` (`:411`). `actor` is built by the `CurrentUser` extractor from the user row it loads per request, so it is the current DB state.
- The test `attendees_owner_of_a_draft_and_a_demoted_owner` demotes the owner with SQL and reuses the old token: the result is 404. That proves the role is not taken from the JWT.
- The order is: parse pid (malformed → 404) → load event (unknown → 404) → `can_view_event` (`:413`, draft not managed → 404) → `can_view_attendees` (`:415`, → 403).
- This is the 7.10 rule: you cannot see it → 404; you can see it but cannot manage it → 403. The reads take no locks.

**`email`.**
- `AttendeeView::new(&reg, &user, show_email)` sets `email: show_email.then(|| user.email.clone())` (`src/views/registrations.rs:94`).
- `show_email = policies::can_view_attendee_email(current.actor.role)`, which is `role == Admin`. Only an admin gets `Some`.
- No other view serialises `users::Model`. `RegistrationView` carries no user at all, and `AttendeeBrief` is the only place `email` appears.
- The test pins it both ways:
  - the owner speaker gets `email: null` on every item, and `"@example.com"` appears nowhere in the body;
  - the admin gets both emails.
- I found no leak path. The decision is made in the controller, not the service; see MINOR-1.

**Status default, sorts, batching.**
- `AttendeeFilter::parse` defaults to `Registered` and ascending order.
- `registered_at` / `-registered_at` both tiebreak on `id` in the same direction.
- Bad values give `invalid_status` / `invalid_sort` (tested). Paging gives `range` (tested).
- The attendees of the page come from one `users.id IN (…)` query (`:432-444`), and there is no per-row query.
- The `event_id` filter is in SQL. The test `attendees_filter_sort_and_paginate` seeds the same user on another event and shows that it does not leak in.

### 2. #14 / #15 (`src/services/registrations.rs:310-393`): correct

**Own rows only.** `.filter(event_registrations::Column::UserId.eq(actor.id))` (`:318`) is part of the `Select` passed to `fetch_page`. It runs in SQL, so both the count and the page are scoped. `list_requires_authentication_and_is_own_only` covers two users on the same event, plus an admin who gets 0.

**`time`.**
- `upcoming` is `events.starts_at >= now`; `past` is `< now`; `all` adds no filter (`:323-327`).
- `ColumnTrait::gte` / `lt` on `events::Column` render as `"events"."starts_at"` against the inner join.
- The test uses a running published event (started an hour ago) to prove that `past` is decided by `starts_at`, not by status.
- The exact `== now` boundary is untested. That is acceptable (app clock, as in Phase 3) and recorded in the notes.

**Sorts.**
- All four sorts are present, each with an `id` tiebreak in the same direction (`:328-341`). `event_starts_at` orders on the joined `events.starts_at`.
- The test sets the event start order to the reverse of the registration order, so a wrong column would fail.
- A second fixture ties both `registered_at` and `starts_at`, and pins the `id` tiebreak for all four sorts.

**Validation.** `invalid_status`, `invalid_time`, `invalid_sort` and `range` are each pinned in `errors.<field>[0].code` with several bad values, including the empty string and wrong case.

**Pagination `meta` with the join.**
- `registrations → events` is many-to-one, and `Entity::find()` selects only `event_registrations` columns, so the join cannot duplicate rows.
- The paginator counts over the same select.
- `total_items` and `total_pages` are asserted on the joined query with `time=all` (4 items) and in the pagination test (5 items, 3 pages, an out-of-range page gives an empty 200).

**Event batch.** The events of the page are loaded with one `id IN (…)` query (`:344-356`), with no N+1. A missing event becomes `Internal`, which is unreachable because of the FK RESTRICT.

**#15.**
- `get_mine` → `parse_pid` → `find_own_by_pid(db, pid, actor.id)` (the user filter is in SQL) → `NotFound`.
- The test compares the 404 bodies for a foreign id fetched by a user, a foreign id fetched by an **admin**, an unknown id and a malformed id, checks they are all equal, and checks that the foreign pid is not echoed.
- Admins get 404 here as well. That matches R6 (own only under `/me`), even though the 7.10 `can_view_registration` policy would let an admin see the row. That policy is still unused, which is fine because no admin registration endpoint exists.

**`effective_status`.** The list test covers registered+published → `registered`, cancelled+published → `cancelled`, registered+cancelled → `event_cancelled` and registered+completed → `event_completed`, and it checks that the wire `status` stays the registration's own. "cancelled + any event status" is also covered by WS-A's unit tests of `effective_status`.

**Shape.** The item keys are pinned (7 keys plus a 5-key `event`), and the test checks that no `user_id` or `event_id` appears. The #15 body equals the matching #14 item.

### 3. R8: correct

**`viewer.registration_*`.**
- `get_for_viewer` (`src/services/events.rs:981-984`) loads `registrations::find_for_viewer(event.id, viewer.id)`, in any status, for a signed-in viewer only.
- `EventView::new` maps it to `registration_id = pid` and `registration_status = status` (`src/views/events.rs:112-113`).
- Tests cover a registered viewer, a cancelled one (`"cancelled"` with its pid), a viewer with no registration (both null), a guest (`viewer: null`), and the same user on a different event (null).

**`online_url`.**
- `has_registered = registration.status == "registered"`, then `viewer_can_manage.is_some_and(|m| can_view_online_url(m, has_registered))` (`:83-85`).
- So a guest never sees it, a cancelled or unregistered viewer does not, and a registered viewer or a manager does.
- TC-AZ-08 (`tc_az_08_registered_viewer_sees_the_online_url_and_lists_never_do`) checks:
  - the registered viewer sees the URL;
  - the cancelled viewer, the unregistered viewer and the guest get `null`, and the host string appears nowhere in their bodies;
  - the public list (fetched as the registered user) shows `null`, and `/me/registrations` has no `online_url` key and no URL.
- The list views (`summary_list`) do not use `EventView` and were not touched.
- `RegistrationView` (#32/#16 responses) has no `online_url`.

**`EventView::new` 4th argument: every call site checked.**
- `controllers/events.rs:287` (#25) passes `found.viewer_registration.as_ref()`, which is correct.
- `controllers/events.rs:301` (`manager_view`, used by #26, #27, #29, #30; #28 returns 204) passes `None`. There the 3rd argument is `Some(true)`, so `online_url` is shown regardless, which is correct for a manager. The only cost is that `viewer.registration_id/status` read `null` for a manager who is also registered for the event. 8.6 describes `viewer` generically, and R8 explicitly says the write responses "may" fill it, so this is acceptable. See MINOR-2.
- `grep` finds no other call sites.

**`registration_count`.**
- `get_detail` counts `user_id = target AND status = 'registered'` across all events (`src/services/admin_users.rs:179-183`).
- It is added only to `AdminUserDetailView`; `AdminUserView` (list and action responses) is unchanged.
- `admin_user_detail_counts_registered_registrations` covers:
  - 0 to start with;
  - registered + cancelled + registered-on-a-cancelled-event gives 2;
  - another user's registrations are not counted.

  `admin_users.rs` asserts 0 on the old test. The "detail only" part is not asserted; see MINOR-3.

**Markers.** All `// Phase 4` markers are removed.

### 4. Placeholder numbering: not applicable (see Evidence).

### 5. Tests: C2 covered, review-b MINORs closed

- **C2 bullets.**
  - All #14 bullets are covered: filters, time, every sort with tiebreak, pinned invalid codes, pagination, own only, all 4 effective statuses.
  - All #15 bullets are covered.
  - #31 covers:
    - owner gets `null` email, admin gets emails;
    - another speaker or a user on a published event gets 403;
    - on a draft they get 404;
    - a guest gets 401;
    - unknown and malformed ids get 404;
    - filter, sort, pagination;
    - the owner of a draft gets 200, and a demoted owner gets 404.
  - R8 is covered by the three tests above.
- **review-b MINOR-1** (pin `event_full` in the mixed sequence) is closed: `registrations_write.rs:681-682`.
- **review-b MINOR-2** is closed:
  - `errors.registration_id` is asserted equal to the first id (`:330`);
  - the R2 step 3 precedence is now tested by `an_already_cancelled_registration_cancels_to_200_whatever_the_event_state` (cancelled, completed, deadline passed and started events each return 200, with the row byte-equal and the counter at 0);
  - `cancel_ignores_any_request_body` was added.
- **review-b MINOR-3** (optional safety-net `registration_id: None`, `src/services/registrations.rs:132`) is not closed. It lives in WS-B write code and was marked optional, so it is out of WS-C scope. I am carrying it forward as a note only.
- **Updated existing tests are still meaningful.**
  - `events_read.rs::tc_az_08_online_url_is_for_managers_only` still asserts `null` and no URL for an unregistered user and another speaker, and the URL for the owner and admin, with the exact `viewer` object.
  - Only its doc comment changed. Its name is now stale; see MINOR-3.

### 6. Hygiene and ownership: respected

- All edits are in WS-C files per PLAN §2.
- Out-of-list touches:
  - `controllers/admin_users.rs` and `controllers/events.rs` change only because of the new arities (required);
  - `registrations_write.rs` changed to close the review-b MINORs (as instructed).
- Nothing in `tests/support/*` changed. Seeding reuses the existing `registration_insert_sql`, `insert_event`, `execute` and `row`.
- The register/cancel logic is unchanged (see Evidence).

## Findings

### MINOR-1: the attendee-email decision lives in the controller, not the service
`src/controllers/registrations.rs:87-90`

`list_attendees` returns full `users::Model`s, email included. The handler then decides `show_email` from `current.actor.role`. Today that is correct and tested. But 7.10 says the service layer is the deciding layer ("Service không giả định controller đã kiểm tra"), and any future caller of `list_attendees`, such as an export or CSV task, would get emails with no policy applied.

**Fix:** have `list_attendees` apply `policies::can_view_attendee_email(actor.role)` itself. For example, return `PageResponse<(Model, users::Model)>` with `email` already blanked, or a small `AttendeeRow { registration, user_pid, name, email: Option<String> }`. Then `AttendeeView::new` just maps it.

### MINOR-2: write responses (#26, #27, #29, #30) leave `viewer.registration_*` null for a registered manager
`src/controllers/events.rs:301`

`manager_view` passes `None`. An admin, or the owner speaker, who also registered for the event sees a pid and `registered` on `GET` #25 but `null` in the PATCH/publish/cancel response for the same event. `online_url` is unaffected, because the 3rd argument is `Some(true)`. R8 permits this ("may be filled too"), so it is optional.

**Fix (optional):** pass `&current.actor` into `manager_view` and call `registrations::find_for_viewer(&ctx.db, event.id, actor.id)` after the write commits.

### MINOR-3: test gaps and a stale name
- **Stale name.** `tests/requests/events_read.rs:201-206`:
  - the name `tc_az_08_online_url_is_for_managers_only` no longer matches its doc comment ("owner, admins and registered users");
  - the comment is wrapped mid-sentence ("for a\n/// guest").

  **Fix:** rename it to something like `tc_az_08_online_url_for_managers_and_not_for_unregistered`, and reflow the comment.
- **`registration_count` "detail only" is not asserted.** `tests/requests/admin_users.rs:395-407` checks only that the list and suspend responses lack `managed_event_count`.

  **Fix:** add `assert!(user.get("registration_count").is_none())` and the same assertion for `suspended`.
- **#31: a demoted owner on a published event is not covered.** `tests/requests/registrations_read.rs:679-699` covers only the draft (404).

  **Fix:** add a published event to that test and expect `403 forbidden` after the demotion.
- **`cancel_ignores_any_request_body`: the garbage-text case uses an unknown id.** `tests/requests/registrations_write.rs:752-761`. The case still proves there is no body extractor, because a rejection would be 400/415 before the 404. But it does not show a successful cancel with a non-JSON body.

  **Fix:** register again, then cancel that registration with `.text("{not json")` and expect 200.

### MINOR-4: status string literals instead of the enum
`src/views/events.rs:83`, `src/services/admin_users.rs:181`

Both use `"registered"`, while the read service uses `RegistrationStatus::Registered.as_str()`. A typo would compile silently and quietly turn off `online_url` or the count.

**Fix:** use `RegistrationStatus::Registered.as_str()` (or `r.status_enum() == Ok(Registered)`) in both places.

## Notes for WS-D

- #15 and #31 already return one shared 404 body for unknown, foreign and malformed ids, so the D2 BOLA tests can reuse that comparison.
- Attendee email is admin-only at request level. If MINOR-1 is applied, add a service-level assertion too.
- The registration read paths take no locks. No concurrency test is needed for them beyond a smoke test that #31 does not block on a held event row (optional).
