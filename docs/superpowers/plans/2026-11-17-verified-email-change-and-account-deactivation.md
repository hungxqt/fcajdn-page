# Self-Service Verified Email Change and Account Deactivation Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.
>
> **Execution boundary:** This document is a plan only. Do not implement code, run migrations, install dependencies, commit, or deploy until the user reviews this plan and explicitly authorizes execution. Resolve available equivalents of the template's skill names when implementation is requested. Do not modify `docs/SYSTEM_DESIGN.md`, `install.ps1`, or `docs/superpowers/plans/2026-11-17-ticket-check-in.md` during planning.

**Goal:** Enable signed-in users to safely change their email address via a two-step mailbox-verified flow (preserving `v1.5`/`v1.6` mailbox ownership guarantees) and permanently close their own account via self-service deactivation (preserving historical FK integrity, `V52` last-admin protection, and `v1.7` FIFO waitlist auto-promotion).

**Architecture:**
1. **Two-Step Verified Email Change (`API-87..89`):** Add `pending_email`, `email_change_token_hash`, `email_change_requested_at`, `email_change_sent_at`, `email_change_notice_sent_at`, `email_change_request_tv`, and `email_change_generation` on `users`. Step 1 (`API-87`, `POST /api/v1/me/email-change`) verifies `current_password` under `SEC-02` Argon2id lockout/timing rules outside DB locks, checks normalized `new_email` uniqueness against `users.email`, records the pending challenge bound to `token_version`, and enqueues two secret-free `AuthEmailWorker` jobs (`EmailChangeConfirm` issuing an OS CSPRNG SHA-256 token link to `pending_email`, and `EmailChangeNotice` alerting the current `users.email`, both covered by `auth_email_sweep`). Step 2 (`API-88`, `POST /api/v1/me/email-change/confirm`) requires the authenticated `CurrentUser` (preventing cross-account confused-deputy link clicks), locks `users FOR UPDATE`, verifies the unexpired SHA-256 token digest and `request_tv`, handles `23505` email-uniqueness races, sets `email = pending_email`, stamps **both** `email_verified_at = now()` and `email_ownership_verified_at = now()` (`account_verification_method = 'email_link'`), appends an immutable `account_verification_audits` row (`event_kind = 'ownership_established'`, `method = 'email_link'`, `source = 'email_change'`), clears outstanding reset/verification tokens, increments `token_version + 1` to revoke other sessions, and returns a fresh `LoginResponse`. `API-89` (`DELETE /api/v1/me/email-change`) cancels a pending request idempotently and bumps `email_change_generation`.
2. **Self-Service Account Deactivation (`API-90`):** Add terminal `AccountStatus::Deactivated` (`status = 'deactivated'` + `deactivated_at TIMESTAMPTZ`), keeping self-closure distinct from Admin `suspended` accounts across `CurrentUser`, `identity::login`, `admin_users`, and `waitlist`. After Argon2id verification of `current_password` outside locks, execute one locking transaction strictly in global lock order (`events FOR UPDATE` in ascending `id` -> `event_participations FOR UPDATE` -> `speaker_submissions` / `speaker_submission_fallbacks` / `attendee_applications` -> `users FOR UPDATE` in ascending `id` -> `user_avatars FOR UPDATE` / `notification_preferences` -> leaf `outbox_events`): cancel/withdraw all active participations on upcoming `published` events (`attendee/registered` decrements `registered_count - 1` and runs `waitlist::promote_eligible_in_tx`; `attendee/pending` cancels and runs `waitlist::promote_eligible_in_tx`; `attendee/waitlisted` cancels; `speaker/approved` withdraws and decrements `approved_speaker_count - 1`; `speaker/pending` withdraws and resolves `requested` fallback to `speaker_withdrawn`), enforce `V52` last-active-admin protection (`409 cannot_deactivate_last_admin`), disable `notification_preferences`, retire active/pending avatars for S3 purge, clear all pending auth tokens, increment `token_version + 1`, and enqueue `waitlist.promoted` outbox jobs post-commit.

**Tech Stack:** Existing Rust 1.95.0, Loco 1.3.1, Axum 0.8, SeaORM 2.0, PostgreSQL 17, Argon2id (`loco_rs::hash`), Tera embedded auth mail templates, React 19, TypeScript, Vite, Vitest, and Testing Library. Zero new Rust crates, zero new npm packages.

**Spec:** Finding 8 in `docs/superpowers/2026-11-17-feature-recommendations.md` and sections 1–6 below. Baseline references: `src/services/{identity,auth_email,admin_users,participation,speaker_submissions,waitlist,avatars}.rs`, `src/models/{users,account_verification_audits,notification_preferences}.rs`, `src/workers/auth_email.rs`, `src/tasks/auth_email_sweep.rs`, `migration/src/{m20261201_000001_extend_users,m20261501_000001_account_verification_and_ownership}.rs`, `deploy/postgres/{roles,harden}.sql`, `deploy/nginx/nginx.conf.template`, `AGENTS.md`, and `.claude/skills/loco/SKILL.md`. All new contracts in this document are **Proposed / Pending review**.

---

## Global constraints

- Follow `AGENTS.md`, `.claude/skills/loco/SKILL.md`, and `.claude/skills/loco/doctrine.md`.
- **“Generate, then edit.”** Generate the schema migration via:
  - `cargo loco generate migration add_email_change_and_account_deactivation`
  Register at `// inject-above` in `migration/src/lib.rs`, run `cargo loco db migrate` and `cargo loco db entities`, and never hand-edit `src/models/_entities/`. Never modify already-applied migrations.
- **“Use the batteries.”** Reuse `AuthEmailWorker` (`enqueue_auth_email`), `AuthMailer`, `auth_email_sweep`, `tokens::generate` / `tokens::hash`, `loco_rs::hash`, `begin_locking_tx`, `waitlist::promote_eligible_in_tx`, `outbox::enqueue_after_commit`, and `ValidJson` / `normalized_email`. Add zero Rust crates and zero npm packages.
- **“Fat model, slim controller.”** Keep `users` finders/token lookups on `src/models/users.rs`, append-only audit persistence/queries on `src/models/account_verification_audits.rs`, bulk preference disablement on `src/models/notification_preferences.rs`, pure authorization predicates on `src/authz/policies.rs`, multi-aggregate transaction orchestration in `src/services/{identity,auth_email}.rs`, and thin HTTP handlers in `src/controllers/me.rs`.
- **PostgreSQL migration, role & `harden.sql` hard invariants:**
  1. Raw SQL in `up`/`down` omits manual `BEGIN`/`COMMIT` (SeaORM wraps each migration in a transaction) and starts with `SET LOCAL lock_timeout = '5s';`.
  2. Every `CHECK` constraint added or replaced on existing tables (`users`, `account_verification_audits`) uses `ADD CONSTRAINT ... NOT VALID;` followed immediately by `ALTER TABLE ... VALIDATE CONSTRAINT ...;`.
  3. All DDL runs cleanly as `NOSUPERUSER` `app_owner` (`deploy/postgres/roles.sql`).
  4. `deploy/postgres/harden.sql` revokes `DELETE` on `users`, `event_participations`, `attendee_applications`, `speaker_submissions`, `speaker_submission_files`, `speaker_submission_fallbacks`, and `user_avatars`, and revokes `UPDATE, DELETE` on `account_verification_audits`. Zero rows in those tables are ever hard-deleted; no new tables are introduced, so `App::truncate` in `src/app.rs` requires no new table entries.
- **Security & privacy hard invariants (`SEC-02`, `SEC-03`, `v1.5`/`v1.6`, `V52`):**
  1. Never run Argon2id inside an open DB transaction or while holding row locks; always gate `verify_blocking` / `dummy_verify` on `argon2_semaphore` and record wrong `current_password` attempts via `record_failed_login` (`SEC-02`).
  2. Never place raw tokens, email addresses, or rendered mail bodies in `pg_loco_queue` (`AuthEmailArgs` stays strictly `{ user_id, kind, generation }`), logs (`tracing`), or error payloads.
  3. Never echo user-supplied `name` or `pending_email` inside `AuthMailer` templates (`SEC-03`).
  4. Route `/api/v1/me/email-change` and `/api/v1/me/deactivate` through Nginx's `zone=auth` (`10 r/min`, `burst=${PROXY_AUTH_BURST}`) in `deploy/nginx/nginx.conf.template`, matching `/api/v1/me/password`.
