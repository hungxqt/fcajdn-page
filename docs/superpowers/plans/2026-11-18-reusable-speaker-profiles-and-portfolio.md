# Reusable Speaker Profile Defaults, Public Program Avatars (`Q61`), `Q45` Active-Speaker Filter & Speaker Portfolio Implementation Plan

> **Status (2026-11-23): FUTURE, NOT IMPLEMENTED.** Nothing in this plan exists in the code. Reconciled against the final curated-registration schema:
> - `users.linkedin_url` and `users.facebook_url` were added by `m20261120_123145_curated_registration_phase1` (`VARCHAR(512)`, `https://` CHECK `ck_users_linkedin_url` / `ck_users_facebook_url`), together with `occupation_status`, `school_name`, `cloud_experience_band`, `job_title` and `company_name`. They are the shared applicant profile, required to apply (`409 profile_incomplete`), edited through `PATCH /api/v1/me`, and visible to the owner and admins only. This plan must **not** add or redefine `linkedin_url` (the migration below would collide with the existing constraint name); it may add only `headline`, `default_speaker_bio`, `github_url` and `website_url`, and only if still wanted. Any public portfolio exposure of `linkedin_url` would be a new product decision, because the curated profile is deliberately never public.
> - `speaker_submission_fallbacks` was dropped by Phase 2; every step below that mentions fallbacks is void.
> - API ids `API-105..106` are already used by the manual e-mail endpoints, and curated registration took `API-213..219`; assign new ids when this plan is scheduled.
> - Re-check this plan against `docs/SYSTEM_DESIGN.md` sections 6.3 and 6.22 to 6.27 before implementation.

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.
>
> **Execution boundary:** This document is a plan only. Do not implement code, run migrations, install dependencies, commit, or deploy until the user reviews this plan and explicitly authorizes execution. Resolve available equivalents of the template's skill names when implementation is requested. Do not modify `docs/SYSTEM_DESIGN.md`, `install.ps1`, or `docs/superpowers/2026-11-17-feature-recommendations.md` during planning.

**Goal:** Eliminate repetitive per-event speaker bio entry, replace the dead v1.2 `speaker_profiles` lookup in Admin submission views, close product questions **`Q45(b)`** (hide suspended accounts from public event programs and speaker portfolios) and **`Q61`** (display EXIF-stripped WebP speaker avatars on public programs), and ship a public Speaker Portfolio page (`/speakers/:speakerId`) backed by `API-105..106`.

**Architecture:** Add four nullable profile columns (`headline`, `default_speaker_bio`, `github_url`, `website_url`; `linkedin_url` already exists, see the status note) directly to `users` via a lock-bounded, forward-only PostgreSQL migration (`NOT VALID` + `VALIDATE CONSTRAINT` length and `^https://` checks). Extend `API-08` (`GET /api/v1/me`) and `API-09` (`PATCH /api/v1/me`) using `double_option` (`Option<Option<String>>`) semantics so users can independently update `name`, set speaker profile fields, or clear individual fields with `null` or `""`. Update `ApplicantView` (`API-38..41`, `API-73`) to read live `users` profile fields (with clean fallback to frozen v1.2 `speaker_profiles` rows if legacy data exists), pre-fill `SubmissionForm.tsx` from `user.default_speaker_bio` on new proposals (with an atomic `save_as_default_bio` option on `API-21`), filter `events::public_program` (`API-16`) in SQL to `users.status = 'active'` (`Q45(b)`), batch-load active `user_avatars` in one query (`0` N+1 queries), and expose two unauthenticated public endpoints (`API-105` `GET /api/v1/speakers/{speaker_id}` and `API-106` `GET /api/v1/speakers/{speaker_id}/avatar/{avatar_id}`) that enforce strict `404` non-enumeration for non-speakers, unapproved applicants, and suspended accounts.

**Tech Stack:** Existing Rust 1.95.0, Loco 1.3.1, Axum 0.8, SeaORM 2.0, PostgreSQL 17, OpenDAL S3/MinIO (`AvatarStorage`), React 19, TypeScript, Vite, Vitest, and Testing Library. Zero new Rust crates and zero new npm packages.

