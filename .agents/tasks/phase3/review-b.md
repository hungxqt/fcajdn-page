# Review: Phase 3 WS-B (event write API #26–30), commit `42a3a8e`

**Verdict: CHANGES_REQUESTED** (1 MAJOR, 8 MINOR, 0 BLOCKER)

The service, the lock discipline, the policy ordering, the state machine and EventView are all solid and match the plan and the design. One client-visible contract defect has to be fixed before WS-C builds on this code: the field key for an unknown `location.type`. The rest are minor items, documentation and test gaps.

Reviewer: fresh Opus agent, read-only on source. Inputs: PLAN.md §0/1.5–1.7/2/3 WS-B, SYSTEM_DESIGN 2.4, 5.6, 7.10, 7.10.1, 7.13, 8.1 (+ the rule paragraph at line 1779), 8.6–8.6.7, 9.4, 12.2, 15.3, 15.4 (TC-SPK-CON-01), the `## ws-B` notes, HANDOFF §2.3.

---

## Evidence

### 1. Transactions and locks: PASS
- Every write opens `begin_locking_tx` (`SET LOCAL lock_timeout = '3s'`, `src/services/mod.rs:19`):
  - `create`: `src/services/events.rs:301`
  - `update`: `:397`
  - `delete`: `:513`
  - `publish_in_tx`: `:550`
  - `cancel`: `:615`
- Every early `return Err` drops the tx, so it rolls back. Publishing an already-published event and cancelling an already-cancelled one also return without committing. Nothing was written in either case, so that is fine.
- **Lock order.** `lock_and_guard` (`:220-265`) takes the event `FOR UPDATE` first (`find_by_pid_for_update` → `lock_exclusive`). It then takes one `find_by_ids_for_share` call over {actor, event.speaker_id, requested speaker}, which sorts, dedups, uses `ORDER BY id` and `lock_shared` (`src/models/users.rs:175-191`).
- `create` locks only `users` (`:310`), and the policy runs after that lock.
- The pid→id lookup of a requested speaker (`resolve_speaker`, `:191`) is an unlocked plain SELECT. Role and status are always read from the locked copy (`locked(&rows, id)`). This is correct.
- **Policy on locked rows.**
  - The actor's role and status come from `actor_row` (`:240-247`, `:311-315`), never from `Actor.role`.
  - Speaker eligibility on publish and reassign is read from the locked rows (`:423-426`, `:566-569`).
- **E1 split.** `publish` = `publish_in_tx` + `after_publish_commit` (no-op, with the Phase 5 comment) (`:532-541`), plus a Phase 5 marker inside the tx (`:595`).
- No outbox, no `perform_later` and no network calls anywhere in WS-B.
- Write responses read the speaker and profile after commit (`speaker_of`, on `ctx.db`), outside any tx. This is an acceptable, documented deviation.

### 2. Policy ordering (E10): PASS
- `lock_and_guard` decides 404 (not viewable), then 403 (viewable but not manageable), before any state, validation, speaker or capacity rule.
- In `update`, a non-admin sending the `speaker_id` key gives 403 (`:400`), and that is checked before the 409 state check (`:403`). The test at `tests/requests/events_write.rs:756-760` pins "403 wins over the cancelled state".

**Deviation 1 (an ex-speaker on their own draft gets 403, not 404): ACCEPTED.**
- Design 8.6.6 lists "403 / 404 … kể cả khi quyền Speaker bị thu hồi đồng thời và commit trước (7.10.1)".
- 7.10.1 says "Policy từ chối, publish trả `403 forbidden`".
- TC-SPK-CON-01(a) sets up a **draft** and expects **403**.
- A literal E10 reading would give 404 here and contradict all three, so the worker's reading is the one the design requires.
- **No leak.** The exception needs `event.speaker_id == Some(actor.id)` on the locked row (`:249`). Only the user recorded as the draft's speaker can get the 403. Every other non-manager, any role, still gets the 404 body that an unknown id gets.
- **Residual: the read side differs.** The same ex-speaker will get 404 on `GET` (WS-C, E2). This is defensible, since GET has no concurrent-revoke race and the user is not an Owner. Design 7.10 should state it, though. See MINOR-4.

**Deviation 2 (DTO validation 400 before 404/403): ACCEPTED.**
- `ValidJson` rejects a bad body without looking at the event. An invalid body gets the same 400 for an unknown id, a malformed id, a foreign draft and the actor's own event, so it is not an existence oracle.
- Everything that depends on the event runs after the guard: time rules, location-required checks, speaker rules, capacity and state.
- The behaviour is not pinned by a test (MINOR-9b).