- **Concurrent workspace file note:** Re-read `migration/src/lib.rs`, `src/errors.rs`, `src/models/event_tickets.rs`, `frontend/src/App.tsx`, `frontend/src/types/api.ts`, and `frontend/src/lib/errors.ts` right before editing so uncommitted `ticket-check-in` (`API-70..72`) changes remain intact.
- Future verification commands before completion: `cargo fmt --all`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `npm.cmd --prefix frontend run lint`, `npm.cmd --prefix frontend test`, and `npm.cmd --prefix frontend run build`.

---

## 1. Verified baseline and scope

Inspected on 2026-11-17. Recheck before implementation.

| Existing file | Relevant current behavior |
|---|---|
| `migration/src/m20261201_000001_extend_users.rs` (lines 35–42) | Defines `ck_users_email_lowercase`, `ck_users_status CHECK (status IN ('active','suspended'))`, `ck_users_status_reason CHECK (status = 'active' OR status_reason IS NOT NULL)`, and `ck_users_counters`. |
| `migration/src/m20261501_000001_account_verification_and_ownership.rs` (lines 49–124) | Defines `ck_users_verification_method` (`IN ('email_link', 'admin_manual')`), `ck_users_email_ownership_requires_account`, and `account_verification_audits` with `uq_account_verification_audits_target_kind UNIQUE (target_user_id, event_kind)`, `ck_account_verification_audits_source` (`'verify_email'`, `'establish_email_ownership'`, `'admin_manual'`), and `ck_account_verification_audits_method_source`. |
| `deploy/postgres/harden.sql` (lines 7–16) | Enforces `REVOKE DELETE ON users, ... FROM app_runtime;` and `REVOKE UPDATE, DELETE ON account_verification_audits FROM app_runtime;`. |
| `src/authz/mod.rs` & `src/extractors/current_user.rs` | `AccountStatus` has `Active` and `Suspended`; `CurrentUser` checks `tv == user.token_version` and rejects `AccountStatus::Suspended` with `403 account_suspended`. |
| `src/services/identity.rs` (lines 172–207, 528–600, 678–754, 988–1165) | Implements `verify_blocking`, `dummy_verify`, `record_failed_login`, `issue_session`, `change_password` (`LoginResult`), and `request_email_ownership` / `confirm_email_ownership` (`request_tv`-bound challenge). |
| `src/workers/auth_email.rs`, `src/services/auth_email.rs`, `src/tasks/auth_email_sweep.rs`, `src/mailers/auth.rs` | `AuthEmailArgs { user_id, kind, generation }` issues CSPRNG SHA-256 tokens in `auth_email::issue_token` right before SMTP delivery; `auth_email::sweep_unsent` recovers unsent jobs (`*_sent_at IS NULL`) after `SWEEP_GRACE_SECONDS` (120s). |
| `src/services/admin_users.rs` (lines 402–577) | Implements `suspend_with_avatar`, `reactivate_with_avatar`, and `change_role_with_avatar` (locking active Admins + target + actor in `users.id ASC` order to enforce `V52`). |
| `src/services/{participation,speaker_submissions,waitlist}.rs` | `participation::cancel_in_tx_full` decrements `registered_count` on `registered` and calls `waitlist::promote_eligible_in_tx` (`src/services/waitlist.rs:463`) on `registered` and `pending` cancellations; `speaker_submissions::withdraw_proposal` decrements `approved_speaker_count` on `approved` and resolves `requested` fallbacks to `OutcomeReason::SpeakerWithdrawn` on `pending`. |
| `src/controllers/me.rs` & `frontend/src/pages/me/{AccountPage,EmailOwnershipConfirmPage}.tsx` | Exposes `/api/v1/me` profile, password, and email-ownership endpoints; `AccountPage.tsx` and `EmailOwnershipConfirmPage.tsx` have no email-change or self-deactivation UI. |

### Proposed product and security decisions (for user review)

1. **API numbering (`API-87..90`):** Following `API-01..69` (`main`), `API-70..72` (check-in), `API-73..83` (Wave 1 Plans 2–5), and `API-84..86` (Wave 2 Plan 7), this plan uses **`API-87..90`**.
2. **Conflict vs. anti-enumeration on authenticated `API-87` (`POST /api/v1/me/email-change`):**
   - Because `/me` (`API-08`) surfaces the caller's own `pending_email_change` banner and `API-89` (`DELETE /api/v1/me/email-change`) cancels it, silently returning `202` without storing `pending_email` when `new_email` collides with an existing `users.email` would still expose a trivial 1-step oracle via `GET /api/v1/me` while leaving legitimate users waiting for an email that was never sent.
   - Instead, `API-87` returns explicit **`409 email_already_exists`** (matching the pre-existing `email_already_exists` entry in `frontend/src/lib/errors.ts:9`) when `new_email` already exists in `users.email`, protected by four layered controls:
     1. Authenticated active verified `CurrentUser`.
     2. Mandatory `current_password` Argon2id verification **before** the uniqueness check (`SEC-02` `record_failed_login` lockout after 5 wrong passwords + `argon2_semaphore` concurrency cap).
     3. Reverse-proxy rate limiting in `deploy/nginx/nginx.conf.template` (`location = /api/v1/me/email-change` in `zone=auth`, `10 r/min`).
     4. Per-account request cooldown (`settings.auth.email_resend_cooldown_seconds = 60s` on `email_change_requested_at`, returning `429 rate_limited` with `Retry-After`).
   - Unconfirmed `pending_email` values on *other* rows are **not** unique-constrained, preventing an attacker from squatting an unconfirmed `pending_email` to block the real mailbox owner; the first user to confirm via `API-88` claims `users.email`, and any racing confirm cleanly receives `409 email_already_exists` (`23505` on `users_email_key`).
3. **Authenticated `CurrentUser` confirmation + seamless session rotation on `API-88` (`POST /api/v1/me/email-change/confirm`):**
   - Matching `API-59` (`POST /api/v1/me/email-ownership/confirm`), `API-88` requires `CurrentUser` (`actor.id` + `email_change_request_tv == actor_tv`). If an attacker enters `victim@corp.com` in `API-87` and the victim clicks the emailed link in their own browser (logged out or logged in as `victim`), `API-88` refuses to bind `victim@corp.com` to the attacker's account. If the legitimate user opens the link on a second device, `<RequireAuth>` + `LoginPage.tsx` already preserves `state.from = "/me/email-change?token=..."` across login (and `identity::login` does not bump `token_version`).
   - On confirmation, `API-88` bumps `token_version + 1` (revoking every older JWT on other devices) and returns `200 OK` `LoginResponse` with a freshly minted JWT for the confirming tab—matching `POST /api/v1/me/password` (`API-10`).
4. **Canonical `v1.5` verification method & append-only audit evolution:**
   - The repository's canonical email-token verification method in `ck_users_verification_method` and `ck_account_verification_audits_method` is **`'email_link'`** (`VerificationMethod::EmailLink`). Confirming `API-88` sets `email_verified_at = verified_at`, `email_ownership_verified_at = verified_at`, and `account_verification_method = 'email_link'`.
   - Because `account_verification_audits` has `REVOKE UPDATE, DELETE` (`deploy/postgres/harden.sql:9`) and a user may already have an `'ownership_established'` row (from `verify_email` or `establish_email_ownership`) and may change emails more than once over their account lifetime, the migration replaces the table-wide `uq_account_verification_audits_target_kind` with partial unique index `uq_account_verification_audits_account_once` (`WHERE event_kind = 'account_verified'`) plus `ix_account_verification_audits_target_time`, and adds `'email_change'` (`VerificationSource::EmailChange`) to `ck_account_verification_audits_source` and `ck_account_verification_audits_method_source`. `find_with_actor_for_target` returns the latest `ownership_established` row for `API-44`.
