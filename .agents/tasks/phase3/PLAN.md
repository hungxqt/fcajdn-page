# Phase 3 Implementation Plan: Event Management

Source of truth: `docs/SYSTEM_DESIGN.md` v1.2. Read before editing:
- **Events:** 2.4 (2.4.1, 2.4.2, FR-EVT-01..10, the "Owner" definition at ~line 291) and 6.6 (events table).
- **Locking:** 5.6 (transaction boundaries, global lock order, plus the Phase 2 paragraph).
- **Authorization:** 7.10 (policies), 7.10.1 (race with revoke), 7.13 (matrix).
- **API:** 8.1 (conventions and the 8.5.3 rule paragraph) and 8.6 (EventView, 8.6.1–8.6.7; **8.6.8 / #31 is Phase 4**).
- **Workflows:** 9.4 (sequence; the outbox part is Phase 5) and 9.8.
- **Background jobs and config:** 10.1 (`complete_past_events` row), 13.4 (scheduler block), Q21 (`chrono-tz` accepted), Q22.
- **Errors:** 12.2.
- **Tests:** 15.3 (TC-AZ-01..06, 08; TC-PUB-01, 03), 15.4.1 (TC-SPK-CON-01, TC-PUB-CON-01).
- **Roadmap and DDL:** 16 (Phase 3), 19.2 (events DDL ~line 4372).

Also read `AGENTS.md`, `.claude/skills/loco/SKILL.md` and `doctrine.md`, `.agents/HANDOFF.md` §2.3 ("Conventions established"), and `.agents/tasks/phase2/REPORT.md`. The Phase 2 code is the style reference:
- `src/services/speakers.rs`, `src/services/admin_users.rs`
- `src/extractors/{listing,valid_json,current_user}.rs`
- `src/views/{common,speakers,admin}.rs`
- `src/authz/policies.rs`
- `tests/services/speaker_concurrency.rs`

Paths: `<root>` = `C:/cmd-folder/fcaj-sharing/web-source`. PowerShell 7 + Bash. Give cargo commands a timeout ≥ 1 200 000 ms. Run sequentially: **WS-A → review → WS-B → review → WS-C → review → WS-D → review → integration**. One shared test DB, so never overlap `cargo test` runs. The dev server is stopped; do not start it.

---

## 0. Decisions for this phase

| # | Decision |
|---|---|
| E1 | **Publish without outbox.** Phase 3 publish = state change only. Structure it like design 5.6: `events::publish_in_tx(...)` does the transaction and returns the event; the public `events::publish` calls it, then a no-op `after_publish_commit(ctx, &event)` with a `// Phase 5: enqueue OutboxDispatchWorker` comment. No `outbox_events` table yet. |
| E2 | **Owner (design 2.4 ~line 291):** `events.speaker_id = actor.id` **and** the actor is currently `role = speaker` and `active`, both read on the locked `users` row. `created_by` is audit only. Admin manages every event. |
| E3 | **Phase 4 parts are null.** The registration parts of `viewer` (`registration_id`, `registration_status`) are `null` in Phase 3 (`// Phase 4:` comment). `can_view_online_url` = `can_manage_event` for now; Phase 4 adds "has a registered registration". #31 and #32 are Phase 4. |
| E4 | **Timezone:** validated as an IANA name with the `chrono-tz` crate (design Q21 says accept the crate). Default `UTC`. |
| E5 | **Time inputs:** RFC 3339 with any offset, stored and returned as UTC with a `Z` suffix (8.1). Deserialize into `DateTime<FixedOffset>` and convert. |
| E6 | **Location.** Requests use a nested `location {type, venue_name, venue_address, online_url}`. Fields that don't apply to the `type` are stored as NULL (8.6.3). In PATCH, `location`, when present, replaces the whole location object (no partial merge inside it). |
| E7 | **PATCH semantics.** Absent field = unchanged. Explicit `null` clears a nullable field (`registration_closes_at`, `cancellation_deadline`, admin `speaker_id` on a **draft** only). Implement absent-vs-null with `Option<Option<T>>` and a small `double_option` deserializer helper in `src/extractors/valid_json.rs`; no new crate. Non-nullable fields sent as `null` → `400 invalid_request` (the app-wide missing/null rule). |
| E8 | **Time rules.** On create, and on PATCH when `starts_at` is part of the patch: `starts_at > now`. Always, on the merged values: `ends_at > starts_at`, and the deadlines (when set) `<= starts_at`. On publish: `starts_at > now` (code `starts_in_past`) and `registration_closes_at` (when set) `> now` (code `registration_closes_in_past`). Editing only the description of a running published event must not fail. |
| E9 | **`speaker_id` in requests is a user pid.** Unknown pid, or a user who is not `role=speaker` + `active` → `400 validation_failed`, field `speaker_id`, code `speaker_not_eligible`.<br>On create, a speaker may omit it or send their own pid; any other pid → `403 forbidden` (TC-AZ-06).<br>On PATCH, a speaker sending the `speaker_id` key at all → `403 forbidden` (8.6.4).<br>Admin: optional on create (draft without speaker allowed); can change it on draft and published; can set `null` only on draft.<br>Publish without a speaker → `validation_failed`, `speaker_id: speaker_required`. |
| E10 | **BOLA (7.10).** A write on an event the actor may not **view** (another user's draft) → `404`. A write on an event the actor can view but not manage → `403`. Policy checks run after the locks, on locked values, before any state check: 404/403 come before 409/400. |
| E11 | **List endpoints (8.6.1).**<br>#24 `GET /events`: `status` ∈ {published (default), completed, cancelled}; `draft` → `validation_failed`. `from`/`to` filter `starts_at` (`from` inclusive, `to` exclusive); `from` defaults to now only when status = published. `location_type`, `speaker_id` (a valid UUID that matches nobody → empty list; malformed → `validation_failed`), `q` 2–100 on title (reuse `ilike_pattern` and the constant-SQL ILIKE pattern from `admin_users`), `sort` ∈ {starts_at (default), -starts_at, published_at, -published_at} with an `id` tiebreak, pagination.<br>#17 `/me/events` (role = speaker, else 403; `speaker_id = actor`) and #42 `/admin/events` take the same params, plus `status=draft`, with no default status filter and no default `from`.<br>Lists return the summary view (no `description`, no `viewer`). |
| E12 | **Public speaker profile, Phase 3 clause (FR-SPK-08).** `GET /speakers/{user_id}` returns 200 when a profile exists **and** (the user is currently a speaker **or** is `speaker_id` of at least one event not in `draft`). `is_active_speaker` = currently `role = speaker`. Replace the `// Phase 3:` marker in `src/services/speakers.rs`. |
| E13 | **`GET /admin/users/{id}`** gains `managed_event_count` (events where `speaker_id` = user, any status). The registration count stays Phase 4. The list view does not get it. |
| E14 | **`complete_past_events`.** A Loco task: one `UPDATE events SET status='completed', completed_at=now(), updated_at=now() WHERE status='published' AND ends_at < now()`. It logs the count.<br>Add a `scheduler:` block to `config/development.yaml` and `config/production.yaml` with only this job, `run every 10 minutes` (design 13.4). Verify with `cargo loco scheduler --list` (or the 1.3.1 equivalent; check `src/cli.rs`) and record the result as the scheduler part of V8 in the notes.<br>Do not change how the dev server is started; the scheduler runs via `start --all` or `cargo loco scheduler`. Record which. |
| E15 | Commits are local only, prefixed `phase3 ws-X: …`. Stage files by name, use LF line endings, and end each message with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`. Never push or touch git config. |

---

## 1. Contract

### 1.1 Schema (WS-A)

`migration/src/m20261220_000001_events.rs`: the 19.2 `events` DDL exactly (every constraint and index name), raw SQL, with a `down`. `App::truncate` order: `events` before `speaker_profiles`, `speaker_applications` and `users`. Regenerate the entities with `cargo loco db entities`.

### 1.2 Model `src/models/events.rs` (WS-A)

- `before_save`: set `pid` on insert and `updated_at` on update.
- `EventStatus` (`draft|published|cancelled|completed`) and `LocationType` (`in_person|online|hybrid`) enums with `as_str`/`FromStr`.
- `find_by_pid_for_update(tx, Uuid) -> Option<Model>`.
- `users::Model::find_by_ids_for_share(tx, &[i64]) -> Vec<Model>`: dedups, `ORDER BY id`, `FOR SHARE` (`lock_shared()`). Lock order: events → users ascending (5.6).

### 1.3 Errors (WS-A)

`AppError::CapacityBelowRegistrations` → 409 `capacity_below_registrations`. Reuse `InvalidStateTransition { from, to }`. Field-level codes come from `AppError::validation` or `ValidationFailed` JSON:
- `speaker_not_eligible`, `speaker_required`
- `starts_in_past`, `registration_closes_in_past`
- `after_starts_at` (for `ends_at`), `deadline_after_start`
- `invalid_timezone`, `https_required`, `required_for_location_type`

### 1.4 Policies, added to `src/authz/policies.rs` (WS-A), pure and unit-tested

```rust
pub fn can_create_event(role: Role, status: AccountStatus) -> bool;            // active && role ∈ {speaker, admin}
pub fn can_manage_event(actor_id: i64, actor_role: Role, actor_status: AccountStatus, event_speaker_id: Option<i64>) -> bool;
    // active && (admin || (speaker && event_speaker_id == Some(actor_id)))
pub fn can_view_event(event_status: EventStatusLike, can_manage: bool) -> bool; // status != draft || can_manage
pub fn can_view_online_url(can_manage: bool /*, Phase 4: has_registration */) -> bool;
pub fn can_assign_speaker(role: Role) -> bool;                                  // admin
pub fn is_eligible_speaker(role: Role, status: AccountStatus) -> bool;          // speaker && active
```

`can_view_event` may take `&str` or the `EventStatus` enum, but keep `authz` free of DB access (it may import the model enum).

### 1.5 Service `src/services/events.rs`

Write side (WS-B):

```rust
pub async fn create(ctx, actor: &Actor, p: NewEvent) -> Result<events::Model, AppError>;
pub async fn update(ctx, actor, pid: &str, patch: EventPatch) -> Result<events::Model, AppError>;
pub async fn delete(ctx, actor, pid) -> Result<(), AppError>;
pub async fn publish(ctx, actor, pid) -> Result<events::Model, AppError>;           // publish_in_tx + after_publish_commit (E1)
pub async fn publish_in_tx(ctx, actor, pid) -> Result<events::Model, AppError>;
pub async fn cancel(ctx, actor, pid, reason: String) -> Result<events::Model, AppError>;
```

- **create:** `begin_locking_tx` → `users` FOR SHARE on {actor, speaker} → `can_create_event` on the locked actor row (else 403) → resolve the speaker per E9 → insert a draft with `created_by = actor`. No outbox.
- **update, delete, publish, cancel:** `begin_locking_tx` → event `FOR UPDATE` by pid (missing or malformed → 404) → `users` FOR SHARE on {actor, event.speaker_id, new speaker if any} → compute `can_manage` from the locked rows → E10 (404/403) → state rules:
  - **update:** draft = all fields; published = everything except the speaker can't touch `speaker_id`; cancelled/completed → `409 invalid_state_transition {from, to: from}`. Capacity below `registered_count` → `409 capacity_below_registrations`. Then E8 on merged values.
  - **delete:** draft only (hard delete, `204`); otherwise `409 invalid_state_transition {from, to: "deleted"}`.
  - **publish:** published → return unchanged (`200`); cancelled/completed → `409 {from, to: "published"}`; draft → speaker required and eligible on the locked row, then E8 publish rules, then `status = published`, `published_at = now`.
  - **cancel:** cancelled → unchanged (`200`); draft or completed → `409 {from, to: "cancelled"}`; published → `cancelled_at = now`, `cancellation_reason`.
- No `perform_later` or network calls inside a transaction.

Read side (WS-C):

```rust
pub async fn get_for_viewer(ctx, viewer: Option<&Actor>, pid) -> Result<EventWithContext, AppError>;
    // non-viewable → 404; returns event + speaker user + speaker profile + can_manage
pub async fn list_public(ctx, filter: EventFilter, page) -> Result<PageResponse<EventSummaryRow>, AppError>;
pub async fn list_mine(ctx, actor, filter, page) -> Result<..., AppError>;    // role != speaker → Forbidden
pub async fn list_admin(ctx, actor, filter, page) -> Result<..., AppError>;
```

Reads take no locks. `can_manage` for the viewer uses the viewer's current DB row (the `CurrentUser` extractor already loaded it). Batch-load speakers and profiles for lists (no N+1, as in the Phase 2 admin list).

### 1.6 Views `src/views/events.rs`

- `EventView` exactly as in 8.6:
  - `location {type, venue_name, venue_address, online_url}`, where `online_url` is null unless `can_view_online_url`;
  - `seats_remaining = capacity - registered_count`;
  - `speaker {id, name, headline} | null`, where `headline` comes from the profile and is null if there is no profile;
  - `viewer {registration_id: null, registration_status: null, can_manage} | null` (null for guests);
  - all timestamps in RFC 3339 `Z`, with nulls present.
- `EventSummaryView` = `EventView` minus `description` and `viewer`. `online_url` is always null in lists.
- WS-B creates `EventView` (needed for write responses: `viewer.can_manage = true` for the actor after a successful write). WS-C adds the summary view.

### 1.7 Routes

| # | Route | Extractor | Success | WS |
|---|---|---|---|---|
| 26 | `POST /api/v1/events` | `CurrentUser` | 201 + `Location` | B |
| 27 | `PATCH /api/v1/events/{event_id}` | `CurrentUser` | 200 | B |
| 28 | `DELETE /api/v1/events/{event_id}` | `CurrentUser` | 204 | B |
| 29 | `POST /api/v1/events/{event_id}/publish` | `CurrentUser` | 200 | B |
| 30 | `POST /api/v1/events/{event_id}/cancel` | `CurrentUser` | 200 | B |
| 24 | `GET /api/v1/events` | none | 200 list | C |
| 25 | `GET /api/v1/events/{event_id}` | `OptionalUser` | 200 / 404 | C |
| 17 | `GET /api/v1/me/events` | `CurrentUser` | 200 / 403 | C |
| 42 | `GET /api/v1/admin/events` | `RequireAdmin` | 200 | C |

Controllers: `src/controllers/events.rs` (#24–30), with #17 in it or in a `me_events.rs`, and #42 in `admin_events.rs`. Generate them with `cargo loco generate controller <name> --auth`, then replace the body and remove the generator stubs. Every route must appear in `cargo loco routes`. Publish takes no body. Cancel uses `ValidJson<CancelParams { reason: 1–1000 }>`.

Request DTO rules (8.6.3):
- `title`: 3–200
- `description`: 1–20000
- `timezone`: IANA
- `location.venue_name` ≤ 200, required for in_person/hybrid
- `location.venue_address` ≤ 500
- `location.online_url`: https only, ≤ 2048, required for online/hybrid
- `capacity`: 1–100000

Trim strings; an empty optional string becomes `None`.

---

## 2. File ownership

| Path | Owner |
|---|---|
| `Cargo.toml` (`chrono-tz`), migration, `src/models/_entities/*`, `src/models/events.rs`, `src/models/users.rs` (new helper), `src/errors.rs`, `src/authz/policies.rs`, `src/app.rs` (truncate, task registration), `src/tasks/complete_past_events.rs`, `config/{development,production}.yaml` (scheduler block only), `tests/models/events.rs`, `tests/tasks/complete_past_events.rs` | A |
| `src/services/events.rs` (write side), `src/views/events.rs` (`EventView`), `src/controllers/events.rs` (#26–30), `double_option` helper, `tests/requests/events_write.rs` | B |
| `src/services/events.rs` (read side, appended), summary view, routes #24, #25, #17, #42, `src/services/speakers.rs` (E12), `src/services/admin_users.rs` + `src/views/admin.rs` (E13), `tests/requests/events_read.rs`, updates to existing speaker/admin tests for E12/E13 | C |
| `tests/services/event_concurrency.rs`, `tests/security/events.rs`, bug fixes listed in the commit | D |
| `tests/support/*` | any WS may **add** helpers (e.g. `create_event(ctx, speaker, status)`, `valid_event_body()`); never change existing signatures |
| `.agents/tasks/phase3/verification-notes.md` | each WS appends `## ws-X` |
| `docs/SYSTEM_DESIGN.md`, `.agents/tasks/phase3/REPORT.md`, `.agents/HANDOFF.md` | integration only |

---

## 3. Workstreams

Gate at the end of every WS: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, all green with the real output recorded. Then append the notes section and make one commit.

### WS-A: schema, model, policies, task

- A1. Add `chrono-tz` to `Cargo.toml`. If it fails to build on msvc, stop and report.
- A2. Migration per 1.1. Round-trip up/down/up on the dev DB. Regenerate the entities. `App::truncate` order.
- A3. Model per 1.2, errors per 1.3, policies per 1.4. The policy unit tests must cover every role × status × ownership combination, and every policy must have tests.
- A4. `complete_past_events` task + registration + scheduler config (E14). The task test checks that published past events become completed with `completed_at` set, and that draft, cancelled, future-published and completed events are untouched. The task is idempotent.
- A5. `tests/models/events.rs`: direct SQL inserts violating each CHECK (`ck_events_status`, `ck_events_location_type`, `ck_events_time_range`, `ck_events_capacity`, `ck_events_registered_count_range`, `ck_events_location_fields` in both branches, `ck_events_deadlines` in both, `ck_events_speaker_required`, `ck_events_status_timestamps` for each status) fail with SQLSTATE `23514` and the exact constraint name. A valid row of each status inserts. The `find_by_ids_for_share` lock is proven with a `FOR UPDATE NOWAIT` from a second connection → `55P03`. The `pid`/`updated_at` hooks are tested.

### WS-B: event write API (#26–30)

- B1. Write-side service per 1.5, `EventView` per 1.6, DTOs, the `double_option` helper (E7).
- B2. Controllers and routes #26–30.
- B3. Request tests, at least the following. Assert DB state each time.
  - **Create:**
    - happy path as speaker (201, `Location`, draft, `speaker` = self, `created_by`);
    - admin with and without `speaker_id`;
    - every validation rule (title/description bounds, timezone, past `starts_at`, `ends_at <= starts_at`, deadlines after start, capacity 0/100001, location rules per type including the https check, fields not applying to the type stored as NULL, offsets converted to UTC);
    - `speaker_not_eligible` (unknown pid, a user, a suspended speaker, an admin).
  - **TC-AZ-01:** a user with a pending application → 403, no row.
  - **TC-AZ-02:** a user with a rejected application → 403.
  - **TC-AZ-03:** revoke the speaker → old token 401; re-login → 403 on create.
  - **TC-AZ-06:** a speaker sending another speaker's id → 403.
  - **TC-AZ-04:** speaker A on B's published event: PATCH, publish, cancel and DELETE all → 403 with data unchanged. On B's draft → 404 (E10).
  - **PATCH:**
    - draft allows all fields;
    - published allows content, time, location, capacity and deadlines;
    - a speaker sending `speaker_id` → 403;
    - admin reassigns the speaker (eligible → 200; ineligible → 400; `null` on published → 400; `null` on draft → 200);
    - capacity below `registered_count` (set by SQL) → 409 `capacity_below_registrations`;
    - cancelled/completed → 409;
    - merged time validation;
    - absent vs `null` semantics;
    - editing only the description of a published event whose `starts_at` is in the past (set by SQL) → 200 (E8).
  - **DELETE:** draft → 204 and the row is gone; published → 409.
  - **Publish:**
    - draft → 200 with `published_at` set;
    - **TC-PUB-01:** publish 3× → all 200, `published_at` unchanged;
    - **TC-PUB-03:** cancelled → 409 `{from: cancelled, to: published}`;
    - no speaker → 400 `speaker_required`;
    - speaker revoked by SQL → 400 `speaker_not_eligible` when an admin publishes, 403 when that speaker publishes;
    - `starts_in_past`, `registration_closes_in_past` (set by SQL).
  - **Cancel:** reason rules (missing/null → `invalid_request`; empty or 1001 → `validation_failed`); published → 200 with fields set; again → 200; draft/completed → 409.
  - A non-UUID id on every route → 404. No token → 401.

### WS-C: event read API (#24, #25, #17, #42), E12, E13

- C1. Read-side service, summary view, controllers and routes.
- C2. Request tests, at least:
  - **TC-AZ-05:** B's draft → 404 for A and for a guest; 200 for B and for an admin.
  - **TC-AZ-08:** an online event's `online_url` is null for a guest and for a non-owner user, and present for the owner and an admin. `viewer` is null for a guest and has `can_manage` true/false correctly.
  - **Public list:**
    - default (published, `starts_at >= now`, sorted by `starts_at`);
    - draft is never listed, even with `status=draft` (→ 400);
    - each filter (`status`, `from`/`to` boundaries, `location_type`, `speaker_id` unknown → empty and malformed → 400, `q` with literal `%`/`_`, case-insensitive);
    - each sort, plus an invalid sort → 400;
    - pagination meta;
    - no `description` or `viewer` in items;
    - `online_url` null.
  - **`/me/events`:** the speaker's events in all statuses including draft; a user → 403.
  - **`/admin/events`:** all events including other people's drafts; non-admin → 403.
  - **E12:** a revoked speaker with a published event → public profile 200 with `is_active_speaker = false`; a revoked speaker with only drafts → 404; an active speaker → 200.
  - **E13:** `managed_event_count` in admin user detail.
  - EventView shape test (field names and nulls equal the 8.6 example keys).

### WS-D: concurrency, security, hardening

- D1. `tests/services/event_concurrency.rs` (the `speaker_concurrency.rs` pattern):
  - **TC-SPK-CON-01:**
    - (a) a test transaction holds the speaker's user row `FOR UPDATE`; publish (via the API or `events::publish`) is blocked (prove it with `pg_blocking_pids`). The test transaction sets `role='user'` and commits → publish returns 403 and the event is still draft.
    - (c) 50 rounds of publish vs revoke-speaker released by a `Barrier` → each round ends either (publish 200 and status published) or (publish 403 and status draft), with role user in both and no 5xx.
    - (b) is already covered in Phase 2.
  - **TC-PUB-CON-01 (event part):** 10 concurrent publishes → all 200 with the same `published_at`, status published.
  - Update vs revoke, create vs revoke, cancel vs publish, update-capacity vs update-capacity (last committed wins, no lost CHECK violations), and admin reassign vs revoke of the new speaker: serialisable end states, no `40P01`.
  - Lock timeout: the event row held `FOR UPDATE` → publish returns 503 with `Retry-After: 1` and no change.
- D2. `tests/security/events.rs`:
  - BOLA (a foreign draft gives a 404 body identical to an unknown id) across GET, PATCH, DELETE, publish and cancel;
  - mass assignment (`status`, `registered_count`, `published_at`, `created_by`, `id` in create/PATCH are ignored);
  - no echo of submitted text in errors;
  - no secrets or numeric ids in `EventView`/summary;
  - `online_url` never leaks in lists.
- D3. Fix the bugs found. Run the full suite 3× in a row and record the results.

### Integration (orchestrator)

- Gate; `cargo loco routes` vs 8.2 (Haiku); a live smoke test (speaker creates → publishes → guest lists and sees no `online_url` → admin cancels; revoke → publish 403); the `complete_past_events` task run on the dev DB.
- Design doc: 0.6 Phase 3 results, 16 status, and any discrepancy in 18.3/18.2. Then REPORT.md, HANDOFF.md, a commit, and a server restart.

---

## 4. Review protocol

Same as Phase 2 (`.agents/tasks/phase2/PLAN.md` §4). The reviewer is a fresh Opus agent, read-only on source. It writes `review-X.md` and `review-X.json` here. BLOCKER or MAJOR findings go back to the worker.