### 3. State rules: PASS
| Rule | Code | Test |
|---|---|---|
| PATCH draft: all fields; published: everything; speaker cannot touch `speaker_id` (403 even for own pid or `null`) | `:400-429` | `:788`, `:844`, `:877` |
| PATCH cancelled/completed → 409 `{from, to: from}` | `:403-405` | `:987` |
| `capacity < registered_count` → 409 `capacity_below_registrations` (equal passes) | `:431-436` | `:958` |
| DELETE draft only, otherwise 409 `{from, to: "deleted"}`; hard delete, then 404 | `:515-518` | `:1271` |
| Publish: published → unchanged 200; cancelled/completed → 409 `{from, to:"published"}`; `speaker_required`; `speaker_not_eligible` on the locked row; `starts_in_past`; `registration_closes_in_past` | `:552-593` | `:1311`, `:1340`, `:1363`, `:1410` |
| Cancel: cancelled → unchanged 200 (new reason ignored); draft/completed → 409 `{from, to:"cancelled"}`; sets `cancelled_at`, `cancellation_reason` | `:617-627` | `:1455` |

- Status transitions satisfy `ck_events_status_timestamps` and `ck_events_speaker_required`. I checked the live constraint definitions in `event_platform_test`.

### 4. E7 / E8 / E9: PASS (with MINOR-7, MINOR-8)
- **`double_option`** (`src/extractors/valid_json.rs`): absent → `None`, `null` → `Some(None)`, value → `Some(Some(v))`.
- **`present` / `trimmed_present`:** `null` is a serde error, so `invalid_request`.
- Unit tests prove that the validator runs on the inner value only when it is present. The request test `:1100` covers every non-nullable key sent as `null` giving `invalid_request`, and nullable deadlines being cleared individually.
- **Merged times (`:439-474`).** `ends_at > starts_at` and both deadlines `<= starts_at` are checked on merged values. `starts_at > now` is checked only when `starts_at` is in the patch. Test `:1010` covers all six permutations and that rejected patches leave the row unchanged.
- Editing only the description of a running published event (start in the past, registration already closed) → 200 (`:1226`).
- **`speaker_id` (E9):**
  - Create, as a speaker: omitted or own pid → self; anything else → 403, including an unknown or malformed pid (`:329-334`, TC-AZ-06).
  - Create, as an admin: optional; ineligible, unknown or malformed → `speaker_not_eligible`.
  - PATCH, as an admin: reassign on draft or published; `null` on published → 400 `speaker_required`; `null` on draft clears it.
  - A malformed pid is never echoed: the message is constant, and the test asserts the body does not contain the pid (`:590`).

### 5. Validation codes: one MAJOR, rest acceptable
- **Deviation 3, unknown `location.type` reported under `kind`: BUG, MAJOR-1** (below).
- A missing or `null` `location.type` → `invalid_request`. This is **consistent** with the app-wide rule ("thiếu trường bắt buộc hoặc … `null` trả `400 invalid_request`", design line 1779, HANDOFF §2.3).
- **Deviation 4:**
  - Fractional or string `capacity` → `invalid_request` is consistent with 12.2 ("sai kiểu").
  - A malformed RFC 3339 string → `invalid_request` follows E5 (deserialize into `DateTime<FixedOffset>`). It contradicts the letter of design line 1779 ("giá trị có nhưng … sai định dạng trả `validation_failed`"). See MINOR-3.
- **Deviation 5, non-applicable location fields still validated:** contradicts 8.6.3 "được bỏ qua". See MINOR-2.
- **Deviation 6, malformed `speaker_id` = unknown:** correct, and never echoed.
- **Deviation 7, `capacity` as `i64`:** correct. 0, −5 and 100001 give `range`; only non-integers give `invalid_request`. `capacity_i32` cannot fail after the range check.
- Codes match PLAN 1.3:
  - `after_starts_at`, `deadline_after_start`, `starts_in_past`, `registration_closes_in_past`
  - `speaker_required`, `speaker_not_eligible`
  - `invalid_timezone`, `https_required`, `required_for_location_type`
  - plus validator `length` / `range` / `url`

### 6. EventView: PASS
- The top-level key set equals the 8.6 example exactly (sorted-keys assertion at `:191-216`).
- The nested objects match too: `location {type, venue_name, venue_address, online_url}`, `speaker {id, name, headline}` and `viewer {registration_id, registration_status, can_manage}`.
- `Option` fields serialize as `null`, never omitted. Timestamps go through `rfc3339` (UTC, `Secs`, `Z`).
- `seats_remaining = capacity - registered_count`.
- `viewer` is `None` for a guest. `online_url` is filtered by `can_view_online_url(can_manage)` and is `null` for `Some(false)` and `None`.
- There are no numeric ids, no `created_by`, no emails, no `completed_at` (it is not in 8.6, so leaving it out is correct), and no secrets.
- `201` returns a `Location: /api/v1/events/{pid}` header, and `DELETE` returns `204` with an empty body (both tested).