5. **Dedicated `AccountStatus::Deactivated` (`status = 'deactivated'` + `deactivated_at`):**
   - Self-closure sets `status = 'deactivated'`, `deactivated_at = now()`, `status_changed_at = now()`, `status_changed_by = actor.id`, and optional `status_reason` (`1..=1000` chars or `NULL`), rather than overloading Admin `suspended`.
   - Login, `CurrentUser`, and authenticated identity challenges (`API-58/59` email ownership, `API-57` actor check) return `403 account_deactivated` (`AppError::AccountDeactivated`); unauthenticated verification flows (`API-02` `verify_email`, `API-03` `resend-verification`) require `AccountStatus::Active` (`InvalidToken` / `Ok(None)`); and Admin mutations (`API-45` `suspend`, `API-46` `reactivate`, `API-49` `change_role`, and `API-57` `verify-account` target check) reject mutating a `deactivated` user with `409 invalid_state_transition` so voluntary account closure is never confused with or undone as a temporary disciplinary suspension.

---

## 2. Database, audit, and auth-email contracts

### 2.1. Schema migration (`add_email_change_and_account_deactivation`)

```sql
SET LOCAL lock_timeout = '5s';

-- 1. Extend users with two-step email change challenge & self-deactivation columns
ALTER TABLE users
  ADD COLUMN pending_email               varchar(254),
  ADD COLUMN email_change_token_hash     varchar(64),
  ADD COLUMN email_change_requested_at   timestamptz,
  ADD COLUMN email_change_sent_at        timestamptz,
  ADD COLUMN email_change_notice_sent_at timestamptz,
  ADD COLUMN email_change_request_tv     integer,
  ADD COLUMN email_change_generation     integer NOT NULL DEFAULT 0,
  ADD COLUMN deactivated_at              timestamptz;

-- 2. Update user status & counter constraints using NOT VALID + VALIDATE CONSTRAINT
ALTER TABLE users DROP CONSTRAINT ck_users_status;
ALTER TABLE users
  ADD CONSTRAINT ck_users_status
    CHECK (status IN ('active', 'suspended', 'deactivated')) NOT VALID;
ALTER TABLE users VALIDATE CONSTRAINT ck_users_status;

ALTER TABLE users DROP CONSTRAINT ck_users_status_reason;
ALTER TABLE users
  ADD CONSTRAINT ck_users_status_reason
    CHECK (
      (status = 'suspended' AND status_reason IS NOT NULL)
      OR status IN ('active', 'deactivated')
    ) NOT VALID;
ALTER TABLE users VALIDATE CONSTRAINT ck_users_status_reason;

ALTER TABLE users DROP CONSTRAINT ck_users_counters;
ALTER TABLE users
  ADD CONSTRAINT ck_users_counters
    CHECK (
      token_version >= 0
      AND failed_login_attempts >= 0
      AND email_verification_generation >= 0
      AND password_reset_generation >= 0
      AND email_change_generation >= 0
    ) NOT VALID;
ALTER TABLE users VALIDATE CONSTRAINT ck_users_counters;

ALTER TABLE users
  ADD CONSTRAINT ck_users_deactivated_at
    CHECK ((status = 'deactivated') = (deactivated_at IS NOT NULL)) NOT VALID,
  ADD CONSTRAINT ck_users_pending_email_valid
    CHECK (
      pending_email IS NULL
      OR (
        pending_email = lower(btrim(pending_email))
        AND char_length(pending_email) BETWEEN 3 AND 254
        AND pending_email <> email
      )
    ) NOT VALID,
  ADD CONSTRAINT ck_users_email_change_state
    CHECK (
      (
        pending_email IS NULL
        AND email_change_token_hash IS NULL
        AND email_change_requested_at IS NULL
        AND email_change_sent_at IS NULL
        AND email_change_notice_sent_at IS NULL
        AND email_change_request_tv IS NULL
      )
      OR
      (
        pending_email IS NOT NULL
        AND email_change_requested_at IS NOT NULL
        AND email_change_request_tv IS NOT NULL
        AND email_change_request_tv >= 0
        AND (email_change_token_hash IS NULL) = (email_change_sent_at IS NULL)
        AND (email_change_token_hash IS NULL OR email_change_token_hash ~ '^[0-9a-f]{64}$')
      )
    ) NOT VALID;

ALTER TABLE users VALIDATE CONSTRAINT ck_users_deactivated_at;
ALTER TABLE users VALIDATE CONSTRAINT ck_users_pending_email_valid;
ALTER TABLE users VALIDATE CONSTRAINT ck_users_email_change_state;

CREATE UNIQUE INDEX uq_users_email_change_token_hash
  ON users (email_change_token_hash)
  WHERE email_change_token_hash IS NOT NULL;

CREATE INDEX ix_users_email_change_unsent
  ON users (email_change_requested_at ASC)
  WHERE pending_email IS NOT NULL
    AND (email_change_sent_at IS NULL OR email_change_notice_sent_at IS NULL);

-- 3. Allow append-only ownership re-establishment audits on confirmed email changes
ALTER TABLE account_verification_audits
  DROP CONSTRAINT uq_account_verification_audits_target_kind;

CREATE UNIQUE INDEX uq_account_verification_audits_account_once
  ON account_verification_audits (target_user_id)
  WHERE event_kind = 'account_verified';

CREATE INDEX ix_account_verification_audits_target_time
  ON account_verification_audits (target_user_id, verified_at DESC, id DESC);

ALTER TABLE account_verification_audits
  DROP CONSTRAINT ck_account_verification_audits_source,
  DROP CONSTRAINT ck_account_verification_audits_method_source;

ALTER TABLE account_verification_audits
  ADD CONSTRAINT ck_account_verification_audits_source
    CHECK (source IN ('verify_email', 'establish_email_ownership', 'admin_manual', 'email_change')) NOT VALID,
  ADD CONSTRAINT ck_account_verification_audits_method_source CHECK (
    (method = 'admin_manual'
      AND event_kind = 'account_verified'
      AND source = 'admin_manual'
      AND actor_user_id IS NOT NULL
      AND actor_user_id <> target_user_id)
    OR
    (method = 'email_link'
      AND source = 'verify_email'
      AND event_kind IN ('account_verified', 'ownership_established')
      AND actor_user_id IS NULL
      AND reason IS NULL)
    OR
    (method = 'email_link'
      AND source IN ('establish_email_ownership', 'email_change')
      AND event_kind = 'ownership_established'
      AND actor_user_id IS NOT NULL
      AND actor_user_id = target_user_id
      AND reason IS NULL)
  ) NOT VALID;

ALTER TABLE account_verification_audits VALIDATE CONSTRAINT ck_account_verification_audits_source;
ALTER TABLE account_verification_audits VALIDATE CONSTRAINT ck_account_verification_audits_method_source;
```

*(Dev-only `down` drops the new indexes/constraints, restores the previous `CHECK` constraints, and drops the added columns on `users`.)*

### 2.2. `AuthEmailWorker`, `AuthMailer`, and `auth_email_sweep` extension