**Spec:** Wave 3 **Finding 18** (Rank #4 in Wave 3 architecture findings, shifted +1 after Finding 14 `API-98..101`) + `docs/SYSTEM_DESIGN.md` `Q45(b)` (line 11566) and `Q61` (line 11744). Assigned new API IDs: **`API-105..106`** (plus additive extensions to `API-08`, `API-09`, `API-16`, `API-21`, `API-38..41`, `API-73`, and `API-75`). Baseline references: `AGENTS.md`, `.claude/skills/loco/SKILL.md`, `.claude/skills/loco/doctrine.md`, `config/production.yaml`, and `deploy/nginx/{nginx.conf.template,api-headers.conf}`. All new contracts in this document are **Proposed / Pending review**.

---

## Global constraints

- Follow `AGENTS.md`, `.claude/skills/loco/SKILL.md`, and `.claude/skills/loco/doctrine.md` (and consult `.agents/skills/modern-web-guidance/SKILL.md` at the start of frontend UI implementation).
- **“Generate, then edit.”** Use `cargo loco generate migration add_user_speaker_profile_fields` and `cargo loco generate controller speakers`, then run `cargo loco db migrate` and `cargo loco db entities` so `src/models/_entities/users.rs` is regenerated cleanly—**never** hand-edit files under `src/models/_entities/`.
- **“Use the batteries.”** Add zero crates and zero npm packages. Reuse `ValidJson`, `https_required`, `user_avatars::Model::find_active_map_for_users`, `avatars::AvatarStorage` (`read_stored_avatar_bytes`), `begin_locking_tx`, and existing UI primitives (`Card`, `Badge`, `Button`, `TextInput`, `TextareaField`, `Alert`, `EmptyState`, `LoadingState`).
- **“Fat model, slim controller.”** Keep validation and speaker-eligibility SQL queries on `src/models/users.rs` / `src/models/speaker_submissions.rs`, transaction and storage orchestration in `src/services/{identity,events,speakers,avatars,speaker_submissions,submission_files}.rs`, pure authorization predicates in `src/authz/policies.rs`, and thin HTTP handlers in `src/controllers/{me,events,speakers}.rs`.
- **Hard security, privacy & domain invariants (CRITICAL):**
  1. **Anti-enumeration `404` indistinguishability (`API-105` & `API-106`):** Both public speaker routes MUST return the exact same `404 not_found` (`AppError::NotFound`) when `speaker_id` / `avatar_id` is malformed, unknown, `users.status != 'active'` (`suspended` — **never** `403 account_suspended` on public speaker routes!), `avatar.status != 'active'` (`pending` or `retired`), or the user has zero qualifying `approved` speaker participations (`e.status IN ('published', 'completed')` for `API-105`; `e.status <> 'draft'` for `API-106`). Regular attendees, admins without approved talks, unapproved speaker applicants, and suspended accounts cannot be enumerated.
  2. **Zero PII / secret leakage on public endpoints (`API-16` & `API-105`):** Never expose `email`, numeric `id`, `role`, `status_reason`, `notes_to_admin`, `review_note`, `events.online_url`, `object_key`, `sha256`, `attendee_fallback`, or presigned slide URLs on `PublicProgramSpeakerView` or `SpeakerPortfolioView`.
  3. **`Q45(b)` SQL-level active-speaker filtering (zero pagination drift):** `events::public_program` (`API-16`) MUST join `users` and filter `users.status = 'active'` **inside the SQL `SELECT` before `fetch_page`**—never post-filtering in Rust after `LIMIT`/`OFFSET`, which would corrupt `meta.total_items` and return under-filled pages. Keep `events.approved_speaker_count` untouched on suspension (`FR-ADM-02` / `Q45(b)`) so suspending a speaker hides them immediately across `API-16`, `API-75`, `API-105`, and `API-106`, and reactivating (`API-46`) restores them cleanly without counter drift.
  4. **Safe public avatar caching (`Q61`) & Nginx header passthrough:** `API-106` streams EXIF/ICC-stripped 512px WebP bytes produced by `src/services/avatar_codec.rs` with `Content-Type: image/webp`, `X-Content-Type-Options: nosniff`, `Content-Disposition: inline; filename="avatar.webp"`, and `Cache-Control: public, max-age=86400, immutable` **only on `200 OK`** (while setting `Cache-Control: no-store` on `404`/`503`/error responses so failures are never publicly cached; `API-56` `/api/v1/users/{id}/avatar/{aid}` remains authenticated Own/Admin with `private, no-store`). A dedicated regex block in `deploy/nginx/nginx.conf.template` passes `API-106`'s upstream `Cache-Control` through instead of `api-headers.conf`'s `no-store`. `API-105` JSON sets `Cache-Control: no-store` so profile edits and `Q45(b)` suspensions take effect immediately.
  5. **Strict `https://` URL validation & XSS defense-in-depth:** `github_url`, `linkedin_url`, and `website_url` enforce `https://` at **three** layers: PostgreSQL `CHECK (... ~* '^https://[^[:space:]]+$')`, Rust `validator` (`url` + `https_required` on `UpdateMeParams` and `users::ActiveModel`), and frontend `toSafeHttpsHref` before rendering `<a href={...} target="_blank" rel="noopener noreferrer">`.
  6. **Global lock order (`docs/SYSTEM_DESIGN.md` §5.6 & §5.12):** `PATCH /api/v1/me` locks only `users FOR UPDATE`. Optional `save_as_default_bio` on `API-21` locks `users FOR UPDATE` strictly **after** `events FOR UPDATE -> event_participations -> speaker_submissions -> speaker_submission_fallbacks` and **before** leaf `outbox_events` insert—100% aligned with global lock order (`0` deadlock cycles).
  7. **Strict CSP compliance (`img-src 'self' blob:`, `style-src 'self'`):** Public speaker avatars render via same-origin `<img src="/api/v1/speakers/{speaker_id}/avatar/{avatar_id}" loading="lazy" decoding="async">` (zero external image hosts, zero `Blob` fetch overhead), and all new/updated JSX uses CSS classes in `frontend/src/styles/global.css` with **zero inline `style={{...}}` attributes**.
- Future verification commands before completion: `cargo fmt --all`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `npm.cmd --prefix frontend run lint`, `npm.cmd --prefix frontend test`, and `npm.cmd --prefix frontend run build`.

---

## 1. Verified baseline and scope

Inspected on 2026-11-18. Recheck before implementation.

| Existing file | Relevant current behavior |
|---|---|
| `src/models/_entities/users.rs` (lines 8–47) & `src/models/users.rs` (lines 60–101) | `users` has no `headline`, `default_speaker_bio`, or social link columns; `Validator` only checks `name` (`2..=100`) and `email`. |
| `src/controllers/me.rs` (lines 28–82) & `src/services/identity.rs` (lines 764–778) | `UpdateMeParams` only accepts `name: Option<String>` via `single_line_opt`; `identity::update_profile` updates `name` without row locking. |
| `src/extractors/valid_json.rs` (lines 181–352, 396–407) | Provides `double_option`, `single_line_nonempty_opt`, `multi_line_nonempty_opt`, `single_line_double_option`, and `https_required(&str)` (which expects `&str` / `Option<String>`, see `ApplicableLocation` in `src/controllers/admin_events.rs:69-95`). |
| `src/views/users.rs` (lines 158–200) & `src/views/admin.rs` (lines 134–176) | `UserView` serializes user metadata and active `AvatarView`; `AdminUserView` and `AdminUserDetailView` embed `#[serde(flatten)] pub base: UserView`, so additive fields on `UserView` automatically propagate to `/me`, auth responses, and `/admin/users*`. |
| `src/views/speaker_submissions.rs` (lines 356–375, 544–575) & `src/services/speaker_submissions.rs` (lines 1651–1735) | `ApplicantView::new` reads `headline` and `bio` exclusively from frozen v1.2 `speaker_profiles` (`deploy/postgres/harden.sql:20` revokes `INSERT, UPDATE, DELETE`), which is `None` for every post-v1.2 user. `PublicProgramSpeakerView` only carries `{ id, name, bio }`. |
| `src/services/events.rs` (lines 989–1137) & `src/services/submission_files.rs` (lines 1224–1263) | `events::public_program` (`API-16`) queries `speaker_submissions INNER JOIN event_participations` without filtering `users.status = 'active'` (`Q45`), and does not load `user_avatars` (`Q61`). `presign_shared_program_slide` (`API-75`) likewise does not check speaker `users.status`. |
| `src/models/user_avatars.rs` (lines 145–196), `src/controllers/avatars.rs` (lines 199–234), & `src/services/avatars.rs` (lines 1063–1169) | `find_active_map_for_users` already exists for 1-query batch loading! `API-56` (`GET /api/v1/users/{user_id}/avatar/{avatar_id}`) requires `CurrentUser` (Own/Admin) and emits `Cache-Control: private, no-store`. |
| `config/production.yaml` (lines 53–57) | Enforces `Content-Security-Policy` with `img-src 'self' blob:; style-src 'self'`. Same-origin `/api/v1/speakers/{id}/avatar/{aid}` works natively in `<img>` without relaxing CSP. |
| `deploy/nginx/nginx.conf.template` (lines 120–125) & `deploy/nginx/api-headers.conf` (lines 1–8) | `location /api/` includes `api-headers.conf`, which runs `proxy_hide_header Cache-Control;` and `add_header Cache-Control "no-store" always;`. Without a dedicated `location` block, production Nginx would strip `API-106`'s `public, max-age=86400, immutable` header. |
| `frontend/src/pages/me/{AccountPage,ApplyToSpeakPage}.tsx`, `frontend/src/components/submissions/SubmissionForm.tsx`, `frontend/src/components/events/ProgramTab.tsx`, & `frontend/src/App.tsx` | `AccountPage.tsx` only edits `name`, avatar, email ownership, preferences, and password; `ApplyToSpeakPage.tsx` starts `speaker_bio` blank on every event; `ProgramTab.tsx` renders only a `<Mic />` icon and plain text name; no `/speakers/:speakerId` route exists in `App.tsx`. |

### Proposed product defaults (for user review)

1. **Assigned API numbering (`API-105..106`):** `API-105` (`GET /api/v1/speakers/{speaker_id}`) and `API-106` (`GET /api/v1/speakers/{speaker_id}/avatar/{avatar_id}`). Recheck the live API registry before implementation.
2. **Portfolio vs. Program event-status scope:**
   - **`API-16` (`GET /api/v1/events/{event_id}/program`) & `API-106` (`GET /api/v1/speakers/{speaker_id}/avatar/{avatar_id}`):** Allow non-draft events (`published`, `completed`, `cancelled`) when speaker `users.status = 'active'`, so speaker avatars on a cancelled event's program page render without broken images.
   - **`API-105` (`GET /api/v1/speakers/{speaker_id}`):** Restricts qualifying talks and portfolio visibility strictly to `events.status IN ('published', 'completed')` (excluding `draft` and `cancelled`). `PublicProgramSpeakerView` includes `has_portfolio: bool` (`true` on all `published`/`completed` events with `0` extra queries; batch-checked on `cancelled` events) so `ProgramTab.tsx` never renders a dead link to `/speakers/:speakerId`.
3. **Bio resolution precedence:**
   - **On `API-16` (`PublicProgramSpeakerView.bio`):** Per-event `speaker_submissions.speaker_bio` takes precedence when non-empty; falls back to `users.default_speaker_bio` when per-event `speaker_bio` was omitted.
   - **On `API-105` (`SpeakerPortfolioView.bio`):** `users.default_speaker_bio` takes precedence when non-empty; falls back to the speaker's most recent non-empty approved `speaker_submissions.speaker_bio` on a `published`/`completed` event (`events.starts_at DESC, reviewed_at DESC NULLS LAST, id DESC`) so existing approved speakers immediately have rich portfolios before editing `/me`.

---

## 2. Database migration & backend domain contracts

### 2.1. Additive migration on `users` (`migration/src/mYYYYMMDD_HHMMSS_add_user_speaker_profile_fields.rs`)

Generate with `cargo loco generate migration add_user_speaker_profile_fields` (registered in `migration/src/lib.rs`). Execute raw PostgreSQL DDL with `SET LOCAL lock_timeout = '5s';`, **no** manual `BEGIN;`/`COMMIT;`, and `NOT VALID` + `VALIDATE CONSTRAINT` checks:

```sql
SET LOCAL lock_timeout = '5s';

ALTER TABLE users
  ADD COLUMN headline VARCHAR(160),
  ADD COLUMN default_speaker_bio VARCHAR(2000),
  ADD COLUMN github_url VARCHAR(512),
  ADD COLUMN linkedin_url VARCHAR(512),
  ADD COLUMN website_url VARCHAR(512);

ALTER TABLE users
  ADD CONSTRAINT ck_users_headline_len CHECK (
    headline IS NULL OR char_length(btrim(headline)) BETWEEN 1 AND 160
  ) NOT VALID,
  ADD CONSTRAINT ck_users_default_speaker_bio_len CHECK (
    default_speaker_bio IS NULL OR char_length(btrim(default_speaker_bio)) BETWEEN 1 AND 2000
  ) NOT VALID,
  ADD CONSTRAINT ck_users_github_url CHECK (
    github_url IS NULL OR (
      char_length(btrim(github_url)) BETWEEN 9 AND 512
      AND github_url ~* '^https://[^[:space:]]+$'
    )
  ) NOT VALID,
  ADD CONSTRAINT ck_users_linkedin_url CHECK (
    linkedin_url IS NULL OR (
      char_length(btrim(linkedin_url)) BETWEEN 9 AND 512
      AND linkedin_url ~* '^https://[^[:space:]]+$'
    )
  ) NOT VALID,
  ADD CONSTRAINT ck_users_website_url CHECK (
    website_url IS NULL OR (
      char_length(btrim(website_url)) BETWEEN 9 AND 512
      AND website_url ~* '^https://[^[:space:]]+$'
    )
  ) NOT VALID;

ALTER TABLE users VALIDATE CONSTRAINT ck_users_headline_len;
ALTER TABLE users VALIDATE CONSTRAINT ck_users_default_speaker_bio_len;
ALTER TABLE users VALIDATE CONSTRAINT ck_users_github_url;
ALTER TABLE users VALIDATE CONSTRAINT ck_users_linkedin_url;
ALTER TABLE users VALIDATE CONSTRAINT ck_users_website_url;
```

- **`down()` (disposable dev/test DBs only):** `SET LOCAL lock_timeout = '5s';`, `ALTER TABLE users DROP CONSTRAINT IF EXISTS ...` (all 5 constraints), then `ALTER TABLE users DROP COLUMN IF EXISTS ...` (all 5 columns).
- **Privileges, truncation & constraint mapping:**
  - No new table is created, so `deploy/postgres/harden.sql` (`REVOKE DELETE ON users ... FROM app_runtime;`) and `App::truncate` (`src/app.rs:157-194`) require **no** table-list changes (`app_runtime` already holds `SELECT, INSERT, UPDATE` on `users`).
  - Existing index `ix_event_participations_user_event` (`(user_id, event_id, participation_type)`) and `ix_event_participations_event_type_status` (`(event_id, participation_type, status, registered_at)`) already cover per-speaker portfolio/avatar lookups and per-event program queries.
  - Register `("23514", "ck_users_headline_len", ...)`, `("23514", "ck_users_default_speaker_bio_len", ...)`, `("23514", "ck_users_github_url", ...)`, `("23514", "ck_users_linkedin_url", ...)`, and `("23514", "ck_users_website_url", ...)` in `CONSTRAINT_ERRORS` (`src/errors.rs`) as defense-in-depth safety nets.

### 2.2. `double_option` serde helpers, `UpdateMeParams`, `users::Model`, and `identity::update_profile`

1. **Clearable non-empty `double_option` helpers (`src/extractors/valid_json.rs`):**
   - Add `single_line_nonempty_double_option` and `multi_line_nonempty_double_option` wrapping `single_line_nonempty_opt(d).map(Some)` and `multi_line_nonempty_opt(d).map(Some)`:
     - Field **absent** (`#[serde(default)]`) → `None` (leave DB column untouched).
     - Field **`null`**, **`""`**, or **whitespace/control-chars-only** → `Some(None)` (clear DB column to `NULL`).
     - Field **non-empty string** → `Some(Some(cleaned))` (trimmed, control-char stripped, NUL rejected with `400 contains_nul`).
2. **Validation on `UpdateMeParams` (`src/controllers/me.rs`) & `users::ActiveModel` (`src/models/users.rs`):**
   - Define bounds constants in `src/models/users.rs`:
     - `pub const HEADLINE_MAX_LENGTH: u64 = 160;`
     - `pub const DEFAULT_SPEAKER_BIO_MAX_LENGTH: u64 = 2000;`
     - `pub const PROFILE_URL_MAX_LENGTH: u64 = 512;`
   - Because `validator`'s `custom(function = "https_required")` takes `&str` (auto-unwrapping `Option<String>`, not `Option<Option<String>>`), follow the codebase's established `ApplicableLocation` pattern (`src/controllers/admin_events.rs:69-95`): implement `Validate` for `UpdateMeParams` by projecting `.as_ref().and_then(Clone::clone)` into a private `#[derive(Validate)] struct ValidatedUpdateMe` where `github_url`, `linkedin_url`, and `website_url` carry `#[validate(length(max = 512, message = "URL tối đa 512 ký tự."), url(message = "URL không hợp lệ."), custom(function = "https_required"))]`, `headline` carries `#[validate(length(min = 1, max = 160, ...))]`, `default_speaker_bio` carries `#[validate(length(min = 1, max = 2000, ...))]`, and `name` preserves `#[validate(length(min = 2, max = 100, ...))]`.
   - Mirror the same rules in `users::Validator` (`src/models/users.rs:60-79`) using `self.<col>.is_set().then(|| self.<col>.as_ref().clone()).flatten()` so `Set(None)` clears cleanly while `Set(Some(v))` enforces invariants on every `ActiveModel` save (Loco Doctrine P3).
3. **Locked partial update (`src/services/identity.rs`):**
   - Introduce `ProfilePatch { pub name: Option<String>, pub headline: Option<Option<String>>, pub default_speaker_bio: Option<Option<String>>, pub github_url: Option<Option<String>>, pub linkedin_url: Option<Option<String>>, pub website_url: Option<Option<String>> }`.
   - In `identity::update_profile(ctx, actor, patch)`:
     - If `patch.is_noop()`, load current `users::Model` (`Unauthorized` if missing, `AccountSuspended` if not `active`) and return without bumping `updated_at` (preserving `tests/requests/me.rs:92-100`).
     - Otherwise open `begin_locking_tx(&ctx.db)`, lock `users::Model::find_by_id_for_update(&tx, actor.id)`, verify `account_status()? == AccountStatus::Active`, apply only `Some(...)` fields onto `ActiveModel` (normalizing the `https://` scheme prefix to lowercase `https://` for canonical storage), `.update(&tx)`, and commit. Concurrent `PATCH /api/v1/me` calls for `name` vs. speaker profile fields serialize cleanly with zero lost updates.

### 2.3. `ApplicantView` live `users` profile fields & `API-21` `save_as_default_bio`

1. **`ApplicantView` (`src/views/speaker_submissions.rs:356-375`):**
   - Extend `ApplicantView` additively with `github_url: Option<String>`, `linkedin_url: Option<String>`, and `website_url: Option<String>`.
   - Update `ApplicantView::new(user: &users::Model, legacy_profile: Option<&speaker_profiles::Model>)`:
     - `headline`: `user.headline.clone().or_else(|| legacy_profile.map(|p| p.headline.clone()).filter(|s| !s.trim().is_empty()))`
     - `bio`: `user.default_speaker_bio.clone().or_else(|| legacy_profile.map(|p| p.bio.clone()).filter(|s| !s.trim().is_empty()))`
     - `github_url`: `user.github_url.clone()`
     - `linkedin_url`: `user.linkedin_url.clone()`
     - `website_url`: `user.website_url.clone()`
   - Post-v1.2 users now show live `headline`, `default_speaker_bio`, and `https://` links in `API-38`, `API-39`, `API-40`, `API-41`, and `API-73`, while any legacy v1.2 `speaker_profiles` test fixture continues to fall back seamlessly.
2. **Optional `save_as_default_bio` on `API-21` (`src/controllers/speaker_submissions.rs` & `src/services/speaker_submissions.rs`):**
   - Add `#[serde(default)] pub save_as_default_bio: Option<bool>` to `CreateSubmissionParams` / `NewProposalInput`.
   - Inside `submit_proposal` (`src/services/speaker_submissions.rs`), after inserting `speaker_submissions` (the fallbacks table no longer exists) and **before** inserting leaf `outbox_events`, if `input.save_as_default_bio == Some(true)` and `submission.speaker_bio` is `Some(ref bio)` (non-empty), lock `users::Model::find_by_id_for_update(&tx, actor.id)` and set `default_speaker_bio = Set(Some(bio.clone()))`. This strictly follows global lock order (`events -> event_participations -> speaker_submissions -> speaker_submission_fallbacks -> users -> outbox_events`).

### 2.4. `Q45(b)` & `Q61` on `events::public_program` (`API-16`) and `API-75`

1. **Authorization policy (`src/authz/policies.rs`):**
   - Update `is_public_program_entry(event_status: EventStatus, participation_status: &str, speaker_status: AccountStatus) -> bool` to require `event_status != EventStatus::Draft && participation_status == "approved" && speaker_status == AccountStatus::Active`.
   - Add pure policies:
     - `can_view_public_speaker_portfolio(speaker_status: AccountStatus, approved_public_talk_count: i64) -> bool` (`speaker_status == AccountStatus::Active && approved_public_talk_count > 0`).
     - `can_view_public_speaker_avatar(speaker_status: AccountStatus, has_approved_non_draft_talk: bool, owner_id: i64, avatar_user_id: i64, avatar_status: &str) -> bool` (`speaker_status == AccountStatus::Active && has_approved_non_draft_talk && owner_id == avatar_user_id && avatar_status == "active"`).
2. **SQL-level `users.status = 'active'` filter & batch avatar lookup in `events::public_program` (`src/services/events.rs:1008-1136`):**
   - Join `event_participations` and `users` in `select` before `fetch_page`:
     ```rust
     let select = speaker_submissions::Entity::find()
         .join(
             JoinType::InnerJoin,
             speaker_submissions::Relation::EventParticipations.def(),
         )
         .join(
             JoinType::InnerJoin,
             event_participations::Relation::Users.def(),
         )
         .filter(event_participations::Column::EventId.eq(event.id))
         .filter(event_participations::Column::ParticipationType.eq("speaker"))
         .filter(event_participations::Column::Status.eq("approved"))
         .filter(users::Column::Status.eq(AccountStatus::Active.as_str()))
         // preserve deterministic agenda ordering...
     ```
   - Batch-load active avatars for all speakers on the page in **1 query** via `user_avatars::Model::find_active_map_for_users(&ctx.db, &user_ids).await?` (`0` N+1 queries!).
   - Determine `has_portfolio` per speaker:
     - When `event_status` is `EventStatus::Published | EventStatus::Completed`: `true` for every row (`0` extra queries, because the current event itself qualifies for `API-105`!).
     - When `event_status == EventStatus::Cancelled`: run 1 batch query `users::Model::find_ids_with_approved_public_talks(&ctx.db, &user_ids)` checking `e.status IN ('published', 'completed')`.
   - Populate `PublicProgramSpeakerView` with `id`, `name`, `headline`, `bio` (`sub.speaker_bio.or_else(|| user.default_speaker_bio.clone())`), `avatar_url` (`/api/v1/speakers/{speaker_pid}/avatar/{avatar_pid}`), `github_url`, `linkedin_url`, `website_url`, and `has_portfolio`.
3. **Consistent `Q45(b)` guard on `API-75` (`src/services/submission_files.rs:1251-1263`):**
   - In `presign_shared_program_slide`, verify the speaker user row has `account_status()? == AccountStatus::Active` (returning `AppError::NotFound` if suspended so a suspended speaker's hidden program session cannot still dispense slide URLs on the public program route).

### 2.5. Public Speaker Portfolio & Avatar service (`src/services/speakers.rs` & `src/services/avatars.rs`)

1. **Shared storage reader (`src/services/avatars.rs`):**
   - Extract `pub(crate) async fn read_stored_avatar_bytes(ctx: &AppContext, settings: &AppSettings, owner: &users::Model, avatar: &user_avatars::Model) -> Result<AvatarDownload, AppError>` from `fetch_avatar_bytes` (`lines 1100–1168`) so both `API-56` (private Own/Admin) and `API-106` (public active speaker) share identical OpenDAL S3/MinIO timeout handling, `404 avatar_unavailable` reconciliation logging, `503` transient/permission error mapping, and byte-size bounds validation.
2. **Model helpers (`src/models/users.rs` & `src/models/speaker_submissions.rs`):**
   - `users::Model::has_approved_non_draft_speaker_talk(&db, user_id: i64) -> ModelResult<bool>`: `SELECT EXISTS (SELECT 1 FROM event_participations p JOIN events e ON e.id = p.event_id WHERE p.user_id = $1 AND p.participation_type = 'speaker' AND p.status = 'approved' AND e.status <> 'draft')`.
   - `users::Model::find_ids_with_approved_public_talks(&db, user_ids: &[i64]) -> ModelResult<HashSet<i64>>`: batch check for `e.status IN ('published', 'completed')`.
   - `speaker_submissions::Model::list_approved_public_portfolio_talks(&db, user_id: i64) -> ModelResult<Vec<PortfolioTalkRow>>`: single joined query (`speaker_submissions INNER JOIN event_participations INNER JOIN events`) where `p.user_id = $1 AND p.participation_type = 'speaker' AND p.status = 'approved' AND e.status IN ('published', 'completed')`, ordered by `e.starts_at DESC, s.session_starts_at DESC NULLS LAST, s.display_order ASC, s.id DESC`.
3. **Service functions (`src/services/speakers.rs`):**
   - `get_public_portfolio(ctx, speaker_pid_raw)` (`API-105`):
     - Parse UUID (`NotFound` on error), load `users::Model::find_by_pid` (`NotFound` if missing), check `user.account_status()? == AccountStatus::Active` (`NotFound` if suspended!).
     - Load `talks = list_approved_public_portfolio_talks(&ctx.db, user.id).await?`.
     - Verify `policies::can_view_public_speaker_portfolio(status, talks.len() as i64)` (`NotFound` when `talks.is_empty()`!).
     - Load `active_avatar = user_avatars::Model::find_active_for_user(&ctx.db, user.id).await?`.
     - Resolve `bio = user.default_speaker_bio.clone().or_else(|| talks.iter().find_map(|t| t.speaker_bio.clone().filter(|b| !b.trim().is_empty())))`.
     - Return `SpeakerPortfolioData` (zero PII, zero `online_url`).
   - `fetch_public_speaker_avatar(ctx, speaker_pid_raw, avatar_pid_raw)` (`API-106`):
     - Parse both UUIDs (`NotFound` on error), load `owner = users::Model::find_by_pid` (`NotFound` if missing), check `owner_status = owner.account_status()?`.
     - Load `avatar = user_avatars::Model::find_by_pid_and_user(&ctx.db, avatar_pid, owner.id)` (`NotFound` if missing).
     - Query `has_talk = users::Model::has_approved_non_draft_speaker_talk(&ctx.db, owner.id).await?`.
     - Enforce `policies::can_view_public_speaker_avatar(owner_status, has_talk, owner.id, avatar.user_id, &avatar.status)` (`false -> Err(AppError::NotFound)`).
     - Call `avatars::read_stored_avatar_bytes(ctx, &settings, &owner, &avatar).await`.

---

## 3. HTTP API contracts (`API-08`, `API-09`, `API-16`, `API-21`, `API-38/39`, `API-105`, `API-106`)

### 3.1. `API-08` (`GET /api/v1/me`) & `API-09` (`PATCH /api/v1/me`)

- **Auth:** `CurrentUser` (active user).
- **`PATCH /api/v1/me` request body (all fields optional; profile fields support `double_option` clear via `null` or `""`):**
  ```json
  {
    "name": "Nguyễn Văn An",
    "headline": "Principal Systems Engineer · Rust & PostgreSQL",
    "default_speaker_bio": "10 năm xây dựng hệ thống phân tán độ trễ thấp tại Việt Nam.",
    "github_url": "https://github.com/nguyenvanan",
    "linkedin_url": "https://www.linkedin.com/in/nguyenvanan",
    "website_url": null
  }
  ```
- **Response `200 OK` (`UserView` — additive fields also present on `API-04`, `API-10`, `API-54/55`, `API-43..46/49/57`):**
  ```json
  {
    "id": "8a100000-0000-4000-8000-000000000012",
    "email": "an@example.com",
    "name": "Nguyễn Văn An",
    "role": "user",
    "status": "active",
    "email_verified": true,
    "created_at": "2026-11-01T08:00:00Z",
    "email_ownership": { "status": "proven", "verified_at": "2026-11-01T08:05:00Z" },
    "verification": { "status": "verified", "method": "email_link", "verified_at": "2026-11-01T08:05:00Z" },
    "avatar_version": "2",
    "avatar": {
      "id": "c4000000-0000-4000-8000-000000000099",
      "url": "/api/v1/users/8a100000-0000-4000-8000-000000000012/avatar/c4000000-0000-4000-8000-000000000099",
      "content_type": "image/webp",
      "width": 512,
      "height": 512,
      "size_bytes": 18432,
      "updated_at": "2026-11-10T09:00:00Z"
    },
    "headline": "Principal Systems Engineer · Rust & PostgreSQL",
    "default_speaker_bio": "10 năm xây dựng hệ thống phân tán độ trễ thấp tại Việt Nam.",
    "github_url": "https://github.com/nguyenvanan",
    "linkedin_url": "https://www.linkedin.com/in/nguyenvanan",
    "website_url": null
  }
  ```
- **Validation errors (`400 validation_failed`):**
  - `headline`: `length` (`> 160` chars)
  - `default_speaker_bio`: `length` (`> 2000` chars)
  - `github_url` / `linkedin_url` / `website_url`: `length` (`> 512`), `url` (malformed URI), `https_required` (non-`https://` scheme such as `http://`, `javascript:`, `data:`)

### 3.2. `API-16` — `GET /api/v1/events/{event_id}/program` (Additive `speaker` enrichment + `Q45(b)`)

- **Behavior update:** Excludes speakers with `users.status != 'active'` (`Q45(b)`) before SQL pagination; batch-loads active `user_avatars` in 1 query (`Q61`).
- **Enriched `speaker` object inside `PublicProgramItemView`:**
  ```json
  {
    "id": "8a100000-0000-4000-8000-000000000012",
    "name": "Nguyễn Văn An",
    "headline": "Principal Systems Engineer · Rust & PostgreSQL",
    "bio": "10 năm xây dựng hệ thống phân tán độ trễ thấp tại Việt Nam.",
    "avatar_url": "/api/v1/speakers/8a100000-0000-4000-8000-000000000012/avatar/c4000000-0000-4000-8000-000000000099",
    "github_url": "https://github.com/nguyenvanan",
    "linkedin_url": "https://www.linkedin.com/in/nguyenvanan",
    "website_url": null,
    "has_portfolio": true
  }
  ```

### 3.3. `API-105` — `GET /api/v1/speakers/{speaker_id}`

- **Auth:** Public (unauthenticated).
- **Headers:** `Cache-Control: no-store`, `X-Content-Type-Options: nosniff`.
- **Response `200 OK` (`SpeakerPortfolioView`):**
  ```json
  {
    "id": "8a100000-0000-4000-8000-000000000012",
    "name": "Nguyễn Văn An",
    "headline": "Principal Systems Engineer · Rust & PostgreSQL",
    "bio": "10 năm xây dựng hệ thống phân tán độ trễ thấp tại Việt Nam.",
    "avatar_url": "/api/v1/speakers/8a100000-0000-4000-8000-000000000012/avatar/c4000000-0000-4000-8000-000000000099",
    "github_url": "https://github.com/nguyenvanan",
    "linkedin_url": "https://www.linkedin.com/in/nguyenvanan",
    "website_url": null,
    "total_talks": 1,
    "talks": [
      {
        "submission_id": "9b200000-0000-4000-8000-000000000055",
        "topic_title": "Kiến trúc Rust bất đồng bộ với Tokio",
        "topic_description": "Phân tích work-stealing scheduler và chống nghẽn kết nối PostgreSQL.",
        "tags": ["rust", "tokio", "postgresql"],
        "estimated_duration_minutes": 45,
        "session_starts_at": "2026-12-20T02:00:00Z",
        "session_ends_at": "2026-12-20T02:45:00Z",
        "session_room": "Hội trường A",
        "event": {
          "id": "3f2e0000-0000-4000-8000-000000000001",
          "title": "FCAJ Sharing #12 — Systems Engineering",
          "status": "published",
          "starts_at": "2026-12-20T01:30:00Z",
          "ends_at": "2026-12-20T05:00:00Z",
          "timezone": "Asia/Ho_Chi_Minh",
          "location_type": "hybrid",
          "venue_name": "Hội trường tầng 5"
        }
      }
    ]
  }
  ```
- **Error `404 Not Found` (`{"error": "not_found", "description": "Resource was not found"}`):** Returned identically when `speaker_id` is invalid, user does not exist, `users.status != 'active'`, or the user has zero `approved` talks on `published`/`completed` events.

### 3.4. `API-106` — `GET /api/v1/speakers/{speaker_id}/avatar/{avatar_id}`

- **Auth:** Public (unauthenticated).
- **Preconditions:** `owner` exists with `status == 'active'`, `avatar` belongs to `owner` with `status == 'active'`, AND `owner` has `>= 1` `approved` speaker participation on an event with `status <> 'draft'`. Otherwise returns `404 not_found`.
- **Response `200 OK`:** Raw `image/webp` byte stream with headers:
  - `Content-Type: image/webp`
  - `Cache-Control: public, max-age=86400, immutable` (**only** on `200 OK`!)
  - `X-Content-Type-Options: nosniff`
  - `Content-Disposition: inline; filename="avatar.webp"`
- **Non-`200` error responses (`404` / `503` / `500`):** The Axum handler catches `Err(err)` from `fetch_public_speaker_avatar`, converts `loco_rs::Error::from(err).into_response()`, and explicitly inserts `Cache-Control: no-store` so missing/retired/suspended avatars (`404`) and transient storage failures (`503` with `Retry-After`) are never cached by browsers or shared proxies.
- **Production Nginx passthrough (`deploy/nginx/nginx.conf.template`):** Because `location /api/` includes `deploy/nginx/api-headers.conf` (`proxy_hide_header Cache-Control;` + `add_header Cache-Control "no-store" always;`), add a dedicated regex location right before `location /api/` so upstream `Cache-Control` passes through while preserving rate limiting and single-header HSTS:
  ```nginx
  # Public speaker avatars (API-106): pass upstream Cache-Control through (200 OK emits
  # `public, max-age=86400, immutable`; 404/503 emit `no-store` in Axum).
  location ~ ^/api/v1/speakers/[^/]+/avatar/[^/]+$ {
      limit_req zone=api burst=${PROXY_API_BURST} nodelay;
      error_page 429 = @rate_limited;
      add_header Strict-Transport-Security "max-age=15552000; includeSubDomains" always;
      proxy_hide_header Strict-Transport-Security;
      proxy_pass http://api_upstream;
  }
  ```

---

## 4. Frontend UX & CSP contracts

1. **`AccountPage.tsx` (`frontend/src/pages/me/AccountPage.tsx`):**
   - Add a **`"Hồ sơ diễn giả"`** `<Card id="speaker-profile">` below `"Cập nhật tên hiển thị"` with:
     - `TextInput` for `headline` (`"Chức danh / Giới thiệu ngắn"`, max `160` chars).
     - `TextareaField` for `default_speaker_bio` (`"Tiểu sử diễn giả mặc định"`, max `2000` chars with `${countChars(defaultBio.trim())}/2000` counter).
     - Three `type="url"` `TextInput`s for `github_url`, `linkedin_url`, and `website_url` (validated client-side via `validateHttpsProfileUrl` requiring `https://` and `<= 512` chars; cleared cleanly by emptying the input and saving).
     - Submits `PATCH /api/v1/me` without `name` (sending `null` for cleared fields) and updates `AuthContext` via `setUserDirectly(updated)`. If the user has an approved talk (or wants to preview), note how their public portfolio appears at `/speakers/{user.id}` once at least one talk is approved.
2. **`ApplyToSpeakPage.tsx` & `SubmissionForm.tsx`:**
   - On `ApplyToSpeakPage.tsx` (create mode), pass `initialValues={{ speaker_bio: user?.default_speaker_bio ?? '' }}` and `defaultBioOption={{ currentDefaultBio: user?.default_speaker_bio ?? null }}` to `SubmissionForm`.
   - In `SubmissionForm.tsx`, when `defaultBioOption` is present:
     - Show a subtle hint when `speaker_bio` was pre-filled from `user.default_speaker_bio` (*"Đã điền sẵn từ Hồ sơ diễn giả của bạn. Bạn có thể chỉnh riêng cho sự kiện này."*).
     - Render a checkbox **`"Lưu làm tiểu sử diễn giả mặc định cho các sự kiện sau"`** (`save_as_default_bio`, defaulting to `true` when `currentDefaultBio` is empty and unchecked when `currentDefaultBio` already exists so per-event edits do not overwrite the saved default unless explicitly ticked).
     - Include `save_as_default_bio` in `POST /api/v1/events/{eventId}/speaker-submissions` (`API-21`) and sync `user.default_speaker_bio` in `AuthContext` upon `201 Created`.
3. **`PublicSpeakerAvatar.tsx` (`frontend/src/components/speakers/PublicSpeakerAvatar.tsx`):**
   - Renders a native `<img src={avatarUrl} alt={decorative ? '' : name} width={size} height={size} loading="lazy" decoding="async" className="user-avatar-img" />` inside `.user-avatar .user-avatar-{32|40|96}` (permitted directly by `img-src 'self' blob:`, avoiding authenticated `Blob` fetches on public pages), falling back automatically to initials or `<User />` icon when `avatarUrl` is `null` or emits `onError`.
4. **`ProgramTab.tsx` & `EventDetailPage.tsx`:**
   - Render `PublicSpeakerAvatar` (`size={40}`, `decorative`), speaker name linked to `/speakers/${speaker.id}` when `speaker.has_portfolio !== false`, optional `speaker.headline` subtitle, and compact `https://`-verified social links (`GitHub`, `LinkedIn`, `Website` with `target="_blank" rel="noopener noreferrer"`).
5. **`SpeakerPortfolioPage.tsx` (`frontend/src/pages/public/SpeakerPortfolioPage.tsx`) & `App.tsx`:**
   - Register public `<Route path="/speakers/:speakerId" element={<SpeakerPortfolioPage />} />` in `frontend/src/App.tsx`.
   - Render profile header card (`PublicSpeakerAvatar` `size={96}`, `name`, `headline`, `total_talks` badge, `https://`-verified external links, multi-line `bio`) + chronological list of approved talks (badged `Sắp diễn ra` / `Đã kết thúc`, formatted in `Asia/Ho_Chi_Minh` via `formatDateRange` / `formatSessionTimeSlot`, linking back to `/events/${talk.event.id}?tab=program`), plus a clean Vietnamese `EmptyState` on `404`.
6. **`AdminSubmissionDetailPage.tsx`:**
   - Display `submission.applicant.headline`, fallback default `bio` (when per-submission `speaker_bio` was left blank), and `https://`-verified social links in the `"Ứng viên diễn giả"` panel.
7. **Zero inline styles:** All layout/spacing classes (`speaker-portfolio-hero`, `speaker-social-links`, `program-speaker-row`, `program-speaker-link`) live in `frontend/src/styles/global.css` (`style-src 'self'`).

---

## 5. File and interface map

| File | Planned change |
|---|---|
| `migration/src/mYYYYMMDD_HHMMSS_add_user_speaker_profile_fields.rs` & `migration/src/lib.rs` | Generate migration adding `headline`, `default_speaker_bio`, `github_url`, `linkedin_url`, `website_url` + `NOT VALID` / `VALIDATE CONSTRAINT` length & `^https://` checks on `users`. |
| `src/models/_entities/users.rs` | Regenerate via `cargo loco db entities` (never hand-edited). |
| `src/models/users.rs` & `src/models/speaker_submissions.rs` | Add length constants, `Validator` rules on `users::ActiveModel`, `has_approved_non_draft_speaker_talk`, `find_ids_with_approved_public_talks`, and `list_approved_public_portfolio_talks`. |
| `src/errors.rs` | Map the 5 new `ck_users_*` `23514` constraint names in `CONSTRAINT_ERRORS`. |
| `src/extractors/valid_json.rs` | Add `single_line_nonempty_double_option` and `multi_line_nonempty_double_option` + unit tests (`absent` vs `null` vs `""` vs `whitespace` vs `NUL`). |
| `src/authz/policies.rs` | Update `is_public_program_entry` (`Q45(b)` `speaker_status == Active`), add `can_view_public_speaker_portfolio` and `can_view_public_speaker_avatar`, plus exhaustive truth-table unit tests. |
| `src/services/identity.rs` & `src/controllers/me.rs` | Add `ProfilePatch`, lock `users FOR UPDATE` on non-noop `update_profile`, and extend `UpdateMeParams` (`API-09`) with `double_option` + `https_required` + `url` validation. |
| `src/views/users.rs` & `src/views/speaker_submissions.rs` | Add the 5 profile fields to `UserView` (`API-08`); update `ApplicantView` (`API-38..41`, `API-73`) to read live `users` fields with legacy `speaker_profiles` fallback; enrich `PublicProgramSpeakerView` (`API-16`). |
| `src/services/speaker_submissions.rs` & `src/controllers/speaker_submissions.rs` | Support optional `save_as_default_bio: Option<bool>` on `API-21` inside the submission transaction in global lock order. |
| `src/services/events.rs` & `src/services/submission_files.rs` | Filter `events::public_program` (`API-16`) in SQL to `users.status = 'active'` (`Q45(b)`), batch-load active `user_avatars` (`Q61`) + `has_portfolio`, and enforce active speaker check in `presign_shared_program_slide` (`API-75`). |
| `src/services/avatars.rs`, `src/services/speakers.rs` (new, exported in `src/services/mod.rs`), `src/views/speakers.rs` (new, exported in `src/views/mod.rs`), `src/controllers/speakers.rs` (generated, registered in `src/controllers/mod.rs` & `src/app.rs`) | Extract `read_stored_avatar_bytes`, implement `get_public_portfolio` (`API-105`) and `fetch_public_speaker_avatar` (`API-106`, emitting `public, max-age=86400, immutable` on `200` and `no-store` on `404`/`503`), and wire `/api/v1/speakers/{speaker_id}` + `/api/v1/speakers/{speaker_id}/avatar/{avatar_id}` before `api_fallback_routes()`. |
| `deploy/nginx/nginx.conf.template` | Add `location ~ ^/api/v1/speakers/[^/]+/avatar/[^/]+$` before `location /api/` (keeping `limit_req zone=api`, `error_page 429 = @rate_limited`, HSTS `add_header` + `proxy_hide_header Strict-Transport-Security`, omitting `api-headers.conf`) so upstream `Cache-Control` passes through in production. |
| `tests/requests/speakers.rs` (new, registered in `tests/requests/mod.rs`) & `tests/requests/{me,program_agenda_and_slides}.rs` | End-to-end integration tests for `PATCH /me` `double_option` & `https://` validation, `ApplicantView` live profile fields + legacy fallback, `API-21` `save_as_default_bio`, `Q45(b)` active-speaker program/slide/portfolio filtering + reactivation, `Q61` batch avatars, and `API-105..106` `404` non-enumeration & MinIO WebP byte streaming. |
| `frontend/src/types/api.ts` & `frontend/src/lib/validation.ts` | Add speaker profile & portfolio TS interfaces, `validateHttpsProfileUrl`, and `toSafeHttpsHref`. |
| `frontend/src/components/speakers/PublicSpeakerAvatar.tsx` | Native lazy `<img>` speaker avatar component with initials/icon fallback (`img-src 'self' blob:`). |
| `frontend/src/pages/me/{AccountPage,ApplyToSpeakPage}.tsx` & `frontend/src/components/submissions/SubmissionForm.tsx` | Add `"Hồ sơ diễn giả"` card on `/me`, pre-fill `speaker_bio` on `/events/:eventId/apply`, and wire `"Lưu làm tiểu sử diễn giả mặc định"`. |
| `frontend/src/components/events/ProgramTab.tsx`, `frontend/src/pages/public/{EventDetailPage,SpeakerPortfolioPage}.tsx`, `frontend/src/pages/admin/AdminSubmissionDetailPage.tsx`, `frontend/src/App.tsx`, & `frontend/src/styles/global.css` | Render program speaker avatars/headlines/links, add `/speakers/:speakerId` `SpeakerPortfolioPage`, surface applicant profile fields in Admin review, and add CSP-safe CSS classes (`0` inline styles) + Vitest component/page tests. |

---

## 6. Implementation tasks

### Task 1: Additive `users` speaker-profile migration, entity regeneration, and model validation

**Files:**
- Create: `migration/src/mYYYYMMDD_HHMMSS_add_user_speaker_profile_fields.rs` (via `cargo loco generate migration add_user_speaker_profile_fields`)
- Modify: `migration/src/lib.rs`, `src/models/_entities/users.rs` (regenerated via `cargo loco db entities`), `src/models/users.rs`, `src/errors.rs`, `src/extractors/valid_json.rs`

- [ ] **Step 1: Generate migration and write raw PostgreSQL `up`/`down` SQL** with `SET LOCAL lock_timeout = '5s';`, nullable `headline`, `default_speaker_bio`, `github_url`, `linkedin_url`, `website_url` columns, and `NOT VALID` + `VALIDATE CONSTRAINT` checks (`ck_users_headline_len`, `ck_users_default_speaker_bio_len`, `ck_users_github_url`, `ck_users_linkedin_url`, `ck_users_website_url`).
- [ ] **Step 2: Run `cargo loco db migrate` and `cargo loco db entities`** (against dev & test DBs) so `src/models/_entities/users.rs` picks up the 5 new `Option<String>` columns without manual edits.
- [ ] **Step 3: Write failing unit tests** in `src/extractors/valid_json.rs` and `src/models/users.rs` covering `single_line_nonempty_double_option` / `multi_line_nonempty_double_option` (`absent -> None`, `null -> Some(None)`, `"" / "  \t " -> Some(None)`, non-empty trimmed -> `Some(Some(...))`, `\0 -> Err`), `users::ActiveModel` `Validatable` length/`https_required`/`url` enforcement, and DB `CHECK` constraint mapping in `src/errors.rs`.
- [ ] **Step 4: Implement helpers, `users::Validator` extensions, and `CONSTRAINT_ERRORS` entries**, then run `cargo test --lib valid_json` and `cargo test --lib models::users` until green.

### Task 2: Extend `API-08` (`UserView`), `API-09` (`PATCH /api/v1/me`), `ApplicantView` (`API-38/39`), and `API-21` (`save_as_default_bio`)

**Files:**
- Modify: `src/views/users.rs`, `src/controllers/me.rs`, `src/services/identity.rs`, `src/views/speaker_submissions.rs`, `src/controllers/speaker_submissions.rs`, `src/services/speaker_submissions.rs`, `tests/requests/me.rs`, `tests/requests/speaker_submissions.rs`

- [ ] **Step 1: Write failing HTTP integration tests** in `tests/requests/me.rs` and `tests/requests/speaker_submissions.rs` asserting:
  1. `GET /api/v1/me` returns the 5 new keys (`null` initially) without leaking internal columns; `AdminUserView` (`API-43/44`) inherits them cleanly via `#[serde(flatten)]`.
  2. `PATCH /api/v1/me` with `{"name": "New Name"}` preserves existing `headline`/`default_speaker_bio`/links; `PATCH /api/v1/me` with `{"headline": "...", "github_url": "https://github.com/fcaj"}` preserves `name`; `{"github_url": null}` and `{"github_url": "   "}` both clear `github_url` to `null`; `{}` is a no-op leaving `updated_at` unchanged.
  3. `PATCH /api/v1/me` rejects `http://`, `javascript:alert(1)`, malformed URLs, `> 160` char `headline`, `> 2000` char `default_speaker_bio`, and `> 512` char URLs with `400 validation_failed` (`https_required` / `url` / `length`).
  4. `API-38` and `API-39` (`ApplicantView`) return live `users.{headline, default_speaker_bio, github_url, linkedin_url, website_url}` for post-v1.2 applicants, while still falling back to `speaker_profiles` when `users` fields are `NULL` and a legacy row exists.
  5. `API-21` with `save_as_default_bio: true` atomically persists `users.default_speaker_bio` on `201 Created` (and leaves `users.default_speaker_bio` untouched when `save_as_default_bio` is `false` or omitted).
- [ ] **Step 2: Implement `UserView`, `UpdateMeParams` (`ValidatedUpdateMe`), locked `identity::update_profile`, `ApplicantView::new`, and `API-21` `save_as_default_bio`.** Also check `tests/` and `tests_e2e/` for any exact-key assertions on `UserView` or `ApplicantView`.
- [ ] **Step 3: Run `cargo test --test mod requests::me` and `cargo test --test mod requests::speaker_submissions`** and verify green.

### Task 3: `Q45(b)` + `Q61` on `API-16`/`API-75` and Public Speaker Portfolio & Avatar (`API-105..106`)

**Files:**
- Create: `src/controllers/speakers.rs` (via `cargo loco generate controller speakers`), `src/services/speakers.rs`, `src/views/speakers.rs`, `tests/requests/speakers.rs`
- Modify: `src/authz/policies.rs`, `src/models/{users,speaker_submissions}.rs`, `src/services/{avatars,events,submission_files,mod}.rs`, `src/views/{speaker_submissions,mod}.rs`, `src/controllers/{events,mod}.rs`, `src/app.rs`, `deploy/nginx/nginx.conf.template`, `tests/requests/{program_agenda_and_slides,mod}.rs`

- [ ] **Step 1: Write failing unit & HTTP/MinIO integration tests** (`src/authz/policies.rs` + `tests/requests/speakers.rs`) covering:
  1. **Exhaustive policy truth tables** for `is_public_program_entry`, `can_view_public_speaker_portfolio`, and `can_view_public_speaker_avatar`.
  2. **`Q45(b)` on `API-16` & `API-75`:** An approved speaker who is suspended via `API-45` immediately disappears from `GET /api/v1/events/{id}/program` (`meta.total_items` decrements accurately with zero short-page pagination bug, while `events.approved_speaker_count` stays intact) and `API-75` returns `404 not_found`; reactivating via `API-46` immediately restores them on `API-16` and `API-75`.
  3. **`Q61` on `API-16` & `API-106`:** Uploading an avatar via `API-54` populates `speaker.avatar_url = "/api/v1/speakers/{speaker_id}/avatar/{avatar_id}"` on `API-16` and `API-105`; unauthenticated `GET /api/v1/speakers/{speaker_id}/avatar/{avatar_id}` returns `200 image/webp` bytes matching MinIO with `Cache-Control: public, max-age=86400, immutable` and `X-Content-Type-Options: nosniff`. Retiring/replacing or deleting (`API-55`) the avatar makes the old `avatar_id` return `404` with `Cache-Control: no-store`.
  4. **`API-105..106` anti-enumeration matrix:** Unknown UUID, malformed UUID, plain verified attendee, user with only `pending`/`rejected`/`withdrawn` speaker submissions, user approved only on a `draft` event, user approved only on a `cancelled` event (`API-105`), and `suspended` user with an approved talk on a `published` event **all** return identical `404 not_found` bodies with `Cache-Control: no-store` (never `403`).
  5. **`API-105` content & privacy guarantees:** Lists only `approved` talks on `published` and `completed` events (omitting `draft`/`cancelled` events and `pending`/`rejected`/`withdrawn` proposals), resolves `bio` (`default_speaker_bio` -> latest approved `speaker_bio`), and never leaks `email`, `online_url`, `notes_to_admin`, `review_note`, `object_key`, or numeric IDs.
- [ ] **Step 2: Implement policies, model queries, `read_stored_avatar_bytes`, `events::public_program` SQL filter + batch avatar enrichment, `API-75` active-speaker check, `speakers` controller/service/views (`public, max-age=86400, immutable` on `200` and `no-store` on errors), and the `location ~ ^/api/v1/speakers/[^/]+/avatar/[^/]+$` block in `deploy/nginx/nginx.conf.template`.** Ensure `controllers::speakers::routes()` is registered before `api_fallback_routes()` in `src/app.rs`.
- [ ] **Step 3: Run `cargo test --lib authz`, `cargo test --test mod requests::speakers`, and `cargo test --test mod requests::program_agenda_and_slides`** and verify green.

### Task 4: Frontend Speaker Profile card (`/me`), `SubmissionForm` pre-fill, Program avatars/links, and `/speakers/:speakerId`

**Files:**
- Create: `frontend/src/components/speakers/PublicSpeakerAvatar.tsx`, `frontend/src/pages/public/SpeakerPortfolioPage.tsx`, `frontend/src/pages/public/SpeakerPortfolioPage.test.tsx`
- Modify: `frontend/src/types/api.ts`, `frontend/src/lib/validation.ts`, `frontend/src/pages/me/{AccountPage,ApplyToSpeakPage}.tsx`, `frontend/src/components/submissions/SubmissionForm.tsx`, `frontend/src/components/events/ProgramTab.tsx`, `frontend/src/pages/public/EventDetailPage.tsx`, `frontend/src/pages/admin/AdminSubmissionDetailPage.tsx`, `frontend/src/App.tsx`, `frontend/src/styles/global.css` (+ update/add Vitest suites for `AccountPage`, `ApplyToSpeakPage`, and `ProgramTab`)

- [ ] **Step 1: Consult `modern-web-guidance` skill**, then write failing Vitest tests covering:
  1. `AccountPage`: rendering initial speaker profile values, validating `https://` URLs (`http://` and `javascript:` rejected inline), saving `PATCH /api/v1/me` without clobbering `name`, clearing fields to `null`, and updating `AuthContext`.
  2. `ApplyToSpeakPage` + `SubmissionForm`: pre-filling `speaker_bio` from `user.default_speaker_bio`, allowing per-event bio override, and submitting `save_as_default_bio`.
  3. `ProgramTab`: rendering `<img loading="lazy">` for `speaker.avatar_url`, falling back to initials on image error/absence, rendering `speaker.headline`, and linking speaker name to `/speakers/:speakerId` (only when `has_portfolio !== false`).
  4. `SpeakerPortfolioPage` (`/speakers/:speakerId`): rendering speaker bio, headline, `https://`-only external links, upcoming/past approved talks linking to `/events/:eventId?tab=program`, and clean `404` `EmptyState`.
- [ ] **Step 2: Implement types, URL validators (`validateHttpsProfileUrl`, `toSafeHttpsHref`), `PublicSpeakerAvatar`, `AccountPage` `"Hồ sơ diễn giả"` card, `ApplyToSpeakPage` / `SubmissionForm` pre-fill, `ProgramTab` speaker row, `SpeakerPortfolioPage`, `AdminSubmissionDetailPage` applicant fields, `/speakers/:speakerId` route in `App.tsx`, and CSP-safe styles in `global.css` (zero inline `style={{...}}`).**
- [ ] **Step 3: Run full verification gates:**
  - `cargo fmt --all -- --check`
  - `cargo clippy --all-targets -- -D warnings`
  - `cargo test`
  - `npm.cmd --prefix frontend run lint`
  - `npm.cmd --prefix frontend test`
  - `npm.cmd --prefix frontend run build`

---

## 7. Completion criteria & review questions for user

Before authorizing implementation, please confirm if these product details look right:

1. **Public portfolio eligibility & anti-enumeration (`API-105..106`):** `GET /api/v1/speakers/{speaker_id}` returns `200` **only** when the account is `active` and has `>= 1` `approved` talk on a `published` or `completed` event (returning `404` for everyone else, including unapproved applicants, plain attendees, and suspended accounts). Meanwhile `API-106` (`GET /api/v1/speakers/{speaker_id}/avatar/{avatar_id}`) allows any non-draft event (`published`, `completed`, `cancelled`) while `active` so avatars on a cancelled event's `API-16` program tab never break. Keep this split?
2. **`Q45(b)` suspension behavior:** Suspending an account (`API-45`) immediately hides that speaker from `API-16` public programs, `API-75` shared program slide downloads, `API-105` portfolios, and `API-106` public avatars without mutating `event_participations.status` or `events.approved_speaker_count`—so reactivating (`API-46`) restores them cleanly. Confirm?
3. **Bio fallback order:** `API-16` prefers per-event `speaker_submissions.speaker_bio` (falling back to `users.default_speaker_bio`), whereas `API-105` (`/speakers/:speakerId`) prefers `users.default_speaker_bio` (falling back to the speaker's latest approved `speaker_bio`). Confirm?