### 7. Tests: GOOD coverage, gaps in MINOR-9
- All of PLAN B3 is covered: TC-AZ-01, 02, 03, 04 (PATCH/publish/cancel/DELETE → 403 with the row unchanged; draft → 404), TC-AZ-06, TC-PUB-01 (3×, `published_at` unchanged in both the body and the DB) and TC-PUB-03.
- DB state is asserted after every write, and rejected requests compare the full row with the snapshot taken before.
- Error codes and `{from, to}` are pinned.
- **Run (reviewer, one run of `cargo test --workspace` on `42a3a8e`):** unit 58 passed, integration 212 passed, 0 failed (integration 156.5 s). This matches the worker's report.

### 8. Hygiene: PASS (with MINOR-5, MINOR-6)
- `git ls-files --eol`: every touched file is `i/lf w/lf`.
- `git diff --stat aaff3fb 42a3a8e`: 2,816 insertions, 1 deletion. The only modified line in an existing file is the `pub` on `https_required`.
- There is no generator test stub (`tests/requests/events.rs` is absent), the routes are wired in `src/app.rs`, and the `cargo loco routes` output in the notes shows #26–30.
- No read endpoints: `routes()` registers only POST, PATCH, DELETE and the two POST actions.
- File ownership: WS-B files plus an additive `tests/support` helper. `speaker_applications.rs` changed by one word, which the notes call out.

---

## Findings

### MAJOR-1: an unknown `location.type` is reported as `errors.kind`, a key that matches no request field
- **Where:** `src/controllers/events.rs:61-63` (`#[serde(rename = "type")] #[validate(custom(function = "location_type_rule"))] pub kind: String`), pinned by `tests/requests/events_write.rs:389`.
- **What happens:**
  - `validator_derive` 0.20.1 ignores `#[serde(rename)]` (no serde handling in its source).
  - `collect_validation_errors` flattens nested errors to the leaf Rust field name.
  - The response is therefore `{"error":"validation_failed","errors":{"kind":[{"code":"invalid_location_type",…}]}}`.
- **Why it matters:**
  - Design 8.1 defines `errors` as per-field detail, and HANDOFF §2.3 says nested errors use the leaf (or parent) field name. The leaf in the JSON is `type`.
  - The sibling location errors already use their JSON leaf names (`venue_name`, `online_url`).
  - A client mapping errors to form fields cannot map `kind`. Fixing this after WS-C/WS-D and a frontend depend on it would be a breaking change.
- **Fix:**
  1. Drop `#[validate(custom(function = "location_type_rule"))]` from `kind`.
  2. In `LocationParams::into_input` (`src/controllers/events.rs:81-89`), map a `LocationType::from_str` failure to `AppError::validation("type", "invalid_location_type", "Loại địa điểm phải là in_person, online hoặc hybrid.")`. Keep the leaf convention: `type`, the same style as `venue_name`.
  3. Change the test case at `:389` to `"type"`, and add the same case for PATCH.

  Alternatively, report it under `location` to match the parent-name option of the convention. Choose one and record it in the notes. `type` is the more consistent choice.

### MINOR-2: fields that don't apply to the location type are validated before being discarded
- **Where:** `src/controllers/events.rs:64-76` together with `LocationInput::normalized` (`src/services/events.rs:40-50`).
- **What happens:** `{"type":"in_person","venue_name":"V","online_url":"http://x"}` → 400 `https_required`. Design 8.6.3 says fields that don't apply to the type "được bỏ qua và lưu NULL". Deviation 5 is acknowledged but not settled.
- **Fix, one of:**
  - (a) Normalize before validating: deserialize through a raw struct with `#[serde(try_from = …)]`/`from` that drops the non-applicable fields, then validate. Or move the https, url and length checks for `online_url`/`venue_*` into `check_location` after `normalized()`.
  - (b) Keep the behaviour and record it as a decision in design 18.x during integration.

### MINOR-3: a malformed RFC 3339 value gives `invalid_request`, but design line 1779 says a wrongly formatted value gives `validation_failed`
- **Where:** `src/controllers/events.rs:106-118`, `:137-153`.
- **What happens:** E5 implies the serde path, so the plan and the design disagree here. The test at `:440-445` pins the current behaviour.
- **Fix:** At integration, record in design 8.6.3 or 18.x that unparseable datetimes count as "sai kiểu" (`invalid_request`). Otherwise, parse into `String` with a validator code such as `invalid_datetime`. Either is fine; don't leave it ambiguous.

