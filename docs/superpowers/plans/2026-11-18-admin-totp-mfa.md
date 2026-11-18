# Admin Multi-Factor Authentication (RFC 6238 TOTP, Recovery Codes & Admin Policy) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.
>
> **Execution boundary:** This document is a plan only. Do not implement code, run migrations, install dependencies, commit, or deploy until the user reviews this plan and explicitly authorizes execution. Resolve available equivalents of the template's skill names when implementation is requested. Do not modify `docs/SYSTEM_DESIGN.md`, `install.ps1`, `docs/superpowers/2026-11-17-feature-recommendations.md`, or any other plan during planning.

**Goal:** Protect high-privilege Administrator accounts (and optionally any user who self-enrolls) with **RFC 6238 Time-Based One-Time Passwords (TOTP)**, **8 single-use SHA-256 recovery codes**, **AES-256-GCM encrypted TOTP secrets at rest**, **strictly monotonic 30-second step replay protection**, and a **`V52`-safe `require_mfa_for_admins` system governance policy** that can never lock out the platform.

**Architecture:**
1. **Zero-Plaintext-Secret Cryptography Using Existing Workspace Batteries:** Generate 20-byte (`160`-bit) CSPRNG TOTP secrets (`rand::rngs::OsRng`) and encrypt them at rest with **AES-256-GCM** (`aws-lc-rs 1.19.0`, already compiled in `Cargo.lock` via `rustls`) keyed by a dedicated 32-byte `settings.auth.mfa_encryption_key` (`MFA_ENCRYPTION_KEY`, boot-validated and domain-separated from `JWT_SECRET` and `UNSUBSCRIBE_TOKEN_SECRET`), binding `user_id` into GCM Associated Data (`AAD`) to prevent cross-user ciphertext transplant. Compute RFC 6238 6-digit `HMAC-SHA1` codes (`±1` 30s step window) and ~30-line pure-Rust RFC 4648 Base32 `otpauth://` URIs rendered client-side via `qrcode.react@4.2.0` (already in `frontend/package.json`).
2. **Append/In-Place `REVOKE DELETE`-Safe Schema (`add_user_totp_mfa`):** Add `user_totp_credentials` (`1:1` per user via `UNIQUE (user_id)`, transitioning in place across `'pending' | 'active' | 'disabled'` and wiping `secret_ciphertext`/`nonce` to `NULL` on `'disabled'`), `user_recovery_codes` (`code_hash CHAR(64)` SHA-256 hex, transitioning in place via `used_at` or `revoked_at` with zero `DELETE` statements), `mfa_enabled_at` + 5-minute `mfa_challenge_token_hash`/`mfa_challenge_expires_at` columns on `users`, and `require_mfa_for_admins BOOLEAN NOT NULL DEFAULT false` on `email_ownership_policies`. Harden `user_totp_credentials` and `user_recovery_codes` with `REVOKE DELETE ... FROM app_runtime` in `deploy/postgres/harden.sql` and child-first `App::truncate`.
3. **Two-Step Login (`API-04` → `API-107`) & Shared `SEC-02` Lockout:** When a user has active TOTP, `POST /api/v1/auth/login` (`API-04`) verifies the password without issuing a JWT or resetting `failed_login_attempts`, stores only the SHA-256 digest of a 5-minute CSPRNG `mfa_challenge_token`, and returns `200 OK { status: "mfa_required", mfa_challenge_token, expires_in: 300 }`. `POST /api/v1/auth/login/mfa` (`API-107`) verifies a 6-digit TOTP code (enforcing `matched_step > COALESCE(last_used_step, -1)` under `FOR UPDATE`) or consumes a recovery code, incrementing `users.failed_login_attempts` on failure and invalidating the challenge upon `SEC-02` lockout.
4. **Self-Service Enrollment (`API-108..110`) & `V52`-Safe Admin Policy (`API-62..64`, `RequireAdmin`):** Users set up, confirm/enable (minting 8 single-use recovery codes once and bumping `token_version + 1`), and disable TOTP (requiring `current_password` + second factor and bumping `token_version + 1`) under `/api/v1/me/mfa/totp/*`. Enabling `require_mfa_for_admins = true` (`API-63`) requires the acting Admin to already hold active MFA (`409 caller_mfa_required_first`), disabling MFA or demoting the last active MFA-enabled Admin while the policy is active is blocked (`409 last_mfa_admin_protected`), and `RequireAdmin` enforces `403 admin_mfa_enrollment_required` across `/api/v1/admin/*` while leaving `/api/v1/me/*` open for self-service enrollment.

**Tech Stack:** Rust 1.95.0, Loco 1.3.1, Axum 0.8, SeaORM 2.0, PostgreSQL 17, `aws-lc-rs 1.19` (already in `Cargo.lock`, zero new lockfile crates), `rand 0.9`, `sha2 0.10`, `base64 0.22`, `hex 0.4`, React 19, TypeScript, `qrcode.react 4.2.0` (already in `frontend/package.json`, zero new npm packages), Vite, Vitest, Testing Library.