Extend `AuthEmailKind` (`src/workers/auth_email.rs`) with two variants:
1. **`AuthEmailKind::EmailChangeConfirm` (`"email_change_confirm"`):**
   - Queue unique key: `auth:email_change_confirm:{user_id}:{generation}`.
   - In `auth_email::issue_token` (`src/services/auth_email.rs`), under `users FOR UPDATE`:
     - Verifies `args.generation == user.email_change_generation`, `user.account_status()? == AccountStatus::Active`, `user.email_verified_at.is_some()`, `user.pending_email.is_some()`, `user.email_change_request_tv == Some(user.token_version)`, and `email_change_requested_at` within `settings.auth.auth_request_max_age_minutes` (60 min).
     - Generates a 32-byte OS CSPRNG base64url token + 64-char SHA-256 hex digest (`tokens::generate()`), stores `email_change_token_hash = Some(digest)` and `email_change_sent_at = Some(sent_at)`, populates `IssuedAuthEmail.email` with **`pending_email`** and `IssuedAuthEmail.raw_token = Some(raw_token)`, commits (releasing the row lock before SMTP), and sends `{frontend_url}/me/email-change?token={raw_token}` to `pending_email` using embedded Tera templates `src/mailers/auth/email_change_confirm/{subject,text,html}.t`.
2. **`AuthEmailKind::EmailChangeNotice` (`"email_change_notice"`):**
   - Queue unique key: `auth:email_change_notice:{user_id}:{generation}`.
   - Carries **no token** (`IssuedAuthEmail.raw_token` changes from `RawToken` to `Option<RawToken>`, set to `None` here, while `IssuedAuthEmail.email` is populated with the current **`user.email`**).
   - Under `users FOR UPDATE`, verifies `args.generation == user.email_change_generation`, `user.account_status()? == AccountStatus::Active`, `user.pending_email.is_some()`, `user.email_change_request_tv == Some(user.token_version)`, and `email_change_requested_at` within `auth_request_max_age_minutes`; stamps `email_change_notice_sent_at = Some(sent_at)`, commits, and sends a security alert to the current `user.email` (`src/mailers/auth/email_change_notice/{subject,text,html}.t`) linking to `{frontend_url}/me` (with **no** `?token=` query parameter) so the owner can cancel (`API-89`), change their password (`API-10`), or revoke all sessions (`API-07`) if unauthorized.
   - `AuthEmailWorker::perform` (`src/workers/auth_email.rs:116-122`) passes `issued.raw_token.as_ref().map(RawToken::expose)` into `AuthMailer::build_email` (`src/mailers/auth.rs:30-66`), whose parameter becomes `raw_token: Option<&str>` (token-bearing kinds require `Some(tok)` or return `AppError::Internal`, while `EmailChangeNotice` builds `{frontend_url}/me` without `?token=`).
   - `SEC-03` invariant: neither template interpolates `user.name` or `pending_email`.
3. **`auth_email::sweep_unsent` (`src/services/auth_email.rs` / `src/tasks/auth_email_sweep.rs`):**
   - Adds two `SWEEP_BATCH` queries using `ix_users_email_change_unsent` (`status = 'active'`, `email_verified_at IS NOT NULL`, `pending_email IS NOT NULL`, `email_change_request_tv = token_version`, `email_change_requested_at BETWEEN oldest AND newest`):
     - `email_change_sent_at IS NULL` → re-enqueues `AuthEmailKind::EmailChangeConfirm`.
     - `email_change_notice_sent_at IS NULL` → re-enqueues `AuthEmailKind::EmailChangeNotice`.

---

## 3. API contracts (`API-87..90` + `UserView` / `AdminUserView` extensions)

### 3.1. Additive fields on `UserView` & `AdminUserView`

On `UserView` (`src/views/users.rs`, returned only to `/me/*`, `/auth/login`, and Admin user views):
```json
{
  "pending_email_change": {
    "pending_email": "new.address@example.com",
    "requested_at": "2026-11-17T16:30:00Z",
    "expires_at": "2026-11-18T16:30:00Z"
  }
}
```
- `pending_email_change` is `null` when `user.pending_email` is `None` or when the challenge has already expired past `email_verification_ttl_hours` (`COALESCE(email_change_sent_at, email_change_requested_at) + ttl < Utc::now()`).
- Never exposes `email_change_token_hash`, `email_change_generation`, or `email_change_request_tv`.

On `AdminUserView` (`src/views/admin.rs`):
- Adds `"deactivated_at": "2026-11-17T17:00:00Z"` (`null` unless `status == "deactivated"`).
- `API-43` (`GET /api/v1/admin/users?status=deactivated`) and `API-66` (`GET /api/v1/admin/waitlist?applicant_status=deactivated`) accept `"deactivated"` via `AccountStatus::from_str`.

### 3.2. New endpoints (`src/controllers/me.rs`)

Because `loco_rs::prelude::format::json` does not emit `Cache-Control: no-store` in `cargo test` (outside the Nginx reverse proxy), all four handlers in `src/controllers/me.rs` explicitly attach `Cache-Control: no-store`—using `format::render().header("Cache-Control", "no-store").json(...)` on `200 OK` responses (matching `me.rs:148-150`) and `(StatusCode::ACCEPTED, [(header::CACHE_CONTROL, "no-store")], AxumJson(...)).into_response()` on `202 Accepted`.

| ID | Method & Path | Auth | Request Body | Success Response & Domain Errors |
|---|---|---|---|---|
| **`API-87`** | `POST /api/v1/me/email-change` | `CurrentUser` | `{ "current_password": "...", "new_email": "..." }` (`normalized_email`, `<= 254` chars) | `202 Accepted` `{ "message": "...", "user": UserView }`. Errors: `400 validation_failed` (`new_email` invalid or `same_as_current`), `401 unauthorized` / `401 invalid_credentials` (wrong password or `locked_until > now`), `403 email_not_verified` / `account_suspended` / `account_deactivated`, `409 email_already_exists`, `429 rate_limited` (`Retry-After` header + `errors.retry_after_seconds` when within 60s cooldown), `503 service_unavailable`. |
| **`API-88`** | `POST /api/v1/me/email-change/confirm` | `CurrentUser` | `{ "token": "<43-char base64url>" }` (`1..=256` chars) | `200 OK` `LoginResponse` (`{ access_token, token_type: "Bearer", expires_in, user: UserView }`). Errors: `400 invalid_token` (missing `pending_email`, wrong/expired token, or `request_tv != actor_tv`), `401 unauthorized`, `403 account_suspended` / `account_deactivated`, `409 email_already_exists` (`23505` race if another user claimed `pending_email`). |
| **`API-89`** | `DELETE /api/v1/me/email-change` | `CurrentUser` | Empty body | `200 OK` `UserView` (`pending_email_change: null`; idempotent `200` if no pending change exists). Errors: `401 unauthorized`, `403 account_suspended` / `account_deactivated`. |
| **`API-90`** | `POST /api/v1/me/deactivate` | `CurrentUser` | `{ "current_password": "...", "reason"?: "..." }` (`reason` optional, `1..=1000` single-line chars) | `200 OK` `{ "message": "account_deactivated" }`. Errors: `400 validation_failed`, `401 unauthorized` / `401 invalid_credentials`, `403 account_suspended` / `account_deactivated`, `409 cannot_deactivate_last_admin` (`V52` guard), `503 service_unavailable`. |

### 3.3. New `AppError` variants (`src/errors.rs` & `src/controllers/me.rs`)

| Variant | HTTP Status | `error` code | Vietnamese `description` |
|---|---|---|---|
| `AppError::AccountDeactivated` | `403 Forbidden` | `account_deactivated` | `"Tài khoản đã được đóng."` |
| `AppError::EmailAlreadyExists` | `409 Conflict` | `email_already_exists` | `"Email này đã được đăng ký."` |
| `AppError::CannotDeactivateLastAdmin` | `409 Conflict` | `cannot_deactivate_last_admin` | `"Không thể đóng tài khoản của Admin hoạt động cuối cùng."` |
| `AppError::RateLimited { retry_after_seconds: u64 }` | `429 Too Many Requests` | `rate_limited` | `"Bạn thao tác quá nhanh. Vui lòng thử lại sau."` (`errors: { "retry_after_seconds": N }`) |

