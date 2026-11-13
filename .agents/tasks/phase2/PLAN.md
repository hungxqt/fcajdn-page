# Phase 2 Implementation Plan: Speaker Management

Source of truth: `docs/SYSTEM_DESIGN.md` v1.2. Sections every worker reads before editing: 2.2, 2.3, 2.7, 5.6, 6.4, 6.5, 6.12, 7.8–7.13, 8.1 (pagination, filtering, errors, idempotency), 8.2 (#18–23, #33–41), 8.5, 8.8 (first five rows), 9.3, 12.2, 15.3 (TC-SPK-01/02, TC-AZ-09), 15.4.1 TC-SPK-CON-01, 16 (Phase 2), 19.2 (speaker DDL), 19.3 (third query). Also read `AGENTS.md`, `.claude/skills/loco/SKILL.md`, `.claude/skills/loco/doctrine.md`, and the Phase 1 code this plan names.

Paths: repo root `C:/cmd-folder/fcaj-sharing/web-source` (`<root>`). Shell: PowerShell 7 (Bash also available). Give `cargo build/test/clippy` a timeout of at least 1 200 000 ms; the integration binary takes ~90 s+ to run.

Execution order is fixed and sequential in one working tree: **WS-A → review → WS-B → review → WS-C → review → WS-D → review → integration**. One test database (`event_platform_test`) is shared, so no two `cargo test` runs may overlap.

---

## 0. Decisions taken for this phase (not open for workers)

| # | Decision | Why |
|---|---|---|
| D1 | `text[]` columns map to `Vec<String>`: add feature `"postgres-array"` to `sea-orm` in root `Cargo.toml`. `jsonb` maps to `serde_json::Value` (`Json`). | SeaORM 2.0.4 needs `postgres-array` for arrays; loco-rs only enables `macros` + `runtime-tokio-rustls`. |
| D2 | Migration is raw SQL (like `m20261201_000001_extend_users`): CHECKs, partial unique index and FK actions have no Loco DSL. One migration file creates both tables. | Matches 19.2 exactly. |
| D3 | Entities regenerated with `cargo loco db entities` (sea-orm-cli 2.0.4 is installed). If the generator output for `users.rs` changes beyond new relations, keep the regenerated file and note it. | Phase 1 precedent (verification-notes line 80). |
| D4 | The revoke-speaker `reason` (1–1000 chars) is validated but **not persisted**: the design has no column for it. The service logs `speaker_revoked` at `info` with actor pid, target pid and `reason_len` only (no free text in logs, 11.13). Recorded as a design gap for the integration step. | No schema invention. |
| D5 | `GET /admin/users/{id}` returns `AdminUserView` without the registration/managed-event counts: those tables arrive in Phases 3/4. Adding fields later is non-breaking (8.1). | No fake zeros. |
| D6 | `GET /speakers/{user_id}` in Phase 2: `200` iff a `speaker_profiles` row exists **and** the user is currently `role = speaker`; otherwise `404`. The "or was speaker of a non-draft event" clause is added in Phase 3 (put `// Phase 3:` comment at the spot). | `events` does not exist yet. |
| D7 | Admin actor role is taken from `RequireAdmin` + a service-level policy check on `Actor`; the admin's own row is not re-locked (design 9.3 locks only the application and the applicant). Target users are always read on the locked row. | Admins are only created/removed by CLI. |
| D8 | List responses use the design shape `{"data": [...], "meta": {page, page_size, total_pages, total_items}}` (8.1), not the generated `dtos::common::Page` (which flattens `items`). | Design 8.1. |
| D9 | `page_size`/`page` out of range → `400 validation_failed` (no clamping), unknown `sort` value → `validation_failed`, unknown query params ignored. Secondary sort key `id` always added. | Design 8.1. |
| D10 | Commits: local only, never push, never touch git config. Prefixes `phase2 ws-A: …` etc. Stage files by name. | Phase 1 convention, HANDOFF §5. |

---

## 1. Shared interface contract

Fixed before WS-A. A later workstream changes a signature here only if it is impossible against Loco 1.3.1 / SeaORM 2.0.4; then change minimally, update this section in the same commit, and say so in the commit message.

### 1.1 Errors — `src/errors.rs` (WS-A)

Add variants (all `409 CONFLICT`), codes exactly as 12.2:

```rust
AlreadySpeaker,               // "already_speaker"
ApplicationAlreadyPending,    // "application_already_pending"
ApplicationNotPending,        // "application_not_pending"
ApplicantNotActive,           // "applicant_not_active"
InvalidStateTransition { from: String, to: String }, // "invalid_state_transition", errors = {"from":..,"to":..}
```

- `From<AppError> for loco_rs::Error` must put `{"from","to"}` into `ErrorDetail.errors` for `InvalidStateTransition` (today only `ValidationFailed` fills `errors`).
- Vietnamese `description` strings in the same style as the existing ones.
- `CONSTRAINT_ERRORS` gains `("uq_speaker_applications_one_pending", || AppError::ApplicationAlreadyPending)`. (Postgres reports the index name as the constraint name for a unique-index violation — WS-A proves it with a test.)
- Extend the unit test `status_and_code_per_variant`.

### 1.2 Policies — `src/authz/policies.rs` (WS-A), pure functions, unit-tested

```rust
pub fn can_apply_speaker(role: Role) -> bool;                       // role == User
pub fn can_review_application(actor: &Actor) -> bool;               // actor.role == Admin
pub fn can_edit_own_speaker_profile(role: Role) -> bool;            // role == Speaker
pub fn can_change_user_status(actor: &Actor, target_id: i64, target_role: Role) -> bool;
    // actor admin && target_id != actor.id && target_role != Admin
```

`authz/mod.rs` gets `pub mod policies;`. Callers pass values read on the **locked** row (7.10).

### 1.3 Listing helpers (WS-A)

- `src/views/common.rs`: `ListResponse<T> { data: Vec<T>, meta: loco_rs::controller::views::pagination::PagerMeta }` (Serialize), built from `loco_rs::model::query::PageResponse<M>` via a mapping fn.
- `src/extractors/listing.rs` (or in `valid_json.rs` if smaller): `PageParams { page: u64 (default 1, min 1), page_size: u64 (default 25, 1..=100) }` with `validator` attributes, usable via `#[serde(flatten)]` inside endpoint query structs consumed by `ValidQuery`; `fn to_loco(&self) -> PaginationQuery`. **Verified in WS-A: plain `u64` fields fail under `#[serde(flatten)]` + `serde_urlencoded` (flatten buffers values as strings, `invalid type: string "2", expected u64`).** `PageParams` therefore uses a `lenient_u64` `deserialize_with` (accepts number or numeric string), so `#[serde(flatten)] #[validate(nested)] page: PageParams` works in endpoint query structs; no need to repeat the fields.
- `pub fn ilike_pattern(q: &str) -> String`: escapes `\`, `%`, `_` and wraps in `%…%`; used with an `ESCAPE '\'` ILIKE through bind parameters only.
- Sort parsing: a small helper/enum per endpoint; unknown value → `AppError::validation("sort", "invalid_sort", "...")`.

### 1.4 Models (WS-A)

`src/models/speaker_applications.rs`, `src/models/speaker_profiles.rs` (+ `models/mod.rs`), on top of generated entities:

- `ActiveModelBehavior::before_save`: on insert set `pid = Uuid::new_v4()` (applications only); on update set `updated_at = now()` (V3: nothing maintains `updated_at`).
- `ApplicationStatus` enum (`pending|approved|rejected`, `as_str`, `FromStr` → `AppError::Internal` on unknown) — place it in `src/models/speaker_applications.rs`.
- Lock helpers mirroring `users::Model::find_by_id_for_update`: `find_by_pid_for_update(tx, pid: Uuid)`.
- `users::Model::find_by_pid_for_update(tx, pid: Uuid)` (new) for admin actions.
- Content validation lives in request DTOs (1.5), not `before_save`.

### 1.5 Request DTOs (WS-B / WS-C, in the controller files like `controllers/me.rs`)

| DTO | Fields and rules (all strings trimmed with `trimmed`/`trimmed_opt`) |
|---|---|
| `SubmitApplicationParams` | `headline` 5–150; `bio` 50–5000; `expertise: Vec<String>` 1–10 items, each 2–50 after trim; `links: Vec<LinkParam>` 0–5 (default empty); `motivation: Option<String>` ≤ 2000, empty after trim → `None` |
| `LinkParam` | `label` 1–50; `url` ≤ 2048, valid URL **and** scheme `https` (`validator` `url` + custom check) |
| `UpdateSpeakerProfileParams` | same fields minus `motivation`, all `Option`, same rules when present; empty body → no change, `200` |
| `ApproveParams` | `note: Option<String>` ≤ 1000 (body may be absent/`{}`) |
| `RejectParams` | `note: String` 1–1000 (required) |
| `SuspendParams` / `RevokeSpeakerParams` | `reason: String` 1–1000 |

Lengths are character counts (`validator` `length` counts chars = `char_length`). Item-level errors on `expertise`/`links` are reported under the field name (`expertise`, `links`) with codes like `item_length`, `https_required`.

### 1.6 Views (WS-B / WS-C) — `src/views/speakers.rs`, `src/views/admin.rs`

All ids are `pid` UUIDs; times RFC 3339 UTC `Z` (reuse the `UserView` formatting); absent values are `null`, never omitted.

- `SpeakerApplicationView` (8.5.1 example): `id, status, headline, bio, expertise, links, motivation, review_note, reviewed_at, created_at`.
- `AdminSpeakerApplicationView`: the above + `applicant {id, name, email}` + `reviewed_by {id, name} | null`.
- `SpeakerProfileView` (own): `headline, bio, expertise, links, created_at, updated_at`.
- `PublicSpeakerView` (8.5.2): `id (user pid), name, headline, bio, expertise, links, is_active_speaker`.
- `AdminUserView`: every `UserView` field + `status_reason, status_changed_at, last_login_at, email_verified_at`. Never `password`, `api_key`, tokens, `token_version`, `failed_login_attempts`, `locked_until` (7.12).

### 1.7 Services

`src/services/speakers.rs` (WS-B):

```rust
pub async fn submit_application(ctx, actor: &Actor, p: NewApplication) -> Result<speaker_applications::Model, AppError>;
pub async fn list_my_applications(ctx, actor, page: &PageParams) -> Result<PageResponse<Model>, AppError>; // -created_at, -id
pub async fn get_my_application(ctx, actor, pid: &str) -> Result<Model, AppError>;   // not own / bad uuid → NotFound
pub async fn get_my_profile(ctx, actor) -> Result<speaker_profiles::Model, AppError>; // role != speaker → Forbidden
pub async fn update_my_profile(ctx, actor, patch: ProfilePatch) -> Result<speaker_profiles::Model, AppError>;
pub async fn public_profile(ctx, user_pid: &str) -> Result<(users::Model, speaker_profiles::Model), AppError>;
pub async fn admin_list_applications(ctx, actor, status, sort, page) -> Result<PageResponse<(Model, users::Model)>, AppError>;
pub async fn admin_get_application(ctx, actor, pid) -> Result<(Model, users::Model /*applicant*/, Option<users::Model> /*reviewer*/), AppError>;
pub async fn approve(ctx, actor, pid, note: Option<String>) -> Result<Model, AppError>;
pub async fn reject(ctx, actor, pid, note: String) -> Result<Model, AppError>;
```

(Exact generic/return shapes may be adjusted by the worker; keep the names and semantics.)

Rules:
- `submit_application`: in a tx, re-read the actor's user row (role/status from DB, not `Actor`); `!can_apply_speaker(role)` → `AlreadySpeaker`; insert `pending`; a `23505` on `uq_speaker_applications_one_pending` → `ApplicationAlreadyPending` (via `CONSTRAINT_ERRORS`). No pre-check SELECT is needed for correctness; a cheap pre-check is allowed but the index is the guarantee.
- `approve` (9.3, 5.6): `begin_locking_tx` → application `FOR UPDATE` by pid (missing → `NotFound`) → `approved` ⇒ commit, return as-is (idempotent `200`, no side effects); `rejected` ⇒ `ApplicationNotPending`; `pending` ⇒ applicant `FOR UPDATE`; `status != active || role != user` ⇒ `ApplicantNotActive`; else update application (`approved`, `reviewed_by = actor.id`, `reviewed_at = now()`, `review_note = note`), update user `role = speaker` (**no** `token_version` change, 7.11; set `updated_at`), upsert `speaker_profiles` from the application content with `INSERT … ON CONFLICT (user_id) DO UPDATE` setting headline/bio/expertise/links/source_application_id/updated_at. One transaction.
- `reject`: application `FOR UPDATE`; `rejected` ⇒ return as-is (`200`); `approved` ⇒ `ApplicationNotPending`; `pending` ⇒ set `rejected`, `review_note`, `reviewed_by`, `reviewed_at`. Users untouched.
- `update_my_profile`: tx; user row `FOR SHARE` (role checked on the locked row) → profile `FOR UPDATE` → apply patch. (Lock order: users then speaker_profiles; speaker_profiles is not in 5.6's list — document it as "after users" in verification-notes.) Missing profile for a speaker → `NotFound`.
- Every service checks its policy itself even though the controller used `RequireAdmin`/`CurrentUser` (7.10).

`src/services/admin_users.rs` (WS-C):

```rust
pub async fn list(ctx, actor, filter: UserFilter /*role, status, q, sort*/, page) -> Result<PageResponse<users::Model>, AppError>;
pub async fn get(ctx, actor, user_pid: &str) -> Result<users::Model, AppError>;
pub async fn suspend(ctx, actor, user_pid, reason: String) -> Result<users::Model, AppError>;
pub async fn reactivate(ctx, actor, user_pid) -> Result<users::Model, AppError>;
pub async fn revoke_speaker(ctx, actor, user_pid, reason: String) -> Result<users::Model, AppError>;
```

- `suspend`: `begin_locking_tx` → target `FOR UPDATE` by pid (unknown → `NotFound`) → `can_change_user_status(actor, target.id, target.role)` false ⇒ `Forbidden` (self or admin; TC-AZ-09) → already `suspended` ⇒ return unchanged (`200`, no second `token_version` bump) → else reuse `identity::suspend_in_tx(&tx, target.id, Some(actor.id), &reason)` (re-locking own row in the same tx is fine).
- `reactivate`: lock, same policy ⇒ `Forbidden`; `active` ⇒ unchanged; else `status = active`, `status_reason = NULL`, `status_changed_at = now()`, `status_changed_by = actor.id`. `token_version` unchanged (7.9).
- `revoke_speaker` (7.10.1, FR-SPK-06): lock target `FOR UPDATE`; `!can_review_application(actor)` ⇒ `Forbidden`; `role != speaker` ⇒ `InvalidStateTransition { from: <role>, to: "user" }`; else `role = user`, `token_version + 1`. `speaker_profiles` kept. Log per D4.
- `list`: filters `role` (`user|speaker|admin`), `status` (`active|suspended`), `q` (2–100 chars, ILIKE on email OR name via `ilike_pattern`, bind params), `sort` ∈ {`created_at`, `-created_at` (default), `email`}, tiebreak `id`. Invalid enum values → `validation_failed`.

### 1.8 Routes (8.2)

| # | Route | Controller file | Extractor | Success |
|---|---|---|---|---|
| 18 | `POST /api/v1/me/speaker-applications` | `controllers/speaker_applications.rs` | `CurrentUser` | `201` + `Location: /api/v1/me/speaker-applications/{id}` |
| 19 | `GET /api/v1/me/speaker-applications` | same | `CurrentUser` | `200` list |
| 20 | `GET /api/v1/me/speaker-applications/{application_id}` | same | `CurrentUser` | `200` / `404` |
| 21 | `GET /api/v1/me/speaker-profile` | `controllers/speakers.rs` | `CurrentUser` | `200` / `403` |
| 22 | `PATCH /api/v1/me/speaker-profile` | same | `CurrentUser` | `200` / `403` |
| 23 | `GET /api/v1/speakers/{user_id}` | same | none (public) | `200` / `404` |
| 33–36 | `/api/v1/admin/speaker-applications[/{id}[/approve|/reject]]` | `controllers/admin/speaker_applications.rs` (or `admin_speaker_applications.rs`) | `RequireAdmin` | `200` |
| 37–41 | `/api/v1/admin/users[/{id}[/suspend|/reactivate|/revoke-speaker]]` | `controllers/admin/users.rs` (or `admin_users.rs`) | `RequireAdmin` | `200` |

Prefer `cargo loco generate controller <name> --api` to create the file + wiring, then replace the body (AGENTS.md rule 1). Every route must appear in `cargo loco routes` output; a handler that exists but is not in `app.rs` is a bug.

Path ids that are not UUIDs → `404 not_found` (never 400/500).

---

## 2. File ownership

| Path | Owner | Later changes |
|---|---|---|
| `Cargo.toml` (sea-orm feature), `Cargo.lock` | A | none |
| `migration/src/m20261215_000001_speakers.rs`, `migration/src/lib.rs` | A | none |
| `src/models/_entities/*` (regenerated), `src/models/{mod,speaker_applications,speaker_profiles}.rs`, `src/models/users.rs` (new lock helper only) | A | B/C may add query helpers to the model files (fat model) |
| `src/errors.rs`, `src/authz/{mod,policies}.rs`, `src/views/common.rs`, listing helpers, `src/app.rs` `truncate` | A | — |
| `src/services/speakers.rs`, `src/views/speakers.rs`, `src/controllers/speaker_applications.rs`, `src/controllers/speakers.rs`, `src/controllers/admin*` for #33–36 | B | D may fix bugs (listed in commit message) |
| `src/services/admin_users.rs`, `src/views/admin.rs` (AdminUserView), controllers for #37–41 | C | D may fix bugs |
| `src/app.rs` routes, `src/controllers/mod.rs`, `src/services/mod.rs`, `src/views/mod.rs` | append-only per WS | — |
| `tests/models/speakers.rs` | A | — |
| `tests/requests/{speaker_applications,speakers,admin_speaker_applications}.rs` | B | — |
| `tests/requests/admin_users.rs` | C | — |
| `tests/services/speaker_concurrency.rs`, `tests/security/*` additions | D | — |
| `tests/support/*` | any WS may **add** helpers (e.g. `create_admin`, `create_speaker`, `admin_token`); never change existing signatures | — |
| `.agents/tasks/phase2/verification-notes.md` | each WS appends its own section | — |
| `docs/SYSTEM_DESIGN.md`, `.agents/tasks/phase2/REPORT.md`, `.agents/HANDOFF.md` | integration step only | workers never edit them |

---

## 3. Workstreams

Common gate at the end of every workstream (Compose must be up; report real output, never claim an unrun pass):

```powershell
docker compose up -d --wait
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Each WS ends with: gate green → append `## ws-X` to `.agents/tasks/phase2/verification-notes.md` (what was built, commands run with results, deviations from this plan, open issues) → one local commit `phase2 ws-X: <summary>` (stage files by name; never `.env`, `target/`).

### WS-A: schema and domain foundation

- [ ] A1. `Cargo.toml`: sea-orm `postgres-array` feature (D1).
- [ ] A2. Migration `m20261215_000001_speakers` = 19.2 DDL for `speaker_applications` + `speaker_profiles` (all constraint/index names exactly as 19.2), with a `down` that drops both. Register in `migration/src/lib.rs` above `// inject-above`. Run `cargo loco db migrate` (dev DB), then `cargo loco db down` + `cargo loco db migrate` round-trip.
- [ ] A3. `cargo loco db entities`; confirm `expertise: Vec<String>`, `links: Json`; models per 1.4.
- [ ] A4. `errors.rs` per 1.1; `authz/policies.rs` per 1.2 with unit tests covering every role combination; listing helpers per 1.3 with unit tests (`ilike_pattern` escaping, PageParams bounds).
- [ ] A5. `app.rs::truncate`: `truncate_table(&ctx.db, speaker_profiles::Entity)`, then `speaker_applications`, then `users`. Loco 1.3.1 `truncate_table` is `T::delete_many()` (`src/db/seed.rs:24`), so FK order matters (`RESTRICT` FKs to `users`). Verify the existing 99 integration tests still pass.
- [ ] A6. `tests/models/speakers.rs`: direct inserts prove every CHECK (`ck_speaker_applications_status/review/rejection_note/lengths`), the partial unique index (second `pending` for the same user fails with SQLSTATE `23505` and constraint `uq_speaker_applications_one_pending`; a `rejected` + a `pending` coexist), `uq_speaker_profiles_user`, `AppError::from(DbErr)` maps the index violation to `application_already_pending`, and `pid`/`updated_at` hooks.

### WS-B: speaker applications, profiles, admin review (#18–23, #33–36)

- [ ] B1. `services/speakers.rs` per 1.7; `views/speakers.rs` per 1.6; DTOs per 1.5.
- [ ] B2. Controllers + routes per 1.8 (#18–23, #33–36). Slim handlers: parse → service → view.
- [ ] B3. Request tests (`tests/requests/…`), at least:
  - submit happy path (201, `Location`, body shape = 8.5.1, nulls present); each validation rule (headline/bio bounds, expertise count/item length, links count/label/https/length, motivation length); speaker/admin submitting → `409 already_speaker`; second pending → `409 application_already_pending`; after a rejection a new application is accepted.
  - my list (pagination meta, `-created_at` order, only own), my detail (other user's id → 404, malformed id → 404).
  - approve: role becomes `speaker`, application `approved` with `reviewed_by/at`, profile created from application content and `source_application_id` set, `token_version` unchanged, old token still works and `GET /me` shows `role: speaker` immediately; approve again → 200 no change; approve a rejected → 409 `application_not_pending`; applicant suspended → 409 `applicant_not_active`; applicant already speaker (via a second approved path set up by SQL) → 409 `applicant_not_active`; re-approval of a later application for a revoked speaker updates the existing profile (upsert).
  - reject: note required (missing/empty/1001 chars → 400), 200 and fields set, reject again → 200, reject approved → 409.
  - admin list: default `status=pending`, `status` filter, `sort` both directions + invalid sort → 400, `applicant {id,name,email}` present; admin detail with `reviewed_by`.
  - authz: non-admin (user, speaker) on #33–36 → 403; no token → 401; `GET/PATCH /me/speaker-profile` as user → 403, as speaker → 200 and PATCH updates; public profile 200 for speaker, 404 for user without profile, 404 for revoked speaker (role=user set by SQL), 404 for malformed id; no leak of email/internal ids in public view.
  - 19.3 reconciliation query returns empty after approvals.

### WS-C: admin user management (#37–41)

- [ ] C1. `services/admin_users.rs` per 1.7; `AdminUserView`; DTOs; controllers + routes #37–41.
- [ ] C2. Request tests, at least:
  - list: filters `role`, `status`, `q` (matches email and name, case-insensitive; `%` and `_` in `q` are literal; `q` length 1 or 101 → 400), sorts incl. invalid → 400, pagination meta, page_size 0/101 → 400; response never contains secrets (7.12 list).
  - detail: 200, unknown/malformed id → 404.
  - suspend: user → 200, `status=suspended`, `status_reason`, `token_version+1`, `password_reset_generation+1`, old token → 401, login → 403 `account_suspended`; again → 200 and `token_version` not bumped twice; **TC-AZ-09**: admin suspending another admin → 403, admin suspending self → 403; reason missing/empty/1001 → 400.
  - reactivate: suspended → active, `status_reason` NULL, login works again; active → 200 unchanged; on admin/self → 403.
  - revoke-speaker: speaker → 200, `role=user`, `token_version+1`, profile still exists, old token → 401, re-login token → `/me/speaker-profile` 403, public profile 404 (D6); non-speaker → 409 `invalid_state_transition` with `errors.from = "user"`, `errors.to = "user"`; revoked user can submit a new application.
  - non-admin on #37–41 → 403; no token → 401.

### WS-D: concurrency, security, hardening

- [ ] D1. `tests/services/speaker_concurrency.rs` (pattern of `tests/services/concurrency.rs`: `Barrier`, `LocalSet`, own connection per request, no 5xx allowed):
  - **TC-SPK-01**: same user, 2 (and also 10) concurrent submissions → exactly one `201`, rest `409 application_already_pending`; exactly one `pending` row.
  - **TC-SPK-02**: two admins, approve vs reject on one pending application, repeated ≥ 20 rounds → exactly one `200` and one `409 application_not_pending` per round; final state consistent: (`approved` ∧ role `speaker` ∧ profile exists) or (`rejected` ∧ role `user`); no `40P01`.
  - Approve vs suspend of the applicant concurrently (≥ 20 rounds): end states are serialisable (either approved-then-suspended: role speaker + suspended, or suspended-then-`409 applicant_not_active`: role user, application pending).
  - **TC-SPK-CON-01 (b)** (Phase-2 part): a test tx holds `SELECT … FROM users WHERE id = S FOR SHARE`; `revoke_speaker` is still not finished after 500 ms; after the test tx commits, revoke completes with `200`.
  - Revoke vs suspend concurrently on the same speaker: both succeed, `token_version` = original + 2.
- [ ] D2. Security tests: BOLA on #20 (other user's application → 404 not 403); mass assignment (submit with `status: "approved"`, `user_id`, `reviewed_by` fields → ignored, stays pending); PATCH profile cannot set `user_id`/`source_application_id`; oversize bio (> 5000) rejected without echoing input; error bodies never contain the submitted text; public/admin views carry no secrets.
- [ ] D3. `lock_timeout` path: a test tx holds the application row `FOR UPDATE` > 3 s → approve returns `503 service_unavailable` with `Retry-After: 1`.
- [ ] D4. Fix any bug found (list each fix in the commit message). Run the full suite 3 times consecutively; record results and any flake.

### Integration / verification (orchestrator, Opus)

- Full gate on HEAD; `cargo loco routes` contains #18–23 and #33–41 exactly; `cargo loco db status`; reconciliation query 19.3 (speaker) on the dev DB.
- Update `docs/SYSTEM_DESIGN.md`: 0.4 (Phase 2 results), 16 Phase 2 status, 18.3 gaps (D4 revoke reason storage, D5, D6 deferral), any Loco/SeaORM discrepancy found.
- Write `.agents/tasks/phase2/REPORT.md`; update `.agents/HANDOFF.md`; commit `phase2 verify: …`.
- Restart the dev server (`start --server-and-worker --binding 0.0.0.0`) on the new build.

---

## 4. Review protocol (Opus reviewer after each WS)

Reviewer is read-only on source (may run `cargo test`, `git diff`, `psql` queries). Inputs: this plan, the design sections listed at top, `git show <ws commit>`. Checks: plan conformance (contract, file ownership, lock order 5.6, transaction boundaries, idempotency semantics, error codes 12.2), security (7.12 leaks, BOLA, logging 11.13), test quality (asserts DB state, not only status codes; concurrency tests really concurrent), Loco idioms (AGENTS.md), no unrecorded deviations. Output: `.agents/tasks/phase2/review-X.md` (findings with file:line, severity BLOCKER/MAJOR/MINOR) and `review-X.json` `{"verdict": "APPROVED"|"CHANGES_REQUESTED", "findings": [...], "reviewDoc": "<path>"}`. BLOCKER/MAJOR → the same worker (resumed) fixes, reviewer re-checks.