**Spec:** Wave 3 Finding 19 (Rank #5 / item 18 in Wave 3 architecture report, assigned `API-107..110` after `API-98..106`). Baseline references: `src/controllers/{auth,me,admin_settings}.rs`, `src/services/{identity,tokens,email_ownership_policies,admin_users}.rs`, `src/extractors/current_user.rs`, `src/settings.rs`, `deploy/nginx/nginx.conf.template`, `deploy/postgres/harden.sql`, `src/app.rs`, `AGENTS.md`, `.claude/skills/loco/SKILL.md`, and `.claude/skills/loco/doctrine.md`. All new contracts in this document are **Proposed / Pending review**.

---

## Global constraints

- Follow `AGENTS.md`, `.claude/skills/loco/SKILL.md`, and `.claude/skills/loco/doctrine.md`.
- **“Generate, then edit.”** Use `cargo loco generate migration add_user_totp_mfa` to scaffold and wire the migration in `migration/src/lib.rs`, run `cargo loco db migrate` + `cargo loco db entities` to regenerate `src/models/_entities/` (**never** hand-edit `src/models/_entities/`), and keep domain finders/transitions on `src/models/{user_totp_credentials,user_recovery_codes,users,email_ownership_policies,email_ownership_policy_audits}.rs`.
- **“Use the batteries.”** Zero new npm packages (`qrcode.react@4.2.0` is already installed) and zero new crates downloaded into `Cargo.lock` (promote `aws-lc-rs = "1.19"` in `Cargo.toml` to use the exact `aws-lc-rs 1.19.0` already compiled in `Cargo.lock` alongside `rand`, `sha2`, `base64`, `hex`, and `loco_rs::hash::verify_password`). Never call `std::env::var` in application code; read all settings from `ctx.config` / `AppSettings`.
- **“Fat model, slim controller.”** Keep SQL queries, `FOR UPDATE` row locks, and state transitions on models, crypto + multi-model transaction orchestration in `src/services/totp_mfa.rs` / `src/services/identity.rs`, and thin request/response handlers in `src/controllers/{auth,me,admin_settings}.rs`. Never `.unwrap()` or `.expect()` in handlers or services.
- **Hard security & domain invariants (CRITICAL):**
  1. **Zero plaintext TOTP secrets or tokens at rest or in logs:** Plaintext 20-byte TOTP secrets are encrypted with `AES-256-GCM` (`12`-byte CSPRNG nonce + `user_id`-bound `AAD`) before touching PostgreSQL, wrapped in a zeroizing type with masked `Debug`, and wiped to `NULL` (`secret_ciphertext = NULL, nonce = NULL`) when disabled. `mfa_challenge_token` and recovery codes store **only** `SHA-256` hex digests in PostgreSQL; all request structs carrying passwords, TOTP codes, recovery codes, or challenge tokens omit `#[derive(Debug)]` and every MFA endpoint emits `Cache-Control: no-store`.
  2. **Strictly monotonic RFC 6238 replay protection:** Under `user_totp_credentials FOR UPDATE`, a 6-digit TOTP code matching candidate step `s ∈ {t - 1, t, t + 1}` (`30`s step) is accepted **if and only if** `s > COALESCE(last_used_step, -1)`, immediately persisting `last_used_step = s` (including during `API-109` `enable`, so the enrollment confirmation code can never be replayed on login or disable within the same `±1` window).
  3. **Up-front `locked_until > now()` enforcement & no `failed_login_attempts` reset before Step-2 completion (`SEC-02`):** Because `CurrentUser` (`src/extractors/current_user.rs:38-52`) does **not** check `user.locked_until` and `record_failed_login` (`src/services/identity.rs:541-547`) resets `failed_login_attempts = 0` when setting `locked_until`, **every** MFA operation — `login_mfa` (`API-107`, checked on the `FOR UPDATE` `users` row), `setup_totp` (`API-108`), `enable_totp` (`API-109`), and `disable_totp` (`API-110`, checked both pre-Argon2 and again on the `FOR UPDATE` `users` row, matching `identity::change_password` at `src/services/identity.rs:690-692`) — **must** immediately reject `locked_until.is_some_and(|until| until > now())` with `401 invalid_credentials` **before** running `verify_blocking` or evaluating any TOTP/recovery code. When MFA is active on `user`, Step-1 `POST /api/v1/auth/login` (`API-04`) **must not** reset `failed_login_attempts` or update `last_login_at`. Failed password/TOTP/recovery attempts on `API-107..110` increment `users.failed_login_attempts` (committed before returning `Err`) and, upon reaching `login_max_failed_attempts`, set `locked_until` and wipe `mfa_challenge_token_hash = NULL` so neither a stolen password nor a `CurrentUser` JWT can loop across lockout cycles for unlimited guesses.
  4. **100% `REVOKE DELETE` compatibility:** `deploy/postgres/harden.sql` revokes `DELETE` on `user_totp_credentials` and `user_recovery_codes` from `app_runtime`. Re-setup, disable, and recovery-code rotation update rows in place (`status = 'disabled'`, `revoked_at = now()`, `used_at = now()`) and **never** issue `DELETE`.
  5. **`V52`-safe Admin MFA governance:** Enabling `require_mfa_for_admins = true` (`API-63`) locks the acting Admin row `FOR UPDATE` first and rejects `409 caller_mfa_required_first` unless the caller already has `active` TOTP. While `require_mfa_for_admins == true`, disabling MFA (`API-110`) or demoting (`API-49`) the last active MFA-enabled Admin rejects `409 last_mfa_admin_protected` under deterministic ascending-`users.id` locking. `RequireAdmin` returns `403 admin_mfa_enrollment_required` on `/api/v1/admin/*` for unenrolled Admins while `/api/v1/me/*` (`CurrentUser`) stays accessible so any Admin can enroll TOTP on `AccountPage.tsx`.
  6. **Strict CSP compliance (`style-src 'self'; img-src 'self' blob:`):** Render QR codes locally via `<QRCodeSVG>` (`qrcode.react`) and style all new MFA UI via CSS classes in `frontend/src/styles/global.css` with **zero inline `style={{ ... }}` attributes** and zero external QR image URLs. When implementing frontend tasks, consult the `modern-web-guidance` skill first for OTP autofill (`autocomplete="one-time-code"`) and accessible modal/dialog patterns.
- Future verification commands before completion: `cargo fmt --all --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `npm.cmd --prefix frontend run lint`, `npm.cmd --prefix frontend test`, and `npm.cmd --prefix frontend run build`.

---

## 1. Verified baseline and scope

Inspected on 2026-11-18. Recheck before implementation.

| Existing file | Relevant current behavior |
|---|---|
| `Cargo.toml` (lines 50–56) & `Cargo.lock` (lines 409–416, 3702–3710) | `rand = "0.9"`, `sha2 = "0.10"`, `hmac = "0.12"`, `base64 = "0.22"`, `hex = "0.4"` are direct dependencies; `aws-lc-rs = "1.19.0"` (with `aead::AES_256_GCM`, `hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY`, `constant_time::verify_slices_are_equal`, and `zeroize`) is already compiled in `Cargo.lock` via `rustls`. |
| `frontend/package.json` (line 18) & `frontend/src/components/tickets/EventTicket.tsx` (lines 4, 111–120) | `qrcode.react@4.2.0` (`QRCodeSVG`) is already installed and used in production under CSP `style-src 'self'`. |
| `src/controllers/auth.rs` (lines 40–47, 100–108, 137–147) | `POST /api/v1/auth/login` (`API-04`) calls `identity::login` and always returns `LoginResponse` (`access_token`, `token_type`, `expires_in`, `user`) after password verification alone. |
| `src/services/identity.rs` (lines 516–600, 678–754) | `login` runs `dummy_verify` on unknown/locked accounts, `verify_blocking` under `argon2_semaphore()`, `record_failed_login` (`SEC-02`, resetting `failed_login_attempts = 0` when setting `locked_until`), checks `email_verified_at` and `AccountStatus`, resets lockout counters, and calls `issue_session`. `change_password` checks `user.locked_until > now()` before `verify_blocking`, bumps `token_version + 1`, and returns a fresh `LoginResult`. |
| `src/services/tokens.rs` (lines 11–48) | `RawToken` masks `Debug` (`RawToken(***)`); `tokens::generate()` produces a 43-char base64url 256-bit CSPRNG token + 64-char lowercase hex SHA-256 digest (`tokens::hash`). |
| `src/extractors/current_user.rs` (lines 18–86) | `CurrentUser` validates JWT `tv == user.token_version` and `status != Suspended` (does **not** check `locked_until`); `RequireAdmin` wraps `CurrentUser` and checks `actor.role == Role::Admin`. All `/api/v1/admin/*` handlers use `RequireAdmin`; `/api/v1/me/*` handlers use `CurrentUser`. |
| `deploy/nginx/nginx.conf.template` (lines 93–106, 120–125) | Applies `limit_req zone=auth` (`10 r/min`, `burst=${PROXY_AUTH_BURST}`) to `location /api/v1/auth/` and `location = /api/v1/me/password` (`SEC-02` password oracle), while `location /api/` allows `300 r/min` (`zone=api`). Without a dedicated `/api/v1/me/mfa/` block, `API-108..110` would fall into the `300 r/min` `zone=api` bucket. |
| `src/models/email_ownership_policies.rs` (lines 14–93), `src/services/email_ownership_policies.rs` (lines 29–272), `migration/src/m20261601_000001_email_ownership_policies.rs` (lines 24–54) | Singleton table `email_ownership_policies (id = 1)` + append-only `email_ownership_policy_audits` (`ck_email_ownership_policy_audits_setting_key` currently allows 2 keys) power `API-62` (`GET /admin/settings/email-ownership`), `API-63` (`PATCH /admin/settings/email-ownership`), and `API-64` (`GET /me/email-ownership-policy`), failing closed on DB errors and defaulting missing row `id = 1` cleanly. |
| `src/settings.rs` (lines 51–60, 774–960) & `config/{production,development,test}.yaml` | `AuthSettings` holds lockout/TTL settings; `production_findings` & `enforce_production` refuse production boot on weak/missing `JWT_SECRET`, `UNSUBSCRIBE_TOKEN_SECRET`, or non-HTTPS origins. |
| `deploy/postgres/harden.sql` (lines 7–22) & `src/app.rs` (lines 157–194) | `harden.sql` revokes `DELETE` on domain/audit tables from `app_runtime`; `App::truncate` truncates child tables before `users`. |
| `src/views/users.rs` (lines 138–200), `tests/requests/auth.rs` (lines 486–543), `tests/requests/email_ownership_policies.rs` (lines 188–275) | `UserView`, `EmailOwnershipPolicyView`, and `AdminEmailOwnershipSettingsView` have strict key-list snapshot assertions in `tests/requests/auth.rs` and `tests/requests/email_ownership_policies.rs` that must be updated in lockstep with additive fields. |
| `frontend/src/lib/api.ts` (lines 68–81, 219), `AuthContext.tsx` (lines 196–212), `LoginPage.tsx`, `AccountPage.tsx`, `AdminSettingsPage.tsx`, `Guards.tsx` | `LoginPage` handles single-step password login; `AccountPage` manages profile, avatar, email ownership, password, and `logoutAll`; `AdminSettingsPage` renders accessible `role="switch"` cards + audit history; `Guards.tsx` `RequireAdmin` gates `/admin/*` client routes. |

### Proposed product defaults (for user review)

1. **Assigned numbering (`Finding 19`, `API-107..110`):** Allocates `API-107` (`POST /api/v1/auth/login/mfa`), `API-108` (`POST /api/v1/me/mfa/totp/setup`), `API-109` (`POST /api/v1/me/mfa/totp/enable`), and `API-110` (`POST /api/v1/me/mfa/totp/disable`), plus additive extensions to `API-04`, `API-08`, and `API-62..64`.
2. **Self-enrollment open to any verified active user; optional policy enforcement scoped to Admins:** Any verified active user (`user` or `admin`) may voluntarily enable TOTP on `AccountPage.tsx`, while `require_mfa_for_admins` (default `false` for zero-friction upgrades and existing test compatibility) enforces TOTP enrollment specifically on `role = 'admin'` for `/api/v1/admin/*`.
3. **TOTP & Challenge parameters:** RFC 6238 `HMAC-SHA1`, `6` digits, `30`-second step, `±1` step clock-skew tolerance (`90`s total window) with strictly monotonic `last_used_step` anti-replay; `5`-minute (`300`s) TTL on `mfa_challenge_token`; `30`-minute (`1800`s) TTL on unverified `'pending'` TOTP setup secrets; `8` single-use `10`-character (`50`-bit CSPRNG) recovery codes formatted `XXXXX-XXXXX`.
4. **Backwards-compatible discriminated `API-04` response:** `POST /api/v1/auth/login` returns `{ "status": "authenticated", "access_token": "...", "token_type": "Bearer", "expires_in": 86400, "user": { ... } }` when MFA is not active (keeping top-level `access_token`/`user` keys intact for existing callers/tests) and `{ "status": "mfa_required", "mfa_challenge_token": "...", "expires_in": 300 }` when MFA is active.

---

## 2. Schema, cryptography & backend domain contracts

### 2.1. Settings & production boot validation (`src/settings.rs` & `config/*.yaml`)

Extend `AuthSettings` in `src/settings.rs`:

```rust
#[derive(Debug, Clone, Deserialize)]
pub struct AuthSettings {
    pub login_max_failed_attempts: i32,
    pub login_lockout_minutes: i64,
    pub email_verification_ttl_hours: i64,
    pub password_reset_ttl_minutes: i64,
    pub email_resend_cooldown_seconds: i64,
    pub auth_request_max_age_minutes: i64,
    /// Base64-encoded 32-byte (256-bit) AES-256-GCM key for encrypting TOTP secrets at rest.
    pub mfa_encryption_key: Secret,
    /// Issuer label in `otpauth://` URIs (1..=64 printable ASCII chars without `:`).
    #[serde(default = "default_mfa_issuer")]
    pub mfa_issuer: String,
    /// Step-2 login challenge TTL in seconds (60..=900, default 300).
    #[serde(default = "default_mfa_challenge_ttl_seconds")]
    pub mfa_challenge_ttl_seconds: i64,
    /// Pending TOTP setup secret TTL in minutes before confirmation is refused (5..=120, default 30).
    #[serde(default = "default_mfa_setup_ttl_minutes")]
    pub mfa_setup_ttl_minutes: i64,
}
```

- **Boot validation (`AuthSettings::validate` called in `AppSettings::from_config`):**
  - `STANDARD.decode(self.mfa_encryption_key.expose().trim())` must succeed and yield **exact length `32` bytes** (`MFA_KEY_BYTES = 32`) in all environments.
  - `mfa_issuer` trimmed length in `1..=64`, containing no `:` or control characters.
  - `mfa_challenge_ttl_seconds` in `60..=900`; `mfa_setup_ttl_minutes` in `5..=120`.
- **Production boot enforcement (`production_findings` & `enforce_production`):**
  - `config/production.yaml` sets `mfa_encryption_key: <%= get_env(name="MFA_ENCRYPTION_KEY") %>` (no default; documented in `config/production.yaml` header, `deploy/.env.prod.example`, and `deploy/docker-compose.prod.yml` `x-app-env`).
  - `config/development.yaml` uses fake dev-only base64 `MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY=` (`"0123456789abcdef0123456789abcdef"`); `config/test.yaml` uses fake test-only base64 `ZmVkY2JhOTg3NjU0MzIxMGZlZGNiYTk4NzY1NDMyMTA=` (`"fedcba9876543210fedcba9876543210"`).
  - `production_findings` refuses to boot in production if `MFA_ENCRYPTION_KEY`:
    1. is missing, invalid base64, or decodes to `!= 32` bytes,
    2. equals the known dev or test placeholder key, or
    3. shares key material with `JWT_SECRET` (first 32 bytes or raw string) or `UNSUBSCRIBE_TOKEN_SECRET` (strict cryptographic domain separation).

### 2.2. Cryptography & TOTP contract (`src/services/totp_mfa.rs`)

Promote `aws-lc-rs = "1.19"` to `[dependencies]` in `Cargo.toml` (resolves to `aws-lc-rs 1.19.0` already in `Cargo.lock` — **zero new crates added to `Cargo.lock`**):

1. **Zeroizing Secret Wrapper (`TotpSecret`):**
   - Holds `[u8; 20]` (`160` bits from `OsRng.try_fill_bytes`), implements `Drop` overwriting bytes via `std::ptr::write_volatile` + compiler fence (or `zeroize`), implements masked `Debug` (`TotpSecret(***)`), and implements neither `Display` nor `Serialize`.
2. **AES-256-GCM Envelope (`encrypt_secret` / `decrypt_secret`):**
   - Uses `aws_lc_rs::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM}` with the decoded 32-byte `mfa_encryption_key`.
   - Generates a fresh 12-byte (`96`-bit) `OsRng` nonce on **every** `setup` (`INSERT` or in-place `UPDATE`), guaranteeing `(key, nonce)` uniqueness across re-setups.
   - Binds `AAD = format!("eventhub:totp:v1:user:{user_id}")` (`Aad::from(...)`) so a `secret_ciphertext` + `nonce` copied from one `user_id` row to another fails GCM tag verification immediately.
   - Produces `secret_ciphertext` of exact length `36` bytes (`20`-byte ciphertext + `16`-byte GCM tag) and `nonce` of exact length `12` bytes.
3. **Pure-Rust RFC 4648 Base32 Encoder (~30 lines):**
   - Encodes `[u8; 20]` (`160` bits, an exact multiple of `5` bits) into `32` uppercase characters from `ABCDEFGHIJKLMNOPQRSTUVWXYZ234567` with no `=` padding (`secret_base32`), plus 4-char grouped display string (`XXXX XXXX ...` for manual entry).
   - Verified by unit tests against RFC 4648 §10 vectors and RFC 6238 Appendix B vectors.
4. **RFC 6238 Verification with Replay Protection:**
   - `current_step = db_now_unix_secs.div_euclid(30)`.
   - Evaluates `step` in `[current_step - 1, current_step, current_step + 1]` using `aws_lc_rs::hmac::{Key, HMAC_SHA1_FOR_LEGACY_USE_ONLY}` + RFC 4226 §5.4 dynamic truncation (`% 1_000_000`, zero-padded to 6 ASCII digits) and `aws_lc_rs::constant_time::verify_slices_are_equal` across all 3 steps without early-exit timing leaks.
   - Accepts `matched_step` **if and only if** `matched_step > last_used_step.unwrap_or(-1)`.
5. **Single-Use Recovery Codes:**
   - Generates `8` codes per enrollment, each `10` characters drawn uniformly from unambiguous 32-char Crockford/alphanumeric alphabet `ABCDEFGHJKLMNPQRSTUVWXYZ23456789` (`50` bits entropy per code; formatted `XXXXX-XXXXX`, e.g. `K7M4P-9R2WT`).
   - Normalizes input by trimming, stripping `-` and ASCII spaces, and uppercasing (`10` chars), hashes via `tokens::hash(&normalized)` (`SHA-256` hex, `64` chars), and compares against the user's active recovery code hashes using `verify_slices_are_equal` in constant time before marking `used_at = db_now`.

### 2.3. Schema migration (`add_user_totp_mfa`), `harden.sql` & `App::truncate`

Single forward-safe raw-SQL SeaORM migration (`SET LOCAL lock_timeout = '5s';`):

```sql
-- 1. User MFA state & 5-minute Step-2 login challenge columns (nullable, metadata-only on PG 17)
ALTER TABLE users
  ADD COLUMN mfa_enabled_at           TIMESTAMPTZ,
  ADD COLUMN mfa_challenge_token_hash VARCHAR(64),
  ADD COLUMN mfa_challenge_expires_at TIMESTAMPTZ;

ALTER TABLE users
  ADD CONSTRAINT ck_users_mfa_challenge_pair
    CHECK ((mfa_challenge_token_hash IS NULL) = (mfa_challenge_expires_at IS NULL)) NOT VALID;
ALTER TABLE users VALIDATE CONSTRAINT ck_users_mfa_challenge_pair;

CREATE UNIQUE INDEX uq_users_mfa_challenge_token_hash
  ON users (mfa_challenge_token_hash)
  WHERE mfa_challenge_token_hash IS NOT NULL;

-- 2. 1:1 TOTP credential row per user (updated in place across pending -> active -> disabled)
CREATE TABLE user_totp_credentials (
  id                BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
  user_id           BIGINT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  secret_ciphertext BYTEA,
  nonce             BYTEA,
  status            VARCHAR(16) NOT NULL,
  last_used_step    BIGINT,
  verified_at       TIMESTAMPTZ,
  disabled_at       TIMESTAMPTZ,
  created_at        TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_at        TIMESTAMPTZ NOT NULL DEFAULT now(),
  CONSTRAINT uq_user_totp_credentials_user UNIQUE (user_id),
  CONSTRAINT ck_user_totp_credentials_status
    CHECK (status IN ('pending', 'active', 'disabled')),
  CONSTRAINT ck_user_totp_credentials_state_fields CHECK (
    (status = 'pending'
      AND secret_ciphertext IS NOT NULL AND octet_length(secret_ciphertext) = 36
      AND nonce IS NOT NULL AND octet_length(nonce) = 12
      AND last_used_step IS NULL AND verified_at IS NULL AND disabled_at IS NULL)
    OR
    (status = 'active'
      AND secret_ciphertext IS NOT NULL AND octet_length(secret_ciphertext) = 36
      AND nonce IS NOT NULL AND octet_length(nonce) = 12
      AND last_used_step IS NOT NULL AND last_used_step >= 0
      AND verified_at IS NOT NULL AND disabled_at IS NULL)
    OR
    (status = 'disabled'
      AND secret_ciphertext IS NULL AND nonce IS NULL
      AND last_used_step IS NULL AND verified_at IS NULL AND disabled_at IS NOT NULL)
  )
);

-- 3. Single-use hashed recovery codes (closed in place via used_at or revoked_at, never deleted)
CREATE TABLE user_recovery_codes (
  id          BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
  user_id     BIGINT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  code_hash   CHAR(64) NOT NULL,
  used_at     TIMESTAMPTZ,
  revoked_at  TIMESTAMPTZ,
  created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
  CONSTRAINT ck_user_recovery_codes_hash_len CHECK (char_length(code_hash) = 64),
  CONSTRAINT ck_user_recovery_codes_terminal CHECK (NOT (used_at IS NOT NULL AND revoked_at IS NOT NULL))
);

CREATE INDEX ix_user_recovery_codes_active_user
  ON user_recovery_codes (user_id)
  WHERE used_at IS NULL AND revoked_at IS NULL;

-- 4. Extend global policy singleton & audit setting_key CHECK
ALTER TABLE email_ownership_policies
  ADD COLUMN require_mfa_for_admins BOOLEAN NOT NULL DEFAULT false;

ALTER TABLE email_ownership_policy_audits
  DROP CONSTRAINT ck_email_ownership_policy_audits_setting_key;
ALTER TABLE email_ownership_policy_audits
  ADD CONSTRAINT ck_email_ownership_policy_audits_setting_key
  CHECK (setting_key IN (
    'require_email_ownership_for_password_reset',
    'require_email_ownership_for_event_emails',
    'require_mfa_for_admins'
  )) NOT VALID;
ALTER TABLE email_ownership_policy_audits
  VALIDATE CONSTRAINT ck_email_ownership_policy_audits_setting_key;
```

- **Hardening (`deploy/postgres/harden.sql`):**
  ```sql
  REVOKE DELETE ON user_totp_credentials, user_recovery_codes FROM app_runtime;
  ```
  Because `user_totp_credentials` updates its single `UNIQUE (user_id)` row in place (`pending -> active -> disabled -> pending`) and `user_recovery_codes` marks unused codes `revoked_at = now()` on disable/re-enable, `app_runtime` requires only `SELECT, INSERT, UPDATE` and **0 `DELETE` privileges**.
- **Test truncation (`src/app.rs` `App::truncate`):**
  Truncate `user_recovery_codes::Entity` and `user_totp_credentials::Entity` immediately before `users::Entity` so FK `ON DELETE RESTRICT` order holds in `cargo test`.
- **Session/credential invalidation hygiene in `src/services/identity.rs`:**
  Also clear `mfa_challenge_token_hash = Set(None)` and `mfa_challenge_expires_at = Set(None)` inside `reset_password`, `change_password`, `logout_all`, and `suspend_in_tx` so any in-flight 5-minute MFA login challenge is immediately revoked whenever credentials or sessions are revoked.
  *(Note on forgotten MFA / lost device + lost recovery codes: password reset (`API-06`) intentionally resets **only** the password factor and does **not** disable `user_totp_credentials` — otherwise mailbox compromise would bypass 2FA! Recovery uses one of the 8 recovery codes, or an operational CLI `Task` if out-of-band identity recovery is ever needed later.)*

### 2.4. Global lock order & `V52` anti-lockout invariants

All MFA & policy transactions use `begin_locking_tx` (`SET LOCAL lock_timeout = '2s'`) and acquire locks in strict hierarchy:
1. **`users` (`FOR UPDATE`, ascending `users.id` when locking multiple admin rows)**
2. **`user_totp_credentials` (`FOR UPDATE` or `FOR SHARE` by `user_id`)**
3. **`user_recovery_codes` (`FOR UPDATE` by `user_id` where `used_at IS NULL AND revoked_at IS NULL`)**
4. **`email_ownership_policies` (`FOR UPDATE` or `FOR SHARE` on singleton `id = 1`) → `email_ownership_policy_audits` (`INSERT`)**

Symmetric `V52` governance invariants:
- **Enabling `require_mfa_for_admins = true` (`API-63`):** Locks `actor_row` (`users FOR UPDATE`), checks `user_totp_credentials` (`status == 'active'` and `actor_row.mfa_enabled_at.is_some()`), then locks `email_ownership_policies (id = 1) FOR UPDATE`. Rejects `409 caller_mfa_required_first` if the calling Admin has not enabled MFA yet.
- **Disabling own MFA (`API-110`) or demoting an active Admin (`API-49`):** Reads `email_ownership_policies` (`FOR SHARE`) after locking active Admin `users` rows (`ORDER BY id ASC FOR UPDATE`). When `require_mfa_for_admins == true` and the target is an active MFA-enabled Admin whose disable/demotion would reduce `active_mfa_admin_count` to `0`, rejects with `409 last_mfa_admin_protected`.

---

## 3. HTTP API contracts (`API-107..110` + `API-04`, `API-08`, `API-62..64`)

All MFA and auth session endpoints emit `Cache-Control: no-store`.

### 3.1. Extended `API-04` — `POST /api/v1/auth/login`

- **Auth:** Public (rate-limited by nginx `/api/v1/auth/*` bucket).
- **Response `200 OK` (`LoginOutcomeResponse`, tagged by `"status"`):**
  - **When `user` does NOT have active TOTP:**
    ```json
    {
      "status": "authenticated",
      "access_token": "eyJ...",
      "token_type": "Bearer",
      "expires_in": 86400,
      "user": { "...": "..." }
    }
    ```
  - **When `user` HAS active TOTP (`user_totp_credentials.status == 'active'`):**
    ```json
    {
      "status": "mfa_required",
      "mfa_challenge_token": "8f2a...43_chars_base64url",
      "expires_in": 300
    }
    ```

### 3.2. `API-107` — `POST /api/v1/auth/login/mfa`

- **Auth:** Public (consumes short-lived `mfa_challenge_token`; automatically under `location /api/v1/auth/` `zone=auth` `10 r/min` nginx rate limit).
- **Request body:**
  ```json
  {
    "mfa_challenge_token": "8f2a...43_chars_base64url",
    "code": "482910",
    "recovery_code": null
  }
  ```
  *(Exactly one of `code` (`6` ASCII digits) or `recovery_code` (`XXXXX-XXXXX` / `10` normalized chars) must be non-null; `#[serde(deny_unknown_fields)]`, no `Debug` derive.)*
- **Response `200 OK`:** `LoginResponse` (`{ access_token, token_type: "Bearer", expires_in, user }` with `user.mfa_recovery_codes_remaining` populated).
- **Lockout & Error behavior:**
  - Unknown, expired, or superseded challenge → `400 invalid_token` (clearing expired `mfa_challenge_*` columns on the locked `users` row).
  - **Up-front `locked_until` guard:** After locking `users FOR UPDATE`, if `locked.locked_until.is_some_and(|until| until > db_now)`, immediately clears `mfa_challenge_token_hash = None` / `mfa_challenge_expires_at = None`, commits, and returns `401 invalid_credentials` **before** decrypting TOTP or checking recovery codes.
  - Wrong TOTP/recovery code (or replayed TOTP step `<= last_used_step`) → increments `failed_login_attempts` and commits; returns `401 invalid_mfa_code` below threshold, or locks account (`locked_until`, resetting `failed_login_attempts = 0`), clears `mfa_challenge_token_hash`, and returns `401 invalid_credentials` on reaching `login_max_failed_attempts`.

### 3.3. `API-108` — `POST /api/v1/me/mfa/totp/setup`

- **Auth & Proxy Rate Limit:** `CurrentUser` (accessible even when `require_mfa_for_admins == true`); scoped to `limit_req zone=auth` (`10 r/min`, `burst=${PROXY_AUTH_BURST}`) via a dedicated `location /api/v1/me/mfa/` block in `deploy/nginx/nginx.conf.template` alongside `location = /api/v1/me/password`:
  ```nginx
  # Password & TOTP/recovery-code oracles (SEC-02): same budget as login, on top of app lockout.
  location /api/v1/me/mfa/ {
      limit_req zone=auth burst=${PROXY_AUTH_BURST} nodelay;
      error_page 429 = @rate_limited;
      include /etc/nginx/snippets/api-headers.conf;
      proxy_pass http://api_upstream;
  }
  ```
- **Request body:** `{ "current_password": "..." }` (`1..=128` chars).
- **Up-front `SEC-02` lockout guard:** Rejects `user.locked_until.is_some_and(|until| until > now())` with `401 invalid_credentials` **before** running `verify_blocking`, and re-checks `locked.locked_until.is_some_and(|until| until > db_now)` on the `users FOR UPDATE` row (matching `identity::change_password` at `src/services/identity.rs:690-692`). Wrong `current_password` calls `record_failed_login` and returns `401 invalid_credentials`.
- **Response `200 OK` (`Cache-Control: no-store`):**
  ```json
  {
    "otpauth_uri": "otpauth://totp/EventHub:admin%40example.com?secret=JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP&issuer=EventHub&algorithm=SHA1&digits=6&period=30",
    "secret_base32": "JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP",
    "manual_entry_key": "JBSW Y3DP EHPK 3PXP JBSW Y3DP EHPK 3PXP",
    "issuer": "EventHub",
    "account_name": "admin@example.com",
    "algorithm": "SHA1",
    "digits": 6,
    "period": 30
  }
  ```
- **Conflict guard:** Returns `409 mfa_already_enabled` if TOTP is already `'active'` (caller must disable with second factor via `API-110` before re-enrolling).

### 3.4. `API-109` — `POST /api/v1/me/mfa/totp/enable`

- **Auth & Proxy Rate Limit:** `CurrentUser`; covered by `location /api/v1/me/mfa/` (`zone=auth`, `10 r/min`).
- **Request body:** `{ "code": "482910" }` (`6` ASCII digits).
- **Behavior:** Checks `user.locked_until > now()` up front (`401 invalid_credentials`) and re-checks `locked.locked_until > db_now` on `users FOR UPDATE` **before** evaluating TOTP so a locked `CurrentUser` JWT cannot guess pending codes across lockout cycles. Verifies `code` against `'pending'` secret (within `mfa_setup_ttl_minutes`; wrong code increments `failed_login_attempts` / sets `locked_until` on threshold, commits, and returns `401 invalid_mfa_code` or `401 invalid_credentials` on lockout), transitions `user_totp_credentials` to `'active'` with `last_used_step = matched_step`, revokes any prior unconsumed recovery codes, inserts `8` new SHA-256 recovery code hashes, sets `users.mfa_enabled_at = db_now`, resets `failed_login_attempts = 0` / `locked_until = None`, increments `users.token_version + 1` (revoking all other sessions), and issues a fresh JWT.
- **Response `200 OK` (`TotpEnableResponse`, `Cache-Control: no-store`):**
  ```json
  {
    "access_token": "eyJ...",
    "token_type": "Bearer",
    "expires_in": 86400,
    "user": {
      "...": "...",
      "mfa_enabled": true,
      "mfa_enabled_at": "2026-11-18T00:00:00Z",
      "mfa_recovery_codes_remaining": 8
    },
    "recovery_codes": [
      "K7M4P-9R2WT",
      "3N8QX-5B6YC",
      "9H2VD-4J7KL",
      "6P3WR-8F5MN",
      "2T9GB-7C4ZX",
      "5V6HJ-3Q8NP",
      "8M4KD-2W9RT",
      "4X7LP-6G3YB"
    ]
  }
  ```

### 3.5. `API-110` — `POST /api/v1/me/mfa/totp/disable`

- **Auth & Proxy Rate Limit:** `CurrentUser`; covered by `location /api/v1/me/mfa/` (`zone=auth`, `10 r/min`).
- **Request body:**
  ```json
  {
    "current_password": "...",
    "code": "482910",
    "recovery_code": null
  }
  ```
  *(Requires `current_password` + exactly one of `code` or `recovery_code`.)*
- **Behavior:** Checks `user.locked_until.is_some_and(|until| until > now())` up front (`401 invalid_credentials`) **before** running `verify_blocking(current_password)`, records `SEC-02` failure on wrong password, re-checks `locked.locked_until > db_now` and `locked.password == user.password` under `users FOR UPDATE`, enforces `409 last_mfa_admin_protected` if `require_mfa_for_admins == true` and caller is the sole active MFA-enabled Admin, verifies TOTP (`> last_used_step`) or recovery code (incrementing `failed_login_attempts` / setting `locked_until` and committing on wrong second factor), sets `user_totp_credentials` in place to `status = 'disabled'` (`secret_ciphertext = NULL, nonce = NULL, verified_at = NULL, last_used_step = NULL, disabled_at = db_now`), sets `revoked_at = db_now` on all unused `user_recovery_codes`, clears `users.mfa_enabled_at = NULL` and `mfa_challenge_* = NULL`, resets `failed_login_attempts = 0` / `locked_until = None`, bumps `users.token_version + 1`, and returns `200 OK` `LoginResponse`.

### 3.6. Additive extensions to `API-08` (`UserView`) & `API-62..64` + `RequireAdmin`

- **`UserView` (`src/views/users.rs`):**
  - Add `pub mfa_enabled: bool` (`user.mfa_enabled_at.is_some()`), `pub mfa_enabled_at: Option<String>` (`user.mfa_enabled_at.map(rfc3339)`), and `#[serde(skip_serializing_if = "Option::is_none")] pub mfa_recovery_codes_remaining: Option<u32>` (populated on `GET /api/v1/me` `API-08`, `API-107`, and `API-109`; omitted on list/public-admin views where recovery counts aren't queried).
  - *(Cross-plan composition note: If Wave 3 Plan 16 `#[derive(ts_rs::TS)]` or Plan 18 speaker-profile `UserView` fields are implemented concurrently or beforehand, derive `TS` on the new MFA view structs and merge the additive `UserView` key lists in `tests/requests/auth.rs` and `tests/requests/email_ownership_policies.rs`.)*
- **`EmailOwnershipPolicyView` (`API-64`) & `AdminEmailOwnershipSettingsView` (`API-62`, `API-63`):**
  - Add `pub require_mfa_for_admins: bool` (default `false`), accepted as an optional boolean in `PATCH /api/v1/admin/settings/email-ownership` (`API-63`) and audited in `recent_audits` under `setting_key = "require_mfa_for_admins"`.
- **New `AppError` variants (`src/errors.rs` & `frontend/src/lib/errors.ts`):**

| HTTP | `error` code | Vietnamese `description` | Trigger |
|---|---|---|---|
| `401` | `invalid_mfa_code` | `"Mã xác thực hai yếu tố hoặc mã khôi phục không đúng."` | Wrong/replayed 6-digit TOTP or invalid/used/revoked recovery code |
| `403` | `admin_mfa_enrollment_required` | `"Hệ thống yêu cầu Quản trị viên bật xác thực hai yếu tố (2FA) trước khi truy cập khu vực quản trị."` | `RequireAdmin` when `require_mfa_for_admins == true` and `user.mfa_enabled_at.is_none()` |
| `409` | `mfa_already_enabled` | `"Xác thực hai yếu tố (2FA) đã được bật trên tài khoản này."` | `API-108` or `API-109` when `status == 'active'` |
| `409` | `mfa_not_enabled` | `"Tài khoản hiện chưa bật xác thực hai yếu tố (2FA)."` | `API-110` when `status != 'active'` |
| `409` | `mfa_setup_required` | `"Chưa có phiên thiết lập 2FA đang chờ xác nhận. Vui lòng tạo mã QR mới."` | `API-109` when no `'pending'` row exists |
| `409` | `mfa_setup_expired` | `"Phiên thiết lập 2FA đã hết hạn. Vui lòng tạo mã QR mới."` | `API-109` when `'pending'` row exceeded `mfa_setup_ttl_minutes` |
| `409` | `caller_mfa_required_first` | `"Bạn cần bật xác thực hai yếu tố (2FA) cho tài khoản của chính mình trước khi bắt buộc chính sách này cho Quản trị viên."` | `API-63` enabling `require_mfa_for_admins = true` when caller lacks active MFA |
| `409` | `last_mfa_admin_protected` | `"Không thể tắt 2FA hoặc hạ quyền của Quản trị viên cuối cùng đang bật 2FA khi chính sách bắt buộc 2FA cho Admin đang bật."` | `API-110` or `API-49` when `require_mfa_for_admins == true` and `active_mfa_admin_count <= 1` |

---

## 4. Frontend UX & CSP/Accessibility contract

*(Before writing JSX/CSS in Task 5, execute `modern-web-guidance` searches for OTP autofill form inputs and confirmation/recovery modal dialogs per `.agents/skills/modern-web-guidance/SKILL.md`.)*

1. **API Client & Auth Context (`frontend/src/lib/api.ts`, `frontend/src/context/AuthContext.tsx`):**
   - Register `/api/v1/auth/login`, `/api/v1/auth/login/mfa`, and `/api/v1/me/mfa/` in `isNonRetryableMutation` (`api.ts`) so transient retries never replay single-use TOTP steps or recovery codes, and exclude `code === 'invalid_mfa_code'` alongside `'invalid_credentials'` from triggering global `unauthorizedHandler` logout on `401`.
   - Update `AuthContext`:
     - `login(email, password)` returns `Promise<LoginFlowOutcome>` (`{ status: 'authenticated'; user: UserView } | { status: 'mfa_required'; mfaChallengeToken: string; expiresIn: number }`).
     - Add `completeMfaLogin(params: { mfaChallengeToken: string; code?: string; recoveryCode?: string }): Promise<UserView>` calling `API-107`, persisting the session via `saveSession`, and updating `user`.
2. **Two-Step Login Screen (`frontend/src/pages/auth/LoginPage.tsx`):**
   - Holds `mfaChallenge` strictly in ephemeral React state (never `sessionStorage`/`localStorage`).
   - Step-2 card renders:
     - Default TOTP mode: single 6-digit input (`inputMode="numeric"`, `autoComplete="one-time-code"`, `maxLength={6}`, autofocused) + **"Xác nhận đăng nhập"** submit CTA.
     - Recovery-code toggle: **"Sử dụng mã khôi phục dự phòng"** ↔ **"Sử dụng mã từ ứng dụng xác thực"** (`autoComplete="off"`, `spellCheck={false}`, placeholder `"K7M4P-9R2WT"`).
     - **"Quay lại bước nhập mật khẩu"** button clearing `mfaChallenge` and `password`.
     - On `401 invalid_mfa_code`: stays on Step 2, clears code field, shows destructive `Alert`. On `400 invalid_token` or `401 invalid_credentials` (5-min expiry or `SEC-02` lockout): returns to Step 1 with clear Vietnamese alert.
3. **Enrollment, Printable Recovery Codes & Disable Flow (`frontend/src/components/account/TotpMfaSection.tsx` & `AccountPage.tsx`):**
   - Mounted in `AccountPage.tsx` (`id="mfa-security"`), plus a `2FA đã bật` / `Chưa bật 2FA` `Badge` in the account header card.
   - **Enrollment (`!user.mfa_enabled`):** Password prompt → `API-108` → renders `<QRCodeSVG value={setup.otpauth_uri} size={200} level="M" marginSize={4} bgColor="#FFFFFF" fgColor="#000000" title="Mã QR thiết lập ứng dụng xác thực" className="mfa-qr-svg" />` + copyable `manual_entry_key` + 6-digit verification form → `API-109` → updates session token (`saveSession`) & `setUserDirectly(res.user)` and opens the **One-Time Recovery Codes Modal**.
   - **Recovery Codes Modal:** Displays the 8 codes in a monospace 2-column grid with **"Sao chép tất cả"**, **"Tải tệp .txt"**, and **"In mã khôi phục"** (`@media print` rules in `global.css`), gated by an explicit acknowledgment checkbox (*"Tôi đã lưu lại 8 mã khôi phục này ở nơi an toàn"*) before closing.
   - **Active & Disable (`user.mfa_enabled`):** Shows `mfa_enabled_at`, `mfa_recovery_codes_remaining` (`warning` alert when `<= 2`), and **"Tắt xác thực 2 yếu tố"** modal requiring `current_password` + 6-digit TOTP `code` or `recovery_code` → `API-110` → updates `saveSession` & `setUserDirectly`.
   - **Zero inline styles:** All layout rules live in `frontend/src/styles/global.css` (`style-src 'self'` safe).
4. **Admin Policy Toggle & Enrollment Gate (`AdminSettingsPage.tsx` & `Guards.tsx`):**
   - `AdminSettingsPage.tsx`: Adds the 3rd `role="switch"` card for `require_mfa_for_admins` (*"Bắt buộc xác thực hai yếu tố (2FA) đối với Quản trị viên"*) + audit label in `SETTING_LABELS`. When `!user?.mfa_enabled && !settings.require_mfa_for_admins`, displays a warning callout with a link to `/me#mfa-security` explaining that the acting Admin must enable 2FA on their own account first.
   - `Guards.tsx` (`RequireAdmin`): When `isAdmin && !user.mfa_enabled`, checks `getMyEmailOwnershipPolicy()` (`API-64`); if `require_mfa_for_admins === true`, renders an actionable enrollment gate card with a primary `<Link to="/me#mfa-security">Thiết lập xác thực 2 yếu tố ngay</Link>` CTA instead of broken admin tables.

---

## 5. File and interface map

| File | Planned change |
|---|---|
| `Cargo.toml` | Promote `aws-lc-rs = "1.19"` to `[dependencies]` (uses `1.19.0` already in `Cargo.lock`; zero new lockfile packages). |
| `src/settings.rs`, `config/{production,development,test}.yaml`, `deploy/.env.prod.example`, `deploy/docker-compose.prod.yml` | Add `mfa_encryption_key: Secret`, `mfa_issuer`, `mfa_challenge_ttl_seconds`, `mfa_setup_ttl_minutes` to `AuthSettings` + boot & `production_findings` validation + `MFA_ENCRYPTION_KEY` config wiring. |
| `migration/src/m20261118_000001_add_user_totp_mfa.rs` & `migration/src/lib.rs` | Generate and write additive migration for `users` MFA columns, `user_totp_credentials`, `user_recovery_codes`, and `email_ownership_policies.require_mfa_for_admins` + audit `CHECK` expansion. |
| `deploy/postgres/harden.sql` & `src/app.rs` | Add `REVOKE DELETE ON user_totp_credentials, user_recovery_codes FROM app_runtime;` and truncate both child tables before `users` in `App::truncate`. |
| `src/models/_entities/{users,email_ownership_policies,user_totp_credentials,user_recovery_codes}.rs` | Regenerate via `cargo loco db entities` after migration. |
| `src/models/{mod,users,user_totp_credentials,user_recovery_codes,email_ownership_policies,email_ownership_policy_audits}.rs` | Add `user_totp_credentials` & `user_recovery_codes` models (in-place state transitions, `FOR UPDATE` locks, active recovery-code queries), `users::Model::find_by_mfa_challenge_hash`, and `require_mfa_for_admins` on policy/audit models. |
| `src/services/totp_mfa.rs` (new, exported in `src/services/mod.rs`) & `src/services/identity.rs` | Implement `AES-256-GCM` envelope (`user_id` AAD), RFC 4648 Base32, RFC 6238 `HMAC-SHA1` TOTP with monotonic `last_used_step`, recovery-code hashing/matching, two-step `login` / `login_mfa` (`API-04`/`107`), `setup_totp` (`API-108`), `enable_totp` (`API-109`), `disable_totp` (`API-110`), and challenge clearing on password/session resets. |
| `src/services/{email_ownership_policies,admin_users}.rs` & `src/extractors/current_user.rs` | Enforce `409 caller_mfa_required_first` in `update_admin_settings_in_tx` (`API-63`), `409 last_mfa_admin_protected` in `disable_totp` & `change_role_with_avatar` (`API-49`), and `403 admin_mfa_enrollment_required` in `RequireAdmin`. |
| `src/errors.rs`, `src/views/{auth,users,admin}.rs`, `src/controllers/{auth,me,admin_settings}.rs` | Add MFA `AppError` variants, `LoginOutcomeResponse`, `TotpSetupResponse`, `TotpEnableResponse`, `UserView` MFA fields, `require_mfa_for_admins` policy views/params, and routes for `API-107..110`. |
| `deploy/nginx/nginx.conf.template` | Add `location /api/v1/me/mfa/` (`limit_req zone=auth burst=${PROXY_AUTH_BURST} nodelay;`, `error_page 429 = @rate_limited;`, `include /etc/nginx/snippets/api-headers.conf;`, `proxy_pass http://api_upstream;`) next to `location = /api/v1/me/password` so `API-108..110` share the `10 r/min` auth oracle budget. |
| `tests/requests/{totp_mfa,auth,email_ownership_policies,mod}.rs` | End-to-end integration + concurrency + `SEC-02` `locked_until` + `harden.sql` `app_runtime` tests in `totp_mfa.rs`, plus snapshot key list updates in `auth.rs` & `email_ownership_policies.rs`. |
| `frontend/src/types/api.ts`, `frontend/src/lib/{api,errors}.ts`, `frontend/src/context/AuthContext.tsx` | Add MFA request/response types, `API-107..110` helpers + `isNonRetryableMutation` entries, Vietnamese error mappings, and two-step `AuthContext` methods. |
| `frontend/src/components/account/TotpMfaSection.tsx`, `frontend/src/pages/{auth/LoginPage,me/AccountPage,admin/AdminSettingsPage}.tsx`, `frontend/src/components/layout/Guards.tsx`, `frontend/src/styles/global.css` | Implement Step-2 login UI, QR enrollment + printable/downloadable recovery codes modal + disable modal, Admin MFA policy toggle, `RequireAdmin` self-enrollment prompt, CSP-safe CSS classes, and Vitest suites. |

---

## 6. Implementation tasks

### Task 1: Settings, `MFA_ENCRYPTION_KEY` boot validation & RFC 6238 / AES-256-GCM crypto core

**Files:**
- Modify: `Cargo.toml`, `src/settings.rs`, `config/{production,development,test}.yaml`, `deploy/.env.prod.example`, `deploy/docker-compose.prod.yml`, `src/services/mod.rs`
- Create: `src/services/totp_mfa.rs`

- [ ] **Step 1: Write failing unit tests** in `src/settings.rs` and `src/services/totp_mfa.rs` covering:
  - `AuthSettings::validate` and `production_findings` rejecting missing, malformed base64, non-32-byte, placeholder, or non-domain-separated `MFA_ENCRYPTION_KEY` values while accepting distinct 32-byte keys.
  - RFC 4648 §10 Base32 test vectors and 20-byte (`32`-char unpadded) encoding.
  - RFC 6238 Appendix B `HMAC-SHA1` TOTP vectors, `±1` step skew acceptance, `±2` step rejection, and strictly monotonic `last_used_step` replay rejection (`matched_step <= last_used_step` rejected).
  - `AES-256-GCM` round-trip encryption/decryption, tampered ciphertext/nonce rejection, wrong-key rejection, and **cross-user `user_id` AAD mismatch rejection**.
  - Recovery code generation (`8` unique `XXXXX-XXXXX` codes), normalization (hyphen/space/case-insensitive), constant-time matching, and masked `Debug` hygiene.
- [ ] **Step 2: Implement `AuthSettings` validation, config YAML updates, and pure crypto primitives in `src/services/totp_mfa.rs`.** Verify `Cargo.lock` adds zero external packages.
- [ ] **Step 3: Run `cargo test --lib settings` and `cargo test --lib totp_mfa`** and verify green.

### Task 2: Database migration (`add_user_totp_mfa`), `harden.sql`, entities & Active Record models

**Files:**
- Create: `migration/src/m20261118_000001_add_user_totp_mfa.rs`, `src/models/user_totp_credentials.rs`, `src/models/user_recovery_codes.rs`
- Modify: `migration/src/lib.rs`, `deploy/postgres/harden.sql`, `src/app.rs`, `src/models/_entities/*` (via `cargo loco db entities`), `src/models/{mod,users,email_ownership_policies,email_ownership_policy_audits}.rs`

- [ ] **Step 1: Generate migration (`cargo loco generate migration add_user_totp_mfa`), write SQL DDL, update `deploy/postgres/harden.sql` (`REVOKE DELETE`) and `src/app.rs` (`App::truncate`), and run `cargo loco db migrate` + `cargo loco db entities`.**
- [ ] **Step 2: Write failing DB model tests** verifying:
  - `ck_user_totp_credentials_state_fields` across `'pending' -> 'active' -> 'disabled' -> 'pending'` in-place transitions (including `secret_ciphertext`/`nonce` length `36`/`12` when active/pending and `NULL` when disabled).
  - `user_recovery_codes` insertion, single-use `consume_in_tx`, bulk in-place `revoke_unused_in_tx` (`ck_user_recovery_codes_terminal`), and `count_available_for_user`.
  - `REVOKE DELETE` enforcement under `app_runtime`: `DELETE` on `user_totp_credentials` / `user_recovery_codes` is denied by PostgreSQL while full setup → enable → consume recovery code → disable → re-setup succeeds 100% via `INSERT`/`UPDATE`.
- [ ] **Step 3: Implement model methods on `user_totp_credentials`, `user_recovery_codes`, `users`, `email_ownership_policies`, and `email_ownership_policy_audits`.**
- [ ] **Step 4: Run `cargo test`** on migration/model suites and verify green.

### Task 3: Two-step login (`API-04` + `API-107`), self-service TOTP lifecycle (`API-108..110`) & Nginx `zone=auth` rate limit

**Files:**
- Modify: `src/errors.rs`, `src/services/{totp_mfa,identity}.rs`, `src/views/{auth,users}.rs`, `src/controllers/{auth,me}.rs`, `deploy/nginx/nginx.conf.template`, `tests/requests/{auth,email_ownership_policies,mod}.rs`
- Create: `tests/requests/totp_mfa.rs`

- [ ] **Step 1: Write failing request integration tests** in `tests/requests/totp_mfa.rs` covering:
  1. Non-MFA user login (`API-04`) returns `200 { status: "authenticated", access_token, ... }` with `user.mfa_enabled == false`.
  2. Full enrollment (`API-108` wrong password → `401` + `SEC-02` increment; `API-108` valid password → `otpauth://` URI + `Cache-Control: no-store` + zero plaintext secret in DB; `API-109` wrong code → `401 invalid_mfa_code` + `SEC-02` increment; `API-109` valid code → activates MFA, returns 8 recovery codes once, bumps `token_version + 1` invalidating old JWT, and sets `last_used_step` so replaying the setup code immediately on `API-110` or `API-107` fails with `401 invalid_mfa_code`).
  3. Two-step login (`API-04` → `status: "mfa_required"`, does **not** reset pre-existing `failed_login_attempts`; `API-107` succeeds with next-step TOTP code, rejects same-step TOTP replay even under concurrent `Barrier` requests, succeeds once with a formatted/lowercase recovery code and rejects its reuse, rejects expired 5-min challenges with `400 invalid_token`, and locks account + wipes `mfa_challenge_token_hash` upon reaching `login_max_failed_attempts`).
  4. **Up-front `locked_until > now()` enforcement across `API-107..110` (`SEC-02`):** When `users.locked_until > now()`, calling `API-107` (with a valid challenge + valid TOTP), `API-108` (with a valid `CurrentUser` JWT + valid `current_password`), `API-109` (with a valid `CurrentUser` JWT + valid pending TOTP `code`), or `API-110` (with a valid `CurrentUser` JWT + valid `current_password` + valid TOTP/recovery code) all immediately return `401 invalid_credentials` without running Argon2 (`argon2_call_counts` unchanged), without advancing `last_used_step`, and without consuming recovery codes (and `API-107` clears `mfa_challenge_token_hash`).
  5. Disable & re-enrollment (`API-110` requires `current_password` + valid TOTP or recovery code, wipes `secret_ciphertext`/`nonce` to `NULL`, revokes remaining recovery codes in place, bumps `token_version + 1`, and allows clean re-setup via `API-108` → `API-109`).
  6. Password reset (`API-06`), password change (`API-10`), `logout_all` (`API-07`), and `suspend` (`API-45`) clear any pending `mfa_challenge_token_hash` while keeping active MFA intact on password reset.
- [ ] **Step 2: Implement `API-04` extension, `API-107..110`, `UserView` MFA fields, `location /api/v1/me/mfa/` (`limit_req zone=auth burst=${PROXY_AUTH_BURST} nodelay;`) in `deploy/nginx/nginx.conf.template`, and update exact-key assertions in `tests/requests/auth.rs` and `tests/requests/email_ownership_policies.rs`.**
- [ ] **Step 3: Run `cargo test --test mod requests::totp_mfa` and `cargo test --test mod requests::auth`** and verify green.

### Task 4: `require_mfa_for_admins` governance policy (`API-62..64`), `RequireAdmin` gate & `V52` concurrency protection

**Files:**
- Modify: `src/extractors/current_user.rs`, `src/services/{email_ownership_policies,admin_users,totp_mfa}.rs`, `src/controllers/admin_settings.rs`, `src/views/{admin,users}.rs`, `tests/requests/{email_ownership_policies,totp_mfa}.rs`

- [ ] **Step 1: Write failing integration & concurrency tests** verifying:
  - `API-62` and `API-64` expose `require_mfa_for_admins: false` by default.
  - Admin without active MFA calling `PATCH /api/v1/admin/settings/email-ownership` (`{"require_mfa_for_admins": true}`) gets `409 caller_mfa_required_first`.
  - MFA-enabled Admin1 toggles `require_mfa_for_admins: true` → audited under `setting_key = "require_mfa_for_admins"`; unenrolled Admin2 immediately gets `403 admin_mfa_enrollment_required` across `/api/v1/admin/*` (`events`, `users`, `settings`), regular `user` still gets `403 forbidden`, and Admin2 CAN still call `/api/v1/me`, `/api/v1/me/email-ownership-policy`, and `/api/v1/me/mfa/totp/{setup,enable}` to enroll and immediately regain `/api/v1/admin/*` access!
  - `V52` protection: when `require_mfa_for_admins == true` and Admin1 is the sole active MFA-enabled Admin, `API-110` (`disable`) by Admin1 and `API-49` (`PATCH /admin/users/{admin1}/role` to `user`) by another Admin (after enrolling, or concurrent race via `tokio::sync::Barrier` between two MFA Admins simultaneously disabling MFA) never leave `0` active MFA-enabled Admins (`409 last_mfa_admin_protected`).
- [ ] **Step 2: Implement `RequireAdmin` check, `API-62..64` `require_mfa_for_admins` support, and `V52` `last_mfa_admin_protected` guards.**
- [ ] **Step 3: Run `cargo test --test mod requests::email_ownership_policies` and `cargo test --test mod requests::totp_mfa`** and verify green.

### Task 5: Frontend Step-2 Login, `TotpMfaSection` (`AccountPage`), `AdminSettingsPage` toggle & `RequireAdmin` prompt

**Files:**
- Create: `frontend/src/components/account/TotpMfaSection.tsx`, `frontend/src/components/account/TotpMfaSection.test.tsx`
- Modify: `frontend/src/types/api.ts`, `frontend/src/lib/{api,errors}.ts`, `frontend/src/context/AuthContext.tsx`, `frontend/src/pages/auth/LoginPage.tsx`, `frontend/src/pages/me/AccountPage.tsx`, `frontend/src/pages/admin/AdminSettingsPage.tsx`, `frontend/src/components/layout/Guards.tsx`, `frontend/src/styles/global.css` (+ existing page Vitest files)

- [ ] **Step 1: Consult `modern-web-guidance` for OTP form inputs and confirmation dialogs, then write failing Vitest + Testing Library suites** covering:
  - `LoginPage`: Step-1 → Step-2 transition on `status: "mfa_required"`, TOTP 6-digit submission, recovery-code toggle submission, stay-on-Step-2 on `invalid_mfa_code`, and reset-to-Step-1 on `invalid_token` / lockout.
  - `TotpMfaSection` & `AccountPage`: password-gated QR setup (`QRCodeSVG` + manual Base32 copy), 6-digit activation → one-time recovery codes modal (copy/download/acknowledgment gate + session token refresh), and password + TOTP/recovery disable flow.
  - `AdminSettingsPage` & `Guards.tsx`: `require_mfa_for_admins` switch + audit rendering, `caller_mfa_required_first` warning/error handling, and `RequireAdmin` self-enrollment CTA card linking to `/me#mfa-security` when `require_mfa_for_admins` is active for an unenrolled Admin.
- [ ] **Step 2: Implement types, API helpers (`isNonRetryableMutation`), `AuthContext`, `LoginPage`, `TotpMfaSection`, `AccountPage`, `AdminSettingsPage`, `Guards`, and CSP-safe CSS classes (zero inline `style` attributes).**
- [ ] **Step 3: Run full backend & frontend verification gates:**
  - `cargo fmt --all --check`
  - `cargo clippy --all-targets -- -D warnings`
  - `cargo test`
  - `npm.cmd --prefix frontend run lint`
  - `npm.cmd --prefix frontend test`
  - `npm.cmd --prefix frontend run build`

---

## 7. Completion criteria & review questions for user

Before authorizing implementation, please confirm if these design choices match your expectations:

1. **Self-enrollment open to all verified active users, policy enforcement scoped to Admins (`require_mfa_for_admins` default `false`):** Any verified member or speaker can optionally protect their account with TOTP on `/me`, while Admins can turn on `require_mfa_for_admins` in `/admin/settings` (gated on the acting Admin already having MFA active + `last_mfa_admin_protected` `V52` guard). Keep this model?
2. **Dedicated `MFA_ENCRYPTION_KEY` (32-byte base64 AES-256-GCM key):** Required in `config/production.yaml` / `deploy/.env.prod.example` alongside `JWT_SECRET` and `UNSUBSCRIBE_TOKEN_SECRET`, with `user_id` bound into GCM `AAD` and ciphertext wiped to `NULL` when MFA is disabled. Confirm?
3. **Password reset (`API-06`) preserves active MFA:** Resetting a forgotten password via email does **not** disable active TOTP (preventing mailbox-compromise 2FA bypass); users without their authenticator device sign in with one of their 8 single-use recovery codes. Confirm?