- Because `loco_rs::Error::CustomError` cannot carry HTTP headers (`src/app.rs:109`), `AppError::RateLimited { retry_after_seconds }` populates `errors = Some(json!({ "retry_after_seconds": retry_after_seconds }))` in `From<AppError> for loco_rs::Error`, and `controllers::me::request_email_change` wraps the service call in a controller helper `map_me_err(err: AppError) -> Result<Response>` (matching `map_submission_file_err` in `src/controllers/speaker_submissions.rs:113-126`) that intercepts `AppError::RateLimited { retry_after_seconds }` to build an explicit `StatusCode::TOO_MANY_REQUESTS` Axum `Response` carrying `[(header::RETRY_AFTER, secs.to_string()), (header::CACHE_CONTROL, "no-store".to_string())]` and the `{ "error": "rate_limited", "description": ..., "errors": { "retry_after_seconds": secs } }` JSON body.
- Also register `("23505", "users_email_key", || AppError::EmailAlreadyExists)` in `CONSTRAINT_ERRORS` (`src/errors.rs`) as a defense-in-depth safety net.

---

## 4. Service orchestration, lock order, and Frontend UX contracts

### 4.1. Cross-cutting token-invalidation & `AccountStatus::Deactivated` hooks in `src/services/identity.rs`

1. **Pending email-change invalidation:** Whenever an account's credentials, sessions, or active status are revoked—specifically in `identity::change_password`, `identity::reset_password`, `identity::logout_all`, `identity::suspend_in_tx`, `identity::confirm_email_change`, and `identity::deactivate_account`—any in-flight email-change challenge on that `users` row is cleared (`pending_email = None`, `email_change_token_hash = None`, `email_change_requested_at = None`, `email_change_sent_at = None`, `email_change_notice_sent_at = None`, `email_change_request_tv = None`, `email_change_generation + 1`) in the same transaction. Thus, if a user receives an unexpected `EmailChangeNotice` alert on their current email and either clicks **Đăng xuất tất cả thiết bị** (`API-07`) or **Đổi mật khẩu** (`API-10`), the attacker's pending email change is immediately dead.
2. **Complete `AccountStatus::Deactivated` handling across `identity.rs`:**
   - `login` (`src/services/identity.rs:590`), `request_email_ownership_in_tx` (`identity.rs:1016, 1043`, `API-58`), and `confirm_email_ownership` (`identity.rs:1114`, `API-59`): map `AccountStatus::Deactivated => return Err(AppError::AccountDeactivated)` (`403 account_deactivated`) alongside `AccountStatus::Suspended => return Err(AppError::AccountSuspended)` via a shared `ensure_active_status(status: AccountStatus) -> Result<(), AppError>` helper.
   - `verify_account_manual_in_tx` (`identity.rs:864, 875-895`, `API-57`): map `actor_row.account_status()?` via `ensure_active_status` (`403 account_deactivated` if the acting Admin was deactivated) and reject `target.account_status()? == AccountStatus::Deactivated` with `Err(AppError::InvalidStateTransition { from: "deactivated".into(), to: "verified".into() })` (`409 invalid_state_transition`).
   - `request_verification_resend_in_tx` (`identity.rs:340`, `API-03`) and `verify_email` (`identity.rs:458`, `API-02`): require `user.account_status()? == AccountStatus::Active` (`return Ok(None)` on resend; `return Err(AppError::InvalidToken)` on `verify_email`) so a deactivated unverified user can never issue or consume account-verification tokens.

### 4.2. Deactivation transaction & global lock order (`API-90`)

`identity::deactivate_account(ctx, actor, actor_tv, current_password, reason)`:
1. **Pre-lock credential check (zero DB locks held):**
   - Load `user` by `actor.id`; verify `user.token_version == actor_tv` and `ensure_active_status(user.account_status()?)?`.
   - If `user.locked_until.is_some_and(|u| u > now())`, call `dummy_verify` and return `401 invalid_credentials`.
   - Verify `current_password` via `verify_blocking` (`argon2_semaphore`). On mismatch, call `record_failed_login` (`SEC-02`) and return `401 invalid_credentials`.