### MINOR-4: the 403 exception for an ex-speaker on their own draft is not in the design
- **Where:** `src/services/events.rs:249-252`.
- **What happens:** The behaviour is correct (see §2), but 7.10 says "không có quyền xem → 404" with no exception, and the read path will return 404.
- **Fix:** At integration, add one sentence to 7.10/7.10.1: "Write endpoints return 403 (not 404) when the actor is still `events.speaker_id` but has lost the speaker role; GET returns 404." Have WS-C confirm the GET side in its notes.

### MINOR-5: doc comment displaced in `valid_json.rs`
- **Where:** `src/extractors/valid_json.rs:137-142` and `:171`.
- **What happens:** The new helpers were inserted between `normalized_email`'s doc comment and its `fn`. Rustdoc now gives `trimmed_nonempty_opt` the text "trim and lowercase an email address… # Errors…", and `normalized_email` has no docs.
- **Fix:** Move the four `///` lines (`:137-140`) back directly above `pub fn normalized_email`. Give the new pub helpers (`trimmed_nonempty_opt`, `present`, `trimmed_present`, `double_option`) their own `# Errors` section, as the existing helpers have.

### MINOR-6: duplicated helpers left behind
- **Where:**
  - `trimmed_nonempty_opt` is still privately copied at `src/controllers/speaker_applications.rs:74`.
  - `rfc3339` is still privately copied at `src/views/admin.rs:8` and `src/views/speakers.rs:11`, now that `views::common::rfc3339` exists.
- **Fix:** Point those files at the shared helpers in a WS-D cleanup commit. They are outside WS-B ownership, which is why they were left alone.

### MINOR-7: PATCH `speaker_id` is not trimmed, unlike create
- **Where:** `src/controllers/events.rs:154-155` (plain `double_option` over `String`) compared with `:119-120` (`trimmed_nonempty_opt`).
- **What happens:** `" <pid> "` is accepted on create but gives `speaker_not_eligible` on PATCH.
- **Fix:** Add a `trimmed_double_option` helper, or trim in the controller before building `EventPatch`.

### MINOR-8: resending an unchanged `starts_at` on a running event fails
- **Where:** `src/services/events.rs:459`.
- **What happens:** A PATCH that includes `starts_at` equal to the stored value of an event that has already started gives 400 `starts_in_past`. A "send the whole form" client therefore can't edit the description of a running event, which E8 says must not fail. This follows the letter of E8 ("when `starts_at` is part of the patch"). Design 8.6.4 talks about *changing* (đổi) the times.
- **Fix:** Check `patch.starts_at.is_some_and(|s| s != stored_starts_at && s <= now)`, and add a test for it.

### MINOR-9: test gaps (non-blocking; WS-D can absorb them)
- (a) No PATCH case for `invalid_location_type`, which matters once MAJOR-1 is fixed.
- (b) Deviation 2 is unpinned: an invalid body on a foreign draft should give a 400 identical to the one for an unknown id. Belongs in `tests/security/events.rs`.
- (c) No admin PATCH, cancel or reassign on a *published* event whose speaker was revoked. 7.10.1: "Chỉ Admin sửa, gán speaker khác, hủy được". `admin_manages_any_event` only uses an active speaker.
- (d) No ex-speaker publish of an already-*published* event (it should give 403, not an idempotent 200), and no ex-speaker cancel.
- (e) `invalid_timezone` with a value longer than 64 characters.
- Nit: an empty PATCH `{}` rewrites every column and bumps `updated_at`. This is harmless, but consider skipping the UPDATE when nothing changed.

---

## Notes for the worker
Only MAJOR-1 must be fixed for approval. Low-cost extras worth doing in the same commit:
- MINOR-5 and MINOR-7, both one-liners.
- MINOR-8.
- MINOR-9(a)–(d).

MINOR-2, -3 and -4 are decisions to record, at integration or in a short note in `verification-notes.md`.

## Re-check by orchestrator (08333c5)

MAJOR-1 fixed: unknown `location.type` reported as `errors.type` / `invalid_location_type` on create and PATCH (src/controllers/events.rs:102), tests updated. MINOR-2,5,6,7,8,9 fixed with tests; MINOR-3 kept as `invalid_request` (serde rule, test pins it; design clarified at integration); MINOR-4 documented in `lock_and_guard`, design 7.10 updated at integration. Gate (worker run): 58 unit + 218 integration passed. Verdict after fixes: APPROVED.
