# Review: Phase 3 WS-C (commit `b8d044b`)

**Verdict: APPROVED** (no BLOCKER or MAJOR findings; 4 MINOR findings).

Scope: the event read API (#24, #25, #17, #42), the public speaker clause (E12) and `managed_event_count` (E13). I checked against PLAN.md sections 0 (E2, E3, E10–E13), 1.5 read side, 1.6, 1.7, 2 and 3 WS-C, and against design 2.3 FR-SPK-08, 2.4 FR-EVT-02/03/09, 7.4 (`OptionalUser`, ~line 1329), 7.13, 8.2 #17/#42, 8.5.2, 8.6, 8.6.1, 8.6.2, 8.8 and 15.3 TC-AZ-05/08.

## Evidence

- `cargo test --workspace` (my rerun): **58 unit + 242 integration passed, 0 failed** (integration finished in 170.76 s). This matches the worker's report.
- `cargo fmt --all -- --check`: clean. I did not rerun clippy. The worker reports it clean and the code compiles warning-free under test.
- **Generated SQL.** A throwaway crate outside the repo replicated `list_rows` with every filter and printed the SQL. I deleted the crate and its `target/debug` artifacts afterwards, and `git status` is unchanged. The output was:
  ```
  ... FROM "events" WHERE "events"."status" = $1 AND "events"."starts_at" >= $2 AND "events"."starts_at" < $3
  AND "events"."location_type" = $4 AND "events"."speaker_id" IN (SELECT "id" FROM "users" WHERE "users"."pid" = $5)
  AND ("events"."title" ILIKE $6 ESCAPE chr(92)) ORDER BY "events"."starts_at" DESC, "events"."id" DESC LIMIT $7 OFFSET $8
  ```
  - Placeholders run sequentially. The hand-written `$1` in the ILIKE fragment is renumbered to `$6`.
  - The reason is in sea-query 1.0.2 `backend/query_builder.rs:473-501`: a numbered `$N` inside `CustomWithExpr` resolves to `values[N-1]` and is rendered through `prepare_expr`, which allocates the next global placeholder.
  - The subquery's unqualified `"id"` resolves to `users`, the innermost scope.
  - The paginator's `COUNT(*)` wrapper re-renders the same AST, so it numbers the same way.
  - `public_list_combines_every_filter` exercises the same combination end to end: q + status + speaker_id + location_type + from + to + sort + page 2.
- `git diff --stat 08333c5 b8d044b`: 18 files, +1950/−81, all within WS-C ownership. No CRLF in any touched file and no whole-file churn.
- **Generator leftovers:** none. `controllers/mod.rs` has the two new modules. The generated stub tests and views are gone. `tests/requests/mod.rs` adds only `events_read`.
- `app.rs`: two `.add_route` lines. `cargo loco routes` in the notes lists all four new routes.

## Checklist

### 1. Visibility
- **#25 draft gate.** Implemented at `src/services/events.rs` `get_for_viewer`.
  - `can_manage` = `policies::can_manage_event(a.id, a.role, a.status, event.speaker_id)`.
  - The `Actor` comes from `CurrentUser`, which reloads the user row by pid on every request (`JWTWithUser`) and checks `tv`. Role and status are therefore current (E2).
  - Then `can_view_event(status, can_manage)`, else `NotFound`.
- **Ex-speaker on their own draft:** 404, and `can_manage: false` on their published event. Covered by `an_ex_speaker_cannot_read_their_own_draft`.
- **404 body:** identical to an unknown id (asserted with `assert_eq!(hidden, unknown)`). A malformed id is also `not_found` (`parse_pid`).
- **`viewer`:** `null` for guests. For signed-in users it is `{registration_id: null, registration_status: null, can_manage}` (E3). Tested for guest, user, other speaker, owner and admin.
- **`online_url` (TC-AZ-08):** gated by `viewer_can_manage.is_some_and(can_view_online_url)`. Tested for all five viewer kinds, including that no `meet.example.com` substring leaks.
- **Bad `Authorization`:** `OptionalUser` treats only a missing header as a guest. Any present header goes through `CurrentUser`, so `garbage` gives 401 (tested), matching design 7.4.
- **Public lists never include drafts.**
  - `EventFilter::parse(Public, …)` maps `None` to `Published` and `Draft` to `invalid_status`. Status parsing is case-sensitive, so `DRAFT` is also 400 (tested).
  - `list_public` re-checks `None | Draft` (`events.rs:918`), so a hand-built filter cannot reach `list_rows` without a status.
  - `list_rows` always emits `status = $n`, and the other filters are AND-ed. No combination widens the list: no status + `speaker_id`, `from` in the past, `q`, or `location_type`.
  - Duplicate `status` keys are rejected by serde (duplicate field) or resolve to one value that is then validated.

### 2. Lists (E11)
- **Defaults.** The public list defaults to `published` and sets `from = now` only when the status is published (cancelled/completed get no `from`; tested). `/me` and `/admin` use `ListScope::Own` with no defaults.
- **Boundaries.** `from` uses `>=` and `to` uses `<`, both on `starts_at`. Tested at the exact boundaries and with a `+07:00` offset.
- **`speaker_id`.**
  - An unknown UUID, or a user with no events, returns an empty list with 200 and `total_items: 0`.
  - Malformed values (`nope`, `1`, empty) return 400 `invalid_speaker_id`.
  - The filter is one subquery, so there is no extra round-trip.
- **`q`.** Trimmed and validated at 2–100 chars (`length`). The pattern goes through `ilike_pattern`; the SQL text is constant and the value is bound. Tests cover literal `%`, `_` and `\`, and case-insensitivity.
- **Sort.** Four values. Each has an `id` tiebreak in the same direction, checked with two events at the same `starts_at`. An invalid sort is 400 `invalid_sort`.
- **Pagination.** Meta is checked across pages 1, 3 and past the end. Paging errors return `range`.
- **Summary view.**
  - Keys equal `VIEW_KEYS` minus `description` and `viewer` (asserted).
  - `online_url` is a hard-coded `None`. It is checked for guest, owner and admin, and in `/me` on an online draft.
- **No N+1.**
  - `load_speakers` (`events.rs:812`) makes two `IN` queries.
  - `speakers.get(&id).cloned()` (`events.rs:902`) is correct for several events sharing a speaker.
  - The inner `profiles.remove(&u.id)` is safe because the user ids are de-duplicated, so each profile is taken once.
  - The regression is covered by `public_list_loads_speaker_cards_for_the_whole_page`.

### 3. `/me/events`
- FR-EVT-09 (actor Speaker) and 8.2 #17 (permission Speaker) both say speaker only.
- `list_mine` returns 403 unless `actor.role == Speaker`, including for admins (tested). A guest gets 401, and a role revoked by SQL gets 403.
- It filters `speaker_id = actor.id` and includes drafts. A foreign `speaker_id` param is AND-ed, so it cannot widen the list (tested).

### 4. `/admin/events`
`RequireAdmin` plus a service check (`actor.is_admin()`). It returns every status, foreign drafts and speaker-less drafts (`speaker: null`). User and speaker get 403 and a guest gets 401 (tested).

### 5. E12
- **Visibility rule.** The profile must exist, and then the user must be `role == speaker` OR have `has_non_draft_event`. That helper checks `speaker_id = user` and `status <> 'draft'`.
- **`is_active_speaker`** = `role == "speaker"`.
- **Tests:**
  - an active speaker with no events gets 200 (true);
  - a revoked speaker gets 404 with no events and 404 with only a draft;
  - published, cancelled and completed events each give 200 (false);
  - an event they created but someone else speaks at does not count;
  - a user without a profile gets 404.
- **Suspended speaker:** see MINOR-1.

### 6. E13
`managed_event_count` = `COUNT(*) WHERE speaker_id = user`, any status, and it appears in `AdminUserDetailView` only. The test covers:
- 0 → 4 across the four statuses;
- events created by the user for another speaker, and speaker-less events, are not counted;
- the count stays after revoke;
- the list and the suspend response do not carry it.

### 7. Views
- `event_view_has_the_documented_shape` asserts the exact 20 keys of the 8.6 example, the location and speaker sub-keys, nulls present, the `Z` suffix on all timestamps, and no `speaker_id`, `created_by`, `"pid"` or email.
- `SpeakerBrief.headline` is null without a profile, and `speaker` is null without a speaker (tested).

### 8. Tests
- **PLAN C2 is fully covered:** TC-AZ-05, TC-AZ-08, every public-list bullet, `/me`, `/admin`, E12, E13, and the shape test.
- **Error codes are pinned:** `not_found`, `forbidden`, `unauthorized`, `validation_failed` with `invalid_status`, `invalid_datetime`, `invalid_location_type`, `invalid_speaker_id`, `invalid_sort`, `length` and `range`.
- **Moved helpers:** `insert_event` and `row` moved verbatim to `tests/support/mod.rs` with the same signatures. The old `row` was `maybe_row(..).expect(..)`; the new one is the same query with `.unwrap().expect("event exists")`, so behaviour is equal. `make_speaker` only lost a now-redundant local `use`, and its signature is unchanged. All `events_write` tests pass.

### 9. Hygiene
- LF endings and a minimal diff. Files are within WS-C ownership; `tests/support` was only added to.
- The `app.rs` wiring is clean. No new crates.
- It follows the HANDOFF §2.3 conventions:
  - `fetch_page`;
  - the constant-SQL ILIKE;
  - no prelude glob in `events.rs` because of `#[validate(nested)]`;
  - generated controllers with the stubs removed.

## Findings

| # | Severity | File:line | Finding | Fix |
|---|---|---|---|---|
| 1 | MINOR | `src/services/speakers.rs:300`, `src/views/speakers.rs:136` | A **suspended** user with `role = speaker` still has a public profile, with `is_active_speaker: true`. FR-SPK-08 / 8.5.2 / E12 only speak of role ("hiện là speaker") and do not mention account status. The behaviour is unchanged from Phase 2 and is defensible, but it is undocumented. Hiding the profile would also be reasonable, because a suspended speaker cannot manage events (E2). | Record the decision in REPORT/HANDOFF at integration. Either keep it (role-only, as E12 states) or make `is_active_speaker = role == speaker && status == active` and keep the profile visible. A design clarification line in 8.5.2 is the cleanest option. No code change is required for approval. |
| 2 | MINOR | `src/services/events.rs:887-895` | `sort=published_at` / `-published_at` on `/me` and `/admin` includes drafts, whose `published_at` is NULL. Postgres puts NULLs last for ASC and **first** for DESC, so `-published_at` leads with drafts. This is unspecified in 8.6.1 and harmless, but surprising. | Either document it, or add an explicit `NULLS LAST` for both directions, e.g. `order_by_with_nulls(EventColumn::PublishedAt, Order::Desc, NullOrdering::Last)`, and pin it with a test. |
| 3 | MINOR | `src/services/speakers.rs:268-278` | `has_non_draft_event` selects a full `events` row (all columns, including `description`, up to 20 000 chars) just to test existence. | Use `.select_only().column(Column::Id).into_tuple::<i64>().one(db)`, or `PaginatorTrait::count` with a `LIMIT 1` / `EXISTS` query. This is cosmetic and only matters for performance. |
| 4 | MINOR | `tests/requests/events_read.rs` (no test) | The no-N+1 property holds by construction (two batch queries), but no test asserts it. A later refactor that loads per row would pass every test. | Optional: WS-D could add a query-count assertion with a page of 3+ events and distinct speakers, or a unit-level test around `load_speakers`. The worker's notes already flag this. |

No BLOCKER or MAJOR findings.