2. **Locking transaction (up to 2 attempts if the caller concurrently created a participation in another tab between pre-read and user lock):**
   - Pre-query distinct `event_id`s where `event_participations.user_id = actor.id` and `event_participations.Column::Status.is_in(models::event_participations::ACTIVE_STATUSES)` (reusing `ACTIVE_STATUSES` rather than hardcoding status literals so Wave 2 Plan 10's `revision_requested` speaker status composes automatically).
   - Begin `begin_locking_tx(&ctx.db)` (`SET LOCAL lock_timeout = '3s'`) and read `tx_now = db_now(&tx)`.
   - **Step A — `events FOR UPDATE` (`ORDER BY events.id ASC`):**
     Lock all candidate `events` rows in ascending `id` order. Filter to upcoming open events: `event.status == "published" && event.starts_at > tx_now.to_utc()` (completed, cancelled, and already-started events keep their historical participation rows and counters untouched!).
   - **Step B — `event_participations FOR UPDATE` → child tables → leaf `outbox_events` (per upcoming `published` event in ascending `event.id` order):**
     - Lock `actor.id`'s active `event_participations` rows (`Column::Status.is_in(ACTIVE_STATUSES)`) on `event.id` (`ORDER BY id ASC FOR UPDATE`).
     - If `participation_type == "attendee"`:
       - `registered`: guarded transition `registered -> cancelled` (`cancelled_at = Some(tx_now)`), guarded decrement `events.registered_count - 1` (`event.registered_count -= 1`), then call `waitlist::promote_eligible_in_tx(&tx, &mut event)` and collect returned `waitlist.promoted` `outbox_ids`.
       - `pending`: guarded transition `pending -> cancelled` (`cancelled_at = Some(tx_now)`), then call `waitlist::promote_eligible_in_tx(&tx, &mut event)` and collect `outbox_ids` (freeing a `pending` slot opens capacity for FIFO promotion per `v1.7` `T4`).
       - `waitlisted`: guarded transition `waitlisted -> cancelled` (`cancelled_at = Some(tx_now)`).
     - If `participation_type == "speaker"`:
       - Lock `speaker_submissions` (`FOR UPDATE`) and `speaker_submission_fallbacks` (`FOR UPDATE`).
       - `let is_approved = part.status == "approved";` — if `is_approved`, guarded decrement `events.approved_speaker_count - 1`.
       - Transition `status -> "withdrawn"` (`cancelled_at = Some(tx_now)`).
       - If `!is_approved` (covering `"pending"` as well as Plan 10's `"revision_requested"`) and fallback `intent_status == "requested"`, resolve fallback to `intent_status = "cancelled"`, `outcome_reason = "speaker_withdrawn"`, `resolved_at = Some(tx_now)`.
     - *(Note: `waitlist::promote_eligible_in_tx` locks only `event_participations FOR UPDATE OF ep`, `attendee_applications FOR UPDATE`, and inserts into leaf `outbox_events` which has zero FKs to `users`, never touching `users` locks.)*
   - **Step C — `users FOR UPDATE` (`ORDER BY users.id ASC`, `V52` serialized):**
     - Lock `(role = 'admin' AND status = 'active') OR id = actor.id` in `ORDER BY users.id ASC FOR UPDATE` (matching `admin_users::change_role_with_avatar`).
     - Re-verify `locked_self.token_version == actor_tv`, `ensure_active_status(locked_self.account_status()?)?`, `locked_self.locked_until <= tx_now`, and `locked_self.password == user.password`.
     - **Self-race guard:** Verify zero remaining rows with `Column::Status.is_in(ACTIVE_STATUSES)` exist for `actor.id` on `published` events with `starts_at > tx_now` outside `candidate_event_ids` (if the user raced themselves in a second tab, rollback and retry once with the updated `event_id` list).
     - **`V52` Last-Active-Admin Guard:** Count `active_admin_count` (`u.role == "admin" && u.status == "active"`) across `locked_users`. If `!policies::can_deactivate_self(locked_self.role()?, locked_self.account_status()?, active_admin_count)` (i.e. `role == Admin && active_admin_count <= 1`), return `Err(AppError::CannotDeactivateLastAdmin)` (`409 cannot_deactivate_last_admin`), rolling back all Step B changes cleanly.
   - **Step D — `user_avatars FOR UPDATE` (`ORDER BY id ASC`), `notification_preferences`, and `users` terminal update:**
     - Lock any `pending`/`active` `user_avatars` rows for `actor.id` (`ORDER BY id ASC FOR UPDATE`), retire them (`retired_reason = 'removed'` for `active` or `'expired'` for `pending`, `purge_after = tx_now + purge_grace`), and bump `avatar_version + 1` if an `active` row was retired.
     - Disable all opt-in notification preferences (`notification_preferences::Model::disable_all_for_user(&tx, actor.id)` -> `SET email_enabled = false, updated_at = now() WHERE user_id = $1 AND email_enabled = true`, preserving `consented_at`).
     - Update `users`: `status = 'deactivated'`, `deactivated_at = Some(tx_now)`, `status_changed_at = Some(tx_now)`, `status_changed_by = Some(actor.id)`, `status_reason = normalized_reason`, clear all verification/reset/email-change token & challenge fields, reset `failed_login_attempts = 0` / `locked_until = None`, and increment `token_version + 1` and all three `*_generation + 1`.
   - Commit `tx`.
3. **Post-commit outbox dispatch:**
   - Call `outbox::enqueue_after_commit(ctx, id).await` for every `outbox_id` returned by `waitlist::promote_eligible_in_tx` (if queue enqueue fails, `outbox_sweep` delivers them automatically).

### 4.3. Frontend UX contracts (`/me` + `/me/email-change` + Admin views)

1. **`EmailChangeSection.tsx` (`frontend/src/components/account/EmailChangeSection.tsx`, mounted on `AccountPage.tsx`):**
   - Shows current `user.email`.
   - When `user.pending_email_change` is non-null: displays an `Alert` (`tone="info"`) naming `pending_email` and `formatEventDateTime(expires_at)` with a **Hủy yêu cầu** button (`DELETE /api/v1/me/email-change`, `API-89`) that updates `setUserDirectly(updatedUser)`.
   - Form with `new_email` (`type="email"`, `autoComplete="email"`) and `current_password` (`type="password"`, `autoComplete="current-password"`) submitting `POST /api/v1/me/email-change` (`API-87`). Displays field/conflict errors (`email_already_exists`, `same_as_current`, `invalid_credentials`, `rate_limited` with `retryAfterSeconds`).
2. **`EmailChangeConfirmPage.tsx` (`frontend/src/pages/me/EmailChangeConfirmPage.tsx`, routed at `/me/email-change` inside `<RequireAuth>` in `frontend/src/App.tsx`):**
   - Extracts `?token=` from `location.search` into component state on mount and immediately removes `?token=` from the URL bar via `navigate(..., { replace: true })` (matching `EmailOwnershipConfirmPage.tsx` so tokens never linger in history).
   - Displays the signed-in account (`user.name`, current `user.email`, and target `user.pending_email_change?.pending_email`) with an explicit **Xác nhận đổi email** button calling `POST /api/v1/me/email-change/confirm` (`API-88`).
   - On `200 OK` (`LoginResponse`): persists the rotated JWT via `saveSession(res.access_token, res.expires_in)` and updates context via `setUserDirectly(res.user)`, then renders a success confirmation card with a button back to `/me`.
3. **`DeactivateAccountSection.tsx` (`frontend/src/components/account/DeactivateAccountSection.tsx`, mounted at bottom of `AccountPage.tsx`):**
   - Danger-zone card with a **Đóng tài khoản** (`destructive-outline`) button opening an accessible confirmation `<Modal>`.
   - Modal explains the permanent closure consequences (upcoming registrations/proposals cancelled/withdrawn, notifications disabled, sessions revoked), requires `current_password`, accepts an optional `reason` (`<= 1000` chars), surfaces `cannot_deactivate_last_admin` / `invalid_credentials` inline inside the modal, and on `200 OK` calls `logout()` and navigates to `/login` (`state: { accountDeactivated: true }`).
4. **Status & audit label updates (`AuthContext.tsx`, `LoginPage.tsx`, `AccountSuspendedPage.tsx`, `AdminUsersPage.tsx`, `AdminUserDetailPage.tsx`, `lib/api.ts`, `lib/errors.ts`):**
   - Mark `/api/v1/me/email-change*` and `/api/v1/me/deactivate` non-retryable in `isNonRetryableMutation` (`frontend/src/lib/api.ts`).
   - Handle `account_deactivated` / `status === 'deactivated'` distinctly from `account_suspended` in `AuthContext.tsx`, `LoginPage.tsx`, `AccountSuspendedPage.tsx`, `AdminUsersPage.tsx`, and `AdminUserDetailPage.tsx` (disabling suspend/reactivate/role controls on `deactivated` users and adding `email_change` to `formatAuditSourceLabel`).

---

## 5. File and interface map

| File | Planned change |
|---|---|
| `migration/src/m20261117_*_add_email_change_and_account_deactivation.rs` (generated) | Add `users` email-change & `deactivated_at` columns, `NOT VALID` + `VALIDATE` constraints, partial indexes, and `account_verification_audits` multi-change ownership index/constraint updates (§2.1). |
| `migration/src/lib.rs` | Register new migration at `// inject-above`. |
| `src/models/_entities/users.rs` | Regenerate via `cargo loco db entities`. |
| `src/authz/mod.rs` & `src/authz/policies.rs` | Add `AccountStatus::Deactivated` (`"deactivated"`) and `policies::can_deactivate_self(role, status, active_admin_count)`. |
| `src/errors.rs` | Add `AccountDeactivated`, `EmailAlreadyExists`, `CannotDeactivateLastAdmin`, `RateLimited { retry_after_seconds }` (`errors.retry_after_seconds`), and `users_email_key` `CONSTRAINT_ERRORS` mapping. |
| `src/extractors/current_user.rs` | Map `AccountStatus::Deactivated` → `AppError::AccountDeactivated` (`403`). |
| `src/models/users.rs` | Add `find_by_email_change_token_hash` helper. |
| `src/models/account_verification_audits.rs` | Add `VerificationSource::EmailChange` (`"email_change"`); order `find_all_for_target` / `find_by_target_and_kind` deterministically so `find_with_actor_for_target` returns the latest `ownership_established` audit. |
| `src/models/notification_preferences.rs` | Add `disable_all_for_user(db, user_id)` (`SET email_enabled = false, updated_at = now()`). |
| `src/models/event_tickets.rs` | Ensure `evaluate_live_eligibility` maps `Deactivated` cleanly alongside `Suspended`. |
| `src/workers/auth_email.rs`, `src/services/auth_email.rs`, `src/mailers/auth.rs`, `src/mailers/auth/{email_change_confirm,email_change_notice}/*.t` | Add `AuthEmailKind::{EmailChangeConfirm, EmailChangeNotice}`, `IssuedAuthEmail { email: pending_email \| user.email, raw_token: Option<RawToken> }`, `AuthMailer::build_email(..., raw_token: Option<&str>)` (no `?token=` on `EmailChangeNotice`), `SEC-03`-safe Vietnamese Tera templates, and `sweep_unsent` recovery queries. |
| `src/services/participation.rs` & `src/services/speaker_submissions.rs` | Expose `pub(crate)` in-tx helpers (or shared participation-cancellation primitives) for `drop_counter` / `drop_speaker_counter` / fallback resolution so `identity::deactivate_account` reuses exact counter & fallback transitions without duplicating SQL. |
| `src/services/identity.rs` | Implement `request_email_change`, `confirm_email_change`, `cancel_email_change`, and `deactivate_account` (using `ACTIVE_STATUSES` and `!is_approved` fallback resolution); clear pending email-change fields in `change_password`, `reset_password`, `logout_all`, and `suspend_in_tx`; enforce `AccountStatus::Deactivated` across `login`, `request_verification_resend_in_tx`, `verify_email`, `verify_account_manual_in_tx` (actor `403` + target `409`), `request_email_ownership_in_tx`, and `confirm_email_ownership`. |
| `src/services/admin_users.rs` & `src/services/waitlist.rs` | Reject `suspend`, `reactivate`, and `change_role` on `Deactivated` targets with `409 invalid_state_transition`; accept `"deactivated"` in `WaitlistFilter::parse` (`API-66`). |
| `src/controllers/me.rs` & `src/views/{users,admin}.rs` | Add `API-87..90` routes/DTOs with explicit `Cache-Control: no-store` headers and `map_me_err` attaching `Retry-After` on `429 RateLimited`; add `PendingEmailChangeView` + `EmailChangeRequestResponse` on `UserView` and `deactivated_at` on `AdminUserView`. |
| `deploy/nginx/nginx.conf.template` | Add `location = /api/v1/me/email-change` and `location = /api/v1/me/deactivate` under `limit_req zone=auth burst=${PROXY_AUTH_BURST} nodelay;`. |
| `frontend/src/types/api.ts`, `frontend/src/lib/{api,errors}.ts` | Add `'deactivated'` to `UserStatus`, `PendingEmailChangeView`, `EmailChangeRequestResponse`, API client helpers (`requestEmailChange`, `confirmEmailChange`, `cancelEmailChange`, `deactivateMyAccount`), `isNonRetryableMutation` entries, and Vietnamese error messages. |
| `frontend/src/components/account/{EmailChangeSection,DeactivateAccountSection}.tsx`, `frontend/src/pages/me/{AccountPage,EmailChangeConfirmPage}.tsx`, `frontend/src/App.tsx` | Build `/me` email-change & account-deactivation sections, `/me/email-change` confirmation route, and wire into `AccountPage.tsx`. |
| `frontend/src/context/AuthContext.tsx`, `frontend/src/pages/auth/{LoginPage,AccountSuspendedPage}.tsx`, `frontend/src/pages/admin/{AdminUsersPage,AdminUserDetailPage}.tsx` | Handle `deactivated` status badges/filters/messages and `email_change` audit source label. |

---

## 6. Implementation tasks

### Task 1: Schema migration, entity regeneration, `AccountStatus::Deactivated`, and audit model updates

**Files:**
- Create: `migration/src/m20261117_*_add_email_change_and_account_deactivation.rs`
- Modify: `migration/src/lib.rs`, `src/models/_entities/users.rs`, `src/authz/{mod,policies}.rs`, `src/errors.rs`, `src/extractors/current_user.rs`, `src/models/{users,account_verification_audits,notification_preferences,event_tickets}.rs`
- Test: `tests/queue/db_roles.rs` and unit tests in `src/authz/{mod,policies}.rs` & `src/errors.rs`

- [ ] **Step 1: Write failing unit & role tests** for `AccountStatus::Deactivated` round-tripping, `policies::can_deactivate_self` truth table (`V52`), new `AppError` status/code/detail mappings (`403 account_deactivated`, `409 email_already_exists`, `409 cannot_deactivate_last_admin`, `429 rate_limited` with `errors.retry_after_seconds`), and `app_runtime` `DELETE` / `UPDATE` denial on `users` and `account_verification_audits` after the new migration.
- [ ] **Step 2: Generate migration, apply SQL per §2.1, run `cargo loco db migrate` & `cargo loco db entities`, and update `authz`, `errors`, `current_user`, `users`, `account_verification_audits`, and `notification_preferences`.**
- [ ] **Step 3: Run `cargo test --lib` and `cargo test --test queue`** and verify green.

### Task 2: `AuthEmailWorker`, `AuthMailer` templates, and `auth_email_sweep` support for email change

**Files:**
- Create: `src/mailers/auth/email_change_confirm/{subject,text,html}.t`, `src/mailers/auth/email_change_notice/{subject,text,html}.t`
- Modify: `src/workers/auth_email.rs`, `src/services/auth_email.rs`, `src/mailers/auth.rs`
- Test: `src/mailers/auth.rs` unit tests + `tests/workers/auth_email.rs` (or `tests/requests/email_change.rs` worker/sweep cases)

- [ ] **Step 1: Write failing mailer, worker, and sweep tests:**
  1. `AuthMailer::build_email` (updated to `raw_token: Option<&str>`) renders `EmailChangeConfirm` (`{frontend_url}/me/email-change?token=...` with `24 giờ` TTL) and token-free `EmailChangeNotice` (`{frontend_url}/me` with **no** `?token=` query param), returns `AppError::Internal` if a token-bearing kind receives `None`, and `SEC-03` adversarial `name` / HTML injection never appears in either body or subject.
  2. `AuthEmailWorker` + `auth_email::issue_token` issues a 43-char CSPRNG token (`SHA-256` stored in `email_change_token_hash`, `email_change_sent_at` stamped, `IssuedAuthEmail.email = pending_email`) for `EmailChangeConfirm`, stamps `email_change_notice_sent_at` with `IssuedAuthEmail.email = user.email` and `raw_token = None` for `EmailChangeNotice`, and skips stale generations, cancelled requests (`pending_email IS NULL`), mismatched `request_tv`, or inactive users.
  3. `auth_email::sweep_unsent` recovers unsent `EmailChangeConfirm` (`email_change_sent_at IS NULL`) and `EmailChangeNotice` (`email_change_notice_sent_at IS NULL`) older than `SWEEP_GRACE_SECONDS` (120s) without re-sweeping already-attempted rows.
- [ ] **Step 2: Implement `AuthEmailKind::{EmailChangeConfirm, EmailChangeNotice}`, templates, `IssuedAuthEmail.raw_token: Option<RawToken>`, `AuthMailer::build_email(..., raw_token: Option<&str>)`, `issue_token`, and `sweep_unsent` queries.**
- [ ] **Step 3: Run `cargo test auth_email` and `cargo test mailers::auth`** and verify green.

### Task 3: Two-step verified email change endpoints (`API-87..89`) and cross-flow invalidation

**Files:**
- Modify: `src/services/identity.rs`, `src/controllers/me.rs`, `src/views/users.rs`, `deploy/nginx/nginx.conf.template`
- Create: `tests/requests/email_change.rs` (registered in `tests/requests/mod.rs`)

- [ ] **Step 1: Write failing integration tests in `tests/requests/email_change.rs`:**
  1. **Happy path (`API-87` → `API-88`):** Requesting change with valid `current_password` + new email returns `202` (`Cache-Control: no-store`) with `user.pending_email_change`; `GET /api/v1/me` shows `pending_email_change`; confirming with the CSPRNG token (`API-88`, `Cache-Control: no-store`) updates `users.email`, sets **both** `email_verified_at` and `email_ownership_verified_at` (`account_verification_method = 'email_link'`), appends `account_verification_audits` (`event_kind = 'ownership_established'`, `method = 'email_link'`, `source = 'email_change'`, `actor_user_id = user.id`), works across **multiple sequential email changes** for the same user (proving `uq_account_verification_audits_target_kind` removal + `API-44` returning latest `ownership_audit`), revokes the old JWT (`401` on `/api/v1/me`), and returns a working new JWT in `LoginResponse`.
  2. **Security & edge cases:**
     - Wrong `current_password` on `API-87` returns `401 invalid_credentials` and increments `failed_login_attempts` (`SEC-02`), locking out on threshold.
     - `new_email` equal to current email → `400 validation_failed` (`same_as_current`); `new_email` already used by another user → `409 email_already_exists`; repeat request within 60s cooldown → `429 rate_limited` with both `Retry-After` HTTP header (`Cache-Control: no-store`) and `errors.retry_after_seconds`.
     - Cross-user token confirm (Bob submitting Alice's raw token on `API-88`) → `400 invalid_token` (`Alice`'s email untouched!).
     - Expired token (`> 24h`), replayed token, or token invalidated by `API-89` (`DELETE /api/v1/me/email-change`, `Cache-Control: no-store`), `API-10` (`change_password`), `API-06` (`reset_password`), or `API-07` (`logout-all`) → `400 invalid_token`.
     - Concurrent email-claim race (`23505` when User B registers or confirms `x@example.com` after User A requested `x@example.com`) → User A's `API-88` returns `409 email_already_exists` cleanly (never `500`).
- [ ] **Step 2: Implement `request_email_change`, `confirm_email_change`, `cancel_email_change`, cross-flow clearing in `identity.rs`, `me.rs` routes/handlers (`Cache-Control: no-store` + `map_me_err` `Retry-After`), `PendingEmailChangeView`, and Nginx `zone=auth` location.**
- [ ] **Step 3: Run `cargo test --test requests email_change`, `cargo test --test requests email_ownership`, and `cargo test --test requests me`** and verify green.

### Task 4: Self-service account deactivation (`API-90`), `V52` guard, and `v1.7` FIFO waitlist auto-promotion

**Files:**
- Modify: `src/services/{identity,admin_users,participation,speaker_submissions,waitlist}.rs`, `src/controllers/me.rs`, `src/views/admin.rs`
- Create: `tests/requests/account_deactivation.rs` (registered in `tests/requests/mod.rs`)

- [ ] **Step 1: Write failing integration tests in `tests/requests/account_deactivation.rs`:**
  1. **Credential & `V52` guards:** Wrong `current_password` returns `401 invalid_credentials` and increments `failed_login_attempts`; sole active Admin calling `API-90` returns `409 cannot_deactivate_last_admin` with zero participation/counter side effects; an Admin when a second active Admin exists succeeds (`200`, `Cache-Control: no-store`).
  2. **Upcoming participation cleanup & `v1.7` FIFO promotion:** Create a user holding:
     - Event A (upcoming `published`, full `capacity = 1`, `registered_count = 1`, even with `cancellation_deadline` already past, plus Waitlisted User W1): `attendee/registered` → cancelled, `registered_count` drops to `0`, W1 synchronously auto-promotes `waitlisted -> pending` (`MODE_AUTO_FIFO`), and `waitlist.promoted` outbox row is created & enqueued!
     - Event B (upcoming `published`, `capacity = 1`, `registered_count = 0`, user holds `attendee/pending`, plus Waitlisted User W2): `attendee/pending` → cancelled, W2 auto-promotes `waitlisted -> pending`!
     - Event C (upcoming `published`): `attendee/waitlisted` → cancelled.
     - Event D (upcoming `published`, user holds `speaker/approved`): `speaker/approved` → `withdrawn`, `approved_speaker_count` decremented by `1`, removed from `API-16` public program.
     - Event E (upcoming `published`, user holds non-approved active speaker row `speaker/pending` + `requested` fallback, discovered via `ACTIVE_STATUSES`): speaker row → `withdrawn`, fallback resolved to `cancelled` (`speaker_withdrawn`).
     - Event F (`completed` past event where user was `attendee/registered` and checked in): untouched (`registered` + `registered_count` preserved!).
     Run `ops::collect_snapshot` after `API-90` and assert **zero** counter or invariant drift (`healthy == true`).
  3. **Post-deactivation state, identity gates & Admin guards:** Old JWT immediately fails (`401`); re-login returns `403 account_deactivated`; `API-02` (`verify-email`) returns `400 invalid_token` and `API-03` (`resend-verification`) is a `202` no-op on a deactivated unverified row; `API-58/59` (`email-ownership`) and `API-57` actor checks return `403 account_deactivated` if deactivated under lock; `notification_preferences` are disabled; active `user_avatars` row is retired (`removed`); `API-45` (`suspend`), `API-46` (`reactivate`), `API-49` (`role`), and `API-57` (`verify-account` target) on a `deactivated` user all return `409 invalid_state_transition`; `API-43` `?status=deactivated` lists the user with `deactivated_at`.
- [ ] **Step 2: Implement `identity::deactivate_account` following the exact §4.2 lock order (`ACTIVE_STATUSES` + `!is_approved` fallback resolution), complete `AccountStatus::Deactivated` checks across `identity.rs` / `admin_users.rs` / `waitlist.rs`, and wire `POST /api/v1/me/deactivate` (`API-90`).**
- [ ] **Step 3: Run `cargo test --test requests account_deactivation`, `cargo test --test requests admin_users`, `cargo test --test requests waitlist`, and `cargo test --test requests ops_report`** and verify green.

### Task 5: Frontend `/me` email-change, `/me/email-change` confirm page, deactivation modal, and Admin UI updates

**Files:**
- Create: `frontend/src/components/account/{EmailChangeSection,DeactivateAccountSection}.tsx`, `frontend/src/pages/me/EmailChangeConfirmPage.tsx`, `frontend/src/pages/me/EmailChangeConfirmPage.test.tsx`, `frontend/src/components/account/AccountLifecycle.test.tsx`
- Modify: `frontend/src/types/api.ts`, `frontend/src/lib/{api,errors}.ts`, `frontend/src/App.tsx`, `frontend/src/pages/me/AccountPage.tsx`, `frontend/src/context/AuthContext.tsx`, `frontend/src/pages/auth/{LoginPage,AccountSuspendedPage}.tsx`, `frontend/src/pages/admin/{AdminUsersPage,AdminUserDetailPage}.tsx`

- [ ] **Step 1: Write Vitest + Testing Library tests:**
  - `EmailChangeSection`: validates input, submits `API-87`, renders pending banner (`pending_email` + expiry), cancels via `API-89`, and renders `409 email_already_exists` / `429 rate_limited` messages.
  - `EmailChangeConfirmPage`: strips `?token=` from URL via `replace`, displays current vs pending email, calls `API-88` on button click, saves rotated JWT via `saveSession` + updates `AuthContext` user without logging out, and handles `invalid_token` / `email_already_exists`.
  - `DeactivateAccountSection`: opens modal, requires `current_password`, surfaces `409 cannot_deactivate_last_admin` inside modal, and on `200` clears session and redirects to `/login` showing the closure confirmation banner.
  - `AdminUsersPage` / `AdminUserDetailPage`: renders `Đã đóng` badge for `deactivated` accounts, disables suspend/reactivate/role controls, and renders `Đổi địa chỉ email (email_change)` in audit details.
- [ ] **Step 2: Implement frontend API types/helpers, account components, `/me/email-change` route, and status/audit updates.**
- [ ] **Step 3: Run full verification gates:**
  - `cargo fmt --all --check`
  - `cargo clippy --all-targets -- -D warnings`
  - `cargo test`
  - `npm.cmd --prefix frontend run lint`
  - `npm.cmd --prefix frontend test`
  - `npm.cmd --prefix frontend run build`

---

## 7. Completion criteria & review questions for user

Before authorizing implementation, please confirm if these defaults look right:

1. **Explicit `409 email_already_exists` on `API-87` (protected by `CurrentUser` + Argon2id `current_password` + `SEC-02` lockout + Nginx `zone=auth` 10 r/min + 60s per-user cooldown):** Because `/me` displays `pending_email_change` and allows cancelling (`API-89`), explicit `409` avoids a broken UX where a user waits 24h for a confirmation email that could never be sent while keeping probing expensive and rate-limited. Confirm?
2. **Authenticated `CurrentUser` confirmation on `API-88` (`/me/email-change?token=...`) returning a fresh `LoginResponse`:** Prevents unsolicited victim-click confused-deputy email binding (matching `v1.5` `API-59` `/me/email-ownership`), revokes all other sessions (`token_version + 1`), and keeps the confirming browser tab seamlessly signed in. Confirm?
3. **Terminal `status = 'deactivated'` (`AccountStatus::Deactivated` + `deactivated_at`) distinct from Admin `suspended`:** Prevents voluntary self-closure from looking like or being accidentally toggled via Admin disciplinary suspension/reactivation (`API-45/46`), while cancelling upcoming participations (including past-`cancellation_deadline` seats before `starts_at`) so seats return to the `v1.7` FIFO waitlist. Confirm?
