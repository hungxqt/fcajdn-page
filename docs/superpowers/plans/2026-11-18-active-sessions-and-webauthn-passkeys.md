# Active Multi-Device Session Registry, Single-Session Logout, Sliding Renewal & WebAuthn Passkeys (FIDO2) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.
>
> **Execution boundary:** This document is a plan only. Do not implement code, run migrations, install dependencies, commit, or deploy until the user reviews this plan and explicitly authorizes execution. Resolve available equivalents of the template's skill names (and execute `modern-web-guidance` first before writing frontend HTML/CSS/TSX) when implementation is requested. Do not modify `docs/SYSTEM_DESIGN.md`, `docs/superpowers/2026-11-17-feature-recommendations.md`, `install.ps1`, or any other plan during planning.

**Goal:** Replace the current client-only `logout()` and coarse `token_version`-only revocation with a server-side **Active Multi-Device Session Registry** (`user_sessions`, JWT `sid` claim), enabling per-device visibility, single-session logout, bounded sliding renewal (up to 7 days), and phishing-resistant **WebAuthn FIDO2 Passkey** registration and passwordless authentication—eliminating the 24h hard-expiry cliff, the 24h stale-bearer-token window after client logout, and real-time AITM-phishable password+TOTP factors.

**Architecture:**
1. **`REVOKE DELETE`-hardened `user_sessions` table with JWT `sid` claim:** Each login creates a `user_sessions` row (`pid` = JWT `sid`, `user_id`, `token_version`, `auth_method IN ('password', 'password_totp', 'passkey')`, sanitized `device_label VARCHAR(120)` with zero raw `User-Agent` in logs per `SEC-06`, `created_at`, `last_seen_at`, `expires_at`, `max_expires_at = created_at + 7 days`, `revoked_at NULL`, `revoked_reason`). `CurrentUser` ([current_user.rs#L38-L52](file:///C:/cmd-folder/fcaj-sharing/web-source/src/extractors/current_user.rs#L38-L52)) validates `sid` (`revoked_at IS NULL AND expires_at > now() AND token_version == user.token_version`) with throttled `last_seen_at` updates (≥ 5 min). Existing `token_version + 1` paths ([identity.rs#L658-L669](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/identity.rs#L658-L669), [identity.rs#L722-L753](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/identity.rs#L722-L753), [identity.rs#L798-L819](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/identity.rs#L798-L819)) bulk-stamp `revoked_at` on all sessions. `AuthContext.tsx` calls `POST /api/v1/auth/logout` on sign-out and proactively renews via `POST /api/v1/auth/renew` when `< 2h` remains up to `max_expires_at`.
2. **Zero-new-crate FIDO2 Passkeys atop locked `aws-lc-rs 1.19.0` ([Cargo.lock#L408-L416](file:///C:/cmd-folder/fcaj-sharing/web-source/Cargo.lock#L408-L416)):** Verify `ES256`, `EdDSA`, and `RS256` assertions via a bounded deterministic CBOR/`COSE_Key` verifier (`attestation: "none"`, `rpIdHash == SHA256(rp_id)`, `clientDataJSON.origin == settings.frontend_url`, `UP`+`UV` flags, monotonic `sign_count` clone guard). Store `REVOKE DELETE`-hardened `user_passkeys` (`status IN ('active', 'revoked')`) + 5-minute single-use `webauthn_challenges` (`challenge_hash CHAR(64)`), gated by Nginx `zone=auth` ([nginx.conf.template#L93-L98](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/nginx/nginx.conf.template#L93-L98)) and satisfying Wave 3 Finding 19's `require_mfa_for_admins` (`V52`-safe last-MFA-Admin guard on revoke).

**Tech Stack:** Existing Rust 1.95.0, Loco 1.3.1, Axum 0.8, SeaORM 2.0, PostgreSQL 17, React 19, TypeScript, Vite, Vitest, and Testing Library. Zero new Rust crates (`aws-lc-rs 1.19.0` already in `Cargo.lock` provides `SHA-256`, `P-256 ECDSA`, `Ed25519`, `RSA-PSS/PKCS1`). Zero new npm packages (`navigator.credentials` is a standard Web API). Zero new background workers.

**Spec:** Wave 5 Finding 35 (board `#107` Rank #5, addressing `SEC-06` sanitized device labels, `ADR-009` zero-WebSocket, and OWASP phishing-resistant auth). Assigned API IDs: **`API-146..155`**, plus modifications to `API-07` (logout-all now also stamps `revoked_at` on `user_sessions`) and additive `sid` claim integration across all JWT-issuing paths. Baseline references: [`src/models/users.rs:310-316`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/models/users.rs#L310-L316), [`src/services/identity.rs:516-526`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/identity.rs#L516-L526), [`src/extractors/current_user.rs:38-52`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/extractors/current_user.rs#L38-L52), [`src/controllers/auth.rs:130-147`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/controllers/auth.rs#L130-L147), [`config/production.yaml:120-123`](file:///C:/cmd-folder/fcaj-sharing/web-source/config/production.yaml#L120-L123), [`frontend/src/context/AuthContext.tsx:79-86`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/context/AuthContext.tsx#L79-L86), [`frontend/src/lib/storage.ts:13-39`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/lib/storage.ts#L13-L39), [`frontend/src/lib/api.ts:219-223`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/lib/api.ts#L219-L223), [`frontend/src/components/layout/Guards.tsx:20-23, 40-43`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/components/layout/Guards.tsx#L20-L43), [`deploy/postgres/harden.sql`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/postgres/harden.sql), [`deploy/nginx/nginx.conf.template`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/nginx/nginx.conf.template), [`src/app.rs:173`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/app.rs#L173), `AGENTS.md`, and `.claude/skills/loco/{SKILL,doctrine}.md`. All new contracts in this document are **Proposed / Pending review**.

---

## Global constraints

- Follow `AGENTS.md`, `.claude/skills/loco/SKILL.md`, and `.claude/skills/loco/doctrine.md`.
- **"Generate, then edit."** Generate scaffolding via:
  - `cargo loco generate migration add_user_sessions_passkeys_challenges`
  - `cargo loco generate controller passkey_auth --api`
  - `cargo loco generate controller user_sessions --api`
  Register the migration at `// inject-above` in `migration/src/lib.rs`, wire routes in `src/app.rs`, run `cargo loco db migrate` and `cargo loco db entities`, and never hand-edit `src/models/_entities/` or already-applied migrations.
- **"Use the batteries."** Add zero Rust crates and zero npm packages. Reuse `CurrentUser`, `RequireAdmin`, `ValidJson`, `OptionalValidJson`, `ValidQuery`, `PageParams`, `begin_locking_tx` (`SET LOCAL lock_timeout = '3s'`), `fetch_page`, `AppSettings`, `Modal`, `Card`, `Badge`, `Alert`, and `Pagination`. Use `aws-lc-rs 1.19.0` (already locked in [`Cargo.lock:408-416`](file:///C:/cmd-folder/fcaj-sharing/web-source/Cargo.lock#L408-L416)) for all cryptographic operations (SHA-256 hashing, ECDSA P-256 `ES256`, Ed25519 `EdDSA`, RSA `RS256` signature verification).
- **"Fat model, slim controller."** Place `SessionStatus` / `PasskeyStatus` parsing, `Validatable` / `before_save` invariants, session lifecycle queries (find by `sid`, find active for user, revoke, renew), passkey credential queries (find by `credential_id_hash`, clone detection), and challenge lifecycle on `src/models/{user_sessions,user_passkeys,webauthn_challenges}.rs`; keep CBOR/COSE parsing, attestation/assertion verification orchestration, and `issue_session` extension in `src/services/{identity,webauthn}.rs`; keep HTTP controllers thin.
- **Hard security, concurrency & domain invariants (CRITICAL):**
  1. **JWT `sid` claim extends, never replaces, `tv` check:** `generate_jwt` ([users.rs#L310-L316](file:///C:/cmd-folder/fcaj-sharing/web-source/src/models/users.rs#L310-L316)) adds `claims.insert("sid", session_pid)` alongside existing `"tv"` claim. `CurrentUser` checks `tv == user.token_version` first (preserving existing nuclear revocation), then validates `sid` against `user_sessions` (`revoked_at IS NULL AND expires_at > now()`). The `sid` lookup uses a `SELECT ... WHERE pid = $1 AND user_id = $2 AND revoked_at IS NULL AND expires_at > now() AND token_version = $3` single indexed query.
  2. **`REVOKE DELETE` on all three new tables:** [`deploy/postgres/harden.sql`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/postgres/harden.sql) enforces `REVOKE DELETE ON user_sessions, user_passkeys, webauthn_challenges FROM app_runtime;`. Sessions and passkeys are soft-revoked in place (`revoked_at`/`status = 'revoked'`), and `webauthn_challenges` are consumed in place (`consumed_at = now()`) and never physically deleted by `app_runtime` (since `purge_history` runs via `ctx.db` as `app_runtime`, it only stamps expired `user_sessions` in place with `revoked_at = COALESCE(revoked_at, expires_at), revoked_reason = COALESCE(revoked_reason, 'expired')`). [`App::truncate`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/app.rs#L173) truncates `webauthn_challenges`, `user_passkeys`, and `user_sessions` before `users`.
  3. **`token_version + 1` bulk revocation preserved:** All existing `token_version + 1` paths ([identity.rs:658-669](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/identity.rs#L658-L669) password reset, [identity.rs:722-753](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/identity.rs#L722-L753) password change, [identity.rs:798-819](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/identity.rs#L798-L819) suspension) additionally execute `UPDATE user_sessions SET revoked_at = now(), revoked_reason = $reason WHERE user_id = $1 AND revoked_at IS NULL` to eagerly stamp all active sessions (defense-in-depth: JWT `sid` check catches stragglers even without eager bulk stamp).
  4. **Zero raw `User-Agent` logging (`SEC-06`):** `device_label` stores only a **sanitized** short label extracted from `User-Agent` (browser family + OS family, capped to 120 chars, no raw header bytes). The raw `User-Agent` is never stored in `user_sessions`, never logged beyond Loco's existing `SafeRequestLog`, and never returned in any API response.
  5. **Throttled `last_seen_at` updates (≥ 5 min):** `CurrentUser` extractor updates `user_sessions.last_seen_at` **at most once per 5 minutes** via `UPDATE ... WHERE pid = $1 AND last_seen_at < now() - interval '5 minutes'` (zero-contention: a no-op row-count=0 means another request already updated it). This bounds DB write amplification to ≤ 1 write/session/5min while keeping the "last active" display meaningful.
  6. **Bounded sliding renewal (≤ `max_expires_at`):** `POST /api/v1/auth/renew` (`API-147`) extends `expires_at` by `jwt.expiration` (24h) up to `max_expires_at = created_at + 7 days`. Once `max_expires_at` is reached, the user must re-authenticate. The renewal re-mints the JWT (new `exp`, same `sid`) and returns a fresh `access_token` + `expires_in`.
  7. **FIDO2 origin-bound phishing resistance & verified-email gating:** Passkey assertion verification checks `rpIdHash == SHA256(rp_id)`, `clientDataJSON.origin == settings.frontend_url` (the same-origin SPA URL from [`config/production.yaml:53`](file:///C:/cmd-folder/fcaj-sharing/web-source/config/production.yaml#L53-L56) CSP), and signature over `authenticatorData || SHA256(clientDataJSON)` per W3C WebAuthn (§6.3.3 / §7.2). Attestation is `"none"` (self-attestation). Both passkey registration (`API-153..154`) and passkey login (`API-151`) require `user.status == 'active'` and `user.email_verified_at.is_some()` (`403 email_not_verified`, matching `identity::login`).
  8. **`V52`-safe Last-MFA-Admin guard on passkey revoke:** When an Admin user revokes a passkey (`API-155`) and Wave 3 Finding 19 `require_mfa_for_admins` policy is active, lock active Admins + `actor.id` `FOR UPDATE` (`ORDER BY users.id ASC`) -> `user_passkeys FOR UPDATE` inside `begin_locking_tx` (matching `src/services/admin_users.rs:640-654`) and refuse revocation with `409 last_mfa_method` if this is the Admin's last active passkey and they have zero active TOTP devices—preventing concurrent Admin MFA lockout races.
  9. **Strict CSP compliance (`style-src 'self'`):** Zero inline `style={{ ... }}` attributes in any new or modified `.tsx` file; all layout/badge/table rules live in CSS files (`frontend/src/styles/global.css`).
  10. **Nginx `zone=auth` rate limiting on all passkey and session mutation endpoints:** `POST /api/v1/auth/logout`, `POST /api/v1/auth/renew`, and `/api/v1/auth/passkeys/*` (`API-146..147, 150..151`) fall under the existing `/api/v1/auth/` location block ([nginx.conf.template#L93-L98](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/nginx/nginx.conf.template#L93-L98)), while `/api/v1/me/passkeys/register/{start,finish}` and `/api/v1/me/passkeys/{id}/revoke` (`API-153..155`) are routed through an explicit `zone=auth` location block before `location /api/` in `deploy/nginx/nginx.conf.template` at `${PROXY_AUTH_RATE}` (10 r/min, burst 5).
- Future verification commands before completion: `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `npm.cmd --prefix frontend run lint`, `npm.cmd --prefix frontend test`, and `npm.cmd --prefix frontend run build`.

---

## 1. Verified baseline and scope

Inspected on 2026-11-18. Recheck before implementation.

| Existing file | Verified current behavior |
|---|---|
| [`src/models/users.rs:310-316`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/models/users.rs#L310-L316) | `generate_jwt` creates JWT with `{ pid, exp, tv }` claims via `jwt::JWT::new(secret).generate_token(expiration, pid, claims)`. No `sid` claim; no session table lookup. |
| [`src/services/identity.rs:516-526`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/identity.rs#L516-L526) | `issue_session` calls `user.generate_jwt(&jwt.secret, jwt.expiration)` and returns `LoginResult { user, avatar, access_token, expires_in }`. No session row creation; no device tracking. |
| [`src/services/identity.rs:658-669`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/identity.rs#L658-L669) | Password reset path: bumps `token_version + 1` to revoke all JWTs. No session bulk-revocation. |
| [`src/services/identity.rs:722-753`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/identity.rs#L722-L753) | Password change path: bumps `token_version + 1`, then calls `issue_session` for a fresh JWT. `logout_all` at line 743-753 also bumps `token_version + 1`. |
| [`src/services/identity.rs:798-819`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/identity.rs#L798-L819) | `suspend_in_tx`: bumps `token_version + 1` and `password_reset_generation + 1`, sets `status = 'suspended'`. No session bulk-revocation. |
| [`src/extractors/current_user.rs:38-52`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/extractors/current_user.rs#L38-L52) | `CurrentUser::from_request_parts` validates JWT `tv` claim against `user.token_version` and checks `status != Suspended`. No `sid` validation; no session table lookup. |
| [`src/controllers/auth.rs:130-147`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/controllers/auth.rs#L130-L147) | Only `POST /api/v1/auth/logout-all` (`API-07`) exists. No single-session `POST /api/v1/auth/logout`. Routes at lines 137-147 register `/register`, `/verify-email`, `/resend-verification`, `/login`, `/forgot-password`, `/reset-password`, `/logout-all`. |
| [`config/production.yaml:120-123`](file:///C:/cmd-folder/fcaj-sharing/web-source/config/production.yaml#L120-L123) | `auth.jwt.expiration: 86400` (24h). Hard expiry, no renewal mechanism. |
| [`config/production.yaml:53-56`](file:///C:/cmd-folder/fcaj-sharing/web-source/config/production.yaml#L53-L56) | CSP: `default-src 'self'; script-src 'self'; ... style-src 'self'; ...`. No `frame-src`. Strict same-origin policy. |
| [`frontend/src/context/AuthContext.tsx:79-86`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/context/AuthContext.tsx#L79-L86) | `logout()` only calls `clearSession()` (clears `sessionStorage`) + `clearAvatarCache()` + `applyUserState(null)`. No server-side `POST /api/v1/auth/logout` call. Copied bearer tokens remain valid server-side for up to 24h. |
| [`frontend/src/lib/storage.ts:13-39`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/lib/storage.ts#L13-L39) | `saveSession(accessToken, expiresInSeconds)` stores token + computed `expiresAtMs` in `sessionStorage`. `loadSession()` returns `null` when `Date.now() >= expiresAtMs`. Hard 24h cliff; no renewal. |
| [`frontend/src/lib/api.ts:219-223`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/lib/api.ts#L219-L223) | Network error handling. No token renewal retry logic. No `401` → renew → retry flow. |
| [`frontend/src/components/layout/Guards.tsx:20-23, 40-43`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/components/layout/Guards.tsx#L20-L43) | `RequireAuth` and `RequireAdmin` redirect to `/login` when `!user`. No proactive session renewal check. |
| [`Cargo.lock:408-416`](file:///C:/cmd-folder/fcaj-sharing/web-source/Cargo.lock#L408-L416) | `aws-lc-rs 1.19.0` locked with `aws-lc-sys` and `zeroize` dependencies. Provides ECDSA P-256, Ed25519, RSA, and SHA-256 primitives. |
| [`src/app.rs:165-198`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/app.rs#L165-L198) | `App::truncate` follows child-first FK order; last entries are `user_avatars`, `account_verification_audits`, `email_ownership_policy_audits`, `email_ownership_policies`, `users`. New session/passkey/challenge tables must precede `users`. |
| [`deploy/postgres/harden.sql:1-51`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/postgres/harden.sql) | `REVOKE DELETE` on 14 tables for `app_runtime`. Pattern: append-only or soft-revoke tables get `REVOKE DELETE`; `purge_history` runs via `ctx.db` as `app_runtime` (only deleting from `outbox_events` and `email_notifications`). |
| [`deploy/nginx/nginx.conf.template:93-125`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/nginx/nginx.conf.template#L93-L125) | `location /api/v1/auth/` applies `zone=auth` rate limit; `location /api/` applies `zone=api`. Passkey ceremony routes under `/api/v1/me/passkeys/*` need an explicit `zone=auth` block before `location /api/`. |

### Proposed product defaults (for user review)

1. **Session lifetime:** 24h JWT `exp` per token (unchanged from current [`production.yaml:123`](file:///C:/cmd-folder/fcaj-sharing/web-source/config/production.yaml#L123)), renewals extend `expires_at` by 24h, absolute maximum session lifetime `max_expires_at = created_at + 7 days`. After 7 days the user must fully re-authenticate.
2. **Renewal trigger:** Client proactively calls `POST /api/v1/auth/renew` when `< 2h` remain on the current JWT. The renewed JWT carries the same `sid` with a fresh `exp`. Failed renewal (revoked session, exceeded `max_expires_at`) redirects to `/login`.
3. **Device label sanitization:** Parse `User-Agent` into `"{browser_family} on {os_family}"` (e.g., `"Chrome on Windows"`, `"Safari on iOS"`), capped to 120 chars. Store zero raw `User-Agent` bytes.
4. **Active sessions page:** `GET /api/v1/me/sessions` (`API-148`) shows device label, auth method, `created_at`, `last_seen_at`, and `is_current` flag. Single-session revoke via `API-149`.
5. **Passkey attestation:** `"none"` (no vendor attestation verification). Supported algorithms: `ES256` (preferred), `EdDSA`, `RS256`. Resident key preferred, user verification required.
6. **Passkey-only login flow:** `POST /api/v1/auth/passkeys/login/start` returns challenge + `allowCredentials = []` (discoverable/resident key) or populated list when `email` is provided; `POST /api/v1/auth/passkeys/login/finish` verifies assertion and returns `LoginResult` with `auth_method = 'passkey'`.
7. **Admin MFA compatibility:** Passkeys satisfy `require_mfa_for_admins` (Wave 3 Finding 19 `V52`). Revoking the last passkey when no TOTP device exists and `require_mfa_for_admins` is active returns `409 last_mfa_method`.

---

## 2. Database, lock-ordering, and authorization contracts

### 2.1. Schema migration (`add_user_sessions_passkeys_challenges`)

Forward-only raw SQL migration (no manual `BEGIN`/`COMMIT`; `NOSUPERUSER` `app_owner` compatible):

```sql
SET LOCAL lock_timeout = '5s';

-- =====================================================================
-- 1. user_sessions: server-side session registry (JWT `sid` claim)
-- =====================================================================
CREATE TABLE user_sessions (
  id              BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
  pid             UUID NOT NULL,
  user_id         BIGINT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  token_version   INTEGER NOT NULL,
  auth_method     VARCHAR(24) NOT NULL,
  device_label    VARCHAR(120) NOT NULL DEFAULT '',
  created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
  last_seen_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
  expires_at      TIMESTAMPTZ NOT NULL,
  max_expires_at  TIMESTAMPTZ NOT NULL,
  revoked_at      TIMESTAMPTZ NULL,
  revoked_reason  VARCHAR(64) NULL,
  updated_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
  CONSTRAINT uq_user_sessions_pid UNIQUE (pid),
  CONSTRAINT ck_user_sessions_auth_method CHECK (
    auth_method IN ('password', 'password_totp', 'passkey')
  ),
  CONSTRAINT ck_user_sessions_max_expires CHECK (
    max_expires_at >= expires_at
  ),
  CONSTRAINT ck_user_sessions_revoked_reason CHECK (
    (revoked_at IS NULL) = (revoked_reason IS NULL)
  )
);

-- Powers CurrentUser sid lookup: find active non-revoked session by pid.
CREATE INDEX ix_user_sessions_pid_active
  ON user_sessions (pid)
  WHERE revoked_at IS NULL;

-- Powers API-148 (GET /api/v1/me/sessions): list sessions for a user, most recent first.
CREATE INDEX ix_user_sessions_user_active
  ON user_sessions (user_id, created_at DESC, id DESC)
  WHERE revoked_at IS NULL;

-- Powers bulk revocation by token_version change and purge_history cleanup.
CREATE INDEX ix_user_sessions_user_id
  ON user_sessions (user_id);

-- =====================================================================
-- 2. user_passkeys: FIDO2 WebAuthn credential store
-- =====================================================================
CREATE TABLE user_passkeys (
  id                  BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
  pid                 UUID NOT NULL,
  user_id             BIGINT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  credential_id       BYTEA NOT NULL,
  credential_id_hash  CHAR(64) NOT NULL,
  public_key_cbor     BYTEA NOT NULL,
  algorithm           VARCHAR(8) NOT NULL,
  sign_count          BIGINT NOT NULL DEFAULT 0,
  label               VARCHAR(120) NOT NULL DEFAULT '',
  status              VARCHAR(16) NOT NULL,
  transports          VARCHAR(255) NOT NULL DEFAULT '',
  created_at          TIMESTAMPTZ NOT NULL DEFAULT now(),
  last_used_at        TIMESTAMPTZ NULL,
  revoked_at          TIMESTAMPTZ NULL,
  updated_at          TIMESTAMPTZ NOT NULL DEFAULT now(),
  CONSTRAINT uq_user_passkeys_pid UNIQUE (pid),
  CONSTRAINT uq_user_passkeys_credential_id UNIQUE (credential_id_hash),
  CONSTRAINT ck_user_passkeys_credential_id_len CHECK (
    octet_length(credential_id) BETWEEN 16 AND 1023
  ),
  CONSTRAINT ck_user_passkeys_algorithm CHECK (
    algorithm IN ('ES256', 'EdDSA', 'RS256')
  ),
  CONSTRAINT ck_user_passkeys_status CHECK (
    status IN ('active', 'revoked')
  ),
  CONSTRAINT ck_user_passkeys_sign_count CHECK (
    sign_count >= 0
  ),
  CONSTRAINT ck_user_passkeys_revoked CHECK (
    (status = 'revoked') = (revoked_at IS NOT NULL)
  )
);

-- Powers passkey authentication: lookup active credential by credential_id_hash.
CREATE INDEX ix_user_passkeys_credential_active
  ON user_passkeys (credential_id_hash)
  WHERE status = 'active';

-- Powers API-152 (GET /api/v1/me/passkeys): list passkeys for a user.
CREATE INDEX ix_user_passkeys_user_active
  ON user_passkeys (user_id, created_at DESC, id DESC)
  WHERE status = 'active';

-- FK B-tree index for ON DELETE RESTRICT parent checks on users(id).
CREATE INDEX ix_user_passkeys_user_id
  ON user_passkeys (user_id);

-- =====================================================================
-- 3. webauthn_challenges: short-lived single-use challenge store
-- =====================================================================
CREATE TABLE webauthn_challenges (
  id              BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
  challenge_hash  CHAR(64) NOT NULL,
  user_id         BIGINT NULL REFERENCES users(id) ON DELETE RESTRICT,
  purpose         VARCHAR(16) NOT NULL,
  created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
  expires_at      TIMESTAMPTZ NOT NULL,
  consumed_at     TIMESTAMPTZ NULL,
  CONSTRAINT uq_webauthn_challenges_hash UNIQUE (challenge_hash),
  CONSTRAINT ck_webauthn_challenges_purpose CHECK (
    purpose IN ('registration', 'authentication')
  )
);

-- Powers challenge lookup and garbage collection.
CREATE INDEX ix_webauthn_challenges_expires
  ON webauthn_challenges (expires_at)
  WHERE consumed_at IS NULL;

-- Cross-plan integration: if Wave 2 Plan 11's admin_audit_logs table already exists,
-- add session and passkey audit actions.
DO $$
BEGIN
  IF to_regclass('public.admin_audit_logs') IS NOT NULL THEN
    ALTER TABLE admin_audit_logs DROP CONSTRAINT IF EXISTS ck_admin_audit_logs_action;
    ALTER TABLE admin_audit_logs ADD CONSTRAINT ck_admin_audit_logs_action CHECK (
      action IN (
        'user.role_changed',
        'user.suspended',
        'user.reactivated',
        'user.verified_by_admin',
        'event.published',
        'event.cancelled',
        'event.draft_deleted',
        'event.staff_assigned',
        'event.staff_revoked',
        'waitlist.promoted',
        'policy.email_ownership_updated',
        'user.passkey_revoked_by_admin'
      )
    ) NOT VALID;
    ALTER TABLE admin_audit_logs VALIDATE CONSTRAINT ck_admin_audit_logs_action;

    ALTER TABLE admin_audit_logs DROP CONSTRAINT IF EXISTS ck_admin_audit_logs_action_target_pair;
    ALTER TABLE admin_audit_logs ADD CONSTRAINT ck_admin_audit_logs_action_target_pair CHECK (
      (action IN ('user.role_changed', 'user.suspended', 'user.reactivated', 'user.verified_by_admin', 'user.passkey_revoked_by_admin') AND target_type = 'user')
      OR (action IN ('event.published', 'event.cancelled', 'event.draft_deleted', 'event.staff_assigned', 'event.staff_revoked') AND target_type = 'event')
      OR (action = 'waitlist.promoted' AND target_type = 'registration')
      OR (action = 'policy.email_ownership_updated' AND target_type = 'policy')
    ) NOT VALID;
    ALTER TABLE admin_audit_logs VALIDATE CONSTRAINT ck_admin_audit_logs_action_target_pair;
  END IF;
END
$$;
```

Dev-only `down` migration:
```sql
SET LOCAL lock_timeout = '5s';

DO $$
BEGIN
  IF to_regclass('public.admin_audit_logs') IS NOT NULL
     AND NOT EXISTS (
       SELECT 1 FROM admin_audit_logs
        WHERE action IN ('user.passkey_revoked_by_admin')
     ) THEN
    ALTER TABLE admin_audit_logs DROP CONSTRAINT IF EXISTS ck_admin_audit_logs_action;
    ALTER TABLE admin_audit_logs ADD CONSTRAINT ck_admin_audit_logs_action CHECK (
      action IN (
        'user.role_changed',
        'user.suspended',
        'user.reactivated',
        'user.verified_by_admin',
        'event.published',
        'event.cancelled',
        'event.draft_deleted',
        'event.staff_assigned',
        'event.staff_revoked',
        'waitlist.promoted',
        'policy.email_ownership_updated'
      )
    ) NOT VALID;
    ALTER TABLE admin_audit_logs VALIDATE CONSTRAINT ck_admin_audit_logs_action;

    ALTER TABLE admin_audit_logs DROP CONSTRAINT IF EXISTS ck_admin_audit_logs_action_target_pair;
    ALTER TABLE admin_audit_logs ADD CONSTRAINT ck_admin_audit_logs_action_target_pair CHECK (
      (action IN ('user.role_changed', 'user.suspended', 'user.reactivated', 'user.verified_by_admin') AND target_type = 'user')
      OR (action IN ('event.published', 'event.cancelled', 'event.draft_deleted', 'event.staff_assigned', 'event.staff_revoked') AND target_type = 'event')
      OR (action = 'waitlist.promoted' AND target_type = 'registration')
      OR (action = 'policy.email_ownership_updated' AND target_type = 'policy')
    ) NOT VALID;
    ALTER TABLE admin_audit_logs VALIDATE CONSTRAINT ck_admin_audit_logs_action_target_pair;
  END IF;
END
$$;

DROP TABLE IF EXISTS webauthn_challenges;
DROP TABLE IF EXISTS user_passkeys;
DROP TABLE IF EXISTS user_sessions;
```

Required companion updates:
1. **`deploy/postgres/harden.sql`:**
   ```sql
   -- Wave 5 (Finding 35): sessions and passkeys are soft-revoked in place, and challenges are consumed in place; never physically deleted by app_runtime.
   REVOKE DELETE ON user_sessions, user_passkeys, webauthn_challenges FROM app_runtime;
   ```
2. **`deploy/nginx/nginx.conf.template`:**
   Add an explicit `zone=auth` location block **before** `location /api/` so authenticated passkey ceremony and revocation endpoints (`API-153..155`) share the same rate-limit budget as `/api/v1/auth/`:
   ```nginx
   location ~ ^/api/v1/me/passkeys(/register/(start|finish)|/[^/]+/revoke)$ {
       limit_req zone=auth burst=${PROXY_AUTH_BURST} nodelay;
       error_page 429 = @rate_limited;
       include /etc/nginx/snippets/api-headers.conf;
       proxy_pass http://api_upstream;
   }
   ```
3. **`src/app.rs` (`App::truncate`):**
   Call `truncate_table(&ctx.db, webauthn_challenges::Entity).await?;`, `truncate_table(&ctx.db, user_passkeys::Entity).await?;`, and `truncate_table(&ctx.db, user_sessions::Entity).await?;` **before** `users::Entity` (insert after `email_ownership_policy_audits::Entity` and before `users::Entity` at [src/app.rs#L196-L198](file:///C:/cmd-folder/fcaj-sharing/web-source/src/app.rs#L196-L198)).

### 2.2. Canonical lock order & deadlock-freedom

```mermaid
flowchart LR
    U["1. users FOR UPDATE / FOR SHARE (id ASC)"] --> S["2. user_sessions FOR UPDATE (id ASC)"]
    S --> P["3. user_passkeys FOR UPDATE (id ASC)"]
    P --> C["4. webauthn_challenges (standalone atomic pre-tx insert / consume)"]
```

Every write path traverses this exact DAG left-to-right with zero backward edges (`webauthn_challenges` is always inserted or atomically consumed via `UPDATE ... SET consumed_at = now() ... RETURNING *` **outside** any multi-table transaction so single-use challenges remain consumed on verification failure and never invert lock ordering):
1. **`issue_session` (login / passkey-login / renewal):** `users FOR SHARE` (read `token_version`) → insert `user_sessions` → return JWT.
2. **`API-146` (`logout`):** `user_sessions FOR UPDATE` (`WHERE pid = $sid AND user_id = $user_id`) → stamp `revoked_at`. No `users` lock needed (session is identified by JWT `sid`).
3. **`API-149` (`revoke session`):** `user_sessions FOR UPDATE` (`WHERE pid = $session_pid AND user_id = $user_id`) → stamp `revoked_at`.
4. **`API-07` / `identity::logout_all`:** `users FOR UPDATE` → `UPDATE user_sessions SET revoked_at = now() WHERE user_id = $1 AND revoked_at IS NULL` → `users.token_version + 1`.
5. **`identity::reset_password` / `change_password` / `suspend_in_tx`:** `users FOR UPDATE` → bulk `UPDATE user_sessions SET revoked_at = now(), revoked_reason = $reason WHERE user_id = $1 AND revoked_at IS NULL` → `users.token_version + 1`.
6. **`API-153..154` (passkey registration):** Pre-tx atomic consume of `webauthn_challenges` (`consumed_at = now()`) → inside `begin_locking_tx`: `users FOR SHARE` (verify `status == 'active'` and `email_verified_at.is_some()`, `403 email_not_verified` otherwise) → insert `user_passkeys`.
7. **`API-150..151` (passkey login):** Pre-tx atomic consume of `webauthn_challenges` (`consumed_at = now()`) and pre-read `passkey.user_id` by `credential_id_hash` → inside `begin_locking_tx`: `users FOR SHARE` (`WHERE id = $user_id`, verify `status == 'active'` and `email_verified_at.is_some()`, `403 email_not_verified` otherwise) → `user_passkeys FOR UPDATE` (`sign_count` monotonic check + update) → insert `user_sessions`.
8. **`API-155` (passkey revoke — `V52`-safe):** Inside `begin_locking_tx` (following `src/services/admin_users.rs:640-654`): lock active Admins + `actor.id` `FOR UPDATE` (`ORDER BY users.id ASC`) → `user_passkeys FOR UPDATE` (`WHERE user_id = $actor_id ORDER BY id ASC`) → if `actor.role == Role::Admin` and `require_mfa_for_admins` is active, verify the Admin retains either another `active` passkey or an `active` TOTP device (`409 last_mfa_method` otherwise) → stamp `revoked_at`, `status = 'revoked'`.

### 2.3. `generate_jwt` extension and `CurrentUser` `sid` validation

1. **`generate_jwt` (`src/models/users.rs`):**
   ```rust
   pub fn generate_jwt_with_sid(
       &self, secret: &str, expiration: u64, session_pid: Uuid,
   ) -> ModelResult<String> {
       let mut claims = Map::new();
       claims.insert("tv".to_string(), json!(self.token_version));
       claims.insert("sid".to_string(), json!(session_pid.to_string()));
       jwt::JWT::new(secret)
           .generate_token(expiration, self.pid.to_string(), claims)
           .map_err(ModelError::from)
   }
   ```
   The existing `generate_jwt` is preserved for backward compatibility during migration but all callers are updated to use `generate_jwt_with_sid`.

2. **`CurrentUser::from_request_parts` (`src/extractors/current_user.rs`):**
   ```rust
   // 1. Existing tv check (unchanged)
   let tv = claims.claims.get("tv").and_then(Value::as_i64);
   if tv != Some(i64::from(user.token_version)) {
       return Err(AppError::Unauthorized.into());
   }
   // 2. Suspended check (unchanged)
   if user.account_status()? == AccountStatus::Suspended {
       return Err(AppError::AccountSuspended.into());
   }
   // 3. NEW: sid session validation
   let sid = claims.claims.get("sid").and_then(Value::as_str);
   if let Some(sid_str) = sid {
       let sid_uuid = Uuid::parse_str(sid_str).map_err(|_| AppError::Unauthorized)?;
       let session = user_sessions::Model::find_active_by_pid(&ctx.db, sid_uuid, user.id).await?;
       match session {
           None => return Err(AppError::Unauthorized.into()),
           Some(s) => {
               // Throttled last_seen_at update (>= 5 min)
               user_sessions::Model::touch_last_seen(&ctx.db, s.id).await.ok();
           }
       }
   }
   // JWTs without `sid` (pre-migration tokens) continue to work via tv-only check
   // until they expire (max 24h). This provides zero-downtime migration.
   ```

### 2.4. `issue_session` extension

The existing `issue_session` ([identity.rs#L516-L526](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/identity.rs#L516-L526)) is extended to create a `user_sessions` row and use `generate_jwt_with_sid`:

```rust
async fn issue_session(
    ctx: &AppContext, user: Model, auth_method: &str, device_label: &str,
) -> Result<LoginResult, AppError> {
    let jwt = ctx.config.get_jwt_config()?;
    let session_pid = Uuid::new_v4();
    let now = chrono::Utc::now();
    let expires_at = now + chrono::Duration::seconds(jwt.expiration as i64);
    let max_expires_at = now + chrono::Duration::days(7);

    // Insert session row
    user_sessions::ActiveModel {
        pid: Set(session_pid),
        user_id: Set(user.id),
        token_version: Set(user.token_version),
        auth_method: Set(auth_method.to_string()),
        device_label: Set(device_label.to_string()),
        expires_at: Set(expires_at.fixed_offset()),
        max_expires_at: Set(max_expires_at.fixed_offset()),
        ..Default::default()
    }.insert(&ctx.db).await?;

    let access_token = user.generate_jwt_with_sid(&jwt.secret, jwt.expiration, session_pid)?;
    let avatar = user_avatars::Model::find_active_for_user(&ctx.db, user.id).await?;
    Ok(LoginResult {
        user,
        avatar,
        access_token,
        expires_in: jwt.expiration,
    })
}
```

All callers of `issue_session` (`login`, `change_password`, `verify_totp_login`) pass `auth_method` and sanitized `device_label`.

---

## 3. HTTP API contracts (`API-146..155` + `API-07` extension + error codes)

All `API-146..155` responses emit `Cache-Control: no-store`.

### 3.1. `API-146` — `POST /api/v1/auth/logout`

- **Auth:** `CurrentUser` (requires valid JWT with `sid`).
- **Request body:** Empty / `{}`.
- **Behavior:** Revokes the **current session only** (`UPDATE user_sessions SET revoked_at = now(), revoked_reason = 'user_logout' WHERE pid = $sid AND user_id = $user_id AND revoked_at IS NULL`).
- **Response `204 No Content`** (same as existing `API-07`).
- **Frontend integration:** `AuthContext.tsx` `logout()` calls `POST /api/v1/auth/logout` **before** `clearSession()`, catching errors silently (best-effort server-side revocation even if offline). Falls back to client-only clear if network unavailable.

### 3.2. `API-147` — `POST /api/v1/auth/renew`

- **Auth:** `CurrentUser` (requires valid JWT with `sid`).
- **Request body:** Empty / `{}`.
- **Behavior:** Extends the current session's `expires_at` by `jwt.expiration` (24h), capped at `max_expires_at`. Re-mints the JWT with updated `exp` (same `sid`, same `tv`).
- **Responses:**
  - `200 OK` (`LoginResult`): `{ access_token, expires_in, user, avatar }`.
  - `409 session_max_lifetime_reached`: when `expires_at` would exceed `max_expires_at` and there is `< 1h` renewable time remaining. Frontend redirects to `/login`.
  - `401 unauthorized`: session already revoked or `token_version` stale.
- **Frontend integration:** `AuthContext.tsx` schedules renewal when `expiresAtMs - Date.now() < 2 * 60 * 60 * 1000` (2h). On success, updates `sessionStorage` via `saveSession(newToken, newExpiresIn)` and refreshes user state. On `401`/`409`, calls `logout()`.

### 3.3. `API-148` — `GET /api/v1/me/sessions`

- **Auth:** `CurrentUser`.
- **Query (`ValidQuery<MySessionsQuery>`):** `page: PageParams` (`default page_size = 20`, `max = 50`).
- **Response `200 OK` (`ListResponse<UserSessionView>`):**
  ```json
  {
    "data": [
      {
        "id": "018f0000-0000-7000-8000-000000000201",
        "auth_method": "password",
        "device_label": "Chrome on Windows",
        "is_current": true,
        "created_at": "2026-11-18T02:00:00Z",
        "last_seen_at": "2026-11-18T03:15:00Z",
        "expires_at": "2026-11-19T02:00:00Z"
      },
      {
        "id": "018f0000-0000-7000-8000-000000000202",
        "auth_method": "passkey",
        "device_label": "Safari on iOS",
        "is_current": false,
        "created_at": "2026-11-17T10:00:00Z",
        "last_seen_at": "2026-11-17T22:30:00Z",
        "expires_at": "2026-11-18T10:00:00Z"
      }
    ],
    "meta": { "page": 1, "page_size": 20, "total_pages": 1, "total_items": 2 }
  }
  ```
- **Scope:** Only active (non-revoked, non-expired) sessions for `user_id = actor.id`. `is_current` is `true` when `session.pid == jwt_sid`.

### 3.4. `API-149` — `POST /api/v1/me/sessions/{session_id}/revoke`

- **Auth:** `CurrentUser`.
- **Path param:** `session_id` = `user_sessions.pid` UUID.
- **Request body:** Empty / `{}`.
- **Behavior:** Revokes the target session (`UPDATE user_sessions SET revoked_at = now(), revoked_reason = 'user_revoked' WHERE pid = $session_id AND user_id = $actor_id AND revoked_at IS NULL`).
- **Responses:**
  - `204 No Content` on success.
  - `404 not_found` when no active session exists with `pid = $session_id` for `user_id = $actor_id`.
  - `409 cannot_revoke_current_session`: when `session_id == jwt_sid` (use `API-146 POST /auth/logout` instead, or `API-07 POST /auth/logout-all` to revoke all including current).
- **Rationale for `409` on current session:** Revoking the session powering the current request would immediately invalidate the caller's JWT. Forcing the user through `API-146` (logout) or `API-07` (logout-all) ensures the client correctly handles the state transition.

### 3.5. `API-150` — `POST /api/v1/auth/passkeys/login/start`

- **Auth:** None (unauthenticated).
- **Rate limiting:** `zone=auth` via [`nginx.conf.template:93-98`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/nginx/nginx.conf.template#L93-L98).
- **Request body (`ValidJson<PasskeyLoginStartParams>`, `#[serde(deny_unknown_fields)]`):**
  ```json
  { "email": null }
  ```
  `email` is optional. When provided, returns `allowCredentials` for that user's active passkeys (non-discoverable flow). When `null`, returns `allowCredentials: []` for discoverable/resident key flow.
- **Behavior:** Generates 32 random bytes via `OsRng`, stores `SHA-256(challenge)` in `webauthn_challenges` (`purpose = 'authentication'`, `expires_at = now() + 5 min`, `user_id = NULL` for discoverable or resolved `user.id` for non-discoverable).
- **Response `200 OK`:**
  ```json
  {
    "challenge": "<base64url-encoded-32-bytes>",
    "rp_id": "fcaj.vn",
    "timeout": 300000,
    "allow_credentials": [],
    "user_verification": "required"
  }
  ```
  When `email` matches an active user with active passkeys, `allow_credentials` lists `[{ "id": "<credential_id_base64url>", "type": "public-key", "transports": ["internal", "hybrid"] }]` (encoding `user_passkeys.credential_id` as base64url).
  When no user or no passkeys, returns `allow_credentials: []` (timing-safe: same response time regardless).

### 3.6. `API-151` — `POST /api/v1/auth/passkeys/login/finish`

- **Auth:** None (unauthenticated).
- **Rate limiting:** `zone=auth`.
- **Request body (`ValidJson<PasskeyLoginFinishParams>`):**
  ```json
  {
    "challenge": "<base64url-encoded-32-bytes>",
    "credential_id": "<base64url>",
    "authenticator_data": "<base64url>",
    "client_data_json": "<base64url>",
    "signature": "<base64url>"
  }
  ```
- **Verification steps:**
  1. Pre-tx atomic consume of `webauthn_challenges` (`UPDATE webauthn_challenges SET consumed_at = now() WHERE challenge_hash = SHA256($challenge) AND purpose = 'authentication' AND consumed_at IS NULL AND expires_at > now() RETURNING *`). `410 challenge_expired_or_consumed` if not found.
  2. Lookup `user_passkeys` by `credential_id_hash = SHA256($credential_id)` and `status = 'active'`. `401 unauthorized` if not found.
  3. Parse `clientDataJSON`: verify `type == "webauthn.get"`, `origin == settings.frontend_url`, `challenge == base64url(original_challenge)`.
  4. Parse `authenticatorData`: verify `rpIdHash == SHA256(settings.rp_id)`, `UP` flag set, `UV` flag set.
  5. Verify signature over **`authenticatorData || SHA256(clientDataJSON)`** (raw `authenticatorData` bytes concatenated with 32-byte SHA-256 of `clientDataJSON`, per W3C WebAuthn §6.3.3 / §7.2: `ES256`/`RS256` hash that concatenation once with SHA-256 during signature verification, while `EdDSA` Ed25519 verifies directly over raw `authenticatorData || SHA256(clientDataJSON)`) using stored `public_key_cbor` and `algorithm`.
  6. Inside `begin_locking_tx` (canonical lock order `users FOR SHARE` -> `user_passkeys FOR UPDATE` -> `user_sessions` insert):
     - Lock `users FOR SHARE` (`WHERE id = passkey.user_id`): verify `status == 'active'` (`403 account_suspended` if suspended) and `email_verified_at.is_some()` (`403 email_not_verified` if unverified, matching `identity::login` at `identity.rs:587-589`).
     - Lock `user_passkeys FOR UPDATE` (`WHERE id = passkey.id` and `status == 'active'`): **Clone detection:** If `authenticator_data.sign_count > 0 && authenticator_data.sign_count <= passkey.sign_count`, return `401 passkey_clone_detected`. Otherwise update `passkey.sign_count` and `passkey.last_used_at`.
     - Create session via `issue_session(ctx, user, "passkey", device_label)`.
- **Response `200 OK` (`LoginResult`):** Same shape as existing login response.

### 3.7. `API-152` — `GET /api/v1/me/passkeys`

- **Auth:** `CurrentUser`.
- **Response `200 OK` (`ListResponse<UserPasskeyView>`):**
  ```json
  {
    "data": [
      {
        "id": "018f0000-0000-7000-8000-000000000301",
        "label": "iPhone 15 Pro",
        "algorithm": "ES256",
        "created_at": "2026-11-15T08:00:00Z",
        "last_used_at": "2026-11-18T02:30:00Z",
        "transports": "internal,hybrid"
      }
    ]
  }
  ```
  Zero `public_key_cbor`, zero `credential_id`, zero `credential_id_hash`, zero `sign_count` in response (private cryptographic material).

### 3.8. `API-153` — `POST /api/v1/me/passkeys/register/start`

- **Auth:** `CurrentUser` (requires `user.status == 'active'` and `user.email_verified_at.is_some()`, returning `403 email_not_verified` otherwise).
- **Rate limiting:** `zone=auth` via `deploy/nginx/nginx.conf.template`.
- **Request body (`ValidJson<PasskeyRegisterStartParams>`):**
  ```json
  { "label": "iPhone 15 Pro" }
  ```
  `label`: `1..=120` chars, sanitized (strip control chars). Used as a human-readable display name for the passkey.
- **Behavior:** Generate 32 random bytes via `OsRng`, store `SHA-256(challenge)` in `webauthn_challenges` (`purpose = 'registration'`, `user_id = actor.id`, `expires_at = now() + 5 min`).
- **Response `200 OK`:**
  ```json
  {
    "challenge": "<base64url-encoded-32-bytes>",
    "rp": { "id": "fcaj.vn", "name": "FCAJ" },
    "user": {
      "id": "<base64url(user.pid.as_bytes())>",
      "name": "<user.email>",
      "display_name": "<user.name>"
    },
    "pub_key_cred_params": [
      { "type": "public-key", "alg": -7 },
      { "type": "public-key", "alg": -8 },
      { "type": "public-key", "alg": -257 }
    ],
    "timeout": 300000,
    "attestation": "none",
    "authenticator_selection": {
      "authenticator_attachment": "platform",
      "resident_key": "preferred",
      "require_resident_key": false,
      "user_verification": "required"
    },
    "exclude_credentials": [
      { "id": "<existing_active_credential_id_base64url>", "type": "public-key" }
    ]
  }
  ```
  `pub_key_cred_params` lists `ES256` (-7, preferred), `EdDSA` (-8), `RS256` (-257). `exclude_credentials` base64url-encodes `user_passkeys.credential_id` for existing active passkeys to prevent re-registering the same authenticator.

### 3.9. `API-154` — `POST /api/v1/me/passkeys/register/finish`

- **Auth:** `CurrentUser` (requires `user.status == 'active'` and `user.email_verified_at.is_some()`, returning `403 email_not_verified` otherwise).
- **Rate limiting:** `zone=auth` via `deploy/nginx/nginx.conf.template`.
- **Request body (`ValidJson<PasskeyRegisterFinishParams>`):**
  ```json
  {
    "challenge": "<base64url>",
    "credential_id": "<base64url>",
    "attestation_object": "<base64url>",
    "client_data_json": "<base64url>",
    "transports": ["internal", "hybrid"]
  }
  ```
- **Verification steps:**
  1. Pre-tx atomic consume of `webauthn_challenges` (`UPDATE webauthn_challenges SET consumed_at = now() WHERE challenge_hash = SHA256($challenge) AND user_id = $actor_id AND purpose = 'registration' AND consumed_at IS NULL AND expires_at > now() RETURNING *`). `410 challenge_expired_or_consumed` if not found.
  2. Parse `clientDataJSON`: verify `type == "webauthn.create"`, `origin == settings.frontend_url`, `challenge == base64url(original_challenge)`.
  3. Parse `attestationObject` (CBOR): extract `authData`. Verify `rpIdHash == SHA256(settings.rp_id)`, `UP` and `UV` flags set.
  4. Extract `credentialId` (`16..=1023` bytes) and `credentialPublicKey` (COSE_Key) from `authData.attestedCredentialData`.
  5. Validate `credentialPublicKey` COSE_Key: parse algorithm (`ES256`/`EdDSA`/`RS256`), extract and validate key parameters. Reject unsupported algorithms with `400 unsupported_algorithm`.
  6. Inside `begin_locking_tx`: lock `users FOR SHARE` (`WHERE id = actor.id`, re-verifying `status == 'active'` and `email_verified_at.is_some()`), verify `credential_id_hash = SHA256(credentialId)` does not already exist in `user_passkeys` (`409 passkey_already_registered`), and insert `user_passkeys` row: `pid = Uuid::new_v4()`, `credential_id = credentialId`, `credential_id_hash = SHA256(credentialId)`, `public_key_cbor = credentialPublicKey`, `algorithm`, `sign_count = authData.signCount`, `label`, `status = 'active'`, `transports = join(transports, ",")`.
- **Response `201 Created` (`UserPasskeyView`):** Same shape as `API-152` list items.

### 3.10. `API-155` — `POST /api/v1/me/passkeys/{passkey_id}/revoke`

- **Auth:** `CurrentUser`.
- **Rate limiting:** `zone=auth` via `deploy/nginx/nginx.conf.template`.
- **Path param:** `passkey_id` = `user_passkeys.pid` UUID.
- **Request body:** Empty / `{}`.
- **Behavior & `V52`-safe Last-MFA-Admin guard:** Inside `begin_locking_tx` (following `src/services/admin_users.rs:640-654`):
  1. Lock active Admins + `actor.id` `FOR UPDATE` (`ORDER BY users.id ASC`) → lock `user_passkeys FOR UPDATE` (`WHERE user_id = $actor_id ORDER BY id ASC`).
  2. Locate target passkey by `pid = $passkey_id AND user_id = $actor_id` (`404 not_found` if missing; idempotent `204` if already `status == 'revoked'`).
  3. If `actor.role == Role::Admin` and Wave 3 `require_mfa_for_admins` policy is active (checked via `to_regclass`-safe query), and this is the Admin's last `active` passkey, and the Admin has zero active TOTP devices (`to_regclass('public.user_totp_devices')` → count active under the held user lock), return `409 last_mfa_method` (*"Không thể thu hồi phương thức xác thực đa yếu tố cuối cùng khi chính sách MFA đang hoạt động."*).
  4. Otherwise update `status = 'revoked'`, `revoked_at = now()`, `updated_at = now()`.
- **Responses:**
  - `204 No Content` on success.
  - `404 not_found` when no passkey exists with `pid = $passkey_id` for `user_id = $actor_id`.
  - `409 last_mfa_method` when revoking would leave Admin without MFA under active policy.

### 3.11. `API-07` Extension — `POST /api/v1/auth/logout-all`

- **Existing behavior preserved:** Bumps `token_version + 1` via [`identity::logout_all`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/identity.rs#L743-L753).
- **New addition:** Before bumping `token_version`, bulk-stamp `revoked_at = now(), revoked_reason = 'logout_all'` on all active `user_sessions` for `user_id = actor.id`.

### 3.12. New `AppError` Variants

- `SessionMaxLifetimeReached` → `409 session_max_lifetime_reached` (*"Phiên đã đạt thời hạn tối đa. Vui lòng đăng nhập lại."*)
- `CannotRevokeCurrentSession` → `409 cannot_revoke_current_session` (*"Không thể thu hồi phiên hiện tại. Vui lòng sử dụng chức năng đăng xuất."*)
- `ChallengeExpiredOrConsumed` → `410 challenge_expired_or_consumed` (*"Thử thách đã hết hạn hoặc đã được sử dụng. Vui lòng thử lại."*)
- `PasskeyAlreadyRegistered` → `409 passkey_already_registered` (*"Khóa xác thực này đã được đăng ký."*)
- `PasskeyCloneDetected` → `401 passkey_clone_detected` (*"Phát hiện bản sao khóa xác thực bất thường. Vui lòng đăng ký lại."*)
- `LastMfaMethod` → `409 last_mfa_method` (*"Không thể thu hồi phương thức xác thực đa yếu tố cuối cùng khi chính sách MFA đang hoạt động."*)
- `UnsupportedAlgorithm` → `400 unsupported_algorithm` (*"Thuật toán khóa xác thực không được hỗ trợ."*)

---

## 4. Frontend UX contract

1. **Session Renewal (`frontend/src/context/AuthContext.tsx` & `frontend/src/lib/storage.ts`):**
   - Add `renewSession()` to `AuthContext`: when `expiresAtMs - Date.now() < 2 * 60 * 60 * 1000` (2h), call `POST /api/v1/auth/renew` (`API-147`). On success, `saveSession(newToken, newExpiresIn)` and refresh user state. On `401`/`409`, call `logout()`.
   - Schedule renewal check via `setTimeout` recalculated after each successful renewal or login. Clear timeout on `logout()` / unmount.
   - `logout()` updated to: (1) call `POST /api/v1/auth/logout` (`API-146`, fire-and-forget with `AbortController` timeout=3s), (2) `clearSession()`, (3) `clearAvatarCache()`, (4) `applyUserState(null)`.

2. **Active Sessions Page (`frontend/src/pages/me/AccountPage.tsx`):**
   - Add `"Phiên đăng nhập"` section showing active sessions from `API-148`.
   - Each session row: device icon (derived from `device_label`), `device_label`, `auth_method` badge (`"Mật khẩu"` / `"Mật khẩu + TOTP"` / `"Passkey"`), `last_seen_at` relative time, and `is_current` badge `"Phiên hiện tại"`.
   - `"Đăng xuất thiết bị"` button on non-current sessions → confirmation `Modal` → `API-149`. Disabled on `is_current` row (tooltip: `"Sử dụng nút Đăng xuất ở trên"`).
   - `"Đăng xuất tất cả thiết bị khác"` button → calls `API-07` (existing logout-all).

3. **Passkey Management (`frontend/src/pages/me/AccountPage.tsx`):**
   - Add `"Khóa xác thực (Passkey)"` section below sessions.
   - List active passkeys from `API-152`: `label`, `algorithm` badge, `created_at`, `last_used_at`.
   - `"Thêm Passkey"` button → (1) call `API-153` to get challenge options, (2) call `navigator.credentials.create(publicKeyCredentialCreationOptions)`, (3) call `API-154` with response. Show success toast on `201`. Guard with `if (window.PublicKeyCredential)` feature check; hide section entirely when WebAuthn is unavailable.
   - `"Thu hồi"` button on each passkey → confirmation `Modal` → `API-155`. Map `last_mfa_method` to Vietnamese error.
   - `"Đăng nhập bằng Passkey"` button on login page (`LoginPage.tsx`) → (1) call `API-150` (empty `email`), (2) call `navigator.credentials.get(publicKeyCredentialRequestOptions)`, (3) call `API-151` with response. On success, `handleLogin(result)`. Guard with `if (window.PublicKeyCredential)`.

4. **Login Page Enhancement (`frontend/src/pages/auth/LoginPage.tsx`):**
   - Add `"Đăng nhập bằng Passkey"` button above or below the password form (conditionally rendered when `window.PublicKeyCredential` is available).
   - Passkey login flow: start → `navigator.credentials.get()` → finish → `handleLogin()`.
   - Map `passkey_clone_detected` and `challenge_expired_or_consumed` to Vietnamese error messages in `frontend/src/lib/errors.ts`.

5. **Device Label Parsing (frontend utility):**
   - The `device_label` is computed **server-side** from `User-Agent` before storage. The frontend displays it as-is with no raw `User-Agent` handling.

6. **Strict CSP Compliance:** Zero inline `style={{ ... }}` in any new or modified `.tsx` file. Use CSS classes in `frontend/src/styles/global.css`.

---

## 5. File and interface map

| File | Planned change |
|---|---|
| `migration/src/m20261118_*_add_user_sessions_passkeys_challenges.rs` & `migration/src/lib.rs` | Create `user_sessions`, `user_passkeys`, `webauthn_challenges` tables with `CHECK` constraints, indexes, and `to_regclass`-guarded `admin_audit_logs` constraint update; register in `Migrator`. |
| `deploy/postgres/harden.sql`, `deploy/nginx/nginx.conf.template`, & `tests/queue/db_roles.rs` | Add `REVOKE DELETE ON user_sessions, user_passkeys, webauthn_challenges FROM app_runtime;`; add `zone=auth` location block for `/api/v1/me/passkeys(/register/(start|finish)|/[^/]+/revoke)` before `location /api/`; assert static + live Postgres 17 `DELETE` denial and `SELECT`/`INSERT`/`UPDATE` allowance. |
| `src/models/_entities/{user_sessions,user_passkeys,webauthn_challenges,users,prelude,mod}.rs` & `src/app.rs` | Regenerate SeaORM entities; add `webauthn_challenges`, `user_passkeys`, `user_sessions` before `users` in `App::truncate`; wire new controller routes. |
| `src/models/users.rs` | Add `generate_jwt_with_sid(secret, expiration, session_pid)` method alongside existing `generate_jwt`. |
| `src/models/user_sessions.rs` (new, exported in `src/models/mod.rs`) | Implement `SessionStatus`, `find_active_by_pid`, `touch_last_seen`, `revoke_session`, `bulk_revoke_for_user`, `list_active_for_user`, `renew_session`. |
| `src/models/user_passkeys.rs` (new, exported in `src/models/mod.rs`) | Implement `PasskeyStatus`, `find_active_by_credential_id_hash`, `count_active_for_user`, `list_active_for_user`, `revoke_passkey`, clone-guard `update_sign_count`. |
| `src/models/webauthn_challenges.rs` (new, exported in `src/models/mod.rs`) | Implement `create_challenge`, `consume_challenge` (atomic `UPDATE ... SET consumed_at = now() WHERE ... AND consumed_at IS NULL RETURNING *`). |
| `src/services/webauthn.rs` (new, exported in `src/services/mod.rs`) | Implement CBOR/COSE_Key parser (bounded, deterministic), `ES256`/`EdDSA`/`RS256` signature verifier over `authenticatorData || SHA256(clientDataJSON)` using `aws-lc-rs`, `verify_registration`, `verify_authentication`, `parse_device_label` (User-Agent sanitizer), plus `#[cfg(test)] mod tests`. |
| `src/services/identity.rs` | Extend `issue_session` to accept `auth_method` + `device_label` and create `user_sessions` row; extend `logout_all`, `reset_password`, `change_password`, `suspend_in_tx` to bulk-stamp `user_sessions.revoked_at`; add `logout_single`, `renew_session`. |
| `src/extractors/current_user.rs` | Extend `CurrentUser::from_request_parts` to validate JWT `sid` claim against `user_sessions` with throttled `last_seen_at` update. |
| `src/controllers/auth.rs` | Add `POST /api/v1/auth/logout` (`API-146`), `POST /api/v1/auth/renew` (`API-147`), `POST /api/v1/auth/passkeys/login/start` (`API-150`), `POST /api/v1/auth/passkeys/login/finish` (`API-151`) routes. |
| `src/controllers/user_sessions.rs` (new) | Mount `GET /api/v1/me/sessions` (`API-148`), `POST /api/v1/me/sessions/{session_id}/revoke` (`API-149`). |
| `src/controllers/passkeys.rs` (new) | Mount `GET /api/v1/me/passkeys` (`API-152`), `POST /api/v1/me/passkeys/register/start` (`API-153`), `POST /api/v1/me/passkeys/register/finish` (`API-154`), `POST /api/v1/me/passkeys/{passkey_id}/revoke` (`API-155`). |
| `src/views/user_sessions.rs` (new, exported in `src/views/mod.rs`) | Define `UserSessionView` (zero raw `User-Agent`, `is_current` flag). |
| `src/views/passkeys.rs` (new, exported in `src/views/mod.rs`) | Define `UserPasskeyView` (zero `public_key_cbor`, zero `credential_id`, zero `credential_id_hash`, zero `sign_count`). |
| `src/errors.rs` | Add `SessionMaxLifetimeReached`, `CannotRevokeCurrentSession`, `ChallengeExpiredOrConsumed`, `PasskeyAlreadyRegistered`, `PasskeyCloneDetected`, `LastMfaMethod`, `UnsupportedAlgorithm`. |
| `src/tasks/purge_history.rs` | Add `UPDATE user_sessions SET revoked_at = COALESCE(revoked_at, expires_at), revoked_reason = COALESCE(revoked_reason, 'expired'), updated_at = now() WHERE revoked_at IS NULL AND expires_at < now() - interval '1 day'` to stamp expired sessions in place under `app_runtime` (zero `DELETE` on `user_sessions`, `user_passkeys`, or `webauthn_challenges`). |
| `tests/migration/tc_mig_user_sessions.rs`, `tests/requests/auth_sessions.rs`, `tests/requests/passkeys.rs`, & `tests/requests/mod.rs` | Migration + `CHECK`/unique index tests, `db_roles` hardening test, end-to-end `API-146..155` tests including renewal, passkey registration/login/revoke, clone detection, `V52` last-MFA guard, and `token_version` bulk revocation. |
| `frontend/src/{types/api.ts,lib/errors.ts,context/AuthContext.tsx,lib/storage.ts,lib/api.ts}` | Add TypeScript session/passkey types, error messages, `renewSession()`, server-side `logout()`, renewal timer. |
| `frontend/src/pages/{me/AccountPage,auth/LoginPage}.tsx` & `frontend/src/styles/global.css` | Sessions list + revoke UI, passkey management UI, passkey login button, CSS classes for all new elements. Zero inline `style={{}}`. |

---

## 6. Implementation tasks

### Task 1: Schema migration, `harden.sql`, `App::truncate`, and `generate_jwt_with_sid`

**Files:**
- Create: `migration/src/m20261118_*_add_user_sessions_passkeys_challenges.rs`, `src/models/user_sessions.rs`, `src/models/user_passkeys.rs`, `src/models/webauthn_challenges.rs`, `tests/migration/tc_mig_user_sessions.rs`
- Modify: `migration/src/lib.rs`, `deploy/postgres/harden.sql`, `tests/queue/db_roles.rs`, `tests/migration/mod.rs`, `src/models/_entities/*`, `src/models/{mod,users}.rs`, `src/app.rs`, `src/errors.rs`

- [ ] **Step 1: Write failing unit, migration, and DB-role tests** covering:
  - `tc_mig_user_sessions`: verifies `uq_user_sessions_pid` (uniqueness), `ck_user_sessions_auth_method` (rejects `'magic_link'`), `ck_user_sessions_max_expires` (rejects `max_expires_at < expires_at`), `ck_user_sessions_revoked_reason` (rejects `revoked_at IS NULL` with non-null `revoked_reason`).
  - `tc_mig_user_passkeys`: verifies `uq_user_passkeys_credential_id` (uniqueness), `ck_user_passkeys_credential_id_len` (`octet_length(credential_id) BETWEEN 16 AND 1023`), `ck_user_passkeys_algorithm` (rejects `'RS384'`), `ck_user_passkeys_status` (rejects `'pending'`), `ck_user_passkeys_revoked` (rejects `status = 'revoked'` with `revoked_at IS NULL`).
  - `tc_mig_webauthn_challenges`: verifies `uq_webauthn_challenges_hash` (uniqueness), `ck_webauthn_challenges_purpose` (rejects `'recovery'`).
  - `db_roles`: verifies `app_runtime` is denied `DELETE FROM public.user_sessions`, `DELETE FROM public.user_passkeys`, `DELETE FROM public.webauthn_challenges` while permitted `SELECT`, `INSERT`, and `UPDATE`.
- [ ] **Step 2: Generate migration & entities, update `harden.sql`, `App::truncate`, add `generate_jwt_with_sid` to `users.rs`, and add `AppError` variants.**
- [ ] **Step 3: Run `cargo test --test mod migration::tc_mig_user_sessions`, `cargo test --test mod queue::db_roles`** and verify green.

### Task 2: Session lifecycle — `issue_session` extension, `CurrentUser` `sid` validation, and `API-146..149`

**Files:**
- Create: `src/views/user_sessions.rs`, `src/controllers/user_sessions.rs`, `tests/requests/auth_sessions.rs`
- Modify: `src/services/identity.rs`, `src/extractors/current_user.rs`, `src/controllers/auth.rs`, `src/views/mod.rs`, `src/controllers/mod.rs`, `src/app.rs`, `src/tasks/purge_history.rs`, `tests/requests/mod.rs`

- [ ] **Step 1: Write failing integration tests (`tests/requests/auth_sessions.rs`)** verifying:
  - Login (`API-04`) returns JWT with `sid` claim; `CurrentUser` accepts it and validates against `user_sessions`.
  - `API-146` (single logout) revokes the current session; subsequent requests with the same JWT return `401`. Other sessions remain active.
  - `API-147` (renew) extends `expires_at` by 24h (up to `max_expires_at = created_at + 7d`), returns fresh JWT with same `sid`. Returns `409 session_max_lifetime_reached` when `max_expires_at` is exhausted.
  - `API-148` (list sessions) returns only active non-revoked sessions with correct `is_current` flag. Zero raw `User-Agent` in response.
  - `API-149` (revoke session) revokes a non-current session (`204`); rejects current session (`409 cannot_revoke_current_session`); returns `404` for unknown `session_id`.
  - `API-07` (logout-all) bulk-stamps `revoked_at` on all sessions AND bumps `token_version` (backward-compatible).
  - Password reset / password change / suspension bulk-stamps `revoked_at` on all sessions.
  - Pre-migration JWTs without `sid` claim continue to work via `tv`-only check until they expire (backward compatibility).
  - `last_seen_at` throttling: two requests within 5 min do not both update `last_seen_at`.
- [ ] **Step 2: Implement `user_sessions` model methods, extend `issue_session`, extend `CurrentUser`, add `logout_single`/`renew_session` to `identity.rs`, create controllers and views, wire routes.**
- [ ] **Step 3: Run `cargo test --test mod requests::auth_sessions` and `cargo test --test mod requests::auth`** and verify green (existing auth tests still pass with new `sid` claim).

### Task 3: CBOR/COSE parser and WebAuthn verification service (`src/services/webauthn.rs`)

**Files:**
- Create: `src/services/webauthn.rs`
- Modify: `src/services/mod.rs`

- [ ] **Step 1: Write failing unit tests (`#[cfg(test)] mod tests` in `src/services/webauthn.rs`)** covering:
  - CBOR parser: decodes `attestationObject` with `authData`, extracts `rpIdHash`, flags, `signCount`, `attestedCredentialData` (credential ID + COSE_Key). Rejects malformed/truncated input, oversized payloads (> 8 KiB), and deeply nested structures (depth > 4).
  - COSE_Key parser: extracts `ES256` P-256 key (`kty=2, alg=-7, crv=1, x, y`), `EdDSA` Ed25519 key (`kty=1, alg=-8, crv=6, x`), `RS256` key (`kty=3, alg=-257, n, e`). Rejects unsupported algorithms.
  - Signature verifier: verifies known-good `ES256`, `EdDSA`, `RS256` test vectors over `authenticatorData || SHA256(clientDataJSON)` using `aws-lc-rs`. Rejects bad signatures, wrong algorithm, truncated inputs.
  - `clientDataJSON` parser: validates `type`, `origin`, `challenge` fields.
  - `rpIdHash` check: `SHA256("fcaj.vn")` matches expected hash.
  - `parse_device_label`: sanitizes common `User-Agent` strings into `"Chrome on Windows"`, `"Safari on iOS"`, `"Firefox on Linux"`, truncates to 120 chars, strips control characters.
- [ ] **Step 2: Implement bounded CBOR/COSE parser (zero external crate), `aws-lc-rs`-based signature verifier, `clientDataJSON` validator, `rpIdHash` checker, and `parse_device_label`.**
- [ ] **Step 3: Run `cargo test --lib services::webauthn`** and verify green.

### Task 4: Passkey registration & authentication endpoints (`API-150..155`)

**Files:**
- Create: `src/controllers/passkeys.rs`, `src/views/passkeys.rs`, `tests/requests/passkeys.rs`
- Modify: `src/controllers/{mod,auth}.rs`, `src/services/identity.rs`, `src/views/mod.rs`, `src/app.rs`, `deploy/nginx/nginx.conf.template`, `tests/requests/mod.rs`

- [ ] **Step 1: Write failing integration tests (`tests/requests/passkeys.rs`)** verifying:
  - `API-153` (register start) returns valid challenge and `publicKey` options with correct `rp.id`, `user.id`, `pubKeyCredParams`, `excludeCredentials` (base64url of `user_passkeys.credential_id`) for existing passkeys, and rejects unverified accounts (`403 email_not_verified`).
  - `API-154` (register finish) stores passkey with correct `credential_id`, `credential_id_hash`, `public_key_cbor`, `algorithm`, `sign_count`, `label`, `transports`. Rejects expired/consumed challenge (`410`), duplicate `credential_id_hash` (`409`), unsupported algorithm (`400`), unverified account (`403`), invalid origin/rpIdHash.
  - `API-150` (login start) returns challenge with `allow_credentials: []` for discoverable flow; with populated list (base64url of `user_passkeys.credential_id`) when `email` matches user with active passkeys; with empty list for unknown email (timing-safe).
  - `API-151` (login finish) verifies assertion over `authenticatorData || SHA256(clientDataJSON)`, creates session with `auth_method = 'passkey'`, returns `LoginResult`. Rejects expired/consumed challenge (`410`), unknown credential (`401`), bad signature (`401`), `sign_count` regression (`401 passkey_clone_detected`), unverified user (`403 email_not_verified`), suspended user (`403 account_suspended`).
  - `API-152` (list passkeys) returns active passkeys for current user with zero `public_key_cbor`/`credential_id`/`credential_id_hash`/`sign_count`.
  - `API-155` (revoke passkey) revokes passkey (`204`), returns `404` for unknown, enforces `V52`-safe last-MFA-Admin guard (`409 last_mfa_method` under `users FOR UPDATE` -> `user_passkeys FOR UPDATE`) when `require_mfa_for_admins` is active.
  - Suspended or unverified user cannot register/login with passkey (`403`).
  - `token_version + 1` does NOT revoke passkey credentials (passkeys survive password reset; only explicit `API-155` revokes them).
- [ ] **Step 2: Implement `passkeys` controller routes (`API-150..155`), passkey views, challenge lifecycle, Nginx `zone=auth` location block, and `identity.rs` passkey login integration.**
- [ ] **Step 3: Run `cargo test --test mod requests::passkeys` and `cargo test --test mod requests::auth`** and verify green.

### Task 5: Frontend — Session renewal, active sessions UI, passkey management, and passkey login

**Files:**
- Modify: `frontend/src/{types/api.ts,lib/errors.ts,lib/storage.ts,lib/api.ts,context/AuthContext.tsx,components/layout/Guards.tsx,pages/me/AccountPage.tsx,pages/auth/LoginPage.tsx}`, `frontend/src/styles/global.css` (+ corresponding `.test.tsx` suites)

- [ ] **Step 1: Consult `modern-web-guidance` skill first, then write failing Vitest tests** covering:
  - `AuthContext`: `logout()` calls `POST /api/v1/auth/logout` before clearing session. `renewSession()` calls `POST /api/v1/auth/renew` and updates storage on success. Renewal timer fires when `< 2h` remaining.
  - `AccountPage` sessions section: renders active sessions from `API-148`, shows `is_current` badge, disables revoke on current session, calls `API-149` on non-current revoke.
  - `AccountPage` passkeys section: renders passkeys from `API-152`, calls registration flow (`API-153` → `navigator.credentials.create` → `API-154`), calls revoke (`API-155`), maps `last_mfa_method` error.
  - `LoginPage` passkey button: conditionally rendered when `window.PublicKeyCredential` is available; calls login flow (`API-150` → `navigator.credentials.get` → `API-151`).
  - Zero `style={{}}` attributes in any new/modified `.tsx` file.
- [ ] **Step 2: Implement `AuthContext` renewal, `AccountPage` sessions & passkeys sections, `LoginPage` passkey login, error mappings, and CSS classes.**
- [ ] **Step 3: Run full verification gates:**
  - `cargo fmt --all -- --check`
  - `cargo clippy --all-targets -- -D warnings`
  - `cargo test`
  - `npm.cmd --prefix frontend run lint`
  - `npm.cmd --prefix frontend test`
  - `npm.cmd --prefix frontend run build`

---

## 7. Completion criteria & review questions for user

Before authorizing implementation, please confirm if these defaults look right:

1. **Session lifetime (24h JWT + 7-day max renewal):** Each JWT expires in 24h (unchanged). The client can renew up to 7 days from session creation. After 7 days the user must fully re-authenticate. Are 24h and 7 days the right thresholds?
2. **Sliding renewal trigger (< 2h remaining):** The frontend proactively renews when `< 2h` remain. Is 2 hours the right threshold?
3. **Device label sanitization:** Storing only `"Browser on OS"` (e.g., `"Chrome on Windows"`) with zero raw `User-Agent` bytes. This limits forensic detail but complies with `SEC-06`. Acceptable?
4. **Passkey attestation `"none"`:** No vendor attestation verification (trusting any FIDO2 authenticator). This maximizes compatibility (platform authenticators, security keys, phones) at the cost of not verifying authenticator identity. Acceptable for this community platform?
5. **Last-MFA-Admin guard:** When `require_mfa_for_admins` (Wave 3 Finding 19) is active, an Admin cannot revoke their last passkey if they have no TOTP device. This prevents Admin MFA lockout. Keep this guard?
6. **Pre-migration backward compatibility:** Existing JWTs without `sid` claim continue to work via `tv`-only check until they expire (max 24h). Zero-downtime migration with no forced re-login. Acceptable?
7. **`API-149` self-revoke guard (`409 cannot_revoke_current_session`):** Prevents users from accidentally invalidating their own active session. They must use `API-146` (logout) or `API-07` (logout-all) instead. Keep this UX guard?
